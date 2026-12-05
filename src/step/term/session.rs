//! The terminal session (P2, D83): raw mode and the alternate screen around a
//! body, with the settings restored on every path.

use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::grid::clean;
use super::tty::Terminal;

/// Alternate screen, hide the cursor, autowrap off (a row that overflows
/// must not wrap or scroll), clear.
pub const ENTER: &str = "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J";
/// Reset attributes, show the cursor, autowrap on, leave the alternate screen.
pub const LEAVE: &str = "\x1b[0m\x1b[?25h\x1b[?7h\x1b[?1049l";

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

/// The one message for a terminal that cannot be used (R17). Section 11 of the spec names it.
pub(crate) fn cannot(why: &str) -> String {
    format!("gloss step: cannot use the terminal ({why})")
}

/// The one message for an internal error (R3, R14).
pub(crate) fn internal(why: &str) -> String {
    format!("gloss: internal error: {why}")
}

fn panicked(msg: &str) -> (i32, Option<String>) {
    (101, Some(internal(msg)))
}

/// A line for the real terminal after the restore: control characters are replaced like
/// every other text the viewer shows (M12).
fn clean_line(line: &str) -> String {
    line.chars().map(clean).collect()
}

/// Save the settings, catch signals, go raw, enter the alternate screen, run `body`, then
/// leave the screen, restore the settings and put the old signal handlers back
/// on every path (P2, P25). A signal caught during the run makes the status
/// 128 plus its number whatever the body returned, and drops the body's text.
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
            let _ = writeln!(err, "{}", clean_line(&cannot(&why)));
            return 3;
        }
        Err(msg) => {
            let _ = writeln!(err, "{}", clean_line(&internal(&msg)));
            return 101;
        }
    };
    let mut entered = false;
    let outcome = guard(|| {
        if let Err(why) = term.install_signals() {
            return (3, Some(cannot(&why)));
        }
        if let Err(why) = term.raw() {
            return (3, Some(cannot(&why)));
        }
        // Set before the write: a partial write of `ENTER` still needs `LEAVE`.
        entered = true;
        if let Err(why) = term.write(ENTER.as_bytes()) {
            return (3, Some(cannot(&why)));
        }
        match body(term) {
            Ok(status) => (status, None),
            Err(line) => (3, Some(line)),
        }
    });
    let (mut status, message) = outcome.unwrap_or_else(|msg| panicked(&msg));
    // Held until after the restore: on the alternate screen they would be lost.
    let mut lines: Vec<String> = message.into_iter().collect();
    // The body's own text (an error or a panic): a signal ends the run without it.
    let body_count = lines.len();
    // A panic in the LEAVE write or in `restore` is an internal error too (R3).
    if entered {
        if let Err(msg) = guard(|| term.write(LEAVE.as_bytes())) {
            status = 101;
            lines.push(internal(&msg));
        }
    }
    let restore = match guard(|| term.restore(&saved)) {
        Ok(Ok(())) => None,
        Ok(Err(why)) => Some(why),
        Err(msg) => {
            status = 101;
            lines.push(internal(&msg));
            Some(msg)
        }
    };
    // Handlers come off after the restore, and the flag is read after that, so
    // a signal caught at any point before this is acted on. A panic here is an
    // internal error like the others (R3).
    if let Err(msg) = guard(|| term.uninstall_signals()) {
        status = 101;
        lines.push(internal(&msg));
    }
    let signal = match guard(|| term.pending_signal()) {
        Ok(signal) => signal,
        Err(msg) => {
            status = 101;
            lines.push(internal(&msg));
            None
        }
    };
    if let Some(n) = signal {
        // A signal wins over any body status and drops the body's text (P25).
        lines.drain(..body_count);
        status = 128 + n;
    }
    for line in lines {
        let _ = writeln!(err, "{}", clean_line(&line));
    }
    if let Some(why) = restore {
        let line = format!("the terminal settings could not be restored ({why}); run stty sane");
        let _ = writeln!(err, "{}", clean_line(&line));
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

    #[test]
    fn enter_stops_autowrap_and_leave_restores_it_in_order() {
        assert_eq!(ENTER, "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J");
        assert_eq!(LEAVE, "\x1b[0m\x1b[?25h\x1b[?7h\x1b[?1049l");
    }

    const CANNOT: &str = "gloss step: cannot use the terminal (fake failure)\n";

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

    const RESTORED: [&str; 5] = [
        "save",
        "install signals",
        "raw",
        "restore saved:1",
        "uninstall signals",
    ];

    #[test]
    fn a_normal_exit_restores_once_in_order() {
        let mut t = FakeTerminal::new();
        assert_eq!(run(&mut t, |_| Ok(0)), (0, String::new()));
        assert_eq!(t.log, RESTORED);
        assert_eq!(written(&t), format!("{ENTER}{LEAVE}"));
    }

    #[test]
    fn restore_happens_after_leave_is_written() {
        let mut t = FakeTerminal::new();
        run(&mut t, |_| Ok(0));
        let after = t.restored_after.unwrap();
        assert_ne!(after, 0);
        assert_eq!(after, t.written.len());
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
    fn a_panic_with_a_formatted_message_and_a_non_string_payload() {
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| panic!("n={}", 3));
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: n=3\n")
        );
        assert_eq!(t.log, RESTORED);
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| std::panic::panic_any(7u8));
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: unknown\n")
        );
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn a_payload_that_panics_on_drop_does_not_escape() {
        struct Bomb;
        impl Drop for Bomb {
            fn drop(&mut self) {
                panic!("drop");
            }
        }
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| std::panic::panic_any(Bomb));
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: unknown\n")
        );
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn the_body_status_is_returned() {
        let mut t = FakeTerminal::new();
        assert_eq!(run(&mut t, |_| Ok(5)), (5, String::new()));
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn a_body_error_is_written_after_the_restore_not_on_the_screen() {
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| {
            Err("gloss step: cannot use the terminal (x)".into())
        });
        assert_eq!(
            (status, err.as_str()),
            (3, "gloss step: cannot use the terminal (x)\n")
        );
        assert_eq!(written(&t), format!("{ENTER}{LEAVE}"));
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn error_text_written_after_the_restore_has_control_characters_replaced() {
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| {
            Err("gloss: internal error: no \x1b]0;pwned\x07 \u{9b}31m x\ty".into())
        });
        assert_eq!(status, 3);
        assert_eq!(
            err,
            "gloss: internal error: no \u{b7}]0;pwned\u{b7} \u{b7}31m x y\n"
        );
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| panic!("bad \x1b[2J"));
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: bad \u{b7}[2J\n")
        );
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

    #[test]
    fn a_failed_enter_write_skips_the_body_but_still_leaves_and_restores() {
        let mut t = FakeTerminal::new();
        t.fail_write = true;
        let mut ran = false;
        let (status, err) = run(&mut t, |_| {
            ran = true;
            Ok(0)
        });
        assert_eq!(
            (status, err.as_str()),
            (3, "gloss step: cannot use the terminal (fake failure)\n")
        );
        assert!(!ran);
        assert_eq!(t.log, RESTORED);
        assert_eq!(t.restored_after, Some(t.written.len()));
    }

    #[test]
    fn a_failed_leave_write_is_ignored() {
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |t| {
            t.fail_write = true;
            Ok(0)
        });
        assert_eq!((status, err.as_str()), (0, ""));
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn a_failed_restore_is_reported_and_makes_success_a_failure() {
        let msg = "the terminal settings could not be restored (fake failure); run stty sane\n";
        let mut t = FakeTerminal::new();
        t.fail_restore = true;
        assert_eq!(run(&mut t, |_| Ok(0)), (3, msg.to_string()));
        let mut t = FakeTerminal::new();
        t.fail_restore = true;
        assert_eq!(run(&mut t, |_| Ok(2)), (2, msg.to_string()));
    }

    #[test]
    fn a_caught_signal_makes_the_status_128_plus_its_number() {
        for (sig, want) in [(2, 130), (1, 129), (15, 143)] {
            for body in [0, 3] {
                let mut t = FakeTerminal::new();
                t.signal_after = Some((0, sig));
                assert_eq!(run(&mut t, |_| Ok(body)), (want, String::new()));
                assert_eq!(t.log, RESTORED);
            }
        }
    }

    #[test]
    fn a_signal_after_some_reads_is_seen_after_the_body_made_them() {
        let mut t = FakeTerminal::new();
        t.signal_after = Some((2, 15));
        let mut early = None;
        let (status, _) = run(&mut t, |t| {
            let mut buf = [0u8; 1];
            t.read(&mut buf).unwrap();
            early = t.pending_signal();
            t.read(&mut buf).unwrap();
            t.read(&mut buf).unwrap();
            Ok(0)
        });
        assert_eq!((early, status), (None, 143));
    }

    #[test]
    fn no_signal_leaves_the_body_status_alone() {
        for want in [0, 5] {
            let mut t = FakeTerminal::new();
            assert_eq!(run(&mut t, |_| Ok(want)), (want, String::new()));
        }
    }

    #[test]
    fn a_signal_does_not_hide_a_failed_restore() {
        let mut t = FakeTerminal::new();
        t.fail_restore = true;
        t.signal_after = Some((0, 1));
        let (status, err) = run(&mut t, |_| Ok(0));
        assert_eq!(status, 129);
        assert!(err.contains("run stty sane"), "{err}");
    }

    #[test]
    fn restore_gets_exactly_the_saved_string() {
        let mut t = FakeTerminal::new();
        t.saved = "gfmt1:cflag=4b00:x y".to_string();
        run(&mut t, |_| Ok(0));
        assert_eq!(
            t.log,
            [
                "save",
                "install signals",
                "raw",
                "restore gfmt1:cflag=4b00:x y",
                "uninstall signals"
            ]
        );
    }

    #[test]
    fn a_dyn_terminal_can_be_passed() {
        let mut t = FakeTerminal::new();
        let d: &mut dyn Terminal = &mut t;
        let mut err = Vec::new();
        assert_eq!(session(d, &mut err, |_| Ok(0)), 0);
        assert_eq!(t.log, RESTORED);
    }

    #[test]
    fn a_payload_whose_drop_panics_with_a_payload_that_panics_on_drop_does_not_escape() {
        struct Inner;
        impl Drop for Inner {
            fn drop(&mut self) {
                panic!("inner drop");
            }
        }
        struct Outer;
        impl Drop for Outer {
            fn drop(&mut self) {
                std::panic::panic_any(Inner);
            }
        }
        let mut t = FakeTerminal::new();
        let (status, err) = run(&mut t, |_| std::panic::panic_any(Outer));
        assert_eq!(
            (status, err.as_str()),
            (101, "gloss: internal error: unknown\n")
        );
        assert_eq!(t.log, RESTORED);
    }
}

/// Terminal calls and `err` lines in one ordered log, and injected panics.
#[cfg(test)]
mod ordered {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::super::{fake::FakeTerminal, tty::Read};
    use super::*;

    type Events = Rc<RefCell<Vec<String>>>;

    struct Spy {
        inner: FakeTerminal,
        ev: Events,
        panic_on: &'static str,
        /// The first write sends a prefix, then fails.
        partial_first_write: bool,
    }

    impl Terminal for Spy {
        fn is_terminal(&self) -> bool {
            true
        }
        fn save(&mut self) -> Result<String, String> {
            self.ev.borrow_mut().push("save".into());
            if self.panic_on == "save" {
                panic!("spy save");
            }
            self.inner.save()
        }
        fn raw(&mut self) -> Result<(), String> {
            self.ev.borrow_mut().push("raw".into());
            if self.panic_on == "raw" {
                panic!("spy raw");
            }
            self.inner.raw()
        }
        fn restore(&mut self, saved: &str) -> Result<(), String> {
            self.ev.borrow_mut().push("restore".into());
            if self.panic_on == "restore" {
                panic!("spy restore");
            }
            self.inner.restore(saved)
        }
        fn size(&mut self) -> Option<(usize, usize)> {
            None
        }
        fn read(&mut self, _: &mut [u8]) -> Result<Read, String> {
            Ok(Read::Eof)
        }
        fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
            let name = if bytes == ENTER.as_bytes() {
                "ENTER"
            } else {
                "LEAVE"
            };
            self.ev.borrow_mut().push(format!("write {name}"));
            if self.panic_on == "leave" && name == "LEAVE" {
                panic!("spy leave");
            }
            if self.partial_first_write && self.inner.written.is_empty() {
                self.inner.written.extend_from_slice(&bytes[..3]);
                return Err("partial".into());
            }
            self.inner.write(bytes)
        }
        fn install_signals(&mut self) -> Result<(), String> {
            self.ev.borrow_mut().push("install".into());
            self.inner.install_signals()
        }
        fn pending_signal(&self) -> Option<i32> {
            self.inner.pending_signal()
        }
        fn uninstall_signals(&mut self) {
            self.ev.borrow_mut().push("uninstall".into());
            if self.panic_on == "uninstall" {
                panic!("spy uninstall");
            }
        }
    }

    /// An `err` that logs each finished line as `err:LINE`.
    struct Sink(Events, Vec<u8>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.1.extend_from_slice(buf);
            while let Some(i) = self.1.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.1.drain(..=i).collect();
                let text = String::from_utf8_lossy(&line[..i]).into_owned();
                self.0.borrow_mut().push(format!("err:{text}"));
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn go(
        configure: impl FnOnce(&mut Spy),
        body: impl FnOnce(&mut Spy) -> Result<i32, String>,
    ) -> (i32, Vec<String>, Vec<u8>) {
        let ev: Events = Rc::default();
        let mut spy = Spy {
            inner: FakeTerminal::new(),
            ev: ev.clone(),
            panic_on: "",
            partial_first_write: false,
        };
        configure(&mut spy);
        let mut err = Sink(ev.clone(), Vec::new());
        let status = session(&mut spy, &mut err, body);
        let events = ev.borrow().clone();
        (status, events, spy.inner.written)
    }

    fn tail(extra: &[&str]) -> Vec<String> {
        [
            "save",
            "install",
            "raw",
            "write ENTER",
            "write LEAVE",
            "restore",
            "uninstall",
        ]
        .iter()
        .chain(extra)
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn a_failed_install_restores_and_uninstalls_and_never_runs_the_body() {
        let mut ran = false;
        let (status, ev, written) = go(
            |s| s.inner.fail_install = true,
            |_| {
                ran = true;
                Ok(0)
            },
        );
        assert_eq!(status, 3);
        assert_eq!(
            ev,
            [
                "save",
                "install",
                "restore",
                "uninstall",
                "err:gloss step: cannot use the terminal (fake failure)"
            ]
        );
        assert!(!ran && written.is_empty());
    }

    #[test]
    fn a_winning_signal_keeps_the_internal_error_lines_of_leave_restore_and_uninstall() {
        let sane = "err:the terminal settings could not be restored (spy restore); run stty sane";
        for (panic_on, lines) in [
            ("leave", vec!["err:gloss: internal error: spy leave"]),
            (
                "restore",
                vec!["err:gloss: internal error: spy restore", sane],
            ),
            (
                "uninstall",
                vec!["err:gloss: internal error: spy uninstall"],
            ),
        ] {
            let (status, ev, _) = go(
                |s| {
                    s.panic_on = panic_on;
                    s.inner.signal_after = Some((0, 15));
                },
                |_| Err("body text".into()),
            );
            assert_eq!((status, ev), (143, tail(&lines)), "{panic_on}");
        }
    }

    #[test]
    fn a_signal_drops_a_body_error_and_a_panic_text_and_wins_the_status() {
        for (sig, want) in [(2, 130), (1, 129), (15, 143)] {
            let sig_after = |s: &mut Spy| s.inner.signal_after = Some((0, sig));
            let (status, ev, _) = go(sig_after, |_| Err("it broke".into()));
            assert_eq!((status, ev), (want, tail(&[])));
            let (status, ev, _) = go(sig_after, |_| panic!("boom"));
            assert_eq!((status, ev), (want, tail(&[])));
        }
    }

    #[test]
    fn a_panic_text_comes_after_the_restore() {
        let (status, ev, _) = go(|_| {}, |_| panic!("boom"));
        assert_eq!(status, 101);
        assert_eq!(ev, tail(&["err:gloss: internal error: boom"]));
    }

    #[test]
    fn a_body_error_text_comes_after_the_restore() {
        let (status, ev, _) = go(|_| {}, |_| Err("it broke".into()));
        assert_eq!(status, 3);
        assert_eq!(ev, tail(&["err:it broke"]));
    }

    #[test]
    fn a_partial_enter_write_still_gets_a_leave_before_the_restore() {
        let (status, ev, written) = go(|s| s.partial_first_write = true, |_| Ok(0));
        assert_eq!(status, 3);
        assert_eq!(
            ev,
            tail(&["err:gloss step: cannot use the terminal (partial)"])
        );
        assert_eq!(written, [&ENTER.as_bytes()[..3], LEAVE.as_bytes()].concat());
    }

    #[test]
    fn a_failed_raw_writes_nothing_and_restores() {
        let (status, ev, written) = go(|s| s.inner.fail_raw = true, |_| Ok(0));
        assert_eq!(status, 3);
        assert_eq!(
            ev,
            [
                "save",
                "install",
                "raw",
                "restore",
                "uninstall",
                "err:gloss step: cannot use the terminal (fake failure)"
            ]
        );
        assert!(written.is_empty());
    }

    #[test]
    fn a_panic_in_save_is_101_and_touches_nothing_else() {
        let (status, ev, written) = go(|s| s.panic_on = "save", |_| Ok(0));
        assert_eq!(status, 101);
        assert_eq!(ev, ["save", "err:gloss: internal error: spy save"]);
        assert!(written.is_empty());
    }

    #[test]
    fn a_panic_in_raw_is_101_and_still_restores() {
        let (status, ev, written) = go(|s| s.panic_on = "raw", |_| Ok(0));
        assert_eq!(status, 101);
        assert_eq!(
            ev,
            [
                "save",
                "install",
                "raw",
                "restore",
                "uninstall",
                "err:gloss: internal error: spy raw"
            ]
        );
        assert!(written.is_empty());
    }

    #[test]
    fn a_panic_in_the_leave_write_is_101_and_still_restores() {
        let (status, ev, _) = go(|s| s.panic_on = "leave", |_| Ok(0));
        assert_eq!(status, 101);
        assert_eq!(ev, tail(&["err:gloss: internal error: spy leave"]));
    }

    #[test]
    fn a_panic_in_restore_is_101_and_reports_the_stty_line() {
        let (status, ev, _) = go(|s| s.panic_on = "restore", |_| Ok(0));
        assert_eq!(status, 101);
        assert_eq!(
            ev,
            tail(&[
                "err:gloss: internal error: spy restore",
                "err:the terminal settings could not be restored (spy restore); run stty sane",
            ])
        );
    }
}
