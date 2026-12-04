//! The text-art flowchart (D83): the layout's pixel coordinates mapped to terminal cells (P16).

// Removed in task 15, when TextChart is public.
#![allow(dead_code)]

use std::collections::BTreeMap;

/// Pixels a terminal column stands for.
pub(super) const COL_PX: i32 = 9;
/// Pixels a terminal row stands for.
pub(super) const ROW_PX: i32 = 20;

/// `cell(to) >= cell(from) + cells`, both in pixel coordinates of the same axis.
#[derive(Clone, Copy)]
pub(super) struct Need {
    pub from: i32,
    pub to: i32,
    pub cells: i32,
}

/// Rank compression with minimum spans (P16): the first value is cell 0, each next distinct value
/// is `max(1, round(delta / unit))` cells after the previous one (halves round up), and a cell is
/// raised to meet every `Need` ending at it, in one pass in sorted order, so later cells move too.
pub(super) fn axis(values: &[i32], unit: i32, needs: &[Need]) -> BTreeMap<i32, i32> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut cells: BTreeMap<i32, i32> = BTreeMap::new();
    let mut prev: Option<(i32, i32)> = None;
    for &v in &sorted {
        let mut cell = match prev {
            None => 0,
            Some((pv, pc)) => pc + ((v - pv + unit / 2) / unit).max(1),
        };
        for n in needs.iter().filter(|n| n.to == v) {
            let from = cells.get(&n.from);
            debug_assert!(
                from.is_some(),
                "a need starts at a coordinate not yet mapped"
            );
            cell = cell.max(from.copied().unwrap_or(0) + n.cells);
        }
        cells.insert(v, cell);
        prev = Some((v, cell));
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::super::layout::layout;
    use super::super::test_support::graph_of;
    use super::*;

    fn pairs(m: &BTreeMap<i32, i32>) -> Vec<(i32, i32)> {
        m.iter().map(|(a, b)| (*a, *b)).collect()
    }

    #[test]
    fn distant_values_scale_by_the_unit() {
        let m = axis(&[16, 106, 196], 9, &[]);
        assert_eq!(pairs(&m), [(16, 0), (106, 10), (196, 20)]);
    }

    #[test]
    fn close_values_never_share_a_cell() {
        assert_eq!(pairs(&axis(&[0, 4, 8], 9, &[])), [(0, 0), (4, 1), (8, 2)]);
        assert_eq!(pairs(&axis(&[0, 0, 9], 9, &[])), [(0, 0), (9, 1)]);
        assert_eq!(pairs(&axis(&[9, 0, 9, 0], 9, &[])), [(0, 0), (9, 1)]);
    }

    #[test]
    fn halves_round_up() {
        let at = |d| axis(&[0, d], 9, &[])[&d];
        assert_eq!((at(9), at(13), at(14), at(18), at(27)), (1, 1, 2, 2, 3));
        // 13.5 px is the half: 27 px on a 18 px unit (13.5 columns of 2) rounds up.
        assert_eq!(axis(&[0, 27], 18, &[])[&27], 2);
        assert_eq!(axis(&[0, 9], 18, &[])[&9], 1);
    }

    #[test]
    fn a_need_raises_a_cell_and_what_follows_moves_with_it() {
        let m = axis(
            &[0, 13, 26, 100],
            9,
            &[Need {
                from: 0,
                to: 26,
                cells: 5,
            }],
        );
        assert_eq!((m[&0], m[&13], m[&26], m[&100]), (0, 1, 5, 5 + 8));
    }

    #[test]
    fn needs_chain_in_one_pass() {
        let needs = [
            Need {
                from: 0,
                to: 5,
                cells: 3,
            },
            Need {
                from: 5,
                to: 10,
                cells: 3,
            },
        ];
        let m = axis(&[0, 5, 10], 9, &needs);
        assert_eq!((m[&0], m[&5], m[&10]), (0, 3, 6));
        // Listed in the other order, the result is the same: the pass is in sorted order.
        let m = axis(&[10, 0, 5], 9, &[needs[1], needs[0]]);
        assert_eq!((m[&0], m[&5], m[&10]), (0, 3, 6));
    }

    #[test]
    fn a_need_that_is_already_met_changes_nothing() {
        let m = axis(
            &[0, 90],
            9,
            &[Need {
                from: 0,
                to: 90,
                cells: 2,
            }],
        );
        assert_eq!(m[&90], 10);
    }

    #[test]
    fn the_mapping_preserves_order_and_equality() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move |m: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % m
        };
        for _ in 0..200 {
            let values: Vec<i32> = (0..1 + next(30)).map(|_| next(300) as i32).collect();
            let unit = [COL_PX, ROW_PX][next(2) as usize];
            let needs: Vec<Need> = (0..next(5))
                .map(|_| {
                    let (a, b) = (
                        values[next(values.len() as u64) as usize],
                        values[next(values.len() as u64) as usize],
                    );
                    Need {
                        from: a.min(b),
                        to: a.max(b),
                        cells: next(6) as i32,
                    }
                })
                .filter(|n| n.from < n.to)
                .collect();
            let m = axis(&values, unit, &needs);
            for &a in &values {
                for &b in &values {
                    assert_eq!(a.cmp(&b), m[&a].cmp(&m[&b]), "{values:?} {a} {b}");
                }
            }
            for n in &needs {
                assert!(m[&n.to] >= m[&n.from] + n.cells, "{values:?}");
            }
        }
    }

    #[test]
    fn real_rows_get_room_for_an_arrow() {
        let g = graph_of("feature start\n  show 1\n  show 2\n");
        let l = layout(&g);
        let mut boxes: Vec<_> = l.boxes.iter().collect();
        boxes.sort_by_key(|r| r.y);
        let mut ys = Vec::new();
        let mut needs = Vec::new();
        for w in boxes.windows(2) {
            let (bottom, top) = (w[0].y + w[0].h, w[1].y);
            assert_eq!(top - bottom, 24, "the gap between rows");
            ys.extend([bottom, top]);
            needs.push(Need {
                from: bottom,
                to: top,
                cells: 2,
            });
        }
        assert_eq!(
            axis(&ys, ROW_PX, &[])[&ys[1]] - axis(&ys, ROW_PX, &[])[&ys[0]],
            1
        );
        let m = axis(&ys, ROW_PX, &needs);
        for n in &needs {
            assert_eq!(m[&n.to] - m[&n.from], 2);
        }
    }
}
