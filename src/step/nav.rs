//! Moving over and out of calls, by the depth each step carries (P3).

use super::Timeline;

impl Timeline {
    /// The depth at position `pos` (clamped): 0 before any step, else the last applied step's.
    pub fn depth_at(&self, pos: usize) -> usize {
        match pos.min(self.steps.len()) {
            0 => 0,
            p => self.steps[p - 1].depth,
        }
    }

    /// The first position after `from` that is no deeper than `from`, else the last position.
    pub fn over(&self, from: usize) -> usize {
        self.next_where(from, |d, here| d <= here)
    }

    /// The first position after `from` that is shallower than `from`, else the last position.
    pub fn out(&self, from: usize) -> usize {
        self.next_where(from, |d, here| d < here)
    }

    fn next_where(&self, from: usize, found: impl Fn(usize, usize) -> bool) -> usize {
        let n = self.steps.len();
        let from = from.min(n);
        let here = self.depth_at(from);
        (from + 1..=n)
            .find(|&q| found(self.depth_at(q), here))
            .unwrap_or(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timeline() -> Timeline {
        let case = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/trace_cases/call_recursion"
        );
        let text = std::fs::read_to_string(format!("{case}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{case}.trace")).unwrap();
        crate::check_program(&text)
            .1
            .unwrap()
            .timeline(&trace)
            .unwrap()
    }

    #[test]
    fn depth_follows_the_open_calls() {
        let t = timeline();
        let depths: Vec<usize> = (0..=11).map(|p| t.depth_at(p)).collect();
        assert_eq!(depths, [0, 0, 1, 1, 2, 2, 3, 2, 1, 0, 0, 0]);
    }

    #[test]
    fn over_an_enter_runs_to_the_last_leave_of_the_call() {
        let t = timeline();
        assert_eq!(t.over(1), 9);
        assert_eq!(t.over(3), 8);
        assert_eq!(t.over(5), 7);
    }

    #[test]
    fn out_from_inside_a_call_stops_on_its_leave() {
        let t = timeline();
        assert_eq!(t.out(4), 8);
        assert_eq!(t.out(6), 7);
        assert_eq!(t.out(1), 10);
    }

    // Depths by position: 0:0 1:0 2:1 3:1 4:2 5:2 6:3 7:2 8:1 9:0 10:0.
    #[test]
    fn over_and_out_from_the_start_and_the_first_call() {
        let t = timeline();
        assert_eq!((t.over(0), t.out(0)), (1, 10));
        assert_eq!((t.over(2), t.out(2)), (3, 9));
        assert_eq!((t.over(7), t.out(7)), (8, 8));
        assert_eq!((t.over(8), t.out(8)), (9, 9));
    }

    #[test]
    fn at_the_last_position_both_stay_and_a_far_position_is_clamped() {
        let t = timeline();
        assert_eq!((t.over(10), t.out(10)), (10, 10));
        assert_eq!((t.over(99), t.out(99)), (10, 10));
    }
}
