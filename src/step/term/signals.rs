//! Catching `SIGHUP`, `SIGINT` and `SIGTERM` (P25): the crate's only `unsafe`.
//!
//! One C call, `signal`. The handler stores the signal number into a static
//! atomic and returns; the viewer reads the flag between reads and `session`
//! exits 128 plus the number after the terminal is restored.

use std::sync::atomic::{AtomicI32, Ordering};

pub(crate) const SIGHUP: i32 = 1;
pub(crate) const SIGINT: i32 = 2;
pub(crate) const SIGTERM: i32 = 15;
#[cfg(test)]
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;
const SIG_ERR: usize = usize::MAX;

// ABI check, `sighandler_t signal(int signum, sighandler_t handler)`:
// - x86-64 Linux (glibc and musl) and arm64 macOS: `int` is 32 bits, a handler
//   (a function pointer) is 64 bits, so `usize` has the same size and class
//   (an integer register) as `sighandler_t`, for the argument and the result.
// - `SIG_DFL` is 0, `SIG_IGN` is 1 and `SIG_ERR` is `(void (*)(int)) -1`,
//   which is `usize::MAX`, on both.
// - `SIGHUP` 1, `SIGINT` 2 and `SIGTERM` 15 on both.
// - Both give BSD semantics through `signal` (the handler stays installed and
//   interrupted reads restart); the loop relies on neither, because every read
//   times out within 0.1 s (P3).
// - Restoring a previous handler through `signal` drops its `sigaction` flags
//   and mask (a 3-argument `SA_SIGINFO` handler would come back without
//   `SA_SIGINFO`). That is sound only because nothing in this std-only binary
//   or in libtest installs a handler for these three signals, so the previous
//   one is `SIG_DFL` or `SIG_IGN` (M5; a std-only limit).
// `sigaction` is not used: its struct differs between the two targets.
unsafe extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

/// The first signal caught since the last `clear`; 0 for none.
static CAUGHT: AtomicI32 = AtomicI32::new(0);

// handler begin
extern "C" fn on_signal(sig: i32) {
    let _ = CAUGHT.compare_exchange(0, sig, Ordering::SeqCst, Ordering::SeqCst);
}
// handler end

/// The first signal caught since the last `clear` or `install`.
pub(crate) fn pending() -> Option<i32> {
    match CAUGHT.load(Ordering::SeqCst) {
        0 => None,
        n => Some(n),
    }
}

pub(crate) fn clear() {
    CAUGHT.store(0, Ordering::SeqCst);
}

/// The address of `on_signal` as `signal` takes it.
fn handler_address() -> usize {
    on_signal as extern "C" fn(i32) as usize
}

/// Set the handler of `sig` and return the previous one.
///
/// Private, and not `unsafe fn`, because every caller in this module keeps its
/// precondition: `handler` must be `SIG_DFL`, `SIG_IGN`, a value an earlier
/// `signal` call returned, or `handler_address()` (any other `usize` is
/// undefined behaviour when the signal arrives), and `sig` is one of the three
/// constants (or, in a test, `SIGKILL`, for which `signal` fails with `EINVAL`
/// and changes nothing).
fn set_handler(sig: i32, handler: usize) -> Result<usize, String> {
    // SAFETY: `signal` is given a signal number from the three constants above
    // and either `SIG_DFL`, `SIG_IGN`, a handler this module saved from an
    // earlier `signal` call, or `on_signal`, an `extern "C"` function that only
    // does an atomic compare-exchange. `signal` has no other precondition.
    let previous = unsafe { signal(sig, handler) };
    if previous == SIG_ERR {
        Err(format!("cannot set the handler of signal {sig}"))
    } else {
        Ok(previous)
    }
}

/// Whether a signal whose handler was `previous` is taken over: one that was
/// ignored on entry stays ignored.
fn takes_over(previous: usize) -> bool {
    previous != SIG_IGN
}

/// The handlers that were in place before `install`.
pub(crate) struct Handlers {
    saved: Vec<(i32, usize)>,
}

impl Handlers {
    /// Catch the three signals and clear the flag. A signal that was ignored
    /// stays ignored. If one cannot be set, those already set are put back.
    pub(crate) fn install() -> Result<Handlers, String> {
        Self::install_these(&[SIGHUP, SIGINT, SIGTERM])
    }

    /// `install` for these signals (a test passes one that cannot be set).
    fn install_these(sigs: &[i32]) -> Result<Handlers, String> {
        clear();
        let mut done = Handlers { saved: Vec::new() };
        for &sig in sigs {
            // `signal` returns the old handler only after replacing it, so an
            // ignored signal is live-handled for the instants before it is put
            // back below (accepted, X18b).
            let previous = match set_handler(sig, handler_address()) {
                Ok(previous) => previous,
                Err(why) => {
                    done.uninstall();
                    return Err(why);
                }
            };
            if takes_over(previous) {
                done.saved.push((sig, previous));
            } else if let Err(why) = set_handler(sig, previous) {
                // Cannot happen (the same call just worked), but if it did the
                // signal would stay caught: save it so the rollback retries.
                done.saved.push((sig, previous));
                done.uninstall();
                return Err(why);
            }
        }
        Ok(done)
    }

    /// Put the saved handlers back, last first.
    pub(crate) fn uninstall(self) {
        for (sig, previous) in self.saved.into_iter().rev() {
            let _ = set_handler(sig, previous);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Every test that reads or writes the static flag or a handler holds this.
    static LOCK: Mutex<()> = Mutex::new(());

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    unsafe extern "C" {
        fn raise(sig: i32) -> i32;
    }

    /// The current handler of `sig`, read by replacing it and putting it back.
    fn current(sig: i32) -> usize {
        // Probed with `SIG_IGN`, not `SIG_DFL`: a real signal in the window is
        // discarded instead of ending the test binary.
        let was = set_handler(sig, SIG_IGN).unwrap();
        set_handler(sig, was).unwrap();
        was
    }

    #[test]
    fn the_first_signal_wins_and_clear_resets() {
        let _g = lock();
        clear();
        assert_eq!(pending(), None);
        on_signal(SIGTERM);
        on_signal(SIGINT);
        assert_eq!(pending(), Some(SIGTERM));
        clear();
        assert_eq!(pending(), None);
    }

    #[test]
    fn the_handler_only_touches_an_atomic() {
        let text = include_str!("signals.rs");
        // The markers are built so this test's own text does not hold them.
        let begin = concat!("// handler", " begin\n");
        let end = concat!("// handler", " end\n");
        let from = text.find(begin).unwrap() + begin.len();
        let body = &text[from..from + text[from..].find(end).unwrap()];
        for banned in [
            "format!",
            "println!",
            "eprintln!",
            "vec!",
            "String",
            "Vec",
            "Box",
            "Mutex",
            "write",
            "stty",
            "Command",
            "alloc",
        ] {
            assert!(!body.contains(banned), "the handler uses {banned}");
        }
        assert!(body.contains("compare_exchange"));
    }

    #[test]
    fn a_previous_ignore_is_not_taken_over() {
        assert!(!takes_over(SIG_IGN));
        assert!(takes_over(SIG_DFL));
        assert!(takes_over(0x1234_5678));
    }

    #[test]
    fn a_real_sighup_sets_the_flag_and_the_old_handler_comes_back() {
        let _g = lock();
        clear();
        let prev = current(SIGHUP);
        // A harness that blocks SIGHUP in the signal mask leaves the handler at
        // `SIG_DFL`, so this cannot see it: `raise` would stay pending and the
        // test would fail red. Checking the mask needs `pthread_sigmask`, more
        // FFI in the only unsafe module, so that limit is documented instead.
        if prev != SIG_DFL {
            // Not the default (nohup, a harness): raising could be ignored.
            eprintln!("skipped: SIGHUP starts with handler {prev:#x}, not the default");
            return;
        }
        let was = set_handler(SIGHUP, handler_address()).unwrap();
        assert_eq!(was, prev);
        // SAFETY: `raise` sends SIGHUP to this thread, whose handler is now
        // `on_signal`, which returns after one atomic store.
        assert_eq!(unsafe { raise(SIGHUP) }, 0);
        assert_eq!(pending(), Some(SIGHUP));
        assert_eq!(set_handler(SIGHUP, prev).unwrap(), handler_address());
        clear();
    }

    #[test]
    fn install_and_uninstall_round_trip_every_handler() {
        let _g = lock();
        let before: Vec<usize> = [SIGHUP, SIGINT, SIGTERM].map(current).to_vec();
        on_signal(SIGINT);
        let handlers = Handlers::install().unwrap();
        assert_eq!(pending(), None, "install clears the flag");
        for (sig, was) in [SIGHUP, SIGINT, SIGTERM].into_iter().zip(&before) {
            let now = current(sig);
            if takes_over(*was) {
                assert_eq!(now, handler_address());
            } else {
                assert_eq!(now, SIG_IGN, "an ignored signal stays ignored");
            }
        }
        handlers.uninstall();
        let after: Vec<usize> = [SIGHUP, SIGINT, SIGTERM].map(current).to_vec();
        assert_eq!(after, before);
        clear();
    }

    #[test]
    fn install_leaves_an_ignored_signal_ignored_throughout() {
        /// Puts SIGTERM back as it was, also when an assertion fails.
        struct Restore(usize);
        impl Drop for Restore {
            fn drop(&mut self) {
                let _ = set_handler(SIGTERM, self.0);
                clear();
            }
        }
        let _g = lock();
        let _restore = Restore(set_handler(SIGTERM, SIG_IGN).unwrap());
        let handlers = Handlers::install().unwrap();
        assert_eq!(current(SIGTERM), SIG_IGN);
        handlers.uninstall();
        assert_eq!(current(SIGTERM), SIG_IGN);
    }

    #[test]
    fn a_failed_install_puts_back_the_handlers_already_set() {
        let _g = lock();
        let before = [SIGHUP, SIGINT].map(current);
        // SIGKILL cannot be caught: `signal` fails with EINVAL, changing nothing.
        let failed = Handlers::install_these(&[SIGHUP, SIGINT, 9]);
        assert!(failed.is_err());
        assert_eq!([SIGHUP, SIGINT].map(current), before);
        clear();
    }
}
