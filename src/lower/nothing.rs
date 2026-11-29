//! Tests of `nothing`, `is nothing` and `show` of values that may be nothing (D69).
#[cfg(test)]
mod tests {
    use crate::irsim::run_source;

    fn shown(text: &str) -> String {
        let o = run_source(text, b"");
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    }

    const CELL: &str = "record Cell\n  value as number\n  next as Cell or nothing\n\n";

    #[test]
    fn the_linked_list() {
        let text = format!(
            "{CELL}feature start\n  set head to nothing as Cell\n  \
             set head to Cell with value 3, next head\n  \
             set head to Cell with value 2, next head\n  \
             set head to Cell with value 1, next head\n\n  set c to head\n  \
             repeat while c is not nothing\n    show value of c\n    set c to next of c\n"
        );
        assert_eq!(shown(&text), "1\n2\n3\n");
    }

    const STUDENT: &str = "record Student\n  name as text\n  marks as number\n\n";

    #[test]
    fn find_gives_nothing_or_a_student() {
        let text = format!(
            "{STUDENT}feature find\n  needs students as list of Student, wanted as text\n  \
             for each s in students\n    if name of s is wanted\n      give s\n  give nothing\n\n\
             feature start\n  set students to list of (Student with name \"Asha\", marks 82), \
             (Student with name \"Ravi\", marks 67)\n  set hit to find with students, \"Ravi\"\n  \
             if hit is not nothing\n    show marks of hit\n  set miss to find with students, \"Zed\"\n  \
             if miss is nothing\n    show \"none\"\n"
        );
        assert_eq!(shown(&text), "67\nnone\n");
    }

    #[test]
    fn the_search_tree() {
        let text = "record Node\n  value as number\n  left as Node or nothing\n  \
            right as Node or nothing\n\nfeature insert\n  needs tree as Node or nothing, v as number\n  \
            if tree is nothing\n    give Node with value v, left nothing, right nothing\n  \
            set t to tree\n  if v is less than value of t\n    set left of t to insert with left of t, v\n  \
            otherwise\n    set right of t to insert with right of t, v\n  give t\n\n\
            feature show_in_order\n  needs tree as Node or nothing\n  if tree is not nothing\n    \
            run show_in_order with left of tree\n    show value of tree\n    \
            run show_in_order with right of tree\n\nfeature start\n  \
            set numbers to list of 5, 2, 8, 1, 9\n  set tree to nothing as Node\n  \
            for each n in numbers\n    set tree to insert with tree, n\n  \
            run show_in_order with tree\n";
        assert_eq!(shown(text), "1\n2\n5\n8\n9\n");
    }

    #[test]
    fn nothing_shows_and_sets_anywhere() {
        let text = format!(
            "{CELL}feature start\n  set c to nothing as Cell\n  show c\n  \
             set c to Cell with value 1, next nothing\n  show c\n  \
             set d to Cell with value 2, next c\n  show d\n  set next of d to nothing\n  show d\n  \
             set e to list of (Cell with value 1, next nothing)\n  show e\n"
        );
        let want = "nothing\nCell with value 1, next nothing\n\
            Cell with value 2, next (Cell with value 1, next nothing)\n\
            Cell with value 2, next nothing\nlist of (Cell with value 1, next nothing)\n";
        assert_eq!(shown(&text), want);
    }

    /// Lines that show `yes` or `no` for the condition.
    fn yes_no(cond: &str) -> String {
        format!("  if {cond}\n    show \"yes\"\n  otherwise\n    show \"no\"\n")
    }

    #[test]
    fn two_nothings_are_equal() {
        let text = format!(
            "{CELL}feature start\n  set a to nothing as Cell\n  set b to nothing as Cell\n{}{}\
             \x20 set c to Cell with value 1, next nothing\n  \
             set d to Cell with value 1, next nothing\n  set a to c\n  set b to d\n{}\
             \x20 set b to nothing as Cell\n{}{}",
            yes_no("a is b"),
            yes_no("a is not b"),
            yes_no("a is b"),
            yes_no("a is b"),
            yes_no("b is nothing")
        );
        assert_eq!(shown(&text), "yes\nno\nyes\nno\nyes\n");
    }

    #[test]
    fn a_set_copies_what_may_be_nothing() {
        let text = format!(
            "{CELL}feature start\n  set a to Cell with value 1, next nothing\n  \
             set b to a\n  set value of b to 7\n  show a\n  show b\n"
        );
        assert_eq!(
            shown(&text),
            "Cell with value 1, next nothing\nCell with value 7, next nothing\n"
        );
    }
}
