//! The interpreter's state: registers, the stack and the call frames.

use super::memory::Memory;
use crate::ir::{Cond, Data, Function, Global, Inst, Label, Module, Reg};
use std::collections::HashMap;

/// The top of the simulated stack, which grows down.
const STACK_TOP: u64 = 0x7fff_0000_0000;

/// The executable's name in the simulated initial stack, and where it sits above the
/// arguments: its end rounds up to `STACK_TOP - 4096` (see `Machine::initial_stack`).
const EXEC_NAME: &[u8] = b"/prog";
const EXEC_NAME_OFFSET: u64 = 100;
/// The most argument bytes (with their NULs) that fit below the name and the stack top.
const MAX_ARG_BYTES: u64 = 3000;

/// What `stack_init` takes as the top of the stack in `irsim`.
pub const INITIAL_STACK_TOP: u64 = STACK_TOP - 4096;

/// The soft stack limit `Prim::StackSize` reports.
pub const STACK_SIZE: i64 = 1024 * 1024;

/// How the program stopped.
pub enum Ended {
    /// The outermost function returned this result.
    Returned(i64),
    /// `Prim::Exit` ran with this status.
    Exited(i32),
}

/// One active call.
#[derive(Clone)]
pub struct Frame {
    pub func: usize,
    pub pc: usize,
    pub args: Vec<i64>,
    pub slots: Vec<i64>,
    /// The caller's `b`, which survives the call.
    saved_b: i64,
    /// The stack pointer once the arguments are dropped.
    return_sp: u64,
}

#[derive(Clone)]
pub struct Machine<'m> {
    pub module: &'m Module,
    pub memory: Memory,
    /// Each function's label positions, by function index.
    labels: Vec<HashMap<Label, usize>>,
    frames: Vec<Frame>,
    pub sp: u64,
    pub a: i64,
    pub b: i64,
    /// The operands of a `Compare` the current instruction may use.
    pub compared: Option<(i64, i64)>,
    /// The operands of the `Compare` just run, usable by the next instruction.
    pub fresh: Option<(i64, i64)>,
    pub stdin: Vec<u8>,
    /// How much of `stdin` `Prim::Read` has handed out.
    pub stdin_pos: usize,
    pub stdout: Vec<u8>,
    /// Test-only write faults.
    pub faults: super::Faults,
    /// The program arguments after `argv[0]`.
    pub args: Vec<String>,
    pub stderr: Vec<u8>,
    /// How many `Write` calls the program made.
    pub writes: u32,
    /// How many `Read` calls on a file from `Open` were made.
    pub file_reads: u32,
    /// The file system the file primitives work on.
    pub files: super::Files,
    /// The descriptors `Open` handed out, from 3 up.
    pub fds: std::collections::BTreeMap<i64, super::system::OpenFile>,
    /// The exit status of each child `Fork` ran that `Wait` has not collected, by pid.
    pub children: std::collections::BTreeMap<i64, i32>,
    /// The pid the next `Fork` hands out.
    pub next_pid: i64,
    /// The blocks `alloc` and `free` handed out, when the leak check is on.
    pub heap: Option<super::heap::Heap>,
}

fn label_positions(function: &Function) -> HashMap<Label, usize> {
    let mut positions = HashMap::new();
    for (i, inst) in function.body.iter().enumerate() {
        if let Inst::Mark(label) = inst {
            positions.insert(*label, i);
        }
    }
    positions
}

impl<'m> Machine<'m> {
    pub fn new(module: &'m Module) -> Machine<'m> {
        Machine {
            module,
            memory: Memory::new(module),
            labels: module.functions.iter().map(label_positions).collect(),
            frames: Vec::new(),
            sp: STACK_TOP,
            a: 0,
            b: 0,
            compared: None,
            fresh: None,
            stdin: Vec::new(),
            stdin_pos: 0,
            stdout: Vec::new(),
            faults: super::Faults::default(),
            args: Vec::new(),
            stderr: Vec::new(),
            writes: 0,
            file_reads: 0,
            files: super::Files::default(),
            fds: std::collections::BTreeMap::new(),
            children: std::collections::BTreeMap::new(),
            next_pid: 100,
            heap: None,
        }
    }

    pub fn push(&mut self, value: i64) {
        self.sp -= 8;
        self.memory.write(self.sp, value);
    }

    /// Panics unless the `len` bytes at `addr` may be read, or written when `write` is set.
    pub fn check(&self, addr: u64, len: u64, write: bool) {
        let in_stack = addr >= self.sp && addr.checked_add(len).is_some_and(|e| e <= STACK_TOP);
        if !in_stack && !self.memory.allows(addr, len, write) {
            let what = if write { "write" } else { "read" };
            panic!("irsim: {what} of {len} bytes at {addr:#x} is outside mapped memory");
        }
        // `alloc` and `free` write the link and header of a free block, and `retain` and `release`
        // may touch the header word of the block they were passed (a stale one is reported by
        // `used`, R22); nothing else may touch a freed block.
        let reads_freed = self.faults.walks_heap;
        if !reads_freed && (self.heap.as_ref()).is_some_and(|h| h.touches_freed(addr, len)) {
            let frame = self.frames.last();
            let name = frame.map(|f| self.module.functions[f.func].name.as_str());
            let header_of_arg = frame
                .and_then(|f| f.args.first())
                .is_some_and(|&arg| len == 8 && addr == (arg as u64).wrapping_sub(8));
            let allowed = match name {
                Some("alloc" | "free") => true,
                Some("retain" | "release") => header_of_arg,
                _ => false,
            };
            if !allowed {
                let what = if write { "store" } else { "load" };
                panic!(
                    "irsim: {what} of {len} bytes at {addr:#x} touches a heap block that was freed and not handed out again (in {})",
                    name.unwrap_or("?")
                );
            }
        }
    }

    /// The address `base` plus `offset` names.
    pub fn effective(&self, base: Reg, offset: i32) -> u64 {
        (self.reg(base) as u64).wrapping_add(offset as i64 as u64)
    }

    /// Whether a callee frame of `bytes` would lie below `Global::StackLimit` (unsigned).
    pub fn stack_overflows(&self, bytes: u32) -> bool {
        let limit = self
            .memory
            .read(self.memory.address_of(Data::Global(Global::StackLimit)));
        self.sp.wrapping_sub(bytes as u64) < limit as u64
    }

    pub fn pop(&mut self) -> i64 {
        let value = self.memory.read(self.sp);
        self.sp += 8;
        value
    }

    pub fn reg(&self, r: Reg) -> i64 {
        match r {
            Reg::A => self.a,
            Reg::B => self.b,
        }
    }

    pub fn holds(&self, cond: Cond) -> bool {
        let Some((a, b)) = self.compared else {
            panic!("irsim: JumpIf and SetIf must directly follow Compare");
        };
        match cond {
            Cond::Eq => a == b,
            Cond::Ne => a != b,
            Cond::Lt => a < b,
            Cond::Le => a <= b,
            Cond::Gt => a > b,
            Cond::Ge => a >= b,
        }
    }

    pub fn set(&mut self, r: Reg, value: i64) {
        match r {
            Reg::A => self.a = value,
            Reg::B => self.b = value,
        }
    }

    pub fn frame(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("no active frame")
    }

    pub fn jump(&mut self, label: Label) {
        let func = self.frame().func;
        let target = self.labels[func][&label];
        self.frame().pc = target;
    }

    fn function_index(&self, name: &str) -> usize {
        match self.module.functions.iter().position(|f| f.name == name) {
            Some(index) => index,
            None => panic!("irsim: no function named {name}"),
        }
    }

    /// Starts a call to the function `name`, whose arguments are already pushed.
    pub fn enter(&mut self, name: &str) {
        let func = self.function_index(name);
        let f = &self.module.functions[func];
        let params = f.params as u64;
        let args: Vec<i64> = (1..=params)
            .map(|i| self.memory.read(self.sp + 8 * (params - i)))
            .collect();
        let return_sp = self.sp + 8 * params;
        if let Some(heap) = &mut self.heap {
            let value = args.first().copied().unwrap_or(0) as u64;
            match name {
                "free" => {
                    heap.freed(value);
                    let header = self.memory.read(value.wrapping_sub(8));
                    heap.freed_range(value, (header as u64 >> 32) * 8);
                }
                "retain" | "release" if value != 0 && self.memory.is_heap(value) => {
                    heap.used(value)
                }
                _ => {}
            }
        }
        // A return address, a saved frame pointer and a saved `b`, then the slots: the x86
        // frame of ruling M2-R12, so `StackPointer` agrees with hardware.
        self.sp -= 8 * (f.slots as u64 + 3);
        self.frames.push(Frame {
            func,
            pc: 0,
            args,
            slots: vec![0; f.slots as usize],
            saved_b: self.b,
            return_sp,
        });
    }

    /// Pops the current frame; gives the result when it was the outermost.
    pub fn leave(&mut self) -> Option<i64> {
        let frame = self.frames.pop().expect("no active frame");
        if let Some(heap) = &mut self.heap {
            if self.module.functions[frame.func].name == "alloc" {
                let block = self.a as u64;
                let header = self.memory.read(block.wrapping_sub(8));
                heap.allocated_sized(block, (header as u64 >> 32) * 8);
            }
        }
        self.sp = frame.return_sp;
        self.b = frame.saved_b;
        self.frames.is_empty().then_some(self.a)
    }

    /// Lays out what the kernel leaves at the entry of a process, like Linux: `argc`, argv, NULL,
    /// envp, NULL, the auxiliary vector ending in `AT_NULL`, and the strings above: the
    /// arguments first, the executable's name last (the highest string), a page or two below
    /// the top. `Global::EntrySp` gets the address of `argc`.
    fn initial_stack(&mut self) {
        let arg_bytes: u64 = self.args.iter().map(|a| a.len() as u64 + 1).sum();
        assert!(arg_bytes <= MAX_ARG_BYTES, "irsim: too many argument bytes");
        let mut at = STACK_TOP - 8192 + EXEC_NAME_OFFSET;
        let mut argv = Vec::new();
        let name_at = at + arg_bytes;
        argv.push(name_at as i64);
        for arg in &self.args {
            argv.push(at as i64);
            for byte in arg.bytes().chain([0]) {
                self.memory.write_byte(at, byte);
                at += 1;
            }
        }
        let name: Vec<u8> = if self.faults.long_exec_name {
            vec![b'x'; 5000]
        } else {
            EXEC_NAME.to_vec()
        };
        for (i, byte) in name.iter().chain(&[0]).enumerate() {
            self.memory.write_byte(name_at + i as u64, *byte);
        }
        // argc, argv, NULL, envp[0], NULL, then the auxiliary vector.
        let mut words = vec![argv.len() as i64];
        words.extend(argv);
        words.extend([0, name_at as i64, 0, 6, 4096]);
        if self.faults.far_exec_name {
            words.extend([33, 0].repeat(64));
        }
        // AT_EXECFN, or AT_SYSINFO_EHDR (33) when the test wants the entry missing.
        let kind = if self.faults.no_exec_name { 33 } else { 31 };
        words.extend([kind, name_at as i64, 0, 0]);
        self.sp = STACK_TOP - 8192 - 8 * words.len() as u64;
        for (i, w) in words.iter().enumerate() {
            self.memory.write(self.sp + 8 * i as u64, *w);
        }
        let entry_sp = self.memory.address_of(Data::Global(Global::EntrySp));
        self.memory.write(entry_sp, self.sp as i64);
    }

    /// Runs `name` with `args` pushed left to right, until it returns or exits.
    pub fn execute(&mut self, name: &str, args: &[i64]) -> Ended {
        if name == "_start" {
            self.initial_stack();
        }
        for &arg in args {
            self.push(arg);
        }
        let func = self.function_index(name);
        assert_eq!(
            self.module.functions[func].params as usize,
            args.len(),
            "irsim: {name} called with the wrong number of arguments"
        );
        self.enter(name);
        loop {
            if let Some(ended) = self.step() {
                return ended;
            }
        }
    }
}
