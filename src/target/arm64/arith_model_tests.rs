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

/// The 61 edge values of the x86-64 number-machine test (`tests/number_machine.rs`,
/// `edge_values`), copied in the same order: the ends of the range, the scale and its halves,
/// and the products and quotients that land on the ends after rounding.
#[rustfmt::skip]
fn edges() -> Vec<i64> {
    let (min, max) = (i64::MIN, i64::MAX);
    let mut edge = vec![min, min + 1, min + 2, max, max - 1, max - 2, 0];
    let ns = [
        1, 2, 3, 4999, 5000, 5001, 9999, 10000, 10001, 19999, 20000, 15000, 25000,
        max / 10000, max / 10000 + 1, max / 10000 - 1, 1 << 31, 1 << 32, 1 << 62, (1 << 62) + 1,
        3_037_000_499, 3_037_000_500, 303_700_049_997, 303_700_049_998, 303_700_050_000,
        min / -10000, max / 10000 * 10000,
    ];
    edge.extend(ns.iter().flat_map(|&n: &i64| [n, -n]));
    edge
}

#[test]
fn the_model_matches_number_on_the_edge_set() {
    let values = edges();
    assert_eq!(values.len(), 61);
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
