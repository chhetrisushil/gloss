use super::inst::{AluOp, Cc, Mem, R, Sym, X, text};
use super::program::assemble;
use crate::ir::{
    Data, Function, Global, Inst, Reg, TEST_STATE_BYTES, TRACE_STATE_BYTES, function_text,
};

fn local(d: i32) -> Mem {
    Mem::Base(R::Rbp, d)
}

fn field() -> Mem {
    Mem::Base(R::Rcx, 8)
}

#[test]
fn moves_print_in_intel_syntax() {
    assert_eq!(text(&X::MovRR(R::Rax, R::R9)), "mov rax, r9");
    assert_eq!(text(&X::MovRM(R::Rax, local(-16))), "mov rax, [rbp-16]");
    assert_eq!(text(&X::MovMR(local(-16), R::Rax)), "mov [rbp-16], rax");
    assert_eq!(text(&X::MovRI(R::Rax, 42)), "movabs rax, 42");
    assert_eq!(text(&X::MovRI(R::R15, -7)), "movabs r15, -7");
    assert_eq!(
        text(&X::MovzxRM8(R::Rax, field())),
        "movzx eax, byte [rcx+8]"
    );
    assert_eq!(
        text(&X::MovzxRM8(R::R10, field())),
        "movzx r10d, byte [rcx+8]"
    );
    assert_eq!(text(&X::MovM8R(field(), R::Rax)), "mov byte [rcx+8], al");
    assert_eq!(text(&X::MovM8R(field(), R::Rsi)), "mov byte [rcx+8], sil");
    assert_eq!(text(&X::MovM8R(field(), R::R12)), "mov byte [rcx+8], r12b");
}

#[test]
fn control_flow_and_markers_print() {
    assert_eq!(text(&X::Jmp("L3".to_string())), "jmp L3");
    assert_eq!(
        text(&X::Call("show_number".to_string())),
        "call show_number"
    );
    assert_eq!(text(&X::Ret), "ret");
    assert_eq!(text(&X::Syscall), "syscall");
    assert_eq!(text(&X::Label("L3".to_string())), "L3:");
    assert_eq!(text(&X::Comment("line 4".to_string())), "; line 4");
}

#[test]
fn memory_operands_and_symbols_print() {
    assert_eq!(
        text(&X::Lea(R::Rax, Mem::Rip(Sym::Text(3)))),
        "lea rax, [rip+text_3]"
    );
    assert_eq!(
        text(&X::Lea(R::Rax, Mem::Rip(Sym::Desc(2)))),
        "lea rax, [rip+desc_2]"
    );
    let out = Mem::Rip(Sym::Global(Global::OutBuf));
    assert_eq!(text(&X::Lea(R::Rdi, out)), "lea rdi, [rip+out_buf]");
    let l = Mem::Rip(Sym::Label("L1".to_string()));
    assert_eq!(text(&X::MovRM(R::Rax, l)), "mov rax, [rip+L1]");
    assert_eq!(
        text(&X::MovRM(R::Rax, Mem::Base(R::Rsp, 0))),
        "mov rax, [rsp+0]"
    );
    assert_eq!(
        text(&X::MovRM(R::Rax, Mem::Base(R::R13, 24))),
        "mov rax, [r13+24]"
    );
    let low = Mem::Base(R::Rbp, i32::MIN);
    assert_eq!(text(&X::MovRM(R::Rax, low)), "mov rax, [rbp-2147483648]");
}

#[test]
fn every_global_prints_its_name() {
    let names = [
        (Global::HeapNext, "heap_next"),
        (Global::HeapEnd, "heap_end"),
        (Global::StackLimit, "stack_limit"),
        (Global::OutLen, "out_len"),
        (Global::OutBuf, "out_buf"),
        (Global::InLen, "in_len"),
        (Global::InPos, "in_pos"),
        (Global::InBuf, "in_buf"),
        (Global::NumBuf, "num_buf"),
        (Global::TestState, "test_state"),
        (Global::EntrySp, "entry_sp"),
        (Global::Tables, "tables"),
        (Global::TraceState, "trace_state"),
        (Global::EqualWork, "equal_work"),
        (Global::ShowWork, "show_work"),
        (Global::JsonWork, "json_work"),
        (Global::FreeLists, "free_lists"),
        (Global::FreeLarge, "free_large"),
        (Global::ReleaseWork, "release_work"),
    ];
    for (g, name) in names {
        let x = X::Lea(R::Rax, Mem::Rip(Sym::Global(g)));
        assert_eq!(text(&x), format!("lea rax, [rip+{name}]"));
        let f = Function {
            name: "f".to_string(),
            params: 0,
            slots: 0,
            body: vec![Inst::AddressOf(Reg::A, Data::Global(g))],
        };
        assert_eq!(
            function_text(&f).lines().nth(1),
            Some(&*format!("  a = address of {name}"))
        );
    }
}

#[test]
fn arithmetic_prints() {
    assert_eq!(text(&X::Alu(AluOp::Add, R::Rax, R::Rcx)), "add rax, rcx");
    assert_eq!(text(&X::Alu(AluOp::Cmp, R::Rax, R::Rcx)), "cmp rax, rcx");
    assert_eq!(text(&X::AluI(AluOp::Sub, R::Rsp, 24)), "sub rsp, 24");
    assert_eq!(text(&X::AluI(AluOp::And, R::Rax, -8)), "and rax, -8");
    assert_eq!(text(&X::Alu(AluOp::Or, R::Rax, R::Rdx)), "or rax, rdx");
    assert_eq!(text(&X::Alu(AluOp::Xor, R::Rdx, R::Rdx)), "xor rdx, rdx");
    assert_eq!(text(&X::Imul(R::Rax, R::Rcx)), "imul rax, rcx");
    assert_eq!(text(&X::ImulWide(R::Rcx)), "imul rcx");
    assert_eq!(text(&X::Mul(R::Rcx)), "mul rcx");
    assert_eq!(text(&X::Idiv(R::Rcx)), "idiv rcx");
    assert_eq!(text(&X::Div(R::Rcx)), "div rcx");
    assert_eq!(text(&X::Cqo), "cqo");
    assert_eq!(text(&X::Neg(R::Rax)), "neg rax");
    assert_eq!(text(&X::Test(R::Rax, R::Rax)), "test rax, rax");
    assert_eq!(text(&X::Test(R::Rax, R::Rcx)), "test rax, rcx");
    assert_eq!(text(&X::Shl(R::Rax, 3)), "shl rax, 3");
    assert_eq!(text(&X::Sar(R::Rax, 63)), "sar rax, 63");
    assert_eq!(text(&X::Shr(R::Rax, 1)), "shr rax, 1");
    assert_eq!(text(&X::Push(R::Rbp)), "push rbp");
    assert_eq!(text(&X::Pop(R::R14)), "pop r14");
}

#[test]
fn every_register_prints_in_each_width() {
    let regs = [
        (R::Rax, "rax", "eax", "al"),
        (R::Rcx, "rcx", "ecx", "cl"),
        (R::Rdx, "rdx", "edx", "dl"),
        (R::Rbx, "rbx", "ebx", "bl"),
        (R::Rsp, "rsp", "esp", "spl"),
        (R::Rbp, "rbp", "ebp", "bpl"),
        (R::Rsi, "rsi", "esi", "sil"),
        (R::Rdi, "rdi", "edi", "dil"),
        (R::R8, "r8", "r8d", "r8b"),
        (R::R9, "r9", "r9d", "r9b"),
        (R::R10, "r10", "r10d", "r10b"),
        (R::R11, "r11", "r11d", "r11b"),
        (R::R12, "r12", "r12d", "r12b"),
        (R::R13, "r13", "r13d", "r13b"),
        (R::R14, "r14", "r14d", "r14b"),
        (R::R15, "r15", "r15d", "r15b"),
    ];
    for (r, wide, dword, byte) in regs {
        assert_eq!(text(&X::Push(r)), format!("push {wide}"));
        assert_eq!(
            text(&X::MovzxRM8(r, field())),
            format!("movzx {dword}, byte [rcx+8]")
        );
        assert_eq!(text(&X::Setcc(Cc::E, r)), format!("sete {byte}"));
    }
}

#[test]
fn conditions_print() {
    let conds = [
        (Cc::E, "e"),
        (Cc::Ne, "ne"),
        (Cc::L, "l"),
        (Cc::Le, "le"),
        (Cc::G, "g"),
        (Cc::Ge, "ge"),
        (Cc::B, "b"),
        (Cc::Ae, "ae"),
        (Cc::O, "o"),
    ];
    for (c, name) in conds {
        assert_eq!(text(&X::Setcc(c, R::Rax)), format!("set{name} al"));
        assert_eq!(text(&X::Jcc(c, "L3".to_string())), format!("j{name} L3"));
    }
}

/// The memory size of the data segment (the third program header) of an executable.
fn data_memsz(exe: &[u8]) -> u64 {
    let at = 64 + 56 * 2 + 40;
    u64::from_le_bytes(exe[at..at + 8].try_into().unwrap())
}

#[test]
fn only_a_module_that_refers_to_the_test_state_reserves_it() {
    let module = |body: Vec<Inst>| {
        let mut m = crate::ir::Module::default();
        m.functions.push(Function {
            name: "_start".into(),
            params: 0,
            slots: 0,
            body,
        });
        m
    };
    let plain = module(vec![Inst::Enter(0), Inst::Return]);
    let with_state = module(vec![
        Inst::Enter(0),
        Inst::AddressOf(Reg::A, Data::Global(Global::TestState)),
        Inst::Return,
    ]);
    let size = |m| data_memsz(&crate::target::x86_64_linux().executable(&m).unwrap());
    let (without, with) = (size(plain), size(with_state));
    assert_eq!(with - without, TEST_STATE_BYTES as u64);
}

#[test]
fn a_program_without_trace_state_has_the_same_layout() {
    let module = |global| {
        let mut m = crate::ir::Module::default();
        m.functions.push(Function {
            name: "_start".into(),
            params: 0,
            slots: 0,
            body: vec![
                Inst::Enter(0),
                Inst::AddressOf(Reg::A, Data::Global(Global::TestState)),
                Inst::AddressOf(Reg::A, Data::Global(global)),
                Inst::Return,
            ],
        });
        m
    };
    let size = |m| data_memsz(&crate::target::x86_64_linux().executable(&m).unwrap());
    // The M4 layout: 8 words, two 4096-byte buffers, the number buffer, the test state.
    let m4 = (8 * 8 + 2 * 4096 + 32 + TEST_STATE_BYTES) as u64;
    assert_eq!(size(module(Global::TestState)), m4);
    assert_eq!(
        size(module(Global::TraceState)),
        m4 + TRACE_STATE_BYTES as u64
    );
    // The free lists come after, and only an executable that uses them has them.
    assert_eq!(size(module(Global::FreeLists)), m4 + 72);
    assert_eq!(size(module(Global::FreeLarge)), m4 + 8);
    assert_eq!(size(module(Global::ReleaseWork)), m4 + 8);
}

fn small_module() -> crate::ir::Module {
    let (_, checked) = crate::check_program("feature start\n  show 1 + 2\n");
    let c = checked.unwrap();
    crate::lower::lower(c.program(), &c.types, c.src()).unwrap()
}

#[test]
fn assembly_lists_every_function_then_the_helpers() {
    let m = small_module();
    let names: Vec<String> = assemble(&m)
        .unwrap()
        .routines
        .into_iter()
        .map(|r| r.name)
        .collect();
    let mut want: Vec<String> = m.functions.iter().map(|f| f.name.clone()).collect();
    want.extend(super::arith::ENTRIES.map(String::from));
    // The helpers' inner labels (`x86_64.multiply_low`, ...) do not start routines.
    assert_eq!(
        &want[want.len() - 3..],
        [
            "x86_64.multiply_number",
            "x86_64.divide_number",
            "x86_64.remainder_number"
        ]
    );
    assert_eq!(names, want);
}

#[test]
fn assembly_concatenated_is_what_executable_encodes() {
    let m = small_module();
    let xs = assemble(&m).unwrap().code();
    let expected = super::program::image(&m, &xs).unwrap();
    assert_eq!(super::program::executable(&m).unwrap(), expected);
    // Another order gives another executable, so `executable` must use `assemble`'s order.
    let mut routines = assemble(&m).unwrap().routines;
    routines.reverse();
    let reversed: Vec<X> = routines.into_iter().flat_map(|r| r.code).collect();
    assert_ne!(super::program::image(&m, &reversed).unwrap(), expected);
}

#[test]
fn each_routine_starts_with_its_own_label() {
    for r in assemble(&small_module()).unwrap().routines {
        assert_eq!(r.code.first(), Some(&X::Label(r.name.clone())));
    }
}

#[test]
fn routines_do_not_contain_each_others_labels() {
    let routines = assemble(&small_module()).unwrap().routines;
    let names: Vec<&String> = routines.iter().map(|r| &r.name).collect();
    for r in &routines {
        for x in &r.code[1..] {
            if let X::Label(l) = x {
                assert!(!names.contains(&l), "{} holds the label of {l}", r.name);
            }
        }
    }
    for h in routines.iter().filter(|r| r.name.starts_with("x86_64.")) {
        assert!(h.code.len() > 1, "{} is only its label", h.name);
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The length and hash were taken from the build before the shared layout moved out of this
/// backend (M11a task 2); a change to any x86-64 byte, header included, fails this.
#[test]
fn fizzbuzz_bytes_are_pinned() {
    let exe = crate::build_executable(include_str!("../../../examples/fizzbuzz.gloss")).unwrap();
    assert_eq!((exe.len(), fnv1a(&exe)), (16384, 5_247_642_754_570_018_837));
}
