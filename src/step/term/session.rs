//! The terminal session (P2, D83): raw mode and the alternate screen around a
//! body, with the settings restored on every path.

use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::tty::Terminal;

/// Alternate screen, hide the cursor, clear.
pub const ENTER: &str = "\x1b[?1049h\x1b[?25l\x1b[2J";
/// Reset attributes, show the cursor, leave the alternate screen.
pub const LEAVE: &str = "\x1b[0m\x1b[?25h\x1b[?1049l";

/// Run `f`, turning a panic into its message (`&str` or `String`, else
/// `unknown`). The payload is dropped under its own guard, so a payload whose
/// `Drop` panics cannot escape either.
fn guard<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => Ok(r),
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "unknown".to_string()
            };
            // A second payload (from a panicking `Drop`) is leaked, not dropped.
            if let Err(second) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(second);
            }
            Err(msg)
        }
    }
}

fn panicked(msg: &str) -> (i32, Option<String>) {
    (101, Some(format!("gloss: internal error: {msg}")))
}

/// Save the settings, go raw, enter the alternate screen, run `body`, then
/// leave the screen and restore the settings on every path (P2).
///
/// `body` returns its exit status, or `Err(line)`: `line` is a complete
/// message (no newline) that `session` writes to `err` after the restore, so
/// it is not lost on the alternate screen; the status is then 3 (P24). A panic
/// in the body gives 101 and `gloss: internal error: MSG`. `restore` is called
/// exactly once; if it fails, `err` gets a `run stty sane` line and a status of
/// 0 becomes 3. Every call into the terminal is guarded, so a panic in one
/// cannot skip the restore; a panic in the LEAVE write or in `restore` is an
/// internal error too (101). `process::exit` and aborts skip it (known limit).
pub fn session<T: Terminal + ?Sized>(
    term: &mut T,
    err: &mut dyn Write,
    body: impl FnOnce(&mut T) -> Result<i32, String>,
) -> i32 {
    let saved = match guard(|| term.save()) {
        Ok(Ok(saved)) => saved,
        Ok(Err(why)) => {
            let _ = writeln!(
                err,
                "gloss step --view terminal cannot use the terminal ({why})"
            );
            return 3;
        }
        Err(msg) => {
            let _ = writeln!(err, "gloss: internal error: {msg}");
            return 101;
        }
    };
    let mut entered = false;
    let outcome = guard(|| {
        if let Err(why) = term.raw() {
            return (
                3,
                Some(format!(
                    "gloss step --view terminal cannot use the terminal ({why})"
                )),
            );
        }
        // Set before the write: a partial write of `ENTER` still needs `LEAVE`.
        entered = true;
        if let Err(why) = term.write(ENTER.as_bytes()) {
            return (
                3,
                Some(format!("gloss step: cannot use the terminal ({why})")),
            );
        }
        match body(term) {
            Ok(status) => (status, None),
            Err(line) => (3, Some(line)),
        }
    });
    let (mut status, message) = outcome.unwrap_or_else(|msg| panicked(&msg));
    // Held until after the restore: on the alternate screen they would be lost.
    let mut lines: Vec<String> = message.into_iter().collect();
    // A panic in the LEAVE write or in `restore` is an internal error too (R3).
    if entered && let Err(msg) = guard(|| term.write(LEAVE.as_bytes())) {
        status = 101;
        lines.push(format!("gloss: internal error: {msg}"));
    }
    let restore = match guard(|| term.restore(&saved)) {
        Ok(Ok(())) => None,
        Ok(Err(why)) => Some(why),
        Err(msg) => {
            status = 101;
            lines.push(format!("gloss: internal error: {msg}"));
            Some(msg)
        }
    };
    for line in lines {
        let _ = writeln!(err, "{line}");
    }
    if let Some(why) = restore {
        let _ = writeln!(
            err,
            "the terminal settings could not be restored ({why}); run stty sane"
        );
        if status == 0 {
            status = 3;
        }
    }
    status
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakeTerminal;
    use super::*;

    const CANNOT: &str = "gloss step --view terminal cannot use the terminal (fake failure)\n";

    fn run(
        t: &mut FakeTerminal,
        body: impl FnOnce(&mut FakeTerminal) -> Result<i32, String>,
    ) -> (i32, String) {
        let mut err = Vec::new();
        let status = session(t, &mut err, body);
        (status, String::from_utf8(err).unwrap())
    }

    fn written(t: &FakeTerminal) -> String {
        String::from_utf8(t.written.clone()).unwrap()
    }

    const RESTORED: [&str; 3] = ["save", "raw", "restore saved:1"];

    #[test]
    fn a_normal_exit_restores_once_in_order() {
        let mut t = FakeTerminal::new();
        assert_eq!(run(&mut t, |_| Ok(0)), (0, String::new()));
        assert_eq!(t.log, RESTORED);
        assert_eq!(written(&t), format!("{ENTER}{LEAVE}"));
    }

    #[test]
    fn a_panic_in_the_body_still_restores_and_is_reported() {
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| panic!("boom"));
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: boom\n")
        );
        assert_eq!(t.log, RESTORED);
        assert!(written(&t).ends_with(LEAVE));
        assert_eq!(t.restored_after, Some(t.written.len()));
    }

    #[test]
    fn a_failed_save_touches_nothing() {
        let mut t = FakeTerminal::new();
        t.fail_save = true;
        let mut ran = false;
        let (status, err) = run(&mut t, |_| {
            ran = true;
            Ok(0)
        });
        assert_eq!((status, err.as_str()), (3, CANNOT));
        assert_eq!(t.log, ["save"]);
        assert!(t.written.is_empty());
        assert!(!ran);
    }

    #[test]
    fn a_failed_raw_still_restores() {
        let mut t = FakeTerminal::new();
        t.fail_raw = true;
        let mut ran = false;
        let (status, err) = run(&mut t, |_| {
            ran = true;
            Ok(0)
        });
        assert_eq!((status, err.as_str()), (3, CANNOT));
        assert_eq!(t.log, RESTORED);
        assert!(!ran);
    }
}
