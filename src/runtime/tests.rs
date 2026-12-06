use super::{Backend, add_reachable, add_reachable_for};
use crate::ir::{
    Data, Function, Global, HEADER, Inst,
    Inst::*,
    IntOp, Label, Module, Prim,
    Reg::{self, A, B},
};
use crate::irsim::{self, Faults, Files, Outcome};

/// A module whose `_start` is `body` followed by `exit 0`, with the runtime it calls.
pub(super) fn program(body: Vec<Inst>, texts: &[&[u8]]) -> Module {
    program_for(Backend::Real, body, texts)
}

/// `program`, with the runtime of `backend`.
pub(super) fn program_for(backend: Backend, body: Vec<Inst>, texts: &[&[u8]]) -> Module {
    let mut m = Module::default();
    for t in texts {
        m.text(t);
    }
    let mut code = vec![Enter(0)];
    code.extend(body);
    code.extend([Const(A, 0), Push(A), System(Prim::Exit)]);
    let called: Vec<String> = code
        .iter()
        .filter_map(|i| match i {
            Call(name) => Some(name.clone()),
            _ => None,
        })
        .collect();
    m.functions.push(Function {
        name: "_start".into(),
        params: 0,
        slots: 0,
        body: code,
    });
    add_reachable_for(&mut m, &called, backend);
    m
}

pub(super) fn run(m: &Module) -> Outcome {
    irsim::run(m, "_start", b"")
}

/// Calls `write_all(fd, text 0's bytes, len)`.
fn write_text(fd: i64, len: i64) -> Vec<Inst> {
    vec![
        Const(A, fd),
        Push(A),
        AddressOf(A, Data::Text(0)),
        AddImm(A, 8),
        Push(A),
        Const(A, len),
        Push(A),
        Call("write_all".into()),
    ]
}

#[test]
fn write_all_writes_every_byte_to_the_descriptor_given() {
    let m = program(write_text(1, 5000), &[&[b'x'; 5000]]);
    let o = run(&m);
    assert_eq!((o.status, o.stdout.len(), o.stderr.len()), (0, 5000, 0));
    let o = run(&program(write_text(2, 3), &[b"abcdef"]));
    assert_eq!((o.stdout.len(), o.stderr), (0, b"abc".to_vec()));
}

#[test]
fn a_failed_write_ends_the_program_with_status_2() {
    let o = run(&program(write_text(9, 3), &[b"abc"]));
    assert_eq!(o.status, 2);
}

fn out_text(index: u32) -> Vec<crate::ir::Inst> {
    vec![
        AddressOf(A, Data::Text(index)),
        Push(A),
        Call("out_text".into()),
    ]
}

#[test]
fn out_text_then_flush_gives_those_bytes() {
    let text = vec![b'x'; 5000];
    let mut body = out_text(0);
    body.push(Call("flush".into()));
    let o = run(&program(body, &[&text]));
    assert_eq!(o.status, 0);
    assert_eq!(o.stdout, text);
}

#[test]
fn small_writes_fill_and_cross_the_buffer_in_order() {
    let mut want = Vec::new();
    let mut body = Vec::new();
    for _ in 0..300 {
        body.extend(out_text(0));
        body.extend(out_text(1));
        want.extend(b"hello, ");
        want.extend(b"world ");
    }
    body.push(Call("flush".into()));
    let o = run(&program(body, &[b"hello, ", b"world "]));
    assert_eq!(o.stdout, want);
}

#[test]
fn a_write_longer_than_the_buffer_keeps_the_order_of_what_came_before() {
    let long = vec![b'L'; 9000];
    let mut body = out_text(0);
    body.extend(out_text(1));
    body.extend(out_text(0));
    body.push(Call("flush".into()));
    let o = run(&program(body, &[b"ab", &long]));
    let mut want = b"ab".to_vec();
    want.extend(&long);
    want.extend(b"ab");
    assert_eq!(o.stdout, want);
}

#[test]
fn only_the_reachable_routines_are_added_once_each() {
    let mut m = Module::default();
    add_reachable(
        &mut m,
        &["out_text".into(), "out_text".into(), "nothing".into()],
    );
    let mut names: Vec<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
    names.sort();
    let want = [
        "buf_bytes",
        "flush",
        "out_bytes",
        "out_text",
        "write_all",
        "write_loop",
    ];
    assert_eq!(names, want);
}

#[test]
fn err_text_writes_to_standard_error_unbuffered() {
    let body = vec![
        AddressOf(A, Data::Text(0)),
        Push(A),
        Call("err_text".into()),
    ];
    let o = run(&program(body, &[b"oops"]));
    assert_eq!(o.stderr, b"oops");
    assert!(o.stdout.is_empty());
}

#[test]
fn err_int_writes_any_number_in_decimal() {
    let cases = [
        0,
        7,
        10,
        4096,
        100,
        -5,
        -123,
        1_000_000_000_000_000_000,
        i64::MAX,
        i64::MIN,
    ];
    for n in cases {
        let body = vec![Const(A, n), Push(A), Call("err_int".into())];
        assert_eq!(
            run(&program(body, &[])).stderr,
            n.to_string().as_bytes(),
            "{n}"
        );
    }
}

#[test]
fn a_failure_flushes_output_then_writes_its_message_and_exits_2() {
    let mut body = out_text(0);
    body.extend([
        Const(A, 7),
        Push(A),
        Const(A, 3),
        Push(A),
        Call("fail_begin".into()),
        AddressOf(A, Data::Text(1)),
        Push(A),
        Call("err_text".into()),
        Call("fail_end".into()),
    ]);
    let o = run(&program(body, &[b"before", b"boom"]));
    assert_eq!(o.status, 2);
    assert_eq!(o.stdout, b"before");
    assert_eq!(o.stderr, b"line 7: failure 3: boom\n");
}

/// Calls `alloc(bytes, 7)` and stores the result in slot `slot`.
fn alloc(bytes: i64, slot: u32) -> Vec<Inst> {
    vec![
        Const(A, bytes),
        Push(A),
        Const(A, 7),
        Push(A),
        Call("alloc".into()),
        StoreSlot(slot, A),
    ]
}

/// A module whose `main` has `slots` slots, runs `body`, then returns slot 1.
fn returning(slots: u32, body: Vec<Inst>) -> Module {
    let mut m = Module::default();
    let mut code = vec![Enter(slots)];
    code.extend(body);
    code.extend([LoadSlot(A, 1), Return]);
    let called: Vec<String> = code
        .iter()
        .filter_map(|i| match i {
            Call(name) => Some(name.clone()),
            _ => None,
        })
        .collect();
    m.functions.push(Function {
        name: "main".into(),
        params: 0,
        slots,
        body: code,
    });
    add_reachable(&mut m, &called);
    m
}

#[test]
fn alloc_gives_aligned_increasing_blocks_across_a_piece_boundary() {
    let mut body = alloc(64 << 20, 1);
    body.extend(alloc(16, 2));
    body.extend(alloc(3, 3));
    body.extend([LoadSlot(A, 2), LoadSlot(B, 1), Int(IntOp::Sub), Return]);
    let m = returning(3, body);
    // The 16 bytes lie in a second piece, after the whole first one.
    assert!(irsim::call(&m, "main", &[]) >= 64 << 20);
    let mut body = alloc(64 << 20, 1);
    body.extend(alloc(16, 2));
    body.extend(alloc(3, 3));
    body.extend([LoadSlot(A, 3), LoadSlot(B, 2), Int(IntOp::Sub), Return]);
    // 16 bytes and the header make 24, which the 32-byte class holds (it was 24 bytes on).
    assert_eq!(irsim::call(&returning(3, body), "main", &[]), 32);
    let mut body = alloc(5, 1);
    body.extend(alloc(0, 2));
    body.extend([LoadSlot(A, 2), LoadSlot(B, 1), Int(IntOp::Sub), Return]);
    assert_eq!(irsim::call(&returning(2, body), "main", &[]), 16);
}

#[test]
fn a_block_that_exactly_fills_the_rest_of_a_piece_stays_in_it() {
    // The first piece is 64 MiB; after 16 bytes (8 and a header), 64 MiB - 16 fit exactly (a
    // payload of 64 MiB - 24).
    let mut body = alloc(8, 1);
    body.extend(alloc((64 << 20) - 24, 2));
    body.extend([LoadSlot(A, 2), LoadSlot(B, 1), Int(IntOp::Sub), Return]);
    assert_eq!(irsim::call(&returning(2, body), "main", &[]), 16);
}

#[test]
fn blocks_around_the_piece_size_never_overlap_the_next() {
    for bytes in [(64 << 20) - 1, 64 << 20, (64 << 20) + 1] {
        let mut body = alloc(bytes, 1);
        body.extend(alloc(8, 2));
        body.extend([LoadSlot(A, 2), LoadSlot(B, 1), Int(IntOp::Sub), Return]);
        let gap = irsim::call(&returning(2, body), "main", &[]);
        assert!(
            gap >= (bytes + 7) & !7,
            "{bytes}: next block {gap} bytes on"
        );
    }
}

#[test]
fn alloc_hands_out_aligned_nonzero_addresses() {
    let mut body = alloc(1, 1);
    body.extend([LoadSlot(A, 1), Const(B, 7), Int(IntOp::And), Return]);
    assert_eq!(irsim::call(&returning(1, body), "main", &[]), 0);
    let body = alloc(0, 1);
    assert_ne!(irsim::call(&returning(1, body), "main", &[]), 0);
}

#[test]
fn a_block_has_a_header_with_its_size_and_count() {
    // 24 payload bytes and the header make 32, which is 4 units: `4 << 32 | 1`.
    let mut body = alloc(24, 1);
    body.extend([
        LoadSlot(A, 1),
        Load {
            to: A,
            base: A,
            offset: -8,
        },
        Return,
    ]);
    assert_eq!(irsim::call(&returning(1, body), "main", &[]), (4 << 32) | 1);
    // A request for nothing still gets a one-word payload: 16 bytes, 2 units.
    let mut body = alloc(0, 1);
    body.extend([
        LoadSlot(A, 1),
        Load {
            to: A,
            base: A,
            offset: -8,
        },
        Return,
    ]);
    assert_eq!(irsim::call(&returning(1, body), "main", &[]), (2 << 32) | 1);
}

#[test]
fn the_payload_is_zeroed_and_aligned() {
    let mut body = alloc(21, 1);
    body.extend([LoadSlot(A, 1), Const(B, 7), Int(IntOp::And), Return]);
    assert_eq!(irsim::call(&returning(1, body), "main", &[]), 0);
    // Three payload words (21 rounds to 24), all zero.
    let mut body = alloc(21, 1);
    body.extend([
        LoadSlot(A, 1),
        Load {
            to: B,
            base: A,
            offset: 0,
        },
        Move { to: A, from: B },
    ]);
    body.extend([
        LoadSlot(B, 1),
        Load {
            to: B,
            base: B,
            offset: 8,
        },
        Int(IntOp::Or),
    ]);
    body.extend([
        LoadSlot(B, 1),
        Load {
            to: B,
            base: B,
            offset: 16,
        },
        Int(IntOp::Or),
        Return,
    ]);
    assert_eq!(irsim::call(&returning(1, body), "main", &[]), 0);
}

#[test]
fn a_failed_map_is_an_out_of_memory_failure() {
    let o = run(&program(alloc(2 << 40, 1), &[]));
    assert_eq!(o.status, 2);
    assert_eq!(o.stderr, b"line 7: failure 10: out of memory\n");
}

#[test]
fn a_size_that_cannot_be_allocated_is_out_of_memory() {
    for bytes in [i64::MAX - 3, i64::MAX - (1 << 40), -16, i64::MAX, i64::MIN] {
        let mut body = alloc(8, 1);
        body.pop(); // `_start` has no slots to store into
        body.extend(alloc(bytes, 2));
        body.extend(out_text(0));
        let o = run(&program(body, &[b"reached"]));
        assert_eq!(o.status, 2, "{bytes}");
        assert!(o.stdout.is_empty(), "{bytes}");
        assert_eq!(o.stderr, b"line 7: failure 10: out of memory\n", "{bytes}");
    }
}

#[test]
fn a_block_whose_size_does_not_fit_the_header_is_out_of_memory() {
    // The header holds the size in 8-byte units in 32 bits: at most 0xFFFF_FFFF * 8 bytes, a
    // payload of 8 less. One more byte would wrap the field, so it must fail (a 32 GiB map
    // succeeds in `irsim`, which is why the guard has to refuse it).
    let most = 0xFFFF_FFFF * 8 - HEADER;
    for bytes in [most + 1, most + 8, 1 << 35, 1 << 36] {
        let mut body = alloc(8, 1);
        body.pop();
        body.extend(alloc(bytes, 2));
        let o = run(&program(body, &[]));
        assert_eq!(o.status, 2, "{bytes}");
        assert_eq!(o.stderr, b"line 7: failure 10: out of memory\n", "{bytes}");
    }
}

/// Frees the block in slot `slot`.
fn free(slot: u32) -> Vec<Inst> {
    vec![LoadSlot(A, slot), Push(A), Call("free".into())]
}

/// Word `word` of the global `g`, in A.
fn global_word(g: Global, word: i32) -> Vec<Inst> {
    vec![AddressOf(A, Data::Global(g)), at(A, 8 * word)]
}

/// A load of the word `offset` from the address in `base`, into A.
fn at(base: Reg, offset: i32) -> Inst {
    Load {
        to: A,
        base,
        offset,
    }
}

/// `value` (instructions that leave a word in A) must equal `expected` (an instruction that
/// loads B): or-ed into slot 10, which so stays 0 while every check holds.
fn must_be(mut value: Vec<Inst>, expected: Inst) -> Vec<Inst> {
    let or = [LoadSlot(B, 10), Int(IntOp::Or), StoreSlot(10, A)];
    value.extend([expected, Int(IntOp::Sub)]);
    value.extend(or);
    value
}

/// Every word of `FreeLists` (0 to 8) and of `FreeLarge` (9) other than `except` is 0.
fn no_other_list(except: i32) -> Vec<Inst> {
    let mut body = vec![];
    for w in (0..10).filter(|&w| w != except) {
        let (g, word) = if w < 9 {
            (Global::FreeLists, w)
        } else {
            (Global::FreeLarge, 0)
        };
        body.extend(must_be(global_word(g, word), Const(B, 0)));
    }
    body
}

/// Runs `body` in a function of 10 slots and gives slot 10, the or of every check.
fn checked(mut body: Vec<Inst>) -> i64 {
    body.extend([LoadSlot(A, 10), Return]);
    irsim::call(&returning(10, body), "main", &[])
}

#[test]
fn free_pushes_a_block_onto_the_list_of_its_class() {
    // The payloads whose blocks are exactly a class: 16, 32, ... 4096 bytes whole.
    for (class, payload) in [8, 24, 56, 120, 248, 504, 1016, 2040, 4088]
        .into_iter()
        .enumerate()
    {
        let mut body = alloc(payload, 1);
        body.extend(free(1));
        // The class's head is the block, the header keeps the size with a count of 0, and the
        // link is 0 (the list was empty).
        let units = (16i64 << class) / 8;
        body.extend(must_be(
            global_word(Global::FreeLists, class as i32),
            LoadSlot(B, 1),
        ));
        body.extend(must_be(
            vec![LoadSlot(A, 1), at(A, -8)],
            Const(B, units << 32),
        ));
        body.extend(must_be(vec![LoadSlot(A, 1), at(A, 0)], Const(B, 0)));
        body.extend(no_other_list(class as i32));
        assert_eq!(checked(body), 0, "{payload}");
    }
}

#[test]
fn a_block_over_the_biggest_class_goes_onto_the_large_list() {
    for payload in [4089, 10_000] {
        let mut body = alloc(payload, 1);
        body.extend(free(1));
        let units = (payload + 15) / 8;
        body.extend(must_be(
            vec![LoadSlot(A, 1), at(A, -8)],
            Const(B, units << 32),
        ));
        body.extend(must_be(global_word(Global::FreeLarge, 0), LoadSlot(B, 1)));
        body.extend(no_other_list(9));
        assert_eq!(checked(body), 0, "{payload}");
    }
}

#[test]
fn freed_blocks_chain_newest_first() {
    let mut body = alloc(24, 1);
    body.extend(alloc(24, 2));
    body.extend(free(1));
    body.extend(free(2));
    // The head is block 2, whose link is block 1, whose link is 0.
    body.extend(must_be(global_word(Global::FreeLists, 1), LoadSlot(B, 2)));
    body.extend(must_be(vec![LoadSlot(A, 2), at(A, 0)], LoadSlot(B, 1)));
    body.extend(must_be(vec![LoadSlot(A, 1), at(A, 0)], Const(B, 0)));
    assert_eq!(checked(body), 0);
}

/// The difference between the address of `first` bytes, freed, and then of `second` bytes.
fn reuse(first: i64, second: i64) -> i64 {
    let mut body = alloc(first, 1);
    body.extend(free(1));
    body.extend(alloc(second, 2));
    body.extend([LoadSlot(A, 1), LoadSlot(B, 2), Int(IntOp::Sub), Return]);
    irsim::call(&returning(2, body), "main", &[])
}

#[test]
fn a_freed_block_is_reused_by_its_class() {
    // 24 and 20 bytes both make a 32-byte block, so the second takes the first's place.
    assert_eq!(reuse(24, 20), 0);
    assert_eq!(reuse(1, 8), 0);
}

#[test]
fn classes_do_not_mix() {
    // A freed 16-byte block is not for 100 bytes (a 128-byte block), and stays free for 8.
    assert_ne!(reuse(8, 100), 0);
    let mut body = alloc(8, 1);
    body.extend(free(1));
    body.extend(alloc(100, 2));
    body.extend(alloc(8, 3));
    body.extend([LoadSlot(A, 1), LoadSlot(B, 3), Int(IntOp::Sub), Return]);
    assert_eq!(irsim::call(&returning(3, body), "main", &[]), 0);
}

#[test]
fn every_class_boundary_picks_its_class() {
    // The payload that just fits a class, and one byte more (the next class), with the units
    // of the block's header; 4089 is the first large block, 4104 bytes whole.
    let sizes = [
        (0, 2),
        (8, 2),
        (9, 4),
        (24, 4),
        (25, 8),
        (56, 8),
        (57, 16),
        (4088, 512),
    ];
    for (payload, units) in sizes.into_iter().chain([(4089, 513), (10_000, 1251)]) {
        let mut body = alloc(payload, 1);
        body.extend([LoadSlot(A, 1), at(A, -8), Return]);
        let got = irsim::call(&returning(1, body), "main", &[]);
        assert_eq!(got, (units << 32) | 1, "{payload}");
    }
    // A block at the top of one class is not reused one byte up, and the reverse.
    for (low, high) in [(8, 9), (24, 25), (4088, 4089), (4089, 4088)] {
        assert_ne!(reuse(low, high), 0, "{low} then {high}");
    }
    assert_eq!(reuse(4089, 4089), 0);
    assert_eq!(reuse(4088, 4088), 0);
}

#[test]
fn a_large_block_is_reused_first_fit() {
    assert_eq!(reuse(10_000, 9_000), 0);
    // Free the 20 000-byte block, then the 5 000: the list is 5 000 then 20 000, and a request
    // of 11 000 skips the first and takes the second (it is under twice the request).
    let mut body = alloc(20_000, 1);
    body.extend(alloc(5_000, 2));
    body.extend(free(1));
    body.extend(free(2));
    body.extend(alloc(11_000, 3));
    body.extend([LoadSlot(A, 1), LoadSlot(B, 3), Int(IntOp::Sub), Return]);
    assert_eq!(irsim::call(&returning(3, body.clone()), "main", &[]), 0);
    // The 5 000 is still free, and is the first fit for 4 500.
    let mut again = body.clone();
    again.truncate(again.len() - 4);
    again.extend(alloc(4_500, 4));
    again.extend([LoadSlot(A, 2), LoadSlot(B, 4), Int(IntOp::Sub), Return]);
    assert_eq!(irsim::call(&returning(4, again), "main", &[]), 0);
}

/// Fills the `words` words of the block in slot `slot` with -1.
fn fill(slot: u32, words: i64) -> Vec<Inst> {
    let mut body = vec![];
    for i in 0..words {
        body.extend([LoadSlot(A, slot), Const(B, -1)]);
        body.push(Store {
            base: A,
            offset: 8 * i as i32,
            from: B,
        });
    }
    body
}

/// The header of the block in slot `slot` must be `units << 32 | 1`: its own size, count 1.
fn header_is(slot: u32, units: i64) -> Vec<Inst> {
    must_be(
        vec![LoadSlot(A, slot), at(A, -8)],
        Const(B, (units << 32) | 1),
    )
}

#[test]
fn a_reused_block_is_zeroed_and_counted() {
    // (payload, the block's own units): two blocks are freed, so the head's link word is the
    // other block, not 0; the reused head must have it zeroed too, and a count of 1.
    for (payload, units) in [(24, 4), (100, 16), (4088, 512), (5_000, 626)] {
        let words = (payload + 7) / 8;
        let mut body = alloc(payload, 1);
        body.extend(alloc(payload, 3));
        body.extend(fill(1, words));
        body.extend(fill(3, words));
        body.extend(free(1));
        body.extend(free(3));
        body.extend(alloc(payload, 2));
        for i in 0..words {
            let word = vec![LoadSlot(A, 2), at(A, 8 * i as i32)];
            body.extend(must_be(word, Const(B, 0)));
        }
        body.extend(must_be(vec![LoadSlot(A, 2)], LoadSlot(B, 3)));
        body.extend(header_is(2, units));
        assert_eq!(checked(body), 0, "{payload}");
    }
}

#[test]
fn a_reused_large_block_keeps_its_own_size() {
    // 10 000 bytes is 1251 units whole; a 9 000-byte request reuses it and the header says so.
    let mut body = alloc(10_000, 1);
    body.extend(free(1));
    body.extend(alloc(9_000, 2));
    body.extend(must_be(vec![LoadSlot(A, 2)], LoadSlot(B, 1)));
    body.extend(header_is(2, 1251));
    assert_eq!(checked(body), 0);
}

#[test]
fn a_program_that_shows_nothing_exits_0_with_no_output() {
    let mut m = Module::default();
    m.functions.push(Function {
        name: "f_start".into(),
        params: 0,
        slots: 0,
        body: vec![Enter(0), Return],
    });
    add_reachable(&mut m, &["_start".into()]);
    let o = run(&m);
    assert_eq!((o.status, o.stdout.len(), o.stderr.len()), (0, 0, 0));
}

fn limit(size: i64, sp: i64) -> i64 {
    let body = vec![
        Const(A, size),
        Push(A),
        Const(A, sp),
        Push(A),
        Call("stack_limit".into()),
        StoreSlot(1, A),
    ];
    irsim::call(&returning(1, body), "main", &[])
}

#[test]
fn the_stack_limit_is_the_size_below_sp_plus_the_margin() {
    let (sp, kib64) = (0x7fff_0000_0000, 64 << 10);
    assert_eq!(limit(-1, sp), sp - (8 << 20) + kib64);
    assert_eq!(limit(1 << 20, sp), sp - (1 << 20) + kib64);
    assert_eq!(limit(1 << 40, sp), sp - (1 << 30) + kib64);
}

fn run_with(m: &Module, faults: Faults) -> Outcome {
    irsim::run_with(m, "_start", b"", &[], faults, &mut Files::default())
}

#[test]
fn write_all_delivers_every_byte_through_short_writes() {
    let faults = Faults {
        short_write: Some(7),
        ..Faults::default()
    };
    let text: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let o = run_with(&program(write_text(1, 5000), &[&text]), faults);
    assert_eq!((o.status, o.stdout), (0, text));
}

#[test]
fn a_failing_standard_output_write_exits_2_with_no_message() {
    let mut body = out_text(0);
    body.push(Call("flush".into()));
    let faults = Faults {
        failing_fds: vec![1],
        ..Faults::default()
    };
    let o = run_with(&program(body, &[b"data"]), faults);
    assert_eq!((o.status, o.stdout.len(), o.stderr.len()), (2, 0, 0));
}

#[test]
fn a_failing_standard_error_write_exits_2() {
    let faults = || Faults {
        failing_fds: vec![2],
        ..Faults::default()
    };
    let say = vec![
        AddressOf(A, Data::Text(0)),
        Push(A),
        Call("err_text".into()),
    ];
    assert_eq!(run_with(&program(say, &[b"oops"]), faults()).status, 2);
    let begin = vec![
        Const(A, 1),
        Push(A),
        Const(A, 2),
        Push(A),
        Call("fail_begin".into()),
    ];
    let o = run_with(&program(begin, &[]), faults());
    assert_eq!((o.status, o.stderr.len()), (2, 0));
}

/// A small fixed-seed generator (xorshift64*), so the reference test needs no crate.
pub(super) fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    state.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

#[test]
fn number_format_equals_number_show_for_5000_values() {
    let mut values = vec![
        i64::MIN,
        i64::MAX,
        0,
        1,
        -1,
        9999,
        -9999,
        10000,
        -10000,
        10001,
        -10001,
        -5000,
        10,
        50500,
        10001,
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15;
    while values.len() < 5000 {
        let r = xorshift(&mut state);
        // Vary the magnitude so short numbers and zero fractions are covered as well.
        values.push((r as i64) >> (xorshift(&mut state) % 64));
    }
    let mut body = Vec::new();
    for v in &values {
        body.extend([Const(A, *v), Push(A)]);
        body.extend([
            Call("number_format".into()),
            Push(A),
            Call("out_text".into()),
        ]);
        body.extend(out_text(0));
    }
    body.push(Call("flush".into()));
    let o = run(&program(body, &[b"\n"]));
    let want: String = values
        .iter()
        .map(|v| format!("{}\n", crate::number::Number(*v).show()))
        .collect();
    assert_eq!(o.status, 0);
    assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
}

#[test]
fn err_number_writes_to_standard_error() {
    let body = vec![Const(A, -75_000), Push(A), Call("err_number".into())];
    let o = run(&program(body, &[]));
    assert_eq!((o.stdout.len(), o.stderr), (0, b"-7.5".to_vec()));
}

#[test]
fn err_number_in_a_failure_message_needs_no_memory() {
    // With an empty heap any allocation would map a piece and move heap_next, and a failed
    // map would add a second failure message. Neither happens.
    let mut body = vec![Const(A, 3), Push(A), Const(A, 7), Push(A)];
    body.extend([Call("fail_begin".into()), Const(A, 12_345), Push(A)]);
    body.extend([Call("err_number".into()), Call("fail_end".into())]);
    let o = run(&program(body, &[]));
    assert_eq!(o.status, 2);
    assert_eq!(o.stderr, b"line 3: failure 7: 1.2345\n");
}

#[test]
fn err_number_leaves_the_heap_untouched() {
    // Any allocation, however small, maps a piece and sets heap_end.
    let body = vec![
        Const(A, 12_345),
        Push(A),
        Call("err_number".into()),
        AddressOf(A, Data::Global(Global::HeapNext)),
        Load {
            to: A,
            base: A,
            offset: 0,
        },
        StoreSlot(1, A),
        AddressOf(A, Data::Global(Global::HeapEnd)),
        Load {
            to: A,
            base: A,
            offset: 0,
        },
        StoreSlot(2, A),
        LoadSlot(B, 1),
        Int(IntOp::Add),
        Return,
    ];
    assert_eq!(irsim::call(&returning(2, body), "main", &[]), 0);
}

#[test]
fn out_number_never_moves_the_heap() {
    // Slot 1 counts down from 100000; slot 2 keeps the first heap_next.
    let mut body = vec![Const(A, 100_000), StoreSlot(1, A)];
    body.extend([
        Mark(Label(1)),
        LoadSlot(A, 1),
        Push(A),
        Call("out_number".into()),
    ]);
    body.extend([LoadSlot(A, 1), AddImm(A, -1), StoreSlot(1, A), Const(B, 0)]);
    body.extend([Compare, JumpIf(crate::ir::Cond::Gt, Label(1))]);
    body.extend([
        AddressOf(A, Data::Global(Global::HeapNext)),
        Load {
            to: A,
            base: A,
            offset: 0,
        },
    ]);
    body.extend([StoreSlot(2, A), Return]);
    let m = returning(2, body);
    assert_eq!(irsim::call(&m, "main", &[]), 0);
}

#[test]
fn the_stack_limit_is_measured_from_the_end_of_the_executable_name() {
    // irsim's initial stack puts argc and the name below its top, at an odd offset: the limit
    // is the name's end rounded up to a page, minus 1 MiB, plus 64 KiB.
    let want = irsim::INITIAL_STACK_TOP as i64 - (1 << 20) + (64 << 10);
    let m = program(
        vec![
            Call("stack_init".into()),
            AddressOf(A, Data::Global(Global::StackLimit)),
            Load {
                to: A,
                base: A,
                offset: 0,
            },
            Const(B, want),
            Compare,
            SetIf(crate::ir::Cond::Eq),
            // Exit 7 when it is, else 1.
            Const(B, 6),
            Int(IntOp::Mul),
            AddImm(A, 1),
            Push(A),
            System(Prim::Exit),
        ],
        &[],
    );
    assert_eq!(run(&m).status, 7);
}

/// Runs `stack_init` on an initial stack of `words` words with `faults`; true when the limit
/// is the fallback's: the stack pointer inside `stack_init` (`argc` is `words` words below the
/// page under the stack top, `_start` takes a 3-word frame, `stack_init` 3 + 3 words), minus
/// 1 MiB, plus 64 KiB.
fn falls_back(faults: Faults, words: i64) -> bool {
    let sp = irsim::INITIAL_STACK_TOP as i64 - 4096 - 8 * words - 24 - 48;
    let want = sp - (1 << 20) + (64 << 10);
    let m = program(
        vec![
            Call("stack_init".into()),
            AddressOf(A, Data::Global(Global::StackLimit)),
            Load {
                to: A,
                base: A,
                offset: 0,
            },
            Const(B, want),
            Compare,
            SetIf(crate::ir::Cond::Eq),
            Const(B, 6),
            Int(IntOp::Mul),
            AddImm(A, 1),
            Push(A),
            System(Prim::Exit),
        ],
        &[],
    );
    run_with(&m, faults).status == 7
}

#[test]
fn without_an_executable_name_the_limit_falls_back_to_the_stack_pointer() {
    let faults = Faults {
        no_exec_name: true,
        ..Faults::default()
    };
    assert!(falls_back(faults, 11));
}

#[test]
fn an_auxv_that_runs_past_64_pairs_falls_back() {
    let faults = Faults {
        far_exec_name: true,
        ..Faults::default()
    };
    assert!(falls_back(faults, 11 + 128));
}

#[test]
fn a_name_of_more_than_4096_bytes_falls_back() {
    let faults = Faults {
        long_exec_name: true,
        ..Faults::default()
    };
    assert!(falls_back(faults, 11));
}

fn equal_of(x: u32, y: u32) -> Vec<Inst> {
    vec![
        AddressOf(A, Data::Text(x)),
        Push(A),
        AddressOf(A, Data::Text(y)),
        Push(A),
        Call("text_equal".into()),
        // The answer is 0 or 1; show it as a digit through `out_number`'s fixed point form.
        Const(B, 10_000),
        Int(IntOp::Mul),
        Push(A),
        Call("out_number".into()),
    ]
}

#[test]
fn text_equal_compares_lengths_then_bytes() {
    // The module interns equal texts, so these five are distinct.
    let texts: [&[u8]; 7] = [
        b"",
        b"abc",
        b"abd",
        b"abcd",
        b"xbc",
        b"twenty bytes of text",
        b"twenty bytes of texT",
    ];
    let mut body = Vec::new();
    let pairs = [
        (0, 1),
        (1, 2),
        (1, 3),
        (3, 1),
        (1, 4),
        (1, 1),
        (0, 0),
        (5, 6),
        (5, 5),
    ];
    for (x, y) in pairs {
        body.extend(equal_of(x, y));
    }
    body.push(Call("flush".into()));
    let o = run(&program(body, &texts));
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "000001101");
}

#[test]
fn a_text_built_on_the_heap_equals_the_same_bytes_in_the_program() {
    let body = vec![
        Const(A, 16),
        Push(A),
        Const(A, 0),
        Push(A),
        Call("alloc".into()),
        Const(B, 3),
        Store {
            base: A,
            offset: 0,
            from: B,
        },
        Push(A),
        AddressOf(B, Data::Text(0)),
        Load {
            to: B,
            base: B,
            offset: 8,
        },
        Store {
            base: A,
            offset: 8,
            from: B,
        },
        AddressOf(B, Data::Text(0)),
        Push(B),
        Call("text_equal".into()),
        Const(B, 10_000),
        Int(IntOp::Mul),
        Push(A),
        Call("out_number".into()),
        Call("flush".into()),
    ];
    let o = run(&program(body, &[b"abc"]));
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "1");
}

#[test]
fn number_text_gives_a_fresh_text_that_outlives_the_next_format() {
    // 7 as text, then 99 as text, then show the first: the scratch has been rewritten.
    let mut body = Vec::new();
    for n in [70_000, 990_000] {
        body.extend([
            Const(A, n),
            Push(A),
            Const(A, 1),
            Push(A),
            Call("number_text".into()),
        ]);
        body.push(Push(A));
    }
    body.extend([
        Const(A, 5),
        Push(A),
        Call("number_format".into()),
        Pop(B),
        Pop(A),
        Push(A),
        Push(B),
        Call("out_text".into()),
        Call("out_text".into()),
        Call("flush".into()),
    ]);
    let o = run(&program(body, &[]));
    assert_eq!(String::from_utf8(o.stdout).unwrap(), "997");
}

#[test]
fn put_decimal_appends_zero_padded_digits_and_returns_the_new_length() {
    let cases: [(i64, i64); 9] = [
        (0, 1),
        (7, 1),
        (10, 1),
        (7, 4),
        (123, 2),
        (9999, 4),
        (42, 0),
        (922_337_203_685_477, 1),
        (i64::MAX, 19),
    ];
    let mut body = Vec::new();
    for (value, width) in cases {
        // A buffer holding "x", kept on the stack while `put_decimal` appends after it.
        body.extend([
            Const(A, 64),
            Push(A),
            Const(A, 1),
            Push(A),
            Call("alloc".into()),
        ]);
        body.extend([
            Const(B, i64::from(b'x')),
            StoreByte {
                base: A,
                offset: 8,
                from: B,
            },
            Push(A),
            Push(A),
        ]);
        for n in [1, value, width] {
            body.extend([Const(A, n), Push(A)]);
        }
        body.extend([Call("put_decimal".into()), Pop(B)]);
        body.extend([
            Store {
                base: B,
                offset: 0,
                from: A,
            },
            Push(B),
            Call("out_text".into()),
        ]);
        body.extend(out_text(0));
    }
    body.push(Call("flush".into()));
    let o = run(&program(body, &[b"\n"]));
    let want: String = cases
        .iter()
        .map(|(v, w)| format!("x{v:0w$}\n", w = *w as usize))
        .collect();
    assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
}

#[test]
fn number_places_equals_with_places_for_3000_values_at_every_place_count() {
    use crate::number::{Number, Places};
    let mut values = vec![
        i64::MIN,
        i64::MAX,
        0,
        1,
        -1,
        5,
        -5,
        49,
        -49,
        50,
        -50,
        499,
        -500,
        -9,
    ];
    let mut state = 0xD1B5_4A32_D192_ED03;
    while values.len() < 3000 {
        let r = xorshift(&mut state);
        values.push((r as i64) >> (xorshift(&mut state) % 64));
    }
    let mut body = Vec::new();
    for v in &values {
        for places in 0..=4 {
            body.extend([Const(A, *v), Push(A), Const(A, places), Push(A)]);
            body.extend([Const(A, 1), Push(A), Call("number_places".into())]);
            body.extend([Push(A), Call("out_text".into())]);
            body.extend(out_text(0));
        }
    }
    body.push(Call("flush".into()));
    let o = run(&program(body, &[b"\n"]));
    let mut want = String::new();
    for v in &values {
        for places in 0..=4 {
            let p = Places::new(places).unwrap();
            want.push_str(&format!("{}\n", Number(*v).with_places(p)));
        }
    }
    assert_eq!(o.status, 0);
    assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
}

/// Calls `file_write(fd, text 0's bytes, len)` and exits with its result.
fn file_write_exiting(fd: i64, len: i64) -> Vec<Inst> {
    let mut body = write_text(fd, len);
    *body.last_mut().unwrap() = Call("file_write".into());
    body.extend([Push(A), System(Prim::Exit)]);
    body
}

#[test]
fn file_write_delivers_every_byte_through_short_writes_and_gives_0() {
    let faults = Faults {
        short_write: Some(7),
        ..Faults::default()
    };
    let text: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let o = run_with(&program(file_write_exiting(1, 5000), &[&text]), faults);
    assert_eq!((o.status, o.stdout), (0, text));
}

#[test]
fn file_write_gives_the_error_instead_of_ending_the_program() {
    let m = program(file_write_exiting(9, 3), &[b"abc"]);
    // The exit status keeps the low 8 bits of the result.
    assert_eq!(run(&m).status, i32::from(-9i8 as u8));
    let faults = Faults {
        failing_fds: vec![2],
        ..Faults::default()
    };
    let o = run_with(&program(file_write_exiting(2, 3), &[b"abc"]), faults);
    assert_eq!((o.status, o.stderr.len()), (i32::from(-5i8 as u8), 0));
}

#[test]
fn grow_text_copies_len_bytes_for_len_up_to_twice_the_room() {
    // len 0, len 1, len = room and len = 2 * room (the bound the exact-size cell copy uses).
    for (len, room) in [(0, 4), (1, 4), (4, 4), (8, 4), (7, 4), (1, 1), (2, 1)] {
        let body = vec![
            AddressOf(A, Data::Text(0)),
            Push(A),
            Const(A, len),
            Push(A),
            Const(A, room),
            Push(A),
            Const(A, 7),
            Push(A),
            Call("grow_text".into()),
            AddImm(A, 8),
            Push(A),
            Const(A, len),
            Push(A),
            Call("out_bytes".into()),
            Call("flush".into()),
        ];
        let o = run(&program(body, &[b"abcdefgh"]));
        assert_eq!(o.status, 0);
        assert_eq!(
            o.stdout,
            &b"abcdefgh"[..len as usize],
            "len {len} room {room}"
        );
    }
}

#[test]
fn the_real_backend_is_unchanged() {
    use super::{Backend, routines, routines_for, test_backend};
    let real = routines_for(Backend::Real);
    assert_eq!(real, routines());
    let mut expected: Vec<Function> = real
        .iter()
        .filter(|f| !test_backend::REPLACED.contains(&f.name.as_str()))
        .cloned()
        .collect();
    expected.extend(test_backend::routines());
    assert_eq!(routines_for(Backend::Test), expected);
    let original = super::output::routines()
        .into_iter()
        .find(|f| f.name == "write_all")
        .unwrap();
    let kept = real.iter().find(|f| f.name == "write_all").unwrap();
    assert_eq!(kept, &original);
}

#[test]
fn a_replaced_routine_is_swapped_by_name() {
    use super::{Backend, routines, routines_for, routines_swapping};
    let stub = Function {
        name: "flush".into(),
        params: 0,
        slots: 0,
        body: vec![Return],
    };
    let swapped = routines_swapping(Backend::Test, &["flush"], vec![stub.clone()]);
    let flushes: Vec<&Function> = swapped.iter().filter(|f| f.name == "flush").collect();
    assert_eq!(flushes, vec![&stub]);
    let real = routines_for(Backend::Real);
    assert_eq!(
        routines_swapping(Backend::Real, &["flush"], vec![stub]),
        routines()
    );
    assert_ne!(
        real.iter().find(|f| f.name == "flush").unwrap().body,
        vec![Return]
    );
}

fn stub_named(name: &str) -> Function {
    Function {
        name: name.into(),
        params: 0,
        slots: 0,
        body: vec![Return],
    }
}

#[test]
#[should_panic(expected = "does not replace it")]
fn an_extra_that_collides_with_a_real_routine_it_does_not_replace_is_refused() {
    super::routines_swapping(super::Backend::Test, &[], vec![stub_named("flush")]);
}

#[test]
#[should_panic(expected = "not a real routine")]
fn a_replaced_name_that_is_no_real_routine_is_refused() {
    super::routines_swapping(super::Backend::Test, &["flsuh"], vec![]);
}

/// A `write_all` that writes nothing itself: per call it puts `fd` and `len` (as digits) on
/// standard output, so the output has two bytes per call.
fn counting_write_all() -> Function {
    let mut body = vec![Enter(0)];
    for arg in [1, 3] {
        body.extend([
            LoadArg(A, arg),
            AddImm(A, i32::from(b'0')),
            Push(A),
            Const(A, 1),
            Push(A),
            StackPointer(A),
            AddImm(A, 8),
            Push(A),
            Const(A, 1),
            Push(A),
            System(Prim::Write),
            Pop(B),
        ]);
    }
    body.extend([Const(A, 0), Return]);
    Function {
        name: "write_all".into(),
        params: 3,
        slots: 0,
        body,
    }
}

#[test]
fn err_int_writes_through_write_all() {
    let body = vec![Const(A, -12), Push(A), Call("err_int".into())];
    let mut m = program(body, &[]);
    let at = m
        .functions
        .iter()
        .position(|f| f.name == "write_all")
        .expect("write_all must be in the module: err_int writes through it");
    m.functions[at] = counting_write_all();
    let o = run(&m);
    assert_eq!(o.status, 0);
    assert_eq!(o.stdout, b"212121", "3 calls, fd 2 and length 1 each");
    assert!(o.stderr.is_empty());
}

/// Calls `routine(text 0's bytes, len[, indent])`.
fn report_call(routine: &str, text: &[u8], indent: Option<i64>, faults: Faults) -> Outcome {
    let mut body = write_text(1, text.len() as i64);
    body.pop();
    body.remove(0);
    body.remove(0);
    if let Some(n) = indent {
        body.extend([Const(A, n), Push(A)]);
    }
    body.push(Call(routine.into()));
    run_with(&program(body, &[text]), faults)
}

#[test]
fn report_lines_indents_every_line() {
    for (text, want) in [
        (&b"a\nb\n"[..], "      a\n      b\n"),
        (b"a\nb", "      a\n      b\n"),
        (b"", ""),
        (b"\n", "      \n"),
    ] {
        let o = report_call("report_lines", text, Some(6), Faults::default());
        assert_eq!(
            (o.status, String::from_utf8(o.stdout).unwrap()),
            (0, want.into())
        );
    }
    let o = report_call("report_lines", b"x", Some(8), Faults::default());
    assert_eq!(o.stdout, b"        x\n");
}

#[test]
fn report_bytes_delivers_every_byte_through_short_writes() {
    let faults = Faults {
        short_write: Some(7),
        ..Faults::default()
    };
    let text: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let o = report_call("report_bytes", &text, None, faults);
    assert_eq!((o.status, o.stdout), (0, text));
}

#[test]
fn report_text_bypasses_the_output_buffer() {
    // The buffered text is never flushed here, so only the report reaches descriptor 1.
    let mut body = out_text(1);
    body.extend([
        AddressOf(A, Data::Text(0)),
        Push(A),
        Call("report_text".into()),
    ]);
    assert_eq!(run(&program(body, &[b"abc", b"buffered"])).stdout, b"abc");
}

#[test]
fn a_failed_report_write_ends_the_process_with_status_2() {
    let faults = Faults {
        failing_fds: vec![1],
        ..Faults::default()
    };
    assert_eq!(report_call("report_bytes", b"abc", None, faults).status, 2);
}

#[test]
fn report_lines_keeps_blank_lines_and_takes_indent_0_and_long_input() {
    let o = report_call("report_lines", b"a\n\nb", Some(6), Faults::default());
    assert_eq!(o.stdout, b"      a\n      \n      b\n");
    let o = report_call("report_lines", b"x\ny", Some(0), Faults::default());
    assert_eq!(o.stdout, b"x\ny\n");
    let lines: Vec<String> = (0..300).map(|i| format!("line {i}")).collect();
    let text = lines.join("\n");
    let want: String = lines.iter().map(|l| format!("    {l}\n")).collect();
    let o = report_call("report_lines", text.as_bytes(), Some(4), Faults::default());
    assert_eq!((o.status, String::from_utf8(o.stdout).unwrap()), (0, want));
}

#[test]
fn test_begin_remembers_the_title() {
    let body = vec![
        AddressOf(A, Data::Text(0)),
        Push(A),
        Call("test_begin".into()),
        AddressOf(B, Data::Global(Global::TestState)),
        Load {
            to: A,
            base: B,
            offset: 0,
        },
        Push(A),
        Call("report_text".into()),
    ];
    assert_eq!(run(&program(body, &[b"title"])).stdout, b"title");
}

/// Calls `routine` with the number arguments, after `test_begin` of text 0 when `title`.
fn report_numbers(routine: &str, args: &[i64], title: bool) -> Outcome {
    let mut body = Vec::new();
    if title {
        body.extend([AddressOf(A, Data::Text(0)), Push(A)]);
        body.push(Call("test_begin".into()));
    }
    for &n in args {
        body.extend([Const(A, n), Push(A)]);
    }
    body.push(Call(routine.into()));
    run(&program(body, &[b"my title"]))
}

#[test]
fn test_pass_prints_the_title_and_exits_0() {
    let o = report_numbers("test_pass", &[], true);
    assert_eq!((o.status, o.stdout), (0, b"pass  my title\n".to_vec()));
}

#[test]
fn test_lost_names_the_status() {
    for (status, want) in [
        (7, "(status 7)"),
        (267, "(status 267)"),
        (-10, "(status -10)"),
    ] {
        let mut body = vec![
            AddressOf(A, Data::Text(0)),
            Push(A),
            Const(A, status),
            Push(A),
        ];
        body.push(Call("test_lost".into()));
        let o = run(&program(body, &[b"my title"]));
        let want = format!("fail  my title\n      ended without a result {want}\n");
        assert_eq!((o.status, String::from_utf8(o.stdout).unwrap()), (0, want));
    }
}

#[test]
fn test_summary_counts() {
    for (passed, failed, want) in [
        (2, 1, "\n2 passed, 1 failed\n"),
        (0, 0, "\n0 passed, 0 failed\n"),
        (12, 105, "\n12 passed, 105 failed\n"),
    ] {
        let o = report_numbers("test_summary", &[passed, failed], false);
        assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
    }
}

#[test]
fn the_trace_backend_swaps_only_its_replaced_routines() {
    use super::{Backend, routines, routines_for, trace_backend};
    assert_eq!(
        trace_backend::REPLACED,
        ["out_bytes", "write_all", "fail_begin", "fail_end", "ask"]
    );
    let mut expected: Vec<Function> = routines()
        .into_iter()
        .filter(|f| !trace_backend::REPLACED.contains(&f.name.as_str()))
        .collect();
    expected.extend(trace_backend::routines());
    assert_eq!(routines_for(Backend::Trace), expected);
}

/// `fail_begin` and `ask` of a trace build of one file, as they were at the base of task 2
/// (the instructions printed with `{:?}`).
const SINGLE_FAIL_BEGIN: &str = "[Enter(0), Const(A, 0), AddressOf(B, Global(TraceState)), Store { base: B, offset: 0, from: A }, AddressOf(A, Global(TraceState)), Load { to: A, base: A, offset: 16 }, Const(B, 0), Compare, JumpIf(Eq, Label(1)), AddressOf(A, Text(81)), Push(A), Call(\"out_text\"), Const(A, 0), AddressOf(B, Global(TraceState)), Store { base: B, offset: 16, from: A }, Mark(Label(1)), AddressOf(A, Text(78)), Push(A), Call(\"out_text\"), LoadArg(A, 1), Push(A), Call(\"json_int\"), AddressOf(A, Text(79)), Push(A), Call(\"out_text\"), LoadArg(A, 2), Push(A), Call(\"json_int\"), AddressOf(A, Text(80)), Push(A), Call(\"out_text\"), Const(A, 1), AddressOf(B, Global(TraceState)), Store { base: B, offset: 8, from: A }, Const(A, 1), AddressOf(B, Global(TraceState)), Store { base: B, offset: 0, from: A }, Const(A, 0), Return]";
const SINGLE_ASK: &str = "[Enter(0), Const(A, 0), AddressOf(B, Global(TraceState)), Store { base: B, offset: 0, from: A }, AddressOf(A, Text(78)), Push(A), Call(\"out_text\"), LoadArg(A, 2), Push(A), Call(\"json_int\"), AddressOf(A, Text(82)), Push(A), Call(\"out_text\"), Const(A, 1), AddressOf(B, Global(TraceState)), Store { base: B, offset: 0, from: A }, LoadArg(A, 1), Push(A), Call(\"out_text\"), Const(A, 0), AddressOf(B, Global(TraceState)), Store { base: B, offset: 0, from: A }, AddressOf(A, Text(81)), Push(A), Call(\"out_text\"), Call(\"flush\"), LoadArg(A, 2), Push(A), Call(\"ask_read\"), Return, Const(A, 0), Return]";

#[test]
fn single_file_trace_routines_are_unchanged() {
    use super::trace_backend;
    let names: Vec<String> = trace_backend::routines()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(
        names,
        [
            "out_bytes",
            "write_all",
            "carry_emit",
            "fail_piece",
            "fail_begin",
            "fail_end",
            "ask"
        ]
    );
    assert_eq!(
        format!("{:?}", trace_backend::fail_begin(false).body),
        SINGLE_FAIL_BEGIN
    );
    assert_eq!(format!("{:?}", trace_backend::ask(false).body), SINGLE_ASK);
    // A one-file trace program that asks and fails: its whole routine list, and the two
    // routines it carries are the single-file ones.
    let (_, checked) = crate::check_files(
        "main.gloss",
        "feature start\n  ask \"x\" into a\n  set n to 0\n  show 1 / n\n",
        &crate::program::folder::MemFolder::new(&[]),
    );
    let checked = checked.expect("checks clean");
    let m = crate::lower::lower_trace_units(&checked.loaded, &checked.types).unwrap();
    let got: Vec<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
    let names = [
        "f_start",
        "_start",
        "tables_init",
        "flush",
        "write_all",
        "fail_piece",
        "out_bytes",
        "json_bytes",
        "buf_bytes",
        "carry_emit",
        "write_loop",
        "stack_init",
        "stack_limit",
        "heap_init",
        "fail_end",
        "out_text",
        "err_text",
        "fail_begin",
        "json_int",
        "number_format",
        "out_number",
        "json_value",
        "list_push",
        "free",
        "alloc",
        "fail_memory",
        "json_scalar",
        "json_text",
        "work_pop",
        "list_new",
        "release",
        "ask",
        "ask_read",
        "grow_text",
        "drop_text",
        "in_fill",
    ];
    assert_eq!(got, names);
    for (name, want) in [("fail_begin", SINGLE_FAIL_BEGIN), ("ask", SINGLE_ASK)] {
        let f = m.functions.iter().find(|f| f.name == name).unwrap();
        // A module renumbers the texts the routine names, so compare without the numbers.
        let blind = |t: String| {
            let mut out = String::new();
            let mut rest = t.as_str();
            while let Some(at) = rest.find("Text(") {
                out.push_str(&rest[..at + 5]);
                let end = rest[at..].find(')').unwrap() + at;
                rest = &rest[end..];
            }
            out + rest
        };
        assert_eq!(
            blind(format!("{:?}", f.body)),
            blind(want.to_string()),
            "{name}"
        );
    }
}

#[test]
#[should_panic(expected = "trace routine `flush`")]
fn a_trace_extra_that_collides_with_a_real_routine_it_does_not_replace_is_refused() {
    let extra = vec![stub_named("flush")];
    super::routines_swapping(
        super::Backend::Trace,
        &super::trace_backend::REPLACED,
        extra,
    );
}

#[test]
#[should_panic(expected = "`flsuh` is replaced but is not a real routine")]
fn a_trace_replaced_name_that_is_no_real_routine_is_refused() {
    super::routines_swapping(super::Backend::Trace, &["flsuh"], vec![]);
}

#[test]
fn buf_bytes_flushes_when_full() {
    // 50 writes of 100 bytes cross the 4096-byte buffer; every byte arrives, in order.
    let text: Vec<u8> = (0..100).map(|i| i as u8).collect();
    let one = [
        AddressOf(A, Data::Text(0)),
        AddImm(A, 8),
        Push(A),
        Const(A, 100),
        Push(A),
        Call("out_bytes".into()),
    ];
    let mut body: Vec<Inst> = one.iter().cloned().cycle().take(one.len() * 50).collect();
    body.push(Call("flush".into()));
    let o = run(&program(body, &[&text]));
    assert_eq!(o.status, 0);
    assert!(
        o.stdout == text.repeat(50),
        "{} bytes arrived",
        o.stdout.len()
    );
}

#[test]
fn a_reused_large_block_zeroes_only_the_request() {
    // A freed 12000-byte block serves 8200 bytes (under twice the request). The request is
    // zero, and the room past it is left alone: zeroing the whole block made a small list
    // after one big free cost the big block's size on every growth.
    let word = |index: i32| {
        let mut body = alloc(12_000, 1);
        body.extend([Const(B, 77), LoadSlot(A, 1)]);
        body.extend([Store {
            base: A,
            offset: 8 * 1400,
            from: B,
        }]);
        body.extend([
            Const(B, 99),
            Store {
                base: A,
                offset: 8 * 1000,
                from: B,
            },
        ]);
        body.extend(free(1));
        body.extend(alloc(8_200, 2));
        body.extend([LoadSlot(A, 2), at(A, 8 * index), Return]);
        irsim::call(&returning(2, body), "main", &[])
    };
    assert_eq!(reuse(12_000, 8_200), 0);
    assert_eq!(word(1000), 0);
    assert_eq!(word(1400), 77);
}

/// The tail of the block in slot `front` (its size in units, 0 count), at `front + bytes`: the
/// payload's address is slot `tail`'s, and it must head `FreeLarge`.
fn tail_is(front: u32, tail: u32, bytes: i32, units: i64) -> Vec<Inst> {
    let mut body = vec![LoadSlot(A, front), AddImm(A, bytes), StoreSlot(tail, A)];
    body.extend(must_be(
        global_word(Global::FreeLarge, 0),
        LoadSlot(B, tail),
    ));
    body.extend(must_be(
        vec![LoadSlot(A, tail), at(A, -8)],
        Const(B, units << 32),
    ));
    body
}

#[test]
fn a_freed_block_over_twice_the_request_is_split() {
    // A freed megabyte (131073 units whole) serves 8200 bytes (1026 units) from its front; the
    // tail, 130047 units, heads `FreeLarge` with a count of 0, and a request near its size
    // takes it whole.
    let mut body = alloc(1 << 20, 1);
    body.extend(free(1));
    body.extend(alloc(8_200, 2));
    body.extend(must_be(vec![LoadSlot(A, 2)], LoadSlot(B, 1)));
    body.extend(header_is(2, 1026));
    body.extend(tail_is(2, 4, 8_208, 130_047));
    body.extend(alloc(600_000, 3));
    body.extend(must_be(vec![LoadSlot(A, 3)], LoadSlot(B, 4)));
    body.extend(header_is(3, 130_047));
    body.extend(must_be(global_word(Global::FreeLarge, 0), Const(B, 0)));
    assert_eq!(checked(body), 0);
}

#[test]
fn a_split_block_last_on_free_large_is_unlinked_and_its_tail_pushed() {
    // FreeLarge is 6000 bytes (too small), then the megabyte. The megabyte, last on the list,
    // is split: its tail heads the list and links to the small block, which now ends it.
    let mut body = alloc(1 << 20, 1);
    body.extend(alloc(6_000, 2));
    body.extend(free(1));
    body.extend(free(2));
    body.extend(alloc(8_200, 3));
    body.extend(must_be(vec![LoadSlot(A, 3)], LoadSlot(B, 1)));
    body.extend(header_is(3, 1026));
    body.extend(tail_is(3, 4, 8_208, 130_047));
    body.extend(must_be(vec![LoadSlot(A, 4), at(A, 0)], LoadSlot(B, 2)));
    body.extend(must_be(vec![LoadSlot(A, 2), at(A, 0)], Const(B, 0)));
    assert_eq!(checked(body), 0);
}

#[test]
fn a_split_block_in_the_middle_of_free_large_keeps_the_rest_linked() {
    // FreeLarge is 6000 bytes, then megabyte A, then megabyte C. A is split: the list becomes
    // A's tail, the small block, then C.
    let mut body = alloc(1 << 20, 1);
    body.extend(alloc(1 << 20, 5));
    body.extend(alloc(6_000, 2));
    body.extend(free(5));
    body.extend(free(1));
    body.extend(free(2));
    body.extend(alloc(8_200, 3));
    body.extend(must_be(vec![LoadSlot(A, 3)], LoadSlot(B, 1)));
    body.extend(tail_is(3, 4, 8_208, 130_047));
    body.extend(must_be(vec![LoadSlot(A, 4), at(A, 0)], LoadSlot(B, 2)));
    body.extend(must_be(vec![LoadSlot(A, 2), at(A, 0)], LoadSlot(B, 5)));
    body.extend(must_be(vec![LoadSlot(A, 5), at(A, 0)], Const(B, 0)));
    assert_eq!(checked(body), 0);
}

#[test]
fn a_split_blocks_front_and_tail_are_freed_and_reused() {
    // Free both halves of a split: the front, then the tail. A request for the front's size
    // takes the tail (the head) and splits it again.
    let mut body = alloc(1 << 20, 1);
    body.extend(free(1));
    body.extend(alloc(8_200, 2));
    body.extend(tail_is(2, 4, 8_208, 130_047));
    body.extend(alloc(600_000, 3));
    body.extend(free(2));
    body.extend(free(3));
    body.extend(alloc(8_200, 5));
    body.extend(must_be(vec![LoadSlot(A, 5)], LoadSlot(B, 4)));
    body.extend(header_is(5, 1026));
    body.extend(tail_is(5, 6, 8_208, 130_047 - 1026));
    // The new tail heads the list, so it is the next first fit, ahead of the front block.
    body.extend(alloc(8_200, 7));
    body.extend(must_be(vec![LoadSlot(A, 7)], LoadSlot(B, 6)));
    body.extend(header_is(7, 1026));
    assert_eq!(checked(body), 0);
}
