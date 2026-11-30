//! Copy-on-change in lowered programs (P10, P11): a store shares, a change copies what it
//! touches, and no program can tell. Every run is leak-checked, so a program that frees a block
//! still held, or leaks one, fails here too.

use crate::ir::{Inst, Module};
use crate::irsim::{Faults, Files, Outcome, run_with};

/// Runs `text` (a real build) with the files `csv` (name, bytes) and the leak check; the status
/// is 0 and the check clean.
fn run(text: &str, csv: &[(&str, &[u8])]) -> (Module, Outcome) {
    let src = crate::source::Source::new(text);
    let program = crate::parse_source(&src).expect("parses");
    let checked = crate::check::check(&program, &src);
    let types = checked
        .types
        .unwrap_or_else(|| panic!("{:?}", checked.diagnostics));
    let m = crate::lower::lower(&program, &types, &src).expect("lowers");
    let files = &mut Files::default();
    for (name, bytes) in csv {
        files.files.insert(name.to_string(), bytes.to_vec());
    }
    let o = run_with(&m, "_start", b"", &[], Faults::default(), files);
    assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(o.heap, None, "{text}");
    (m, o)
}

/// What `text` shows, and how many blocks it allocated.
fn shown(text: &str) -> (String, usize) {
    let (_, o) = run(text, &[]);
    (String::from_utf8(o.stdout).unwrap(), o.allocs)
}

/// How many times `f_start` calls `routine`.
fn calls(m: &Module, routine: &str) -> usize {
    let f = m.functions.iter().find(|f| f.name == "f_start").unwrap();
    f.body
        .iter()
        .filter(|i| matches!(i, Inst::Call(c) if c == routine))
        .count()
}

const ORDER: &str = "record Line\n  qty as number\n\nrecord Order\n  lines as list of Line\n\n";

#[test]
fn a_change_calls_unique_on_each_block_it_goes_through_and_a_read_never_does() {
    // `o` (a frame slot), `lines of o` and `item 1 of lines of o` are gone through; the
    // number set is not a block, and the old record is not made unique either.
    let start = "feature start\n  set o to Order with lines (list of (Line with qty 1))\n";
    let deep = "  set qty of item 1 of lines of o to 5\n";
    let (m, _) = run(&format!("{ORDER}{start}{deep}"), &[]);
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (1, 2));
    let (m, _) = run(
        &format!("{ORDER}{start}  show qty of item 1 of lines of o\n"),
        &[],
    );
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (0, 0));
    let item = "feature start\n  set xs to list of 1, 2\n  set item 1 of xs to 0\n";
    let (m, _) = run(item, &[]);
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (1, 0));
}

#[test]
fn append_calls_unique_on_its_list_whatever_names_it() {
    let var = "feature start\n  set xs to list of 1\n  append 2 to xs\n";
    assert_eq!(calls(&run(var, &[]).0, "unique_block"), 1);
    let row = "feature start\n  set g to list of (list of 1)\n  append 2 to item 1 of g\n";
    assert_eq!(calls(&run(row, &[]).0, "unique"), 1);
    let looped =
        "feature start\n  set g to list of (list of 1)\n  for each row in g\n    append 2 to row\n";
    assert_eq!(calls(&run(looped, &[]).0, "unique"), 1);
    let table = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                 feature start\n  append (Row with n 1) to rows\n";
    assert_eq!(calls(&run(table, &[]).0, "unique"), 1);
}

#[test]
fn a_change_to_an_unshared_value_copies_nothing() {
    let build =
        format!("{ORDER}feature start\n  set o to Order with lines (list of (Line with qty 1))\n");
    let changed = format!(
        "{build}  set qty of item 1 of lines of o to 5\n  add 1 to qty of item 1 of lines of o\n  \
         append (Line with qty 9) to lines of o\n  show o\n"
    );
    let (base, changed) = (shown(&format!("{build}  show o\n")), shown(&changed));
    assert_eq!(
        changed.0,
        "Order with lines (list of (Line with qty 6), (Line with qty 9))\n"
    );
    // The appended record is the only new block.
    assert_eq!(changed.1, base.1 + 1);
}

#[test]
fn a_change_through_the_loop_variable_makes_its_path_unique_and_a_read_does_not() {
    let rows = "record Line\n  qty as number\n\nrecord Order\n  lines as list of Line\n\n";
    let head =
        format!("{rows}feature start\n  set o to Order with lines (list of (Line with qty 1))\n");
    let counts = |body: &str| {
        let (m, _) = run(&format!("{head}{body}"), &[]);
        (calls(&m, "unique_block"), calls(&m, "unique"))
    };
    // Reading only: nothing is made unique.
    assert_eq!(
        counts("  for each l in lines of o\n    show qty of l\n"),
        (0, 0)
    );
    // A change through the loop variable: `o` and `lines of o` where `l` is derived, and the
    // item when `l` is gone through.
    assert_eq!(
        counts("  for each l in lines of o\n    add 1 to qty of l\n"),
        (1, 2)
    );
    // The change may be in a nested block.
    let nested = "  for each l in lines of o\n    if qty of l is 1\n      set qty of l to 2\n";
    assert_eq!(counts(nested), (1, 2));
    // A plain variable is replaced, not changed in place.
    let total = "  set n to 0\n  for each l in lines of o\n    add 1 to n\n";
    assert_eq!(counts(total), (0, 0));
    // A table is walked in place too.
    let table = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                 feature start\n  for each r in rows\n    add 1 to n of r\n";
    let (m, _) = run(table, &[("rows.csv", b"n\n1\n")]);
    assert_eq!((calls(&m, "unique_block"), calls(&m, "unique")), (0, 2));
}

#[test]
fn set_b_to_a_shares_until_a_change() {
    let text = "feature start\n  set a to list of 1, 2, 3\n  set b to a\n  \
                set item 1 of b to 0\n  show a\n  show b\n";
    let (m, o) = run(text, &[]);
    assert_eq!(o.stdout, b"list of 1, 2, 3\nlist of 0, 2, 3\n");
    assert_eq!(calls(&m, "list_new"), 1, "only the build of a makes a list");
    let base = "feature start\n  set a to list of 1, 2, 3\n  set b to a\n  show a\n  show b\n";
    // The change made one new header and one new items block.
    assert_eq!(o.allocs, shown(base).1 + 2);
}

#[test]
fn append_to_a_shared_list_copies_it_once() {
    let base = "feature start\n  set a to list of 1, 2\n  set b to a\n  show a\n  show b\n";
    let more = "feature start\n  set a to list of 1, 2\n  set b to a\n  append 3 to b\n  \
                append 4 to b\n  show a\n  show b\n";
    let (base, more) = (shown(base), shown(more));
    assert_eq!(more.0, "list of 1, 2\nlist of 1, 2, 3, 4\n");
    assert_eq!(more.1, base.1 + 2, "a header and an items block, once");
}

#[test]
fn a_change_through_a_table_row() {
    let text = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                feature start\n  load rows\n  set saved to rows\n  \
                add 5 to n of item 1 of rows\n  for each r in rows\n    add 1 to n of r\n  \
                show saved\n  show rows\n";
    let (_, o) = run(text, &[("rows.csv", b"n\n1\n2\n")]);
    let want = "list of (Row with n 1), (Row with n 2)\nlist of (Row with n 7), (Row with n 3)\n";
    assert_eq!(String::from_utf8(o.stdout).unwrap(), want);
}

#[test]
fn changing_items_of_a_shared_list_in_a_loop() {
    let text = format!(
        "{ORDER}feature start\n  set a to list of (Line with qty 1), (Line with qty 2)\n  \
         set b to a\n  for each r in b\n    add 1 to qty of r\n  show a\n  show b\n"
    );
    let want = "list of (Line with qty 1), (Line with qty 2)\n\
                list of (Line with qty 2), (Line with qty 3)\n";
    assert_eq!(shown(&text).0, want);
}

#[test]
fn a_row_changed_through_a_loop_variable_is_not_the_original() {
    let text = "feature start\n  set a to list of (list of 1), (list of 2)\n  set b to a\n  \
                for each row in b\n    append 0 to row\n  show a\n  show b\n";
    let want = "list of (list of 1), (list of 2)\nlist of (list of 1, 0), (list of 2, 0)\n";
    assert_eq!(shown(text).0, want);
}

#[test]
fn walking_a_shared_list_without_changing_it_copies_nothing() {
    let base =
        "feature start\n  set a to list of (list of 1), (list of 2)\n  set b to a\n  show b\n";
    let walk = "feature start\n  set a to list of (list of 1), (list of 2)\n  set b to a\n  \
                for each row in b\n    set r to row\n  show b\n";
    assert_eq!(shown(walk).1, shown(base).1);
}

#[test]
fn set_c_to_next_of_c_walks_without_copying() {
    // A chain of n cells is built and walked; each cell more is one more block, and the walk
    // itself allocates nothing.
    let chain = |n: i32| {
        let mut text = String::from(
            "record Cell\n  value as number\n  next as Cell or nothing\n\nfeature start\n  \
             set head to nothing as Cell\n",
        );
        for i in 0..n {
            text += &format!("  set head to Cell with value {i}, next head\n");
        }
        text += "  set c to head\n  repeat while c is not nothing\n    show value of c\n    \
                 set c to next of c\n";
        shown(&text)
    };
    let (one, four) = (chain(1), chain(4));
    assert_eq!(four.0, "3\n2\n1\n0\n");
    assert_eq!(four.1, one.1 + 3);
}

const WIPE_HEAD: &str = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                         feature wipe\n  clear rows\n  append (Row with n 7) to rows\n  give 1\n\n";
const WIPE: &str = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n\
                    feature wipe\n  clear rows\n  append (Row with n 7) to rows\n  give 1\n\n\
                    feature start\n  clear rows\n  append (Row with n 1) to rows\n";

#[test]
fn an_index_that_replaces_the_table_is_worked_out_before_the_path_is_followed() {
    // M8a followed the old list (a leaked block then) and wrote into it, so `rows` kept 7. The
    // path is now followed after its index, so item 1 is the new list's, and nothing freed is read.
    let write = format!("{WIPE}  set n of item (wipe) of rows to 5\n  show rows\n");
    let (_, o) = run(&write, &[]);
    assert_eq!(o.stdout, b"list of (Row with n 5)\n");
    let read = format!("{WIPE}  show n of item (wipe) of rows\n  show rows\n");
    let (_, o) = run(&read, &[]);
    assert_eq!(o.stdout, b"7\nlist of (Row with n 7)\n");
}

#[test]
fn a_change_through_a_shared_three_deep_record_copies_the_three_on_its_path() {
    let types = "record Leaf\n  n as number\n\nrecord Mid\n  left as Leaf\n  right as Leaf\n\n\
                 record Top\n  mid as Mid\n  other as Leaf\n\n";
    let build = "feature start\n  set a to Top with mid (Mid with left (Leaf with n 1), right (Leaf with n 2)), other (Leaf with n 3)\n  set b to a\n";
    let shows = "  show a\n  show b\n";
    let (base, changed) = (
        shown(&format!("{types}{build}{shows}")),
        shown(&format!(
            "{types}{build}  set n of left of mid of b to 9\n{shows}"
        )),
    );
    assert_eq!(
        changed.0.lines().next(),
        base.0.lines().next(),
        "a is unchanged"
    );
    assert_ne!(changed.0, base.0);
    // Top, Mid and the left Leaf: not `right` or `other`, which stay the same blocks as a's
    // (the runtime test checks addresses and counts).
    assert_eq!(changed.1, base.1 + 3);
}

/// How many hidden-slot stores `f_start` makes.
fn stores(m: &Module) -> usize {
    let f = m.functions.iter().find(|f| f.name == "f_start").unwrap();
    f.body
        .iter()
        .filter(|i| matches!(i, Inst::StoreSlot(..)))
        .count()
}

#[test]
fn only_an_index_that_can_run_code_is_spilled_into_a_hidden_slot() {
    // R31: a plain position is read in place, so it spends no slot; one with a call is worked
    // out first, into a slot, and costs exactly that store.
    let head = "feature one\n  give 1\n\nfeature start\n  set xs to list of 5\n  set i to 1\n";
    let store = |position: &str| {
        let text = format!("{head}  show item {position} of xs\n");
        let (m, o) = run(&text, &[]);
        assert_eq!(o.stdout, b"5\n");
        stores(&m)
    };
    let (literal, name, call, name_call) =
        (store("1"), store("i"), store("one"), store("(one * i)"));
    assert_eq!(literal, name);
    assert_eq!(call, literal + 1);
    assert_eq!(name_call, literal + 1);
    // A path of two positions: the call is first, so the plain one after it is read in place.
    let two = |inner: &str, outer: &str| {
        let text = format!(
            "{head}  set g to list of (list of 7)\n  show item {outer} of item {inner} of g\n"
        );
        let (m, o) = run(&text, &[]);
        assert_eq!(o.stdout, b"7\n");
        stores(&m)
    };
    assert_eq!(two("one", "i"), two("i", "i") + 1);
    assert_eq!(two("i", "one"), two("i", "i") + 2);
}

#[test]
fn an_argument_borrowed_from_a_table_outlives_a_call_that_replaces_the_table() {
    // `h` reads its input while `wipe` clears the table the input came from. The input is its
    // first row, as it was when `h` was called, and no freed block is read (R30).
    let text = format!(
        "{WIPE_HEAD}feature h\n  needs xs as list of Row\n  show n of item (wipe) of xs\n\n\
         feature start\n  clear rows\n  append (Row with n 1) to rows\n  run h with rows\n  \
         show rows\n"
    );
    let (_, o) = run(&text, &[]);
    assert_eq!(o.stdout, b"1\nlist of (Row with n 7)\n");
    // An item of the table is borrowed from it too. (A loop variable that walks the table is
    // too, but the checker now refuses a callee that clears the table inside that walk.)
    let item = text.replace("run h with rows", "run g with item 1 of rows");
    let g = "feature g\n  needs row as Row\n  show n of row\n  show n of (item (wipe) of rows)\n\n";
    let (_, o) = run(
        &item.replace("feature start", &format!("{g}feature start")),
        &[],
    );
    assert_eq!(o.stdout, b"1\n7\nlist of (Row with n 7)\n");
}

#[test]
fn nested_walks_change_through_both_loop_variables_and_share_nothing() {
    // The two boxes share one block, and so do their lines; each change copies its own path.
    let text = format!(
        "{ORDER}record Box\n  tag as number\n  lines as list of Line\n\n\
         feature start\n  set bx to Box with tag 0, lines (list of (Line with qty 1), (Line with qty 2))\n  \
         set boxes to list of bx, bx\n  set saved to boxes\n  for each b in boxes\n    \
         add 1 to tag of b\n    for each l in lines of b\n      add 10 to qty of l\n  \
         show saved\n  show boxes\n  show bx\n"
    );
    let old = "Box with tag 0, lines (list of (Line with qty 1), (Line with qty 2))";
    let new = "Box with tag 1, lines (list of (Line with qty 11), (Line with qty 12))";
    let want = format!("list of ({old}), ({old})\nlist of ({new}), ({new})\n{old}\n");
    assert_eq!(shown(&text).0, want);
}

/// A feature that gives its input back, so its result shares the caller's block.
const SAME: &str = "feature same\n  needs o as Order\n  give o\n\n";

#[test]
fn stop_and_give_inside_a_walk_over_a_call_result_free_it() {
    let start = "feature start\n  set o to Order with lines (list of (Line with qty 1), (Line with qty 2))\n";
    let stop =
        "  for each l in lines of (same with o)\n    add 1 to qty of l\n    stop\n  show o\n";
    let (out, _) = shown(&format!("{ORDER}{SAME}{start}{stop}"));
    assert_eq!(
        out,
        "Order with lines (list of (Line with qty 1), (Line with qty 2))\n"
    );
    let give = "feature first_qty\n  needs o as Order\n  for each l in lines of (same with o)\n    \
                add 1 to qty of l\n    give qty of l\n  give 0\n\n";
    let (out, _) = shown(&format!(
        "{ORDER}{SAME}{give}{start}  show (first_qty with o)\n  show o\n"
    ));
    assert_eq!(
        out,
        "2\nOrder with lines (list of (Line with qty 1), (Line with qty 2))\n"
    );
}

#[test]
fn walking_a_field_of_a_call_result_changes_a_copy_and_frees_it() {
    // `same with o` shares `o`'s block, so a change through `l` copies it first (no deep copy
    // of the list is made up front), leaves `o` alone, and frees the call result at the exit.
    let start = "feature start\n  set o to Order with lines (list of (Line with qty 1))\n";
    let walk = "  for each l in lines of (same with o)\n    add 1 to qty of l\n    show qty of l\n";
    let (out, allocs) = shown(&format!("{ORDER}{SAME}{start}{walk}  show o\n"));
    assert_eq!(out, "2\nOrder with lines (list of (Line with qty 1))\n");
    let read = "  for each l in lines of (same with o)\n    show qty of l\n";
    let base = shown(&format!("{ORDER}{SAME}{start}{read}  show o\n")).1;
    // The one change copied the order, the list's header and items, and the line.
    assert_eq!(allocs, base + 4);
}

const ROW: &str = "record Row\n  n as number\n\ntable rows of Row in \"rows.csv\"\n\n";
const ROWS: &[(&str, &[u8])] = &[("rows.csv", b"n\n1\n2\n")];

/// What `text` shows when the table `rows` holds 1 and 2.
fn shown_with_rows(text: &str) -> String {
    String::from_utf8(run(&format!("{ROW}{text}"), ROWS).1.stdout).unwrap()
}

#[test]
fn a_name_stored_in_the_body_keeps_its_values_while_the_loop_changes_the_walked_list() {
    // I1: the body stores the walked list (or a block above it), then changes through `r`.
    let r = "record R\n  n as number\n\n";
    let list = format!(
        "{r}feature start\n  set xs to list of (R with n 1), (R with n 2)\n  set y to xs\n  \
         for each r in xs\n    set y to xs\n    add 10 to n of r\n  show y\n  show xs\n"
    );
    let want = "list of (R with n 11), (R with n 2)\nlist of (R with n 11), (R with n 12)\n";
    assert_eq!(shown(&list).0, want);
    let order = format!(
        "{ORDER}feature start\n  set o to Order with lines (list of (Line with qty 1))\n  \
         set keep to o\n  for each l in lines of o\n    set keep to o\n    add 1 to qty of l\n  \
         show keep\n  show o\n"
    );
    let want = "Order with lines (list of (Line with qty 1))\n\
                Order with lines (list of (Line with qty 2))\n";
    assert_eq!(shown(&order).0, want);
    let table = "feature start\n  load rows\n  set saved to rows\n  for each r in rows\n    \
                 set saved to rows\n    add 5 to n of r\n  show saved\n  show rows\n";
    let want = "list of (Row with n 6), (Row with n 2)\nlist of (Row with n 6), (Row with n 7)\n";
    assert_eq!(shown_with_rows(table), want);
}

#[test]
fn a_call_that_changes_the_walked_table_is_seen_whether_or_not_it_was_shared() {
    // I2: the walk sees the table as it is now, so a callee's change to row 2 shows on turn 2.
    let bump = "feature bump\n  add 10 to n of item 2 of rows\n\n";
    let walk = "  for each r in rows\n    show n of r\n    run bump\n";
    let alone = format!("{bump}feature start\n  load rows\n{walk}  show rows\n");
    let want = "1\n12\nlist of (Row with n 1), (Row with n 22)\n";
    assert_eq!(shown_with_rows(&alone), want);
    let shared =
        format!("{bump}feature start\n  load rows\n  set saved to rows\n{walk}  show saved\n");
    let want = "1\n12\nlist of (Row with n 1), (Row with n 2)\n";
    assert_eq!(shown_with_rows(&shared), want);
}

#[test]
fn sharing_inside_the_loop_then_changing_by_another_route_and_through_the_loop_variable() {
    // R27: `y` takes the list, then another route changes it, then `r` changes an item. Each
    // change copies what it touches, so `y` keeps the values it was given.
    let r = "record R\n  n as number\n\n";
    let text = format!(
        "{r}feature start\n  set xs to list of (R with n 1), (R with n 2)\n  \
         set y to xs\n  for each r in xs\n    set y to xs\n    add 100 to n of item 1 of xs\n    \
         add 10 to n of r\n  show y\n  show xs\n"
    );
    let want = "list of (R with n 111), (R with n 2)\nlist of (R with n 211), (R with n 12)\n";
    assert_eq!(shown(&text).0, want);
}

/// A feature whose call in a body makes a hidden temp, and one that gives its input back.
const TWICE: &str = "feature twice\n  needs x as number\n  give x * 2\n\n";

#[test]
fn nested_walks_with_calls_in_the_body_keep_their_own_slots() {
    // I2: each statement's hidden temps are freed at its end, but never the slots of the walks
    // around it (the walked call results, their positions, the loop variables' routes).
    let helpers = "feature grid\n  needs n as number\n  give list of (list of n, n + 1), (list of n + 2, n + 3)\n\n\
                   feature same_row\n  needs r as list of number\n  give r\n\n\
                   feature tag\n  needs x as number\n  give x as text\n\n";
    let text = format!(
        "{TWICE}{helpers}feature start\n  set total to 0\n  for each row in (grid with 1)\n    \
         for each x in (same_row with row)\n      add (twice with x) to total\n      \
         show (tag with x)\n      show total\n    show total\n"
    );
    assert_eq!(shown(&text).0, "1\n2\n2\n6\n6\n3\n12\n4\n20\n20\n");
}

#[test]
fn a_set_with_a_call_in_the_body_of_a_walk_keeps_the_walk_intact() {
    // The loop variable `r` and the index `(twice with 1)` each need a slot, over a table.
    let bump = "feature bump\n  needs x as number\n  give x + 100\n\n";
    let walk =
        "  for each r in rows\n    set n of r to bump with n of r\n    show n of r\n  show rows\n";
    let want = "101\n102\nlist of (Row with n 101), (Row with n 102)\n";
    assert_eq!(
        shown_with_rows(&format!("{bump}feature start\n  load rows\n{walk}")),
        want
    );
    let index = format!(
        "{TWICE}{bump}feature start\n  set ys to list of 0, 0, 0\n  for each x in (list of 1, 2)\n    \
         set item (twice with 1) of ys to x + (bump with x)\n    show x\n  show ys\n"
    );
    assert_eq!(shown(&index).0, "1\n2\nlist of 0, 104, 0\n");
}

#[test]
fn an_if_comparing_a_table_value_with_a_call_result_inside_a_walk() {
    // R33: the borrowed operand is held while `echo` runs, inside a walk over the same table.
    let table = "record P\n  name as text\n\ntable ps of P in \"ps.csv\"\n\n";
    let echo = "feature echo\n  needs s as text\n  give s\n\nfeature all\n  needs n as number\n  give ps\n\n";
    let walk = "feature start\n  load ps\n  for each p in (all with 0)\n    for each q in (all with 1)\n      \
                if name of item 1 of ps is echo with name of q\n        show \"same\"\n      \
                otherwise\n        show \"other\"\n      show (echo with name of q)\n      \
                if name of item 2 of ps is echo with name of p\n        show \"same2\"\n      \
                show name of p\n    show name of p\n";
    let (_, o) = run(
        &format!("{table}{echo}{walk}"),
        &[("ps.csv", b"name\nann\nbob\n")],
    );
    let want = "same\nann\nann\nother\nbob\nann\nann\nsame\nann\nsame2\nbob\nother\nbob\n\
                same2\nbob\nbob\n";
    assert_eq!(String::from_utf8_lossy(&o.stdout), want);
}

#[test]
fn stop_and_give_inside_nested_walks_with_hidden_temps() {
    let stop = format!(
        "{TWICE}feature start\n  set grid to list of (list of 1, 2), (list of 3, 4)\n  set seen to 0\n  \
         for each row in grid\n    for each x in row\n      add (twice with x) to seen\n      \
         if seen is greater than 5\n        stop\n    show seen\n  show seen\n"
    );
    assert_eq!(shown(&stop).0, "6\n12\n12\n");
    let find = "feature find\n  needs limit as number\n  for each row in (list of (list of 1, 2), (list of 3, 4))\n    \
                for each x in row\n      set t to twice with x\n      if t is greater than limit\n        give x\n  give 0\n\n";
    let text =
        format!("{TWICE}{find}feature start\n  show (find with 5)\n  show (find with 100)\n");
    assert_eq!(shown(&text).0, "3\n0\n");
}
