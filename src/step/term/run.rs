//! The event loop of the terminal view (P2, P3, P5, P14, P24, P25): read, decode,
//! drive the viewer, play on timeouts, redraw, and end with the right status.

use super::app::Effect;
use super::keys::{Key, decode};
use super::session::{cannot, internal};
use super::tty::{Read, Terminal};
use super::viewer::Viewer;

/// The largest grid drawn (M3): a larger window or a misreported size is cut to this.
const MAX_SIZE: (usize, usize) = (1000, 500);

/// Ask the size (`None` or a zero is 80 by 24, P5; at most `MAX_SIZE`), build the screen,
/// write it. Returns the size it drew at.
fn draw<T: Terminal + ?Sized>(
    term: &mut T,
    viewer: &mut Viewer,
    colour: bool,
    size: Option<(usize, usize)>,
) -> Result<(usize, usize), String> {
    let (w, h) = size.unwrap_or_else(|| window(term));
    let grid = viewer.screen(w, h);
    term.write(&grid.ansi(colour)).map_err(|why| cannot(&why))?;
    Ok((w, h))
}

/// The window size as drawn: unknown or zero is 80 by 24, and it is at most `MAX_SIZE`.
fn window<T: Terminal + ?Sized>(term: &mut T) -> (usize, usize) {
    match term.size() {
        Some((w, h)) if w > 0 && h > 0 => (w.min(MAX_SIZE.0), h.min(MAX_SIZE.1)),
        _ => (80, 24),
    }
}

/// While nothing changes the window size is asked once a second: every tenth read timeout (M10).
const IDLE_CHECK: usize = 10;

/// Draw once, then loop on the 0.1 s read until quit, end of input or a signal.
/// One redraw per read that changed something. `Ok(status)` is the exit status;
/// `Err(text)` is for `session` to print after the restore (status 3).
pub fn run_loop<T: Terminal + ?Sized>(
    term: &mut T,
    viewer: &mut Viewer,
    colour: bool,
) -> Result<i32, String> {
    let mut shown = draw(term, viewer, colour, None)?;
    let (mut idle, mut seen) = (0, None);
    let mut buf = [0u8; 64];
    loop {
        let read = term.read(&mut buf).map_err(|why| cannot(&why))?;
        // A caught signal ends the loop at once; `session` makes the status.
        if term.pending_signal().is_some() {
            return Ok(0);
        }
        let mut redraw = false;
        match read {
            Read::Eof => return Ok(0),
            Read::Timeout => match viewer.tick().map_err(|why| internal(&why))? {
                Effect::Quit => return Ok(0),
                Effect::Redraw => redraw = true,
                Effect::None => {
                    idle += 1;
                    if idle >= IDLE_CHECK {
                        idle = 0;
                        let now = window(term);
                        redraw = now != shown;
                        // Kept only for this redraw: any later redraw asks again (P5).
                        seen = redraw.then_some(now);
                    }
                }
            },
            Read::Bytes(n) => {
                idle = 0;
                // Known limit (R15): a key sequence split across reads is decoded per read.
                for key in decode(&buf[..n]) {
                    if key == Key::Interrupt {
                        return Ok(0);
                    }
                    match viewer.key(key).map_err(|why| internal(&why))? {
                        Effect::Quit => return Ok(0),
                        Effect::Redraw => redraw = true,
                        Effect::None => {}
                    }
                }
            }
        }
        if redraw {
            shown = draw(term, viewer, colour, seen.take())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{FakeTerminal, Input};
    use super::super::session::{LEAVE, session};
    use super::*;

    fn viewer() -> Viewer {
        let dir = format!(
            "{}/tests/step_cases/call_recursion",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(format!("{dir}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{dir}.trace")).unwrap();
        let checked = crate::check_program(&text).1.unwrap();
        let mut v = Viewer::new(checked.timeline(&trace).unwrap(), checked.text_charts());
        v.goto(5).unwrap();
        v
    }

    fn bytes(s: &str) -> Input {
        Input::Bytes(s.as_bytes().to_vec())
    }

    fn go(t: &mut FakeTerminal) -> Result<i32, String> {
        run_loop(t, &mut viewer(), true)
    }

    fn written(t: &FakeTerminal) -> String {
        String::from_utf8(t.written.clone()).unwrap()
    }

    #[test]
    fn q_quits_with_status_zero_and_draws_once() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("q")]);
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.log, ["size"]);
    }

    #[test]
    fn keys_in_one_read_cause_one_redraw() {
        // X7: "nnq" would quit at once; the one-read case is "nn" then end of input.
        let mut t = FakeTerminal::new().with_input(vec![bytes("nn"), Input::Eof]);
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.log, ["size", "size"]);
        let input = vec![bytes("n"), bytes("n"), bytes("q")];
        let mut t = FakeTerminal::new().with_input(input);
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.log, ["size", "size", "size"]);
    }

    #[test]
    fn a_huge_size_is_clamped_before_the_grid_is_built() {
        let mut t = FakeTerminal::new()
            .with_input(vec![bytes("q")])
            .with_size(30000, 30000);
        go(&mut t).unwrap();
        let out = written(&t);
        assert!(out.contains("\x1b[500;1H") && !out.contains("\x1b[501;1H"));
    }

    #[test]
    fn a_none_size_means_80_by_24() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("n"), bytes("q")]);
        t.size = None;
        go(&mut t).unwrap();
        assert_eq!(t.log, ["size", "size"]);
        let out = written(&t);
        assert!(out.contains("\x1b[24;1H") && !out.contains("\x1b[25;1H"));
        let mut t = FakeTerminal::new()
            .with_input(vec![bytes("q")])
            .with_size(0, 5);
        go(&mut t).unwrap();
        assert!(written(&t).contains("\x1b[24;1H"));
        let mut t = FakeTerminal::new()
            .with_input(vec![bytes("q")])
            .with_size(5, 0);
        go(&mut t).unwrap();
        assert!(written(&t).contains("\x1b[24;1H"));
    }

    /// A size that changes after the first `.2` questions (80x24, then 120x40).
    struct Resizing(FakeTerminal, usize, usize);

    impl Terminal for Resizing {
        fn is_terminal(&self) -> bool {
            true
        }
        fn save(&mut self) -> Result<String, String> {
            self.0.save()
        }
        fn raw(&mut self) -> Result<(), String> {
            self.0.raw()
        }
        fn restore(&mut self, s: &str) -> Result<(), String> {
            self.0.restore(s)
        }
        fn size(&mut self) -> Option<(usize, usize)> {
            self.1 += 1;
            Some(if self.1 <= self.2 {
                (80, 24)
            } else {
                (120, 40)
            })
        }
        fn read(&mut self, b: &mut [u8]) -> Result<Read, String> {
            self.0.read(b)
        }
        fn write(&mut self, b: &[u8]) -> Result<(), String> {
            self.0.write(b)
        }
        fn install_signals(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn pending_signal(&self) -> Option<i32> {
            None
        }
        fn uninstall_signals(&mut self) {}
    }

    #[test]
    fn a_resize_is_picked_up_at_the_next_redraw() {
        let mut t = Resizing(
            FakeTerminal::new().with_input(vec![bytes("n"), bytes("q")]),
            0,
            1,
        );
        run_loop(&mut t, &mut viewer(), true).unwrap();
        let out = written(&t.0);
        assert!(out.contains("\x1b[24;1H") && out.contains("\x1b[40;1H"));
        assert_eq!(out.matches("\x1b[1;1H").count(), 2);
    }

    #[test]
    fn a_paused_viewer_checks_the_size_every_tenth_timeout_and_redraws_on_a_change() {
        let frames = |timeouts: usize| {
            let mut input: Vec<Input> = (0..timeouts).map(|_| Input::Timeout).collect();
            input.push(bytes("q"));
            let mut t = Resizing(FakeTerminal::new().with_input(input), 0, 1);
            run_loop(&mut t, &mut viewer(), true).unwrap();
            (written(&t.0).matches("\x1b[1;1H").count(), t.1)
        };
        // No size check, no redraw before the tenth timeout.
        assert_eq!(frames(9), (1, 1));
        // The tenth asks the size, sees the window grew, and redraws once.
        assert_eq!(frames(10), (2, 2));
        assert_eq!(frames(19), (2, 2));
        // The twentieth asks again: the size is the same, so no redraw.
        assert_eq!(frames(20), (2, 3));
    }

    #[test]
    fn a_key_redraw_after_an_unchanged_idle_check_asks_the_size_again() {
        // The idle check (10th timeout) sees the same 80x24; the window then grows, and the
        // redraw for `n` must ask again (P5) rather than reuse the idle check's answer.
        let mut input: Vec<Input> = (0..10).map(|_| Input::Timeout).collect();
        input.push(bytes("n"));
        input.push(bytes("q"));
        let mut t = Resizing(FakeTerminal::new().with_input(input), 0, 2);
        run_loop(&mut t, &mut viewer(), true).unwrap();
        assert_eq!(
            t.1, 3,
            "the first draw, the idle check and the key redraw each ask"
        );
        assert!(
            written(&t.0).contains("\x1b[40;1H"),
            "the key redraw uses the new size"
        );
    }

    #[test]
    fn play_advances_on_timeouts_and_stops_at_the_end() {
        let mut input = vec![bytes("+++++"), bytes(" ")];
        input.extend((0..30).map(|_| Input::Timeout));
        input.push(bytes("q"));
        let mut t = FakeTerminal::new().with_input(input);
        go(&mut t).unwrap();
        let out = written(&t);
        let last = &out[out.rfind("\x1b[1;1H").unwrap()..];
        assert!(last.contains("paused") && last.contains("step 10 of 10"));
        assert!(!out.contains("step 11"));
        // The first draw, "+++++", " ", then one frame per step taken (5 to 10).
        assert_eq!(out.matches("\x1b[1;1H").count(), 8);
    }

    #[test]
    fn a_paused_viewer_does_not_redraw_on_timeouts() {
        let mut input: Vec<Input> = (0..20).map(|_| Input::Timeout).collect();
        input.push(bytes("q"));
        let mut t = FakeTerminal::new().with_input(input);
        assert_eq!(go(&mut t), Ok(0));
        // The first draw, then the size check at the 10th and 20th timeout (M10): no redraw.
        assert_eq!(t.log, ["size", "size", "size"]);
        assert_eq!(written(&t).matches("\x1b[1;1H").count(), 1);
    }

    #[test]
    fn a_caught_signal_ends_the_loop_promptly() {
        let mut input: Vec<Input> = (0..3).map(|_| Input::Timeout).collect();
        input.push(Input::Panic);
        let mut t = FakeTerminal::new().with_input(input);
        t.signal_after = Some((3, 15));
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!((t.reads, t.log.len()), (3, 1));
    }

    #[test]
    fn end_of_input_and_ctrl_c_quit_with_status_zero() {
        let mut t = FakeTerminal::new().with_input(vec![Input::Eof]);
        assert_eq!(go(&mut t), Ok(0));
        let mut t = FakeTerminal::new().with_input(vec![Input::Bytes(vec![3]), Input::Panic]);
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.log, ["size"]);
    }

    #[test]
    fn a_write_error_is_reported_as_an_error_text() {
        let mut t = FakeTerminal::new();
        t.fail_write = true;
        assert_eq!(
            go(&mut t),
            Err("gloss step: cannot use the terminal (fake failure)".to_string())
        );
    }

    #[test]
    fn a_signal_on_a_bytes_read_ends_the_loop_with_no_redraw() {
        let input = vec![bytes("n"), bytes("n"), Input::Panic];
        let mut t = FakeTerminal::new().with_input(input);
        t.signal_after = Some((2, 15));
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.reads, 2);
        assert_eq!(t.log, ["size", "size"]);
    }

    #[test]
    fn a_read_error_is_reported_as_an_error_text() {
        let mut t = FakeTerminal::new();
        t.fail_read = true;
        assert_eq!(
            go(&mut t),
            Err("gloss step: cannot use the terminal (fake failure)".to_string())
        );
    }

    #[test]
    fn colour_on_writes_the_colour_codes() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("q")]);
        run_loop(&mut t, &mut viewer(), true).unwrap();
        assert!(written(&t).contains("\x1b[1;36m"));
    }

    #[test]
    fn a_write_error_in_a_redraw_is_status_three_after_the_restore() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("n")]);
        t.fail_write_after = Some(1); // ENTER and the first frame, then fail
        let mut err = Vec::new();
        let status = session(&mut t, &mut err, |t| run_loop(t, &mut viewer(), true));
        assert_eq!(status, 3);
        assert_eq!(
            String::from_utf8(err).unwrap(),
            "gloss step: cannot use the terminal (fake failure)\n"
        );
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn colour_off_writes_no_colour_codes() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("q")]);
        run_loop(&mut t, &mut viewer(), false).unwrap();
        let out = written(&t);
        assert!(out.contains("\x1b[7m"), "{out:?}");
        assert!(!out.contains("\x1b[1;36m") && !out.contains("\x1b[33m"));
    }

    const RESTORED: [&str; 6] = [
        "save",
        "install signals",
        "raw",
        "size",
        "restore saved:1",
        "uninstall signals",
    ];

    fn whole(t: &mut FakeTerminal) -> (i32, String) {
        let mut err = Vec::new();
        let status = session(t, &mut err, |t| run_loop(t, &mut viewer(), true));
        (status, String::from_utf8(err).unwrap())
    }

    #[test]
    fn a_panic_inside_the_loop_is_restored_by_the_session() {
        let mut t = FakeTerminal::new().with_input(vec![Input::Panic]);
        let (status, err) = whole(&mut t);
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: fake terminal panic\n")
        );
        assert_eq!(t.log, RESTORED);
        assert!(written(&t).ends_with(LEAVE));
    }

    #[test]
    fn the_whole_session_turns_a_signal_into_143_and_still_restores() {
        let mut t = FakeTerminal::new().with_input(vec![Input::Timeout, Input::Timeout]);
        t.signal_after = Some((2, 15));
        assert_eq!(whole(&mut t), (143, String::new()));
        assert_eq!(t.log, RESTORED);
        assert!(written(&t).ends_with(LEAVE));
    }

    #[test]
    fn a_player_error_is_an_internal_error_printed_after_the_restore() {
        use crate::step::Change;
        let dir = format!(
            "{}/tests/step_cases/call_recursion",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(format!("{dir}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{dir}.trace")).unwrap();
        let checked = crate::check_program(&text).1.unwrap();
        let mut timeline = checked.timeline(&trace).unwrap();
        let mut frame = timeline
            .steps
            .iter()
            .flat_map(|s| &s.changes)
            .find_map(|c| match c {
                Change::Push(f) => Some(f.clone()),
                _ => None,
            })
            .unwrap();
        frame.feature.push('?');
        timeline.steps[0].changes.insert(0, Change::Pop(frame));
        let mut v = Viewer::new(timeline, checked.text_charts());
        let mut t = FakeTerminal::new().with_input(vec![bytes("n")]);
        let mut err = Vec::new();
        let status = session(&mut t, &mut err, |t| run_loop(t, &mut v, true));
        let err = String::from_utf8(err).unwrap();
        assert_eq!(status, 3);
        assert!(err.starts_with("gloss: internal error: step 1: "), "{err}");
        assert_eq!(err.matches('\n').count(), 1);
        assert_eq!(t.log, RESTORED);
        assert!(written(&t).ends_with(LEAVE));
        assert_eq!(t.restored_after, Some(t.written.len()));
    }

    #[test]
    fn the_whole_session_on_a_normal_run_restores_once() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("nnbq")]);
        assert_eq!(whole(&mut t), (0, String::new()));
        assert_eq!(t.log, RESTORED);
    }
}
