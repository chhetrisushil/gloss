//! The model against `Number`: an edge set (range ends, halves, negatives, a zero divisor)
//! and 20 000 values from a fixed-seed generator.

use super::arith_model::{OK, RANGE, ZERO, divide, multiply, remainder};
use crate::number::{NumFail, Number};

fn expected(r: Result<Number, NumFail>) -> (i64, u64) {
    match r {
        Ok(n) => (n.0, OK),
        Err(NumFail::OutOfRange) => (0, RANGE),
        Err(NumFail::DivideByZero) => (0, ZERO),
    }
}

/// Compares the model with `Number` for one pair; a result counts only when the status is 0.
fn check(a: i64, b: i64) {
    let (x, y) = (Number(a), Number(b));
    let cases = [
        ("*", multiply(a, b), expected(x.mul_round(y))),
        ("/", divide(a, b), expected(x.div_round(y))),
        ("%", remainder(a, b), expected(x.rem(y))),
    ];
    for (op, got, want) in cases {
        let same = got.1 == want.1 && (got.1 != OK || got.0 == want.0);
        assert!(same, "{a} {op} {b}: model {got:?}, Number {want:?}");
    }
}

#[rustfmt::skip]
fn edges() -> Vec<i64> {
    let (min, max) = (i64::MIN, i64::MAX);
    vec![
        0, 1, -1, 2, -2, 3, -3, 4999, 5000, 5001, -4999, -5000, -5001, 9999, 10_000, 10_001,
        -10_000, 20_000, 123_456, 789_012, -123_456, 1 << 32, (1 << 32) - 1, -(1 << 32), 1 << 62,
        max, max - 1, max - 5000, min, min + 1, min + 5000, 3_037_000_500,
    ]
}

#[test]
fn the_model_matches_number_on_the_edge_set() {
    let values = edges();
    for &a in &values {
        for &b in &values {
            check(a, b);
        }
    }
}

#[test]
fn the_model_matches_number_on_fixed_seed_values() {
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as i64
    };
    for i in 0..20_000 {
        let (a, b) = match i % 3 {
            0 => (next(), next()),
            1 => (
                next().rem_euclid(200_000_001) - 100_000_000,
                next().rem_euclid(200_000_001) - 100_000_000,
            ),
            // Near the 64-bit range, so products and quotients fall on both sides of it.
            _ => (next() >> (next() & 31), next() >> (next() & 31)),
        };
        check(a, b);
    }
}
