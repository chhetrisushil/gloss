//! The macOS `_start` entry code (B12): dyld enters with `x0` = argc and `x1` = argv, and the code
//! builds the Linux-shaped block `EntrySp` points at: argc, argv, NULL, a NULL ending envp, and
//! a 0 `AT_NULL`.

use std::collections::HashMap;

use super::Os;
use super::encode::encode;
use super::inst::{A, R, text};
use super::lower::lower_function_for;
use crate::ir::Function;

fn start() -> Function {
    Function {
        name: "_start".to_string(),
        params: 0,
        slots: 0,
        body: vec![],
    }
}

fn entry() -> Vec<A> {
    let code = lower_function_for(Os::Macos, &start(), &HashMap::new()).unwrap();
    encode(&code).expect("the entry code must encode");
    code
}

#[test]
fn the_entry_code_builds_the_block_and_stores_it_in_entry_sp() {
    let lines: Vec<String> = entry().iter().map(text).collect();
    assert_eq!(
        lines,
        [
            "_start:",
            "lsl x0, x0, #32",
            "lsr x0, x0, #32",
            "add x9, x0, #0x4",
            "lsl x9, x9, #3",
            "add x9, x9, #0xf",
            "mov x10, #0xfffffffffffffff0",
            "and x9, x9, x10",
            "mov x11, sp",
            "sub x11, x11, x9",
            "mov sp, x11",
            "str x0, [x11]",
            "add x12, x11, #0x8",
            "mov x13, x1",
            "mov x14, x0",
            "_start_args:",
            "cbz x14, _start_args_done",
            "ldr x15, [x13]",
            "str x15, [x12]",
            "add x13, x13, #0x8",
            "add x12, x12, #0x8",
            "sub x14, x14, #0x1",
            "b _start_args",
            "_start_args_done:",
            "str xzr, [x12]",
            "str xzr, [x12, #8]",
            "str xzr, [x12, #16]",
            "adrp x10, entry_sp",
            "add x10, x10, :lo12:entry_sp",
            "str x11, [x10]",
        ]
    );
}

/// A model of the entry code's instructions: registers, `sp` and a word memory.
struct Model {
    x: [u64; 32],
    sp: u64,
    mem: HashMap<u64, u64>,
}

impl Model {
    fn get(&self, r: &R) -> u64 {
        match r {
            R::X(n) => self.x[*n as usize],
            R::Sp => self.sp,
            R::Xzr => 0,
        }
    }

    fn set(&mut self, r: &R, v: u64) {
        match r {
            R::X(n) => self.x[*n as usize] = v,
            R::Sp => self.sp = v,
            R::Xzr => {}
        }
    }
}

/// The address the model gives `entry_sp`.
const ENTRY_SP: u64 = 0xe000;

/// Runs the entry code for `argc` arguments at `argv`; returns the model.
fn run(argc: u64) -> Model {
    run_with_x0(argc, argc)
}

/// As `run`, with `x0` holding `x0` (argc plus whatever sits in its upper half).
fn run_with_x0(argc: u64, x0: u64) -> Model {
    let code = entry();
    let labels: HashMap<&str, usize> = code
        .iter()
        .enumerate()
        .filter_map(|(i, a)| match a {
            A::Label(l) => Some((l.as_str(), i)),
            _ => None,
        })
        .collect();
    let (argv, top) = (0x1000, 0x7000_0000_0000u64);
    let mut m = Model {
        x: [0; 32],
        sp: top,
        mem: HashMap::new(),
    };
    m.x[0] = x0;
    m.x[1] = argv;
    for i in 0..argc {
        m.mem.insert(argv + 8 * i, 0x2000 + 0x10 * i);
    }
    m.mem.insert(argv + 8 * argc, 0);
    let mut pc = 0;
    while pc < code.len() {
        let mut next = pc + 1;
        match &code[pc] {
            A::Label(_) => {}
            A::AddI(d, a, v) => m.set(d, m.get(a) + u64::from(*v)),
            A::SubI(d, a, v) => m.set(d, m.get(a) - u64::from(*v)),
            A::Add(d, a, b) => m.set(d, m.get(a) + m.get(b)),
            A::Sub(d, a, b) => m.set(d, m.get(a) - m.get(b)),
            A::Lsl(d, a, n) => m.set(d, m.get(a) << n),
            A::Lsr(d, a, n) => m.set(d, m.get(a) >> n),
            A::And(d, a, b) => m.set(d, m.get(a) & m.get(b)),
            A::MovN(d, v, 0) => m.set(d, !u64::from(*v)),
            A::MovR(d, s) | A::MovSp(d, s) => m.set(d, m.get(s)),
            A::Str(s, b, off) => {
                let at = m.get(b) + *off as u64;
                m.mem.insert(at, m.get(s));
            }
            A::Ldr(d, b, off) => {
                let at = m.get(b) + *off as u64;
                m.set(d, m.mem[&at]);
            }
            A::Cbz(r, l) => {
                if m.get(r) == 0 {
                    next = labels[l.as_str()];
                }
            }
            A::B(l) => next = labels[l.as_str()],
            A::Adrp(d, _) => m.set(d, ENTRY_SP),
            A::AddLo(d, a, _) => m.set(d, m.get(a)),
            other => panic!("unmodelled {}", text(other)),
        }
        pc = next;
    }
    m
}

#[test]
fn argc_is_the_low_word_of_x0() {
    // `main`'s argc is an `int`: the upper half of `x0` is not defined.
    let m = run_with_x0(2, 0xdead_beef_0000_0002);
    assert_eq!(0x7000_0000_0000 - m.sp, 48);
    assert_eq!(m.mem[&m.sp], 2);
}

#[test]
fn the_block_has_argc_plus_four_words_rounded_up_to_sixteen_bytes() {
    // argc 1: 5 words = 40 bytes, 48. argc 3: 7 words = 56 bytes, 64.
    for (argc, size) in [(1u64, 48u64), (3, 64), (0, 32), (2, 48)] {
        let m = run(argc);
        let block = m.sp;
        assert_eq!(0x7000_0000_0000 - block, size, "argc {argc}");
        assert_eq!(block % 16, 0);
        assert_eq!(m.mem[&ENTRY_SP], block, "EntrySp holds the block");
        assert_eq!(m.mem[&block], argc);
        for i in 0..argc {
            assert_eq!(m.mem[&(block + 8 + 8 * i)], 0x2000 + 0x10 * i, "argv[{i}]");
        }
        // argv's NULL, envp's NULL and `AT_NULL`.
        for k in 0..3 {
            assert_eq!(m.mem[&(block + 8 + 8 * argc + 8 * k)], 0, "terminator {k}");
        }
    }
}
