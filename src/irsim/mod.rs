//! `irsim`: a test-only interpreter for the Gloss IR. It follows the IR's documented
//! semantics exactly, so runtime routines written in IR can be checked against the Rust
//! `Number` reference and whole programs can run on any host.

mod cases;
mod exec;
#[cfg(test)]
mod fail_file_tests;
mod files;
mod heap;
#[cfg(test)]
mod heap_tests;
mod multi_cases;
mod test_cases;
mod trace_cases;
pub use files::Files;
mod machine;
pub use machine::INITIAL_STACK_TOP;
mod memory;
mod num;
mod system;
#[cfg(test)]
mod tests;

use crate::ir::Module;
use machine::{Ended, Machine};

/// What a whole program did.
pub struct Outcome {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: i32,
    /// How many `Write` calls the program made.
    pub writes: u32,
    /// The files when the program ended.
    pub files: Files,
    /// The descriptors from `Open` still open when it ended.
    pub open_fds: Vec<i64>,
    /// The leak check's complaint, when a run that exited with status 0 failed it.
    pub heap: Option<String>,
    /// How many blocks the program allocated. The counter lives in the leak check's `Heap`, which
    /// `run_with` always installs, so it counts in every run.
    pub allocs: usize,
}

/// Parses, checks, lowers (real mode) and runs `text`, for tests that need its output.
#[cfg(test)]
pub(crate) fn run_source(text: &str, stdin: &[u8]) -> Outcome {
    let src = crate::source::Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let types = crate::check::check(&program, &src)
        .types
        .expect("checks clean");
    let module = crate::lower::lower(&program, &types, &src).expect("lowers");
    run(&module, "_start", stdin)
}

/// Faults a test can make `Write` show, as a real kernel sometimes does.
#[derive(Clone, Default)]
pub struct Faults {
    /// The initial stack's auxiliary vector has no `AT_EXECFN` entry.
    pub no_exec_name: bool,
    /// `AT_EXECFN` comes after 64 other pairs, past the walk's bound.
    pub far_exec_name: bool,
    /// The executable's name has 5000 bytes before its NUL, past the walk's bound.
    pub long_exec_name: bool,
    /// `Write` takes at most this many bytes per call (a short write).
    pub short_write: Option<u64>,
    /// `Write` to these descriptors fails with a negative result.
    pub failing_fds: Vec<i64>,
    /// `Read` fails with a negative result.
    pub failing_read: bool,
    /// The program walks the heap block by block, so it reads the headers of freed blocks.
    pub walks_heap: bool,
    /// `Open` of this normalised path fails with a permission error.
    pub failing_open: Option<String>,
    /// `Open` to create a file directly in one of these folders fails with a permission error.
    pub read_only_folders: std::collections::BTreeSet<String>,
    /// `Write` to a descriptor from `Open` takes at most this many bytes per call; 0 is a write
    /// that gives 0.
    pub short_file_write: Option<u64>,
    /// `Write` to a descriptor from `Open` fails with an I/O error.
    pub failing_file_write: bool,
    /// The Nth `Read` (counting from 1) of a descriptor from `Open` fails with an I/O error.
    pub failing_file_read: Option<u32>,
    /// `Fork` fails with a negative result and starts no child.
    pub failing_fork: bool,
    /// `Wait` gives `-10` (no such child), as when `SIGCHLD` is ignored: the child still ran.
    pub failing_wait: bool,
}

/// Runs the function `entry` as a program, feeding it `stdin`.
pub fn run(m: &Module, entry: &str, stdin: &[u8]) -> Outcome {
    let (faults, mut files) = (Faults::default(), Files::default());
    run_with(m, entry, stdin, &[], faults, &mut files)
}

/// Like `run`, with the program arguments (after `argv[0]`), faults and the starting `files`,
/// which hold the final state afterwards, too. The leak check (P12) is always on: see
/// `Outcome::heap`.
pub fn run_with(
    m: &Module,
    entry: &str,
    stdin: &[u8],
    args: &[&str],
    faults: Faults,
    files: &mut Files,
) -> Outcome {
    run_inner(m, entry, stdin, args, faults, files)
}

fn run_inner(
    m: &Module,
    entry: &str,
    stdin: &[u8],
    args: &[&str],
    faults: Faults,
    files: &mut Files,
) -> Outcome {
    let mut machine = Machine::new(m);
    machine.heap = Some(heap::Heap::default());
    machine.files = files.clone();
    machine.faults = faults;
    machine.stdin = stdin.to_vec();
    machine.args = args.iter().map(|a| a.to_string()).collect();
    let status = match machine.execute(entry, &[]) {
        // An entry that returns ends with status 0, so it is checked like an exit with 0.
        Ended::Returned(_) => {
            machine.finish_heap();
            0
        }
        Ended::Exited(status) => status,
    };
    *files = machine.files.clone();
    let allocs = machine.heap.as_ref().map_or(0, |h| h.allocs);
    Outcome {
        stdout: machine.stdout,
        stderr: machine.stderr,
        status,
        writes: machine.writes,
        open_fds: machine.fds.keys().copied().collect(),
        heap: machine.heap.and_then(|h| h.report()),
        allocs,
        files: machine.files,
    }
}

/// Runs the one function `name` with `args`, for unit tests.
pub fn call(m: &Module, name: &str, args: &[i64]) -> i64 {
    match Machine::new(m).execute(name, args) {
        Ended::Returned(result) => result,
        Ended::Exited(status) => panic!("irsim: {name} exited with status {status}"),
    }
}
