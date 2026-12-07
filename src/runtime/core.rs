//! The entry routine, the allocator and the stack limit.

use super::asm::Asm;
use crate::ir::Cond::{Eq, Ge, Gt, Le, Lt, Ne};
use crate::ir::Reg::{A, B};
use crate::ir::{Data, Function, Global, Inst::*, IntOp, Label, Prim};

pub use crate::ir::{HEADER, IMMORTAL};

/// The whole size in bytes of the biggest class; a bigger block goes on `FreeLarge`.
const BIGGEST_CLASS: i64 = 4096;
/// The most a header's size field holds, in bytes: `0xFFFF_FFFF` units of 8.
const MAX_BLOCK: i64 = 0xFFFF_FFFF * 8;

/// The least the allocator maps at a time.
const PIECE: i64 = 64 << 20;
/// The stack size assumed when the limit is unlimited (`StackSize` gives -1).
const DEFAULT_STACK: i64 = 8 << 20;
/// The most of the stack the limit allows.
const MAX_STACK: i64 = 1 << 30;
/// How far above the real end of the stack the limit sits.
const STACK_MARGIN: i64 = 64 << 10;

/// `_start`: runs the program's `f_start` (every feature is named `f_<feature>`, so features
/// never clash with runtime routines).
fn start() -> Function {
    let mut s = Asm::default();
    s.call("heap_init");
    s.call("stack_init");
    s.call("args_check");
    s.call("tables_init");
    s.call("f_start");
    s.call("flush");
    s.push_const(0);
    s.i(System(Prim::Exit));
    s.finish("_start", 0, 0)
}

/// `tables_init`, for a module whose program declares no tables: nothing to set up. Lowering
/// always emits the program's own `tables_init`, which takes the place of this one.
fn tables_init() -> Function {
    Asm::default().finish("tables_init", 0, 0)
}

fn heap_init() -> Function {
    let mut s = Asm::default();
    s.i(Const(A, 0));
    s.gstore(Global::HeapNext, A, B);
    s.gstore(Global::HeapEnd, A, B);
    s.finish("heap_init", 0, 0)
}

/// `alloc(bytes, line)`: the address of `bytes` zeroed bytes (at least 8, rounded up to a
/// multiple of 8), right after a header word holding count 1 and the whole block's size in
/// 8-byte units. A request whose block (`bytes` and the header) fits a class of 16, 32, ...
/// 4096 bytes gets a block of the smallest such class, the head of that class's free list if
/// there is one. A bigger request gets the first block on `FreeLarge` that is big enough: one
/// over twice the request is split, the front handed out with a header of the request's size and
/// the tail (bigger than the request, so never small enough for a class) pushed onto `FreeLarge`
/// with a header of its own; else a block of its own size rounded to 8. With nothing
/// to reuse, the block is bumped from the heap. A reused block is zeroed first.
/// Slots: 1 the whole size (header included), 2 the size of a new piece, 3 the block's address
/// (the header's, when bumped; the payload's, when reused), 4 the address of the word that holds
/// the block, `FreeLarge` or a class's head or the link of the block before it, 5 the class
/// number, then (once a block is taken) the tail's address and then the bytes of the payload
/// still to zero: the request's, not the block's, 6 the size of the block found.
fn alloc() -> Function {
    let mut s = Asm::default();
    let (nonzero, fits, big, mapped, bad) = (s.label(), s.label(), s.label(), s.label(), s.label());
    let (large, top, found, search, take) = (s.label(), s.label(), s.label(), s.label(), s.label());
    let (zero, zeroed, bump, next) = (s.label(), s.label(), s.label(), s.label());
    let whole = s.label();
    // A negative size, or one whose block would not fit the header's size field, is out of
    // memory.
    s.i(LoadArg(A, 1));
    s.i(Const(B, 0));
    s.jump_if(Lt, bad);
    s.i(Const(B, MAX_BLOCK - HEADER));
    s.jump_if(Gt, bad);
    s.i(AddImm(A, 7));
    s.i(Const(B, -8));
    s.i(Int(IntOp::And));
    s.i(Const(B, 0));
    s.jump_if(Ne, nonzero);
    s.i(Const(A, 8));
    s.i(Mark(nonzero));
    s.i(AddImm(A, HEADER as i32));
    s.i(StoreSlot(1, A));
    s.i(Const(B, BIGGEST_CLASS));
    s.jump_if(Gt, large);
    // The class: the number of doublings from 16 bytes to the first size that holds the block.
    s.i(Const(A, 16));
    s.i(Const(B, 0));
    s.i(StoreSlot(5, B));
    s.i(Mark(top));
    s.i(LoadSlot(B, 1));
    s.jump_if(Ge, found);
    s.i(Shift(crate::ir::Shift::Left, 1));
    s.i(LoadSlot(B, 5));
    s.i(AddImm(B, 1));
    s.i(StoreSlot(5, B));
    s.i(Jump(top));
    s.i(Mark(found));
    s.i(StoreSlot(1, A));
    s.i(LoadSlot(A, 5));
    s.i(Shift(crate::ir::Shift::Left, 3));
    s.i(AddressOf(B, Data::Global(Global::FreeLists)));
    s.i(Int(IntOp::Add));
    s.i(StoreSlot(4, A));
    s.i(Jump(search));
    s.i(Mark(large));
    s.i(AddressOf(A, Data::Global(Global::FreeLarge)));
    s.i(StoreSlot(4, A));
    // Walk the list from the word in slot 4: no block left means bump a new one, and the first
    // block that is big enough is taken, and split when it is over twice the request (every
    // block on a class's list is exactly its size).
    s.i(Mark(search));
    s.i(LoadSlot(A, 4));
    s.i(Load {
        to: B,
        base: A,
        offset: 0,
    });
    s.i(Const(A, 0));
    s.jump_if(Eq, bump);
    s.i(StoreSlot(3, B));
    s.i(Load {
        to: A,
        base: B,
        offset: -(HEADER as i32),
    });
    s.i(Shift(crate::ir::Shift::RightLogical, 32));
    s.i(Shift(crate::ir::Shift::Left, 3));
    // Too small is skipped.
    s.i(StoreSlot(6, A));
    s.i(LoadSlot(B, 1));
    s.jump_if(Ge, take);
    s.i(Mark(next));
    s.i(LoadSlot(A, 3));
    s.i(StoreSlot(4, A));
    s.i(Jump(search));
    // Unlink the block, zero its payload, and give it a count of 1.
    s.i(Mark(take));
    s.i(LoadSlot(B, 3));
    s.i(Load {
        to: A,
        base: B,
        offset: 0,
    });
    s.i(LoadSlot(B, 4));
    s.i(Store {
        base: B,
        offset: 0,
        from: A,
    });
    // A block over twice the request is split: a small list must not pin a huge freed block. The
    // front keeps the address and gets the request's size; the tail, a block of its own with
    // count 0, goes onto `FreeLarge`.
    s.i(LoadSlot(A, 1));
    s.i(Shift(crate::ir::Shift::Left, 1));
    s.i(LoadSlot(B, 6));
    s.jump_if(Ge, whole);
    s.i(LoadSlot(A, 3));
    s.i(LoadSlot(B, 1));
    s.i(Int(IntOp::Add));
    s.i(StoreSlot(5, A));
    s.i(LoadSlot(A, 6));
    s.i(Int(IntOp::Sub));
    s.i(Shift(crate::ir::Shift::Left, 29));
    s.i(LoadSlot(B, 5));
    s.i(Store {
        base: B,
        offset: -(HEADER as i32),
        from: A,
    });
    s.i(AddressOf(A, Data::Global(Global::FreeLarge)));
    s.i(Load {
        to: B,
        base: A,
        offset: 0,
    });
    s.i(LoadSlot(A, 5));
    s.i(Store {
        base: A,
        offset: 0,
        from: B,
    });
    s.i(AddressOf(B, Data::Global(Global::FreeLarge)));
    s.i(Store {
        base: B,
        offset: 0,
        from: A,
    });
    s.i(LoadSlot(A, 1));
    s.i(Shift(crate::ir::Shift::Left, 29));
    s.i(LoadSlot(B, 3));
    s.i(Store {
        base: B,
        offset: -(HEADER as i32),
        from: A,
    });
    s.i(Mark(whole));
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, -(HEADER as i32)));
    s.i(StoreSlot(5, A));
    s.i(Mark(zero));
    s.i(LoadSlot(A, 5));
    s.i(Const(B, 0));
    s.jump_if(Le, zeroed);
    s.i(AddImm(A, -8));
    s.i(StoreSlot(5, A));
    s.i(LoadSlot(B, 3));
    s.i(Int(IntOp::Add));
    s.i(Const(B, 0));
    s.i(Store {
        base: A,
        offset: 0,
        from: B,
    });
    s.i(Jump(zero));
    s.i(Mark(zeroed));
    s.i(LoadSlot(B, 3));
    s.i(Load {
        to: A,
        base: B,
        offset: -(HEADER as i32),
    });
    s.i(AddImm(A, 1));
    s.i(Store {
        base: B,
        offset: -(HEADER as i32),
        from: A,
    });
    s.i(Move { to: A, from: B });
    s.i(Return);
    // Nothing to reuse. It fits when the room left, `heap_end - heap_next`, is at least the
    // size.
    s.i(Mark(bump));
    s.gload(A, Global::HeapEnd);
    s.gload(B, Global::HeapNext);
    s.i(Int(IntOp::Sub));
    s.i(LoadSlot(B, 1));
    s.jump_if(Ge, fits);
    // The block does not fit: map a piece of `max(PIECE, size)` and start allocating there.
    s.i(LoadSlot(A, 1));
    s.i(Const(B, PIECE));
    s.jump_if(Ge, big);
    s.i(Move { to: A, from: B });
    s.i(Mark(big));
    s.i(StoreSlot(2, A));
    s.i(Push(A));
    s.i(System(Prim::Map));
    s.i(Const(B, 0));
    s.jump_if(Ne, mapped);
    s.i(Mark(bad));
    s.push_arg(2);
    s.call("fail_memory");
    s.i(Mark(mapped));
    s.gstore(Global::HeapNext, A, B);
    s.i(LoadSlot(B, 2));
    s.i(Int(IntOp::Add));
    s.gstore(Global::HeapEnd, A, B);
    s.i(Mark(fits));
    s.gload(A, Global::HeapNext);
    s.i(StoreSlot(3, A));
    s.i(LoadSlot(B, 1));
    s.i(Int(IntOp::Add));
    s.gstore(Global::HeapNext, A, B);
    // The header is `size in units << 32 | 1`, which is `size << 29 | 1`.
    s.i(LoadSlot(A, 1));
    s.i(Shift(crate::ir::Shift::Left, 29));
    s.i(AddImm(A, 1));
    s.i(LoadSlot(B, 3));
    s.i(Store {
        base: B,
        offset: 0,
        from: A,
    });
    s.i(Move { to: A, from: B });
    s.i(AddImm(A, HEADER as i32));
    s.i(Return);
    s.finish("alloc", 2, 6)
}

/// `free(block)`: gives a block back. Its count becomes 0 (its size stays), and it is pushed
/// onto the free list of its class, or onto `FreeLarge` when it is over the biggest class; a
/// free block's first payload word links to the next one. A leaf: it calls nothing (D70).
/// The caller's contract: `block` is not 0, not immortal (a text constant), and not already free;
/// `free` checks none of it.
/// Slots: 1 the size in units, 2 the class number, 3 the class size in units, 4 the address of
/// the list's head word.
fn free() -> Function {
    let mut s = Asm::default();
    let (top, found, large, link) = (s.label(), s.label(), s.label(), s.label());
    s.i(Const(A, 0));
    s.i(StoreSlot(2, A));
    s.i(LoadArg(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: -(HEADER as i32),
    });
    s.i(Shift(crate::ir::Shift::RightLogical, 32));
    s.i(StoreSlot(1, A));
    // Keep the size, clear the count.
    s.i(Shift(crate::ir::Shift::Left, 32));
    s.i(LoadArg(B, 1));
    s.i(Store {
        base: B,
        offset: -(HEADER as i32),
        from: A,
    });
    s.i(LoadSlot(A, 1));
    s.i(Const(B, BIGGEST_CLASS / 8));
    s.jump_if(Gt, large);
    // The class number is how many doublings take 16 bytes (2 units) to the block's size.
    s.i(Const(A, 2));
    s.i(StoreSlot(3, A));
    s.i(Mark(top));
    s.i(LoadSlot(A, 3));
    s.i(LoadSlot(B, 1));
    s.jump_if(Ge, found);
    s.i(Shift(crate::ir::Shift::Left, 1));
    s.i(StoreSlot(3, A));
    s.i(LoadSlot(A, 2));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(2, A));
    s.i(Jump(top));
    s.i(Mark(found));
    s.i(LoadSlot(A, 2));
    s.i(Shift(crate::ir::Shift::Left, 3));
    s.i(AddressOf(B, Data::Global(Global::FreeLists)));
    s.i(Int(IntOp::Add));
    s.i(StoreSlot(4, A));
    s.i(Jump(link));
    s.i(Mark(large));
    s.i(AddressOf(A, Data::Global(Global::FreeLarge)));
    s.i(StoreSlot(4, A));
    // The block's link is the old head; the head is the block.
    s.i(Mark(link));
    s.i(LoadSlot(A, 4));
    s.i(Load {
        to: B,
        base: A,
        offset: 0,
    });
    s.i(LoadArg(A, 1));
    s.i(Store {
        base: A,
        offset: 0,
        from: B,
    });
    s.i(LoadSlot(B, 4));
    s.i(Store {
        base: B,
        offset: 0,
        from: A,
    });
    s.finish("free", 1, 4)
}

fn fail_memory() -> Function {
    let mut s = Asm::default();
    s.push_arg(1);
    s.push_const(10);
    s.call("fail_begin");
    s.push_text(super::OUT_OF_MEMORY);
    s.call("err_text");
    s.call("fail_end");
    s.finish("fail_memory", 1, 0)
}

/// `stack_limit(size, top)`: the limit for a stack top `top` and a `StackSize` of `size`
/// (-1 for unlimited): `top - min(size, 1 GiB) + 64 KiB`, with `size` 8 MiB when unlimited.
fn stack_limit() -> Function {
    let mut s = Asm::default();
    let (known, capped) = (s.label(), s.label());
    s.i(LoadArg(A, 1));
    s.i(Const(B, 0));
    s.jump_if(Ge, known);
    s.i(Const(A, DEFAULT_STACK));
    s.i(Mark(known));
    s.i(Const(B, MAX_STACK));
    s.jump_if(Le, capped);
    s.i(Move { to: A, from: B });
    s.i(Mark(capped));
    s.i(Move { to: B, from: A });
    s.i(LoadArg(A, 2));
    s.i(Int(IntOp::Sub));
    s.i(AddImm(A, STACK_MARGIN as i32));
    s.i(Return);
    s.finish("stack_limit", 2, 0)
}

/// `stack_init`: sets the limit from the top of the initial stack. The kernel puts `argc`,
/// argv, envp and the auxiliary vector at the entry stack pointer (`Global::EntrySp`) and the
/// strings above them; `AT_EXECFN` (31) points at the executable's name, the highest string, so
/// its end rounded up to a page is the stack top, however big the environment is. Without
/// `AT_EXECFN` the stack pointer here is used instead, which may leave too small a margin.
/// Every walk is bounded (65536 envp entries, 64 auxv pairs, 4096 name bytes); a bound that
/// is hit takes the same fallback. Slots: 1 the cursor through the entry stack, 2 the stack
/// top, 3 what is left of the current walk's bound.
fn stack_init() -> Function {
    const MAX_ENV: i64 = 65536;
    const MAX_AUX: i64 = 64;
    const MAX_NAME: i64 = 4096;
    const AT_EXECFN: i64 = 31;
    let mut s = Asm::default();
    let (env, env_end, aux, found, scan, ended, none, have) = (
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
        s.label(),
    );
    // Skip `argc`, the argv pointers and their NULL: `8 * (argc + 2)` bytes.
    s.gload(A, Global::EntrySp);
    s.i(StoreSlot(1, A));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(AddImm(A, 2));
    s.i(Shift(crate::ir::Shift::Left, 3));
    s.i(LoadSlot(B, 1));
    s.i(Int(IntOp::Add));
    s.i(StoreSlot(1, A));
    // Skip the envp pointers and their NULL, at most `MAX_ENV` of them.
    s.i(Const(A, MAX_ENV));
    s.i(StoreSlot(3, A));
    s.i(Mark(env));
    bounded(&mut s, none);
    s.i(LoadSlot(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Const(B, 0));
    s.jump_if(Eq, env_end);
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, 8));
    s.i(StoreSlot(1, A));
    s.i(Jump(env));
    s.i(Mark(env_end));
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, 8));
    s.i(StoreSlot(1, A));
    // Walk the (type, value) pairs to `AT_EXECFN` or the `AT_NULL` that ends them.
    s.i(Const(A, MAX_AUX));
    s.i(StoreSlot(3, A));
    s.i(Mark(aux));
    bounded(&mut s, none);
    s.i(LoadSlot(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Const(B, 0));
    s.jump_if(Eq, none);
    s.i(Const(B, AT_EXECFN));
    s.jump_if(Eq, found);
    s.i(LoadSlot(A, 1));
    s.i(AddImm(A, 16));
    s.i(StoreSlot(1, A));
    s.i(Jump(aux));
    // The name's end (past its NUL), rounded up to a page.
    s.i(Mark(found));
    s.i(LoadSlot(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: 8,
    });
    s.i(StoreSlot(2, A));
    s.i(Const(A, MAX_NAME));
    s.i(StoreSlot(3, A));
    s.i(Mark(scan));
    bounded(&mut s, none);
    s.i(LoadSlot(A, 2));
    s.i(LoadByte {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Const(B, 0));
    s.jump_if(Eq, ended);
    s.i(LoadSlot(A, 2));
    s.i(AddImm(A, 1));
    s.i(StoreSlot(2, A));
    s.i(Jump(scan));
    s.i(Mark(ended));
    s.i(LoadSlot(A, 2));
    s.i(AddImm(A, 1 + 4095));
    s.i(Const(B, -4096));
    s.i(Int(IntOp::And));
    s.i(StoreSlot(2, A));
    s.i(Jump(have));
    s.i(Mark(none));
    s.i(StackPointer(A));
    s.i(StoreSlot(2, A));
    s.i(Mark(have));
    s.i(System(Prim::StackSize));
    s.i(Push(A));
    s.push_slot(2);
    s.call("stack_limit");
    s.gstore(Global::StackLimit, A, B);
    s.finish("stack_init", 0, 3)
}

/// The macOS `stack_init` (B11, B12): the target gives the top of the stack (`StackTop`), so no
/// entry stack is walked. The same name and no parameters, so the macOS `assemble` can swap it
/// for `stack_init`; Linux modules never contain it. Slot 1 keeps the top across `StackSize`.
/// Nothing calls it until the macOS `assemble` (M11b task 12) swaps it in.
#[allow(dead_code)]
pub(crate) fn stack_init_from_top() -> Function {
    let mut s = Asm::default();
    s.i(System(Prim::StackTop));
    s.i(StoreSlot(1, A));
    s.i(System(Prim::StackSize));
    // `stack_limit(size, top)`: argument 1 is pushed first.
    s.i(Push(A));
    s.push_slot(1);
    s.call("stack_limit");
    s.gstore(Global::StackLimit, A, B);
    s.finish("stack_init", 0, 1)
}

/// One step of a bounded walk: jumps to `out` when slot 3 has run out, else counts it down.
fn bounded(s: &mut Asm, out: Label) {
    s.i(LoadSlot(A, 3));
    s.i(Const(B, 0));
    s.jump_if(Eq, out);
    s.i(AddImm(A, -1));
    s.i(StoreSlot(3, A));
}

pub fn routines() -> Vec<Function> {
    vec![
        start(),
        heap_init(),
        tables_init(),
        alloc(),
        free(),
        fail_memory(),
        stack_limit(),
        stack_init(),
    ]
}
