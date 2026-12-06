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

/// The sweep, and how many candidate forms the encoder refuses (they are left out, and the
/// encoder's unit tests pin each refusal).
pub fn sweep() -> (Vec<A>, usize) {
    let all = candidates();
    let total = all.len();
    let keep: Vec<A> = all
        .into_iter()
        .filter(|a| match a {
            A::Label(_)
            | A::Comment(_)
            | A::B(_)
            | A::Bl(_)
            | A::Bcc(..)
            | A::Cbz(..)
            | A::Cbnz(..) => true,
            _ => encode(std::slice::from_ref(a)).is_ok(),
        })
        .collect();
    let rejected = total - keep.len();
    (keep, rejected)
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
            for o in [-256, -16, 0, 8, 255] {
                xs.extend([A::StrPre(d, b, o), A::LdrPost(d, b, o)]);
            }
            for o in [-512, -16, 0, 8, 504] {
                xs.extend([A::StpPre(d, R::X(1), b, o), A::LdpPost(d, R::Xzr, b, o)]);
            }
        }
    }
    for &d in &PLAIN {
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
