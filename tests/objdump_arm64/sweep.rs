//! Every `A` variant over a representative set of registers, immediates and labels.

use gloss::ir::Global;
use gloss::target::Sym;
use gloss::target::arm64::encode::encode;
use gloss::target::arm64::inst::{A, Cc, R};

const REGS: [R; 6] = [R::X(0), R::X(9), R::X(17), R::X(29), R::X(30), R::Xzr];
const WITH_SP: [R; 7] = [
    R::X(0),
    R::X(9),
    R::X(17),
    R::X(29),
    R::X(30),
    R::Xzr,
    R::Sp,
];
const CCS: [Cc; 14] = [
    Cc::Eq,
    Cc::Ne,
    Cc::Hs,
    Cc::Lo,
    Cc::Mi,
    Cc::Pl,
    Cc::Vs,
    Cc::Vc,
    Cc::Hi,
    Cc::Ls,
    Cc::Ge,
    Cc::Lt,
    Cc::Gt,
    Cc::Le,
];
const OFFS: [i32; 9] = [0, 8, 4088, 32760, -8, -256, 255, 1, 300];
const BYTE_OFFS: [i32; 6] = [0, 1, 4095, -1, -256, 255];
const IMM12: [u16; 4] = [0, 1, 0xfff, 0x123];

/// The registers that are not `sp` and not `xzr`, for forms an alias would change.
const PLAIN: [R; 4] = [R::X(0), R::X(9), R::X(17), R::X(30)];

/// The forms the lowering needs (rulings P6 to P9), written as the lowering writes them. Each
/// must encode and be in the sweep.
pub fn required() -> Vec<A> {
    let (sp, fp, lr, x0) = (R::Sp, R::X(29), R::X(30), R::X(0));
    vec![
        A::AddLo(x0, x0, Sym::Text(3)),
        A::Adrp(x0, Sym::Text(3)),
        // The macOS forms (rulings B4 to B6).
        A::LdrGot(R::X(16), Sym::Import("write")),
        A::Sxtw(x0, x0),
        A::LdrW(x0, x0, 0),
        A::Ldrh(x0, R::X(9), 4),
        A::StrW(x0, sp, 0),
        A::MovSp(fp, sp),
        A::MovSp(sp, fp),
        A::StrPre(x0, sp, -16),
        A::LdrPost(x0, sp, 16),
        A::StpPre(fp, lr, sp, -16),
        A::LdpPost(fp, lr, sp, 16),
        A::SubI(sp, sp, 48),
        A::AddI(sp, sp, 32),
        A::Ldr(x0, fp, -8),
        A::Str(x0, fp, -8),
        A::Ldr(x0, fp, 16),
        A::Str(x0, fp, 16),
        // `Enter` saves `x1` at word n + 1 and zeroes each slot.
        A::Str(R::X(1), fp, -24),
        A::Str(R::Xzr, fp, -8),
        // The Linux primitives (task 9): save and restore `x1`, a system-call number, the error
        // test, and the buffers on the stack.
        A::MovR(R::X(17), R::X(1)),
        A::MovR(R::X(1), R::X(17)),
        A::MovZ(R::X(8), 437, 0),
        A::MovN(R::X(4), 0, 0),
        A::LdrPost(R::X(2), sp, 16),
        A::Lsr(R::X(0), R::X(9), 8),
        A::Str(R::Xzr, sp, 24),
        A::MovK(R::X(10), 8, 16),
        A::Str(R::Xzr, sp, 8),
        A::Str(R::X(10), sp, 16),
        A::MovSp(R::X(1), sp),
        A::AddsI(R::Xzr, x0, 0xfff),
        A::Ldr(x0, sp, 0),
        A::SubI(sp, sp, 16),
        A::AddI(sp, sp, 16),
        A::Svc,
    ]
}

/// The sweep, and the candidate forms the encoder refuses with its error (they are left out;
/// the test pins how many there are of each kind).
pub fn sweep() -> (Vec<A>, Vec<(A, String)>) {
    let (mut keep, mut refused) = (Vec::new(), Vec::new());
    for a in candidates() {
        let branch_or_marker = matches!(
            a,
            A::Label(_)
                | A::Comment(_)
                | A::B(_)
                | A::Bl(_)
                | A::Bcc(..)
                | A::Cbz(..)
                | A::Cbnz(..)
        );
        match encode(std::slice::from_ref(&a)) {
            Err(e) if !branch_or_marker => refused.push((a, e)),
            _ => keep.push(a),
        }
    }
    (keep, refused)
}

/// The kind of a refusal: `sp` in `AddLo`, a base that is also a transfer register, an
/// offset out of range, or `xzr`/`sp` where the field cannot name it.
pub fn kind(a: &A, err: &str) -> &'static str {
    if matches!(a, A::AddLo(R::Sp, ..) | A::AddLo(_, R::Sp, _)) {
        "addlo names sp"
    } else if err.contains("one register twice") {
        "load pair repeats a register"
    } else if err.contains("transfer register") {
        "writeback base is a transfer register"
    } else if err.contains("offset") {
        "offset out of range"
    } else if err.contains("xzr") || err.contains("sp") {
        "xzr or sp misuse"
    } else {
        "other"
    }
}

fn candidates() -> Vec<A> {
    let mut xs = vec![A::Comment("sweep".into()), A::Label("start".into())];
    for &d in &REGS {
        for v in [0, 1, 0x4d2, 0xffff] {
            for s in [0, 16, 32, 48] {
                xs.extend([A::MovZ(d, v, s), A::MovN(d, v, s), A::MovK(d, v, s)]);
            }
        }
        for &s in &REGS {
            xs.push(A::MovR(d, s));
            xs.extend([A::Neg(d, s), A::Negs(d, s), A::Cmp(d, s)]);
            for n in [0, 1, 63] {
                xs.extend([A::Lsl(d, s, n), A::Lsr(d, s, n), A::Asr(d, s, n)]);
            }
            for &m in &REGS {
                xs.extend([
                    A::And(d, s, m),
                    A::Eor(d, s, m),
                    A::Mul(d, s, m),
                    A::Smulh(d, s, m),
                    A::Umulh(d, s, m),
                    A::Sdiv(d, s, m),
                    A::Udiv(d, s, m),
                    A::Add(d, s, m),
                    A::Sub(d, s, m),
                    A::Adds(d, s, m),
                    A::Subs(d, s, m),
                    A::Orr(d, s, m),
                ]);
                xs.extend(REGS.iter().map(|&a| A::Msub(d, s, m, a)));
            }
        }
        for n in IMM12 {
            xs.extend([A::CmpI(d, n), A::AddsI(d, d, n), A::SubsI(d, d, n)]);
        }
        xs.extend(CCS.iter().map(|&c| A::Cset(d, c)));
        xs.push(A::Adrp(d, Sym::Text(3)));
        xs.push(A::Adrp(d, Sym::Global(Global::OutBuf)));
        for &s in &REGS {
            xs.push(A::Sxtw(d, s));
        }
        for &b in &WITH_SP {
            xs.push(A::AddLo(d, b, Sym::Text(3)));
            xs.push(A::AddLo(d, b, Sym::Desc(1)));
            for n in IMM12 {
                xs.extend([A::AddI(d, b, n), A::SubI(d, b, n)]);
            }
            for o in OFFS {
                xs.extend([A::Ldr(d, b, o), A::Str(d, b, o)]);
            }
            for o in BYTE_OFFS {
                xs.extend([A::Ldrb(d, b, o), A::Strb(d, b, o)]);
            }
            // The last three offsets of each are refused (negative, unaligned, one unit past
            // the largest): the encoder, not objdump, decides, and the pinned counts see it.
            for o in [0, 4, 16380, -4, 2, 16384] {
                xs.extend([A::LdrW(d, b, o), A::StrW(d, b, o)]);
            }
            for o in [0, 2, 8190, -2, 1, 8192] {
                xs.push(A::Ldrh(d, b, o));
            }
            for o in [-256, -16, 0, 8, 255] {
                xs.extend([A::StrPre(d, b, o), A::LdrPost(d, b, o)]);
            }
            for o in [-512, -16, 0, 8, 504] {
                xs.extend([A::StpPre(d, R::X(1), b, o), A::LdpPost(d, R::Xzr, b, o)]);
            }
        }
    }
    for &d in &PLAIN {
        xs.push(A::LdrGot(d, Sym::Import("write")));
        xs.push(A::LdrGot(d, Sym::Import("__error")));
        for n in IMM12 {
            xs.extend([
                A::AddI(R::Sp, d, n),
                A::AddI(d, d, n),
                A::SubI(R::Sp, R::Sp, n),
            ]);
        }
    }
    for &d in &WITH_SP {
        xs.extend(WITH_SP.iter().map(|&s| A::MovSp(d, s)));
    }
    xs.extend(required());
    xs.extend([A::Blr(R::X(8)), A::Blr(R::X(30)), A::Ret, A::Svc]);
    xs.push(A::Label("back".into()));
    xs.push(A::Ret);
    xs.extend([
        A::B("back".into()),
        A::Bl("back".into()),
        A::B("start".into()),
    ]);
    xs.extend(CCS.iter().map(|&c| A::Bcc(c, "back".into())));
    xs.extend(CCS.iter().map(|&c| A::Bcc(c, "fwd".into())));
    for &r in &REGS {
        xs.extend([A::Cbz(r, "back".into()), A::Cbnz(r, "fwd".into())]);
    }
    xs.extend([A::B("fwd".into()), A::Bl("fwd".into())]);
    xs.push(A::Label("fwd".into()));
    xs.push(A::Ret);
    xs
}
