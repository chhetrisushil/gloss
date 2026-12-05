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
    let tops = [p.source.row, p.calls.row, p.condition.row];
    for row in 0..h {
        for col in 0..w {
            let c = g.cell(col, row);
            if c.ch.is_control() {
                return Err(format!("control {:?} at {col},{row}", c.ch));
            }
            if c.style == Style::Heading {
                let status = row == 0 && col < format!("step {pos} of {n}").len();
                let title = tops.contains(&row) || p.chart.is_some_and(|r| r.row == row);
                let right = [p.values, p.output].iter().flatten().any(|r| r.row == row);
                if !(status || title || right) {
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
    let evil = "\u{1b}[2J\u{202e}evil\u{7}\u{85}\u{9b}31m\u{200b}";
    let json = "\\u001b[2J\\u202eevil\\u0007\\u0085\\u009b31m\\u200b";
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
    let mut v = Viewer::new(t, checked.text_charts());
    let mut seen = String::new();
    for size in SIZES {
        for p in 0..=n {
            v.goto(p).unwrap();
            let g = v.screen(size.0, size.1);
            for bad in [
                '\u{1b}', '\u{202e}', '\u{7}', '\u{85}', '\u{9b}', '\u{200b}',
            ] {
                assert!(!g.text().contains(bad), "{bad:?} reached the screen");
            }
            for colour in [true, false] {
                only_known_escapes(&g.ansi(colour)).unwrap();
            }
            seen.push_str(&g.text());
        }
    }
    assert!(
        seen.contains("\u{b7}[2J\u{b7}evil"),
        "the cleaned text is shown"
    );
    let (checked, t) = timeline_text(&program, &trace).unwrap();
    script(&checked, t, true).unwrap();
}
