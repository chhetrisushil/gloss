//! The event loop of the terminal view (P2, P3, P5, P14, P24, P25): read, decode,
//! drive the viewer, play on timeouts, redraw, and end with the right status.

use super::app::Effect;
use super::keys::{Key, decode};
use super::tty::{Read, Terminal};
use super::viewer::Viewer;

fn cannot(why: &str) -> String {
    format!("gloss step: cannot use the terminal ({why})")
}

fn internal(why: &str) -> String {
    format!("gloss: internal error: {why}")
}

/// Ask the size (`None` or a zero is 80 by 24, P5), build the screen, write it.
fn draw<T: Terminal + ?Sized>(
    term: &mut T,
    viewer: &mut Viewer,
    colour: bool,
) -> Result<(), String> {
    let (w, h) = match term.size() {
        Some((w, h)) if w > 0 && h > 0 => (w, h),
        _ => (80, 24),
    };
    let grid = viewer.screen(w, h);
    term.write(&grid.ansi(colour)).map_err(|why| cannot(&why))
}

/// Draw once, then loop on the 0.1 s read until quit, end of input or a signal.
/// One redraw per read that changed something. `Ok(status)` is the exit status;
/// `Err(text)` is for `session` to print after the restore (status 3).
pub fn run_loop<T: Terminal + ?Sized>(
    term: &mut T,
    viewer: &mut Viewer,
    colour: bool,
) -> Result<i32, String> {
    draw(term, viewer, colour)?;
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
                Effect::None => {}
            },
            Read::Bytes(n) => {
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
            draw(term, viewer, colour)?;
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
        // X7: "nnq" would quit at once; the one-read case is "nn" then a timeout.
        let mut t = FakeTerminal::new().with_input(vec![bytes("nn"), Input::Eof]);
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.log, ["size", "size"]);
        let input = vec![bytes("n"), bytes("n"), bytes("q")];
        let mut t = FakeTerminal::new().with_input(input);
        assert_eq!(go(&mut t), Ok(0));
        assert_eq!(t.log, ["size", "size", "size"]);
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
    fn the_whole_session_on_a_normal_run_restores_once() {
        let mut t = FakeTerminal::new().with_input(vec![bytes("nnbq")]);
        assert_eq!(whole(&mut t), (0, String::new()));
        assert_eq!(t.log, RESTORED);
    }
}
