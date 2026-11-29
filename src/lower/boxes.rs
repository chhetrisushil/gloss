//! Tests of boxes (`number or nothing`, `truth or nothing`) and checked reads (D69).
#[cfg(test)]
mod tests {
    use crate::irsim::run_source;

    fn shown(text: &str) -> String {
        let o = run_source(text, b"");
        assert_eq!(o.status, 0, "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    }

    const R: &str = "record R\n  score as number or nothing\n  plain as number\n\n";

    #[test]
    fn number_or_nothing_boxes() {
        let text = format!(
            "{R}feature start\n  set r to R with score 5, plain 3\n  show r\n  \
             if score of r is not nothing\n    show score of r + 1, \" \", plain of r + 1\n  \
             set score of r to nothing\n  show r\n"
        );
        assert_eq!(
            shown(&text),
            "R with score 5, plain 3\n6 4\nR with score nothing, plain 3\n"
        );
    }

    /// Lines that show `yes` or `no` for the condition.
    fn yes_no(cond: &str) -> String {
        format!("  if {cond}\n    show \"yes\"\n  otherwise\n    show \"no\"\n")
    }

    #[test]
    fn two_boxes_compare_by_value_in_both_directions() {
        let head = format!("{R}feature start\n  set a to R with score 5, plain 1\n");
        let more = "  set b to R with score 5, plain 1\n  set n to R with score nothing, plain 1\n";
        let conds = [
            "score of a is 5",
            "5 is score of a",
            "score of a is score of b",
            "score of a is not score of b",
            "score of a is 6",
            "6 is score of a",
            "score of a is score of n",
            "score of n is nothing",
            "score of n is 0",
            "score of n is score of n",
        ];
        let mut text = format!("{head}{more}");
        for c in conds {
            text.push_str(&yes_no(c));
        }
        assert_eq!(
            shown(&text),
            "yes\nyes\nyes\nno\nno\nno\nno\nyes\nno\nyes\n"
        );
    }

    #[test]
    fn a_truth_or_nothing_boxes() {
        let text = "record Flag\n  on as truth or nothing\n\nfeature start\n  \
                    set f to Flag with on no\n  show f\n  if on of f is not nothing\n    \
                    show on of f\n  set on of f to yes\n  show on of f\n  \
                    set on of f to nothing\n  show f\n";
        assert_eq!(
            shown(text),
            "Flag with on no\nno\nyes\nFlag with on nothing\n"
        );
    }

    #[test]
    fn a_feature_gives_a_number_or_nothing() {
        let text = "feature pick\n  needs n as number\n  if n is greater than 3\n    give n\n  \
                    give nothing\n\nfeature twice\n  needs m as number or nothing\n  \
                    if m is nothing\n    give 0\n  give m * 2\n\nfeature start\n  \
                    set a to pick with 5\n  set b to pick with 1\n  show a\n  show b\n  \
                    show (twice with a), \" \", (twice with b)\n";
        assert_eq!(shown(text), "5\nnothing\n10 0\n");
    }

    #[test]
    fn a_set_stores_a_checked_read_as_a_new_box() {
        let text = format!(
            "{R}feature start\n  set r to R with score 5, plain 1\n  set s to r\n  \
             if score of r is not nothing\n    set plain of r to score of r\n    \
             set score of r to 9\n  show r\n  show s\n"
        );
        let want = "R with score 9, plain 5\nR with score 5, plain 1\n";
        assert_eq!(shown(&text), want);
    }

    #[test]
    fn a_verb_works_through_a_box() {
        let text = format!(
            "{R}feature start\n  set r to R with score 5, plain 1\n  if score of r is not nothing\n    \
             add 1 to score of r\n  if score of r is not nothing\n    \
             multiply score of r by 3\n  show r\n"
        );
        assert_eq!(shown(&text), "R with score 18, plain 1\n");
    }

    #[test]
    fn a_verb_never_changes_a_box_another_value_shares() {
        let text = format!(
            "{R}feature start\n  set r to R with score 5, plain 1\n  set s to r\n  \
             set xs to list of r\n  if score of r is not nothing\n    add 1 to score of r\n  \
             show r\n  show s\n  show xs\n"
        );
        let want =
            "R with score 6, plain 1\nR with score 5, plain 1\nlist of (R with score 5, plain 1)\n";
        assert_eq!(shown(&text), want);
    }

    #[test]
    fn a_verb_never_changes_a_box_a_variable_shares() {
        // `best` and the field hold the one box, which a copy does not duplicate.
        let text = format!(
            "{R}feature start\n  set best to nothing as number\n  set best to 4\n  \
             set r to R with score best, plain 1\n  if score of r is not nothing\n    \
             add 1 to score of r\n  show r\n  show best\n"
        );
        assert_eq!(shown(&text), "R with score 5, plain 1\n4\n");
    }

    #[test]
    fn a_verb_on_a_variable_and_an_item_works_through_a_box() {
        let text = "record Q\n  n as number or nothing\n\nfeature start\n  \
                    set qs to list of (Q with n 1), (Q with n 2)\n  set top to item 1 of qs\n  \
                    if n of item 2 of qs is not nothing\n    subtract 1 from n of item 2 of qs\n  \
                    for each q in qs\n    if n of q is not nothing\n      add 10 to n of q\n  \
                    show qs\n  show top\n";
        assert_eq!(
            shown(text),
            "list of (Q with n 11), (Q with n 11)\nQ with n 1\n"
        );
    }

    #[test]
    fn a_variable_may_be_a_number_or_nothing() {
        let text = "feature start\n  set best to nothing as number\n  show best\n  set best to 4\n  \
                    show best\n  if best is not nothing\n    add 1 to best\n  if best is not nothing\n    show best + 1\n";
        assert_eq!(shown(text), "nothing\n4\n6\n");
    }
}
