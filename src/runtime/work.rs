//! The work list: an ordinary list block (`list_new`, `list_push`) used as a stack of words, so
//! a copy of any depth keeps its pending work on the heap and no routine calls itself (D70).

use super::asm::Asm;
use crate::ir::Inst::*;
use crate::ir::Reg::{A, B};
use crate::ir::{Function, Shift};

/// `work_pop(list)`: lowers the count by one and gives the last word. The caller checks that the
/// count is not 0 first.
fn work_pop() -> Function {
    let mut s = Asm::default();
    s.i(LoadArg(A, 1));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(AddImm(A, -1));
    s.i(LoadArg(B, 1));
    s.i(Store {
        base: B,
        offset: 0,
        from: A,
    });
    s.i(Shift(Shift::Left, 3));
    s.i(Load {
        to: B,
        base: B,
        offset: 16,
    });
    s.i(Int(crate::ir::IntOp::Add));
    s.i(Load {
        to: A,
        base: A,
        offset: 0,
    });
    s.i(Return);
    s.finish("work_pop", 1, 0)
}

pub(super) fn routines() -> Vec<Function> {
    vec![work_pop()]
}

#[cfg(test)]
mod tests {
    use super::super::heap_tests::{Heap, W};
    use super::super::{Backend, routines_for};
    use crate::ir::{Inst, Module};
    use std::collections::{BTreeSet, HashMap};

    type Graph = HashMap<String, Vec<String>>;

    /// The Test backend's cycle: `flush`, `write_all(1)`, `shown_add`, `grow_text` or
    /// `shown_init`, `alloc`, `fail_memory`, `fail_begin`, then `flush`, `err_text` or `err_int`
    /// and `write_all` again. It is bounded, whatever the data: `fail_begin` sets `FAILING`
    /// before its `flush`, and a failing `shown_add` never allocates, so the cycle runs at most
    /// twice (`test_fail` flushes before it sets `FAILING`, one more level).
    const TEST_CYCLE: &str = "alloc err_int err_text fail_begin fail_end fail_memory flush \
        grow_text shown_add shown_init test_fail write_all";

    /// The Trace backend's cycle: `write_all`, `fail_piece`, `out_bytes` or `carry_emit`,
    /// `buf_bytes` or `json_bytes`, `flush`, `write_all`. It is bounded by the file descriptor:
    /// `flush` and `buf_bytes` call `write_all` with fd 1, and the trace `write_all` reaches
    /// `fail_piece` only for fd 2 while failing, so it re-enters at most once.
    const TRACE_CYCLE: &str =
        "buf_bytes carry_emit fail_piece flush json_bytes out_bytes write_all";

    /// The routines allowed on a call cycle in `backend`: exactly those the graph has.
    fn allowed(backend: Backend) -> BTreeSet<String> {
        let more = match backend {
            Backend::Real => "",
            Backend::Test => TEST_CYCLE,
            Backend::Trace => TRACE_CYCLE,
        };
        more.split_whitespace().map(String::from).collect()
    }

    /// Every routine that can reach itself through calls, without recursion.
    fn on_a_cycle(graph: &Graph) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        for start in graph.keys() {
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            let mut pending: Vec<&str> = graph[start].iter().map(String::as_str).collect();
            while let Some(name) = pending.pop() {
                if name == start {
                    found.insert(start.clone());
                    break;
                }
                if seen.insert(name) {
                    pending.extend(graph.get(name).into_iter().flatten().map(String::as_str));
                }
            }
        }
        found
    }

    fn graph(backend: Backend) -> Graph {
        routines_for(backend)
            .into_iter()
            .map(|f| {
                let callees = f
                    .body
                    .iter()
                    .filter_map(|i| match i {
                        Inst::Call(name) => Some(name.clone()),
                        _ => None,
                    })
                    .collect();
                (f.name, callees)
            })
            .collect()
    }

    fn calls(pairs: &[(&str, &[&str])]) -> Graph {
        let owned = |b: &[&str]| b.iter().map(|s| s.to_string()).collect();
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), owned(b)))
            .collect()
    }

    #[test]
    fn work_pop_gives_the_last_word_and_lowers_the_count() {
        let mut h = Heap::default();
        let list = h.list(&[W::N(40_000), W::N(50_000), W::N(60_000)]);
        h.print_call("work_pop", list);
        h.print_call("work_pop", list);
        h.print_call("work_pop", list);
        // Each pop gives the last word left: the count went down.
        assert_eq!(h.finish(Module::default()), b"654");
    }

    #[test]
    fn the_cycle_finder_sees_every_cycle() {
        let own = calls(&[("a", &["a"]), ("b", &[])]);
        assert_eq!(on_a_cycle(&own), BTreeSet::from(["a".to_string()]));
        let through = calls(&[("a", &["b"]), ("b", &["c"]), ("c", &["a", "d"]), ("d", &[])]);
        let names: Vec<&str> = ["a", "b", "c"].into();
        assert_eq!(
            on_a_cycle(&through)
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            names
        );
        let diamond = calls(&[("a", &["b", "c"]), ("b", &["d"]), ("c", &["d"]), ("d", &[])]);
        assert!(on_a_cycle(&diamond).is_empty());
    }

    #[test]
    fn free_and_retain_never_call_anything() {
        // Both are leaves in every build: they can never join a call cycle, whatever calls them.
        for backend in [Backend::Real, Backend::Test, Backend::Trace] {
            let g = graph(backend);
            for leaf in ["free", "retain"] {
                assert_eq!(g.get(leaf), Some(&Vec::new()), "{backend:?} {leaf}");
            }
        }
    }

    #[test]
    fn no_runtime_routine_recurses() {
        for backend in [Backend::Real, Backend::Test, Backend::Trace] {
            let g = graph(backend);
            for routine in ["copy_value", "equal_values", "show_value", "json_value"] {
                assert!(g.contains_key(routine), "{backend:?} has no {routine}");
            }
            for routine in ["retain", "release", "unique", "unique_block"] {
                assert!(g.contains_key(routine), "{backend:?} has no {routine}");
            }
            assert_eq!(
                on_a_cycle(&g),
                allowed(backend),
                "{backend:?}: the routines on a call cycle are not the ones allowed"
            );
        }
    }
}
