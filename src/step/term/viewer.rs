//! The whole screen of the terminal view (P5, P8 to P11, P13, P15): the status
//! line, the panels and the hint line, drawn into one `Grid`. Program text
//! reaches the grid only through the panels and the grid's put functions.

use super::app::{App, Effect};
use super::grid::{Grid, Rect, Style};
use super::keys::Key;
use super::panels;
use super::player::Player;
use super::screen;
use crate::flowchart::TextChart;
use crate::step::Timeline;

/// P12: every key, the key column padded to 13.
const HELP: [(&str, &str); 13] = [
    ("n or Right", "next step"),
    ("b or Left", "back one step"),
    ("o", "over: next step at the same depth or shallower"),
    ("u", "out: next step in the caller"),
    ("g, G", "first, last step"),
    (":", "type a step number, then Enter"),
    ("space", "play or pause"),
    ("+, -", "speed"),
    ("H J K L", "scroll the chart left, down, up, right"),
    ("f", "follow the running box"),
    ("Tab", "flowchart or values (below 120 columns)"),
    ("?", "this help"),
    ("q", "quit"),
];

/// The help panel fills the body rows between the status and hint lines.
fn help(g: &mut Grid, w: usize, h: usize) {
    screen::frame(
        g,
        Rect {
            col: 0,
            row: 1,
            w,
            h: h - 2,
        },
        "help",
    );
    let inside = Rect {
        col: 1,
        row: 2,
        w: w - 2,
        h: h - 4,
    };
    for (k, (key, what)) in HELP.iter().enumerate() {
        g.put_clipped(
            inside,
            inside.row + k,
            &format!("{key:<13}{what}"),
            Style::Plain,
        );
    }
}

pub struct Viewer {
    player: Player,
    charts: Vec<TextChart>,
    app: App,
    /// The width of the last screen built (0 before the first), for keys that depend on it.
    width: usize,
}

impl Viewer {
    pub fn new(timeline: Timeline, charts: Vec<TextChart>) -> Viewer {
        Viewer {
            player: Player::new(timeline),
            charts,
            app: App::new(),
            width: 0,
        }
    }

    pub fn key(&mut self, key: Key) -> Result<Effect, String> {
        // From 120 columns both the chart and the values show, so Tab has nothing to swap
        // and must not flip state that would surface when the window narrows (M11).
        if key == Key::Tab && self.width >= 120 && !self.app.help() {
            return Ok(Effect::None);
        }
        self.app.key(key, &mut self.player)
    }

    pub fn tick(&mut self) -> Result<Effect, String> {
        self.app.tick(&mut self.player)
    }

    pub fn goto(&mut self, pos: usize) -> Result<(), String> {
        self.player.goto(pos)
    }

    pub fn playing(&self) -> bool {
        self.app.playing()
    }

    pub fn pos(&self) -> usize {
        self.player.pos()
    }

    /// The screen at `w` by `h`: exactly that size, or the P5 notice below 80 by 24.
    pub fn screen(&mut self, w: usize, h: usize) -> Grid {
        self.width = w;
        let mut g = Grid::new(w, h);
        if w < 80 || h < 24 {
            let all = Rect {
                col: 0,
                row: 0,
                w,
                h,
            };
            g.put_clipped(all, 0, &screen::too_small(w, h), Style::Plain);
            return g;
        }
        let (pos, len) = (self.player.pos(), self.player.len());
        let playing = self.app.playing().then(|| self.app.speed());
        let line = screen::status_line(w, pos, len, self.player.caption(), playing);
        g.put(0, 0, &line, Style::Plain);
        g.put(0, 0, &format!("step {pos} of {len}"), Style::Heading);
        let jump = self.app.jump().map(|d| (d, len));
        g.put(0, h - 1, &screen::hint_line(w, jump), Style::Plain);
        if self.app.help() {
            help(&mut g, w, h);
        } else {
            self.panels(&mut g, w, h);
        }
        g
    }

    fn panels(&mut self, g: &mut Grid, w: usize, h: usize) {
        let model = self.player.model();
        let p = screen::panels(w, h, self.app.show_values());
        let cursor = &model.cursor;
        let timeline = self.player.timeline();
        let unit_of = |name: &str| {
            let feature = timeline.features.iter().find(|f| f.name == name);
            debug_assert!(feature.is_some(), "no feature {name:?} in the timeline");
            feature.map_or(0, |f| f.unit)
        };
        // The cursor's line is in the file the step's own line is in (R6), except at an enter,
        // where the cursor is on the callee's first line, in the callee's file. A leave has
        // its callee as the cursor's feature but the caller's line.
        let unit = match (self.player.pos(), cursor.end) {
            (n, true) => {
                // `build` never ends a cursor at a leave before the first step.
                debug_assert!(n > 0, "a leave cursor at position 0");
                timeline.steps[n - 1].unit
            }
            _ => unit_of(&cursor.feature),
        };
        // A frame's call line is in its caller's file, the frame below it.
        let waiting: Vec<u32> = model
            .frames
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(k, _)| unit_of(&model.frames[k - 1].feature) == unit)
            .filter_map(|(_, f)| f.call_line)
            .collect();
        let (title, src) = match unit {
            0 => ("source".to_string(), &timeline.source),
            n => (
                format!("source {}", timeline.used[n - 1].0),
                &timeline.used[n - 1].1,
            ),
        };
        screen::frame(g, p.source, &title);
        panels::draw_source(g, p.source, src, cursor.line, &waiting);
        screen::frame(g, p.calls, "calls");
        panels::draw_calls(g, p.calls, &model.frames);
        screen::frame(g, p.condition, "condition");
        panels::draw_condition(g, p.condition, model);
        if let Some(r) = p.values {
            screen::frame(g, r, "values");
            panels::draw_values(g, r, model);
        }
        if let Some(r) = p.output {
            screen::frame(g, r, "output");
            panels::draw_output(g, r, model);
        }
        if let Some(r) = p.chart {
            let title = panels::chart_title(&cursor.feature, self.app.follow());
            screen::frame(g, r, &title);
            let chart = self.charts.iter().find(|c| c.feature == cursor.feature);
            let lit = chart
                .map(|c| c.lit(cursor.line, cursor.end))
                .unwrap_or_default();
            // P13: follow the lit box, then keep the scroll inside the chart.
            let view = (r.w.saturating_sub(2), r.h.saturating_sub(2));
            if let (true, Some(c)) = (self.app.follow(), chart) {
                let s = panels::follow_scroll(c, &lit, view, self.app.scroll());
                self.app.set_scroll_to(s.0, s.1);
            }
            if let Some(c) = chart {
                let max = panels::max_scroll(c, view);
                self.app.clamp_scroll(max.0, max.1);
            }
            panels::draw_chart(g, r, chart, &lit, self.app.scroll());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewer(name: &str, pos: usize) -> Viewer {
        let dir = format!("{}/tests/step_cases/{name}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(format!("{dir}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{dir}.trace")).unwrap();
        let checked = crate::check_program(&text).1.unwrap();
        let mut v = Viewer::new(checked.timeline(&trace).unwrap(), checked.text_charts());
        v.goto(pos).unwrap();
        v
    }

    fn rows(g: &Grid) -> Vec<String> {
        g.text().lines().map(String::from).collect()
    }

    fn screen(name: &str, pos: usize, w: usize, h: usize) -> Vec<String> {
        rows(&viewer(name, pos).screen(w, h))
    }

    #[test]
    fn the_status_line_is_the_first_row() {
        let r = screen("call_recursion", 5, 80, 24);
        let want = "step 5 of 10 | line 5: calling gcd with a = 12, b = 0 | paused";
        assert_eq!(r[0].trim_end(), want);
        let g = viewer("call_recursion", 5).screen(80, 24);
        assert_eq!(g.cell(0, 0).style, Style::Heading);
        assert_eq!(g.cell(13, 0).style, Style::Plain);
    }

    #[test]
    fn the_hint_is_the_last_row_and_the_jump_prompt_replaces_it() {
        assert_eq!(
            screen("call_recursion", 5, 80, 24)[23].trim_end(),
            screen::HINT
        );
        let mut v = viewer("call_recursion", 5);
        for k in [Key::Char(':'), Key::Char('1'), Key::Char('2')] {
            v.key(k).unwrap();
        }
        let last = rows(&v.screen(80, 24))[23].clone();
        assert_eq!(last.trim_end(), "jump to step (0 to 10): 12");
    }

    #[test]
    fn the_borders_have_their_titles() {
        let r = screen("call_recursion", 5, 80, 24);
        assert!(r[1].starts_with("\u{250c} source \u{2500}"), "{}", r[1]);
        assert_eq!(r[1].chars().nth(40), Some('\u{250c}'));
        assert!(r[1].contains(" flowchart gcd (follow) "), "{}", r[1]);
        let r = screen("call_recursion", 5, 120, 40);
        let title: String = r[1].chars().skip(60).take(24).collect();
        assert_eq!(title, "\u{250c} flowchart gcd (follow)");
        assert!(r.iter().any(|l| l.contains("\u{250c} calls ")));
        assert!(r.iter().any(|l| l.contains("\u{250c} condition ")));
        assert!(r.iter().any(|l| l.contains("\u{250c} values ")));
        assert!(r.iter().any(|l| l.contains("\u{250c} output ")));
    }

    #[test]
    fn too_small_shows_only_the_notice() {
        for (w, h) in [(79, 24), (80, 23)] {
            let r = screen("call_recursion", 5, w, h);
            assert_eq!(r.len(), h, "{r:?}");
            let want = screen::too_small(w, h);
            assert_eq!(r[0].trim_end(), want.chars().take(w).collect::<String>());
            assert!(r[1..].iter().all(|l| l.trim().is_empty()));
        }
    }

    #[test]
    fn the_screen_is_exactly_w_by_h() {
        for (w, h) in [(80, 24), (120, 40), (200, 60)] {
            let r = screen("call_recursion", 5, w, h);
            assert_eq!(r.len(), h);
            assert!(r.iter().all(|l| l.chars().count() <= w));
            assert_eq!(viewer("call_recursion", 5).screen(w, h).height(), h);
        }
    }

    #[test]
    fn the_calls_panel_has_four_rows_at_position_5() {
        let r = screen("call_recursion", 5, 80, 24);
        let at = r.iter().position(|l| l.contains(" calls ")).unwrap();
        let got: Vec<String> = (1..5)
            .map(|k| r[at + k].chars().take(39).collect::<String>())
            .map(|s| s.trim_end().to_string())
            .collect();
        let want = [
            "  start",
            "  gcd  (line 8)",
            "  gcd  (line 5)",
            "> gcd  (line 5)",
        ];
        assert_eq!(got, want.map(|s| format!("\u{2502}{s}")));
    }

    #[test]
    fn the_current_source_line_is_marked_and_reverse() {
        let g = viewer("call_recursion", 5).screen(80, 24);
        let r = rows(&g);
        assert!(r[2].starts_with("\u{2502}>  1 feature gcd"), "{}", r[2]);
        assert!((1..39).all(|c| g.cell(c, 2).style == Style::Reverse));
        assert_eq!(g.cell(1, 3).style, Style::Plain);
    }

    #[test]
    fn tab_swaps_chart_for_values_at_80_and_not_at_120() {
        let mut v = viewer("call_recursion", 5);
        assert_eq!(v.key(Key::Tab), Ok(Effect::Redraw));
        let r = rows(&v.screen(80, 24));
        assert!(
            r[1].contains(" values ") && !r[1].contains("flowchart"),
            "{}",
            r[1]
        );
        assert!(r.iter().any(|l| l.contains(" output ")));
        let r = rows(&v.screen(120, 40));
        assert!(r[1].contains(" flowchart gcd"), "{}", r[1]);
        assert!(r.iter().any(|l| l.contains(" values ")));
    }

    #[test]
    fn tab_is_ignored_at_120_columns_and_leaves_no_hidden_state() {
        let mut v = viewer("call_recursion", 5);
        let wide = rows(&v.screen(120, 40));
        assert_eq!(v.key(Key::Tab), Ok(Effect::None));
        assert_eq!(rows(&v.screen(120, 40)), wide);
        // Narrowed later, the chart is still where it was.
        let r = rows(&v.screen(80, 24));
        assert!(r[1].contains(" flowchart gcd"), "{}", r[1]);
        assert_eq!(v.key(Key::Tab), Ok(Effect::Redraw));
    }

    /// The running box is reverse inside the chart panel's inside (cols 41 to 78, rows 2 to 21
    /// at 80 by 24), at every step of every case, even when it lies past the unscrolled view.
    #[test]
    fn the_running_box_is_reverse_in_the_chart_even_off_the_window() {
        let dir = format!("{}/tests/step_cases", env!("CARGO_MANIFEST_DIR"));
        let mut off_window = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if path.extension().is_none_or(|e| e != "gloss") {
                continue;
            }
            let len = viewer(name, 0).player.len();
            for pos in 0..=len {
                let mut v = viewer(name, pos);
                let (cur, c) = (v.player.model().cursor.clone(), v.charts.clone());
                let chart = c.iter().find(|c| c.feature == cur.feature).unwrap();
                let lit = chart.lit(cur.line, cur.end);
                off_window += lit.iter().any(|&i| {
                    let b = &chart.boxes[i];
                    b.col + b.w > 38 || b.row + b.h > 20
                }) as usize;
                let g = v.screen(80, 24);
                let cells = |f: &dyn Fn(usize, usize) -> bool| {
                    (1..23)
                        .flat_map(|r| (40..80).map(move |c| (c, r)))
                        .filter(|&(c, r)| g.cell(c, r).style == Style::Reverse && f(c, r))
                        .count()
                };
                let inside = cells(&|c, r| (41..79).contains(&c) && (2..22).contains(&r));
                assert_eq!(cells(&|_, _| true), inside, "{name} step {pos}");
                assert_eq!(inside > 0, !lit.is_empty(), "{name} step {pos}");
            }
        }
        assert!(off_window > 0, "no case lights a box past a 38 by 20 view");
    }

    const HELP: [&str; 13] = [
        "n or Right   next step",
        "b or Left    back one step",
        "o            over: next step at the same depth or shallower",
        "u            out: next step in the caller",
        "g, G         first, last step",
        ":            type a step number, then Enter",
        "space        play or pause",
        "+, -         speed",
        "H J K L      scroll the chart left, down, up, right",
        "f            follow the running box",
        "Tab          flowchart or values (below 120 columns)",
        "?            this help",
        "q            quit",
    ];

    #[test]
    fn help_replaces_the_panels_and_any_key_returns() {
        let mut v = viewer("call_recursion", 5);
        assert_eq!(v.key(Key::Char('?')), Ok(Effect::Redraw));
        for (w, h) in [(80, 24), (120, 40)] {
            let r = rows(&v.screen(w, h));
            assert!(r[0].starts_with("step 5 of 10 | "), "{}", r[0]);
            assert_eq!(r[h - 1].trim_end(), screen::HINT);
            assert!(r[1].starts_with("\u{250c} help \u{2500}"), "{}", r[1]);
            assert!(r[h - 2].starts_with("\u{2514}"), "{}", r[h - 2]);
            for (k, want) in HELP.iter().enumerate() {
                let got: String = r[2 + k].chars().skip(1).take(w - 2).collect();
                assert_eq!(got.trim_end(), *want);
            }
            assert!(
                !r.iter()
                    .any(|l| l.contains(" source ") || l.contains(" calls "))
            );
        }
        assert_eq!(v.key(Key::Char('n')), Ok(Effect::Redraw));
        assert_eq!(v.pos(), 5, "the key that closes help does nothing else");
        assert!(rows(&v.screen(80, 24))[1].starts_with("\u{250c} source"));
        v.key(Key::Char('?')).unwrap();
        assert_eq!(v.key(Key::Char('q')), Ok(Effect::Quit));
    }

    #[test]
    fn a_screen_has_no_control_characters_or_markup_effects() {
        let mut v = viewer("show_markup", 0);
        v.key(Key::Char('G')).unwrap();
        v.key(Key::Tab).unwrap();
        let g = v.screen(80, 24);
        let out = rows(&g)[1..]
            .iter()
            .find(|l| l.contains("\u{2502}</script>"))
            .unwrap()
            .clone();
        assert!(out.contains("\u{2502}</script><b>x"), "{out}");
        assert!(!g.text().chars().any(|c| c.is_control() && c != '\n'));
    }

    const CASES: [&str; 13] = [
        "ask_then_set",
        "call_recursion",
        "check_repeat_while",
        "fail_item",
        "file_load_bad_row",
        "file_load_rows",
        "loop_feature_root",
        "loop_list",
        "loop_table",
        "nested_grid",
        "nested_linked_list",
        "set_field_in_loop",
        "show_markup",
    ];

    /// The cursor chart's maximum scroll in the 80 by 24 chart view (38 by 20).
    fn max_at(v: &Viewer) -> (usize, usize) {
        let cur = &v.player.model().cursor;
        let c = v.charts.iter().find(|c| c.feature == cur.feature).unwrap();
        panels::max_scroll(c, (38, 20))
    }

    /// A case and last step whose chart scrolls at least `need` columns and rows.
    fn scrolling(need: (usize, usize)) -> Viewer {
        for name in CASES {
            let mut v = viewer(name, 0);
            for pos in 0..=v.player.len() {
                v.goto(pos).unwrap();
                let m = max_at(&v);
                if m.0 >= need.0 && m.1 >= need.1 {
                    return v;
                }
            }
        }
        panic!("no chart scrolls {need:?}");
    }

    fn press(v: &mut Viewer, k: char, n: usize) {
        for _ in 0..n {
            v.key(Key::Char(k)).unwrap();
        }
    }

    fn title(v: &mut Viewer) -> String {
        rows(&v.screen(80, 24))[1].clone()
    }

    #[test]
    fn scroll_keys_leave_follow_move_by_8_and_4_and_stop_at_the_edges() {
        let mut v = scrolling((17, 5));
        let max = max_at(&v);
        assert!(title(&mut v).contains("(follow)"));
        let s0 = v.app.scroll();
        press(&mut v, 'L', 1);
        press(&mut v, 'J', 1);
        let t = title(&mut v);
        assert!(!t.contains("(follow)") && t.contains("flowchart"), "{t}");
        assert_eq!(
            v.app.scroll(),
            ((s0.0 + 8).min(max.0), (s0.1 + 4).min(max.1))
        );
        press(&mut v, 'L', 60);
        press(&mut v, 'J', 60);
        title(&mut v);
        assert_eq!(v.app.scroll(), max);
        press(&mut v, 'H', 60);
        press(&mut v, 'K', 60);
        title(&mut v);
        assert_eq!(v.app.scroll(), (0, 0));
    }

    #[test]
    fn f_after_scrolling_away_brings_the_lit_box_back() {
        let mut v = scrolling((17, 5));
        press(&mut v, 'L', 60);
        press(&mut v, 'J', 60);
        assert!(!title(&mut v).contains("(follow)"));
        let cur = v.player.model().cursor.clone();
        let chart = v
            .charts
            .iter()
            .find(|c| c.feature == cur.feature)
            .unwrap()
            .clone();
        let lit = chart.lit(cur.line, cur.end);
        let bx = &chart.boxes[lit[0]];
        v.key(Key::Char('f')).unwrap();
        assert!(title(&mut v).contains("(follow)"));
        let s = v.app.scroll();
        assert!(
            bx.col >= s.0 && bx.col + bx.w <= s.0 + 38 || bx.w > 38,
            "{s:?}"
        );
        assert!(
            bx.row >= s.1 && bx.row + bx.h <= s.1 + 20 || bx.h > 20,
            "{s:?}"
        );
        let g = v.screen(80, 24);
        let reversed = (41..79).any(|c| (2..22).any(|r| g.cell(c, r).style == Style::Reverse));
        assert!(reversed);
    }

    fn chart_reverse(g: &Grid) -> std::collections::BTreeSet<(usize, usize)> {
        (41..79)
            .flat_map(|c| (2..22).map(move |r| (c, r)))
            .filter(|&(c, r)| g.cell(c, r).style == Style::Reverse)
            .collect()
    }

    fn box_cells(
        v: &Viewer,
        pick: &dyn Fn(&crate::flowchart::ChartBox) -> bool,
    ) -> Vec<(usize, usize)> {
        let cur = &v.player.model().cursor;
        let c = v.charts.iter().find(|c| c.feature == cur.feature).unwrap();
        let s = v.app.scroll();
        let mut out = vec![];
        for b in c.boxes.iter().filter(|b| pick(b)) {
            for (col, row) in
                (b.col..b.col + b.w).flat_map(|c| (b.row..b.row + b.h).map(move |r| (c, r)))
            {
                if col >= s.0 && col < s.0 + 38 && row >= s.1 && row < s.1 + 20 {
                    out.push((41 + col - s.0, 2 + row - s.1));
                }
            }
        }
        out
    }

    #[test]
    fn a_leave_lights_only_the_end_box_and_a_line_step_only_that_lines_box() {
        for pos in [7, 9] {
            let mut v = viewer("call_recursion", pos);
            let g = v.screen(80, 24);
            let want = box_cells(&v, &|b| b.end);
            assert!(!want.is_empty());
            let got: Vec<_> = chart_reverse(&g).into_iter().collect();
            let mut want = want;
            want.sort();
            assert_eq!(got, want, "step {pos}");
        }
        for (pos, line) in [(5, 1), (2, 3)] {
            let mut v = viewer("call_recursion", pos);
            let g = v.screen(80, 24);
            let mut want = box_cells(&v, &|b| !b.end && b.line == line);
            want.sort();
            assert!(!want.is_empty(), "step {pos}");
            assert_eq!(
                chart_reverse(&g).into_iter().collect::<Vec<_>>(),
                want,
                "step {pos}"
            );
        }
    }

    fn text_at(g: &Grid, col: usize, row: usize, n: usize) -> String {
        (col..col + n)
            .map(|c| g.cell(c, row).ch)
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    #[test]
    fn condition_values_and_output_show_their_content_at_their_rects() {
        // 80 by 24: the condition is in the left column, values and output after Tab.
        let mut v = viewer("check_repeat_while", 6);
        let g = v.screen(80, 24);
        assert_eq!(text_at(&g, 0, 19, 11), "\u{250c} condition");
        assert_eq!(text_at(&g, 1, 20, 38), "line 3: n is less than 2");
        assert_eq!(text_at(&g, 1, 21, 38), "n = 2 -> no");
        v.key(Key::Tab).unwrap();
        let g = v.screen(80, 24);
        assert_eq!(text_at(&g, 41, 2, 38), "n = 2");
        let mut v = viewer("fail_item", 3);
        v.key(Key::Tab).unwrap();
        let g = v.screen(80, 24);
        assert_eq!(text_at(&g, 40, 12, 8), "\u{250c} output");
        assert_eq!(text_at(&g, 41, 13, 38), "have xs");
        assert_eq!(
            text_at(&g, 41, 14, 38),
            "failure 2: there is no item 7 in xs; \u{2026}"
        );
        assert_eq!(text_at(&g, 41, 2, 38), "xs = list of 4, 9, 2");
        // 120 by 40: values at (60, 20), output at (60, 30).
        let g = v.screen(120, 40);
        assert_eq!(text_at(&g, 60, 20, 8), "\u{250c} values");
        assert_eq!(text_at(&g, 61, 21, 40), "xs = list of 4, 9, 2");
        assert_eq!(text_at(&g, 60, 30, 8), "\u{250c} output");
        assert_eq!(text_at(&g, 61, 31, 40), "have xs");
        assert!(text_at(&g, 61, 32, 58).starts_with("failure 2: there is no item 7"));
        let mut v = viewer("loop_list", 4);
        v.key(Key::Tab).unwrap();
        let g = v.screen(80, 24);
        assert_eq!(text_at(&g, 41, 2, 38), "prices = list of 150, 20");
        assert_eq!(text_at(&g, 41, 3, 38), "price = 20");
        assert_eq!(g.cell(41 + 22, 2).style, Style::Reverse);
        assert_eq!(g.cell(41 + 17, 2).style, Style::Plain);
        assert_eq!(g.cell(41, 2).style, Style::Plain);
    }

    #[test]
    fn any_key_closes_help_and_q_quits_from_it() {
        for k in [
            Key::Esc,
            Key::Tab,
            Key::Char('3'),
            Key::Char('?'),
            Key::Char('x'),
        ] {
            let mut v = viewer("call_recursion", 5);
            v.key(Key::Char('?')).unwrap();
            assert_eq!(v.key(k), Ok(Effect::Redraw), "{k:?}");
            let r = rows(&v.screen(80, 24));
            assert!(r[1].starts_with("\u{250c} source"), "{k:?}");
            assert_eq!(v.pos(), 5);
            assert!(
                r[1].contains("flowchart"),
                "Tab inside help must not flip: {k:?}"
            );
        }
        let mut v = viewer("call_recursion", 5);
        v.key(Key::Char('?')).unwrap();
        assert_eq!(v.key(Key::Char('q')), Ok(Effect::Quit));
    }

    #[test]
    fn keys_work_while_the_screen_is_too_small() {
        let mut v = viewer("call_recursion", 5);
        assert!(rows(&v.screen(79, 24))[0].starts_with("the terminal is"));
        assert_eq!(v.key(Key::Char('n')), Ok(Effect::Redraw));
        assert_eq!(v.pos(), 6);
        assert!(rows(&v.screen(79, 24))[0].starts_with("the terminal is"));
        assert!(rows(&v.screen(80, 24))[0].starts_with("step 6 of 10 | "));
    }

    const MAIN: &str = "use \"r.gloss\"\n\nfeature start\n  run f of r.gloss\n";
    const USED: &str = "feature f\n  run g\n\nfeature g\n  show 1\n";
    const TRACE: &str = concat!(
        r#"{"line":4,"event":"enter","feature":"f of r.gloss","inputs":{}}"#,
        "\n",
        r#"{"line":2,"source":"r.gloss","event":"enter","feature":"g of r.gloss","inputs":{}}"#,
        "\n",
        r#"{"line":5,"source":"r.gloss","event":"show","text":"1"}"#,
        "\n",
        r#"{"line":2,"source":"r.gloss","event":"leave","feature":"g of r.gloss"}"#,
        "\n",
        r#"{"line":4,"event":"leave","feature":"f of r.gloss"}"#,
        "\n",
    );

    fn multi(pos: usize) -> Vec<String> {
        let folder = crate::program::folder::MemFolder::new(&[("r.gloss", USED)]);
        let checked = crate::check_files("main.gloss", MAIN, &folder).1.unwrap();
        let mut v = Viewer::new(checked.timeline(TRACE).unwrap(), checked.text_charts());
        v.goto(pos).unwrap();
        rows(&v.screen(80, 24))
    }

    #[test]
    fn source_panel_shows_the_running_files_lines_and_path() {
        let r = multi(3);
        assert!(
            r[1].starts_with("\u{250c} source r.gloss \u{2500}"),
            "{}",
            r[1]
        );
        assert!(r[2].starts_with("\u{2502}   1 feature f"), "{}", r[2]);
        assert!(r[6].starts_with("\u{2502}>  5   show 1"), "{}", r[6]);
        // The leave step's line is the caller's, in the main file.
        let r = multi(5);
        assert!(r[1].starts_with("\u{250c} source \u{2500}"), "{}", r[1]);
        assert!(
            r[5].starts_with("\u{2502}>  4   run f of r.gloss"),
            "{}",
            r[5]
        );
    }

    #[test]
    fn waiting_lines_are_marked_in_their_own_file() {
        // At the show: g waits at line 2 of r.gloss; f waits at line 4 of the main file.
        let r = multi(3);
        assert!(r[3].starts_with("\u{2502}~  2   run g"), "{}", r[3]);
        assert!(r[5].starts_with("\u{2502}   4 feature g"), "{}", r[5]);
        // At the enter of g the cursor is on g's line 4; f waits at line 2, the main file's
        // line 4 is not marked in r.gloss.
        let r = multi(2);
        assert!(r[3].starts_with("\u{2502}~  2   run g"), "{}", r[3]);
        assert!(r[5].starts_with("\u{2502}>  4 feature g"), "{}", r[5]);
    }

    #[test]
    fn the_enter_step_shows_the_callees_file_and_the_leave_step_the_callers() {
        let r = multi(1);
        assert!(r[1].starts_with("\u{250c} source r.gloss "), "{}", r[1]);
        assert!(r[2].starts_with("\u{2502}>  1 feature f"), "{}", r[2]);
        assert!(r[3].starts_with("\u{2502}   2   run g"), "{}", r[3]);
    }

    #[test]
    fn calls_panel_names_a_used_files_feature() {
        let r = multi(3);
        let text = r.join("\n");
        assert!(text.contains("\u{2502}  f of r.gloss  (line 4)"), "{text}");
        assert!(text.contains("\u{2502}> g of r.gloss  (line 2)"), "{text}");
    }

    #[test]
    fn chart_panel_shows_a_used_files_chart() {
        let r = multi(3);
        assert!(
            r[1].contains(" flowchart g of r.gloss (follow) "),
            "{}",
            r[1]
        );
        let text = r.join("\n");
        assert!(text.contains("feature g"), "{text}");
    }
}
