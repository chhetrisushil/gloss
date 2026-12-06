//! A Rust model of the arm64 number helpers (test-only). Each function follows the arm64 code
//! step by step, with the same registers' values and the same 64-bit wrapping operations, and
//! returns `(result, status)`: status 0 ok, 1 out of range, 2 divide by zero (the result is
//! meaningless unless the status is 0). The comments on `helpers()` name the line they mirror.

const SCALE: u64 = 10_000;

pub const OK: u64 = 0;
pub const RANGE: u64 = 1;
pub const ZERO: u64 = 2;

/// `smulh`: the high 64 bits of the signed 128-bit product.
fn smulh(a: i64, b: i64) -> u64 {
    ((i128::from(a) * i128::from(b)) >> 64) as u64
}

/// `umulh`: the high 64 bits of the unsigned 128-bit product.
fn umulh(a: u64, b: u64) -> u64 {
    ((u128::from(a) * u128::from(b)) >> 64) as u64
}

/// Range-checks the quotient `hi:lo` and applies `sign` (0 or 1): the magnitude may reach
/// `i64::MAX`, or 2^63 when negative.
fn finish(hi: u64, lo: u64, sign: u64) -> (i64, u64) {
    if hi != 0 {
        return (0, RANGE);
    }
    let limit = (i64::MAX as u64).wrapping_add(sign);
    if limit < lo {
        return (0, RANGE);
    }
    let value = if sign == 0 { lo } else { 0u64.wrapping_sub(lo) };
    (value as i64, OK)
}

/// `arm64.multiply_number`.
pub fn multiply(a: i64, b: i64) -> (i64, u64) {
    let mut lo = a.wrapping_mul(b) as u64;
    let mut hi = smulh(a, b);
    let sign = hi >> 63;
    if sign != 0 {
        // Negate the 128-bit product: -hi, less one more unless the low half is 0.
        hi = 0u64.wrapping_sub(hi);
        if lo != 0 {
            hi = hi.wrapping_sub(1);
        }
        lo = 0u64.wrapping_sub(lo);
    }
    // Add half the scale across the pair, so the floor of the quotient rounds.
    let (sum, carry) = lo.overflowing_add(SCALE / 2);
    lo = sum;
    if carry {
        hi += 1;
    }
    // Divide hi:lo by the scale: the high half, then lo in two 32-bit chunks (the remainder
    // is below the scale, so each partial dividend fits 64 bits).
    let q_hi = hi / SCALE;
    let r = hi - q_hi * SCALE;
    let part = (r << 32) | (lo >> 32);
    let q1 = part / SCALE;
    let r1 = part - q1 * SCALE;
    let part = (r1 << 32) | (lo & 0xffff_ffff);
    let q0 = part / SCALE;
    finish(q_hi, (q1 << 32) | q0, sign)
}

/// `arm64.divide_number`.
pub fn divide(a: i64, b: i64) -> (i64, u64) {
    if b == 0 {
        return (0, ZERO);
    }
    let (sa, sb) = (((a >> 63) as u64), ((b >> 63) as u64));
    let magnitude_a = (a as u64 ^ sa).wrapping_sub(sa);
    let d = (b as u64 ^ sb).wrapping_sub(sb);
    let sign = (sa ^ sb) >> 63;
    // hi:lo = |a| * 10000, then the restoring divide by |b|, one bit per step: the dividend's
    // top bit enters the remainder, and the quotient bit enters the dividend's low end.
    let mut lo = magnitude_a.wrapping_mul(SCALE);
    let mut hi = umulh(magnitude_a, SCALE);
    let mut rem = 0u64;
    for _ in 0..128 {
        let top = hi >> 63;
        let carry = lo >> 63;
        hi = (hi << 1) | carry;
        lo <<= 1;
        rem = (rem << 1) | top;
        if rem >= d {
            rem -= d;
            lo += 1;
        }
    }
    // Round up when the remainder is at least half the divisor: r >= |b| - r.
    if rem >= d - rem {
        let (sum, carry) = lo.overflowing_add(1);
        lo = sum;
        if carry {
            hi += 1;
        }
    }
    finish(hi, lo, sign)
}

/// `arm64.remainder_number`: the remainder keeps the dividend's sign. `sdiv` does not trap on
/// `i64::MIN / -1` (it gives `i64::MIN`) and `msub` then gives 0, so -1 needs no case.
pub fn remainder(a: i64, b: i64) -> (i64, u64) {
    if b == 0 {
        return (0, ZERO);
    }
    let q = if a == i64::MIN && b == -1 {
        i64::MIN
    } else {
        a / b
    };
    (a.wrapping_sub(q.wrapping_mul(b)), OK)
}
