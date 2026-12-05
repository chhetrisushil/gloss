//! The sweep of the terminal view (D84, P5, P6, P15): every position of every trace case at
//! three sizes, forwards and back, through the real `Viewer`; then a key script through the real
//! `session` and `run_loop` on a `FakeTerminal`; then hostile text. The ANSI output of every
//! screen goes through `only_known_escapes`, which does not share code with `clean`.
//! Every position of every case is drawn (the whole sweep takes a few seconds).

mod step_support;

use gloss::step::term::fake::{FakeTerminal, Input};
use gloss::step::term::grid::{Grid, Style, only_known_escapes};
use gloss::step::term::keys::Key;
use gloss::step::term::run::run_loop;
use gloss::step::term::screen::panels;
use gloss::step::term::session::session;
use gloss::step::term::viewer::Viewer;
use step_support::{MIN_TRACE_CASES, timeline_of, timeline_text, trace_cases};

const SIZES: [(usize, usize); 3] = [(80, 24), (120, 40), (200, 50)];

/// The checks every screen must pass; `pos` of `n` steps.
fn check(g: &Grid, (w, h): (usize, usize), pos: usize, n: usize) -> Result<(), String> {
    let text = g.text();
    let rows: Vec<&str> = text.lines().collect();
    if rows.len() != h {
        return Err(format!("{} rows, want {h}", rows.len()));
    }
    if let Some(r) = rows.iter().find(|r| r.chars().count() > w) {
        return Err(format!("row longer than {w}: {r:?}"));
    }
    let head = format!("step {pos} of {n} | ");
    if !rows[0].starts_with(&head) {
        return Err(format!("status line {:?} lacks {head:?}", rows[0]));
    }
    let p = panels(w, h, false);
    let rects: Vec<_> = [Some(p.source), Some(p.calls), Some(p.condition), p.chart]
        .into_iter()
        .chain([p.values, p.output])
        .flatten()
        .collect();
    for row in 0..h {
        for col in 0..w {
            let c = g.cell(col, row);
            if c.ch.is_control() {
                return Err(format!("control {:?} at {col},{row}", c.ch));
            }
            if c.style == Style::Heading {
                let status = row == 0 && col < format!("step {pos} of {n}").len();
                let title = rects
                    .iter()
                    .any(|r| r.row == row && col >= r.col + 2 && col + 2 < r.col + r.w);
                if !(status || title) {
                    return Err(format!("Heading outside a title at {col},{row}"));
                }
            }
        }
    }
    for colour in [true, false] {
        only_known_escapes(&g.ansi(colour)).map_err(|e| format!("escapes: {e}"))?;
    }
    Ok(())
}

/// X13 (P15): a lit box brings a Reverse cell into the chart panel; no lit box, none.
fn check_lit(g: &Grid, size: (usize, usize), lit: bool) -> Result<(), String> {
    let Some(r) = panels(size.0, size.1, false).chart else {
        return Ok(());
    };
    let any = (r.row..r.row + r.h)
        .any(|y| (r.col..r.col + r.w).any(|x| g.cell(x, y).style == Style::Reverse));
    match (lit, any) {
        (true, false) => Err("a lit box but no Reverse cell in the chart".into()),
        (false, true) => Err("no lit box but a Reverse cell in the chart".into()),
        _ => Ok(()),
    }
}

/// Every cell outside the chart panel. The chart's pan is view state (P13: follow keeps the
/// scroll while the lit box is in view), so it may differ after a round trip; the rest may not.
fn outside_chart(g: &Grid, (w, h): (usize, usize)) -> Vec<(char, Style)> {
    let chart = panels(w, h, false).chart;
    let inside = |x: usize, y: usize| {
        chart.is_some_and(|r| x >= r.col && x < r.col + r.w && y >= r.row && y < r.row + r.h)
    };
    let cells = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
    let kept = cells.filter(|&(x, y)| !inside(x, y));
    kept.map(|(x, y)| (g.cell(x, y).ch, g.cell(x, y).style))
        .collect()
}

fn sweep_case(program: &std::path::Path) -> Result<usize, String> {
    let (checked, t) = timeline_of(program)?;
    let (_, models) = timeline_of(program)?;
    let n = models.steps.len();
    // The cursor at every position, from the engine's own forward replay.
    let mut m = models.initial();
    let mut cursors = vec![m.cursor.clone()];
    for step in &models.steps {
        for c in &step.changes {
            m.apply(c)?;
        }
        cursors.push(m.cursor.clone());
    }
    let charts = checked.text_charts();
    drop(t);
    let mut seen = 0;
    for size in SIZES {
        let mut v = Viewer::new(timeline_of(program)?.1, checked.text_charts());
        let mut forward = Vec::new();
        for p in 0..=n {
            let g = v.screen(size.0, size.1);
            check(&g, size, p, n).map_err(|e| format!("forward {size:?} p{p}: {e}"))?;
            let cur = cursors.get(p).unwrap();
            let lit = charts
                .iter()
                .find(|c| c.feature == cur.feature)
                .is_some_and(|c| !c.lit(cur.line, cur.end).is_empty());
            check_lit(&g, size, lit).map_err(|e| format!("{size:?} p{p}: {e}"))?;
            forward.push(outside_chart(&g, size));
            seen += 1;
            if p < n {
                v.key(Key::Char('n'))?;
            }
        }
        for p in (0..n).rev() {
            v.key(Key::Char('b'))?;
            let g = v.screen(size.0, size.1);
            check(&g, size, p, n).map_err(|e| format!("back {size:?} p{p}: {e}"))?;
            if outside_chart(&g, size) != forward[p] {
                return Err(format!("{size:?}: p{p} differs back from forwards"));
            }
            seen += 1;
        }
        // A jump to the middle, the end and the start draws a clean screen too.
        let mut j = Viewer::new(timeline_of(program)?.1, checked.text_charts());
        for p in [n / 2, n, 0] {
            j.goto(p)?;
            check(&j.screen(size.0, size.1), size, p, n)
                .map_err(|e| format!("goto {size:?} p{p}: {e}"))?;
        }
    }
    // Every position forwards and every one but the last back, at every size.
    if seen != SIZES.len() * (2 * n + 1) {
        return Err(format!("drew {seen} screens for {n} steps"));
    }
    Ok(seen)
}

#[test]
fn every_position_of_every_case_at_three_sizes() {
    let cases = trace_cases();
    let mut seen = 0;
    let mut failures = Vec::new();
    for program in &cases {
        match std::panic::catch_unwind(|| sweep_case(program)) {
            Ok(Ok(k)) => seen += k,
            Ok(Err(e)) => failures.push(format!("{}: {e}", program.display())),
            Err(_) => failures.push(format!("{}: panicked", program.display())),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(cases.len() >= MIN_TRACE_CASES, "only {} cases", cases.len());
    assert!(seen > cases.len() * SIZES.len());
}

fn keys() -> Vec<Input> {
    let bytes = |s: &str| Input::Bytes(s.as_bytes().to_vec());
    let mut script: Vec<Input> = ["G", "g", "n", "n", "b", "o", "u", ":", "3", "\r", " "]
        .iter()
        .map(|k| bytes(k))
        .collect();
    script.extend((0..5).map(|_| Input::Timeout));
    script.extend(
        [" ", "+", "-", "H", "J", "K", "L", "f", "\t", "?", "?", "q"]
            .iter()
            .map(|k| bytes(k)),
    );
    script
}

/// A key script through `session` and `run_loop`: status 0, one restore, known escapes only.
fn script(checked: &gloss::Checked, t: gloss::step::Timeline, colour: bool) -> Result<(), String> {
    let mut term = FakeTerminal::new().with_input(keys());
    let mut viewer = Viewer::new(t, checked.text_charts());
    let mut err = Vec::new();
    let status = session(&mut term, &mut err, |t| run_loop(t, &mut viewer, colour));
    if status != 0 || !err.is_empty() {
        return Err(format!(
            "status {status}, err {:?}",
            String::from_utf8_lossy(&err)
        ));
    }
    let restores = term.log.iter().filter(|l| l.starts_with("restore")).count();
    if restores != 1 {
        return Err(format!("{restores} restores"));
    }
    only_known_escapes(&term.written)
}

#[test]
fn the_key_script_runs_on_every_case() {
    for program in trace_cases() {
        for colour in [true, false] {
            let (checked, t) = timeline_of(&program).unwrap();
            script(&checked, t, colour).unwrap_or_else(|e| panic!("{}: {e}", program.display()));
        }
    }
}

#[test]
fn hostile_text_never_reaches_the_terminal() {
    // One of every R8 class: C0 (ESC, BEL, CR, LF, tab), DEL, C1, line and paragraph
    // separators, every bidi control, zero-width and format characters, a tag character.
    let classes = "\u{1b}[2J\u{7}\r\n\t\u{7f}\u{85}\u{9b}\u{2028}\u{2029}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}\u{2066}\u{2067}\u{2068}\u{2069}\u{200e}\u{200f}\u{61c}\u{200b}\u{200c}\u{200d}\u{2060}\u{feff}\u{ad}\u{e0041}";
    // The program text cannot hold a line break; the trace (JSON `\u` escapes) holds all.
    let evil: String = classes.chars().filter(|c| !"\r\n\t".contains(*c)).collect();
    let json: String = classes
        .encode_utf16()
        .map(|u| format!("\\u{u:04x}"))
        .collect();
    let program = format!(
        "feature start\n  ask \"{evil}\" into who\n  set who to \"{evil}\"\n  show \"{evil}\"\n"
    );
    let trace = format!(
        "{{\"line\":2,\"event\":\"show\",\"text\":\"{json}\"}}\n\
         {{\"line\":2,\"event\":\"ask\",\"name\":\"who\",\"question\":\"{json}\",\"answer\":\"{json}\"}}\n\
         {{\"line\":3,\"event\":\"set\",\"name\":\"who\",\"from\":{{\"text\":\"{json}\"}},\"to\":{{\"text\":\"{json}\"}}}}\n\
         {{\"line\":4,\"event\":\"show\",\"text\":\"{json}\"}}\n"
    );
    let (checked, t) = timeline_text(&program, &trace).unwrap();
    let n = t.steps.len();
    drop(t);
    // The narrow screen shows the chart; with Tab it shows the values and output instead.
    let views = [
        (80, 24, true),
        (80, 24, false),
        (120, 40, false),
        (200, 50, false),
    ];
    let mut shown = 0;
    for (w, h, tab) in views {
        let (_, t) = timeline_text(&program, &trace).unwrap();
        let mut v = Viewer::new(t, checked.text_charts());
        for p in 0..=n {
            v.goto(p).unwrap();
            if tab && p == 0 {
                v.key(Key::Tab).unwrap();
            }
            let g = v.screen(w, h);
            let text = g.text();
            for colour in [true, false] {
                let bytes = g.ansi(colour);
                only_known_escapes(&bytes).unwrap();
                let out = String::from_utf8(bytes).unwrap();
                assert!(!out.contains("\u{1b}[2J"), "a clear reached the output");
                for bad in classes.chars().filter(|c| !"\u{1b}[2J".contains(*c)) {
                    let tabbed = bad == '\t';
                    assert!(tabbed || !out.contains(bad), "{bad:?} reached the output");
                    assert!(
                        tabbed || bad == '\n' || !text.contains(bad),
                        "{bad:?} reached the screen"
                    );
                }
            }
            // The cleaned text itself is on the screen (values and output when they show).
            let right = text.lines().any(|l| {
                l.chars()
                    .skip(w / 2)
                    .collect::<String>()
                    .contains("\u{b7}[2J\u{b7}")
            });
            if p == n && (tab || w >= 120) {
                assert!(
                    right,
                    "{w}x{h}: the cleaned text is not in the right column"
                );
                shown += 1;
            }
        }
    }
    assert_eq!(shown, 3);
    let (checked, t) = timeline_text(&program, &trace).unwrap();
    script(&checked, t, true).unwrap();
}
