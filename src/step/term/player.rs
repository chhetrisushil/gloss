//! The player: the engine's timeline and model, moved one step at a time.

use crate::step::{Model, Timeline};

pub struct Player {
    timeline: Timeline,
    model: Model,
    pos: usize,
    #[cfg(test)]
    applied: usize,
}

impl Player {
    pub fn new(timeline: Timeline) -> Player {
        let model = timeline.initial();
        Player {
            timeline,
            model,
            pos: 0,
            #[cfg(test)]
            applied: 0,
        }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn len(&self) -> usize {
        self.timeline.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Moves to `p` (clamped to `0..=len`); a failing change stops at the position reached.
    /// The step that failed may be part-applied: the model is then not the one
    /// at any position, so the viewer treats the error as fatal.
    pub fn goto(&mut self, p: usize) -> Result<(), String> {
        let p = p.min(self.len());
        while self.pos < p {
            let n = self.pos + 1;
            for c in &self.timeline.steps[self.pos].changes {
                self.model.apply(c).map_err(|e| format!("step {n}: {e}"))?;
                #[cfg(test)]
                {
                    self.applied += 1;
                }
            }
            self.pos = n;
        }
        while self.pos > p {
            let n = self.pos;
            for c in self.timeline.steps[n - 1].changes.iter().rev() {
                self.model.undo(c).map_err(|e| format!("step {n}: {e}"))?;
                #[cfg(test)]
                {
                    self.applied += 1;
                }
            }
            self.pos = n - 1;
        }
        Ok(())
    }

    // `next` and `back` are the viewer's names for the moves and they can fail,
    // so `Iterator::next` (which returns an Option and cannot fail) is not meant.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<(), String> {
        self.goto(self.pos + 1)
    }

    pub fn back(&mut self) -> Result<(), String> {
        self.goto(self.pos.saturating_sub(1))
    }

    pub fn over(&mut self) -> Result<(), String> {
        self.goto(self.timeline.over(self.pos))
    }

    pub fn out(&mut self) -> Result<(), String> {
        self.goto(self.timeline.out(self.pos))
    }

    pub fn first(&mut self) -> Result<(), String> {
        self.goto(0)
    }

    pub fn last(&mut self) -> Result<(), String> {
        self.goto(self.len())
    }

    /// The caption of the last applied step, `""` before any.
    pub fn caption(&self) -> &str {
        match self.pos {
            0 => "",
            p => &self.timeline.steps[p - 1].caption,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::Change;

    fn timeline_of(case: &str) -> Timeline {
        let case = format!("{}/tests/trace_cases/{case}", env!("CARGO_MANIFEST_DIR"));
        let text = std::fs::read_to_string(format!("{case}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{case}.trace")).unwrap();
        crate::check_program(&text)
            .1
            .unwrap()
            .timeline(&trace)
            .unwrap()
    }

    fn timeline() -> Timeline {
        timeline_of("call_recursion")
    }

    #[test]
    fn going_from_any_position_to_any_other_gives_the_forward_model() {
        let t = timeline();
        let mut m = t.initial();
        let mut want = vec![m.dump()];
        for s in &t.steps {
            for c in &s.changes {
                m.apply(c).unwrap();
            }
            want.push(m.dump());
        }
        let mut p = Player::new(t);
        for a in 0..=p.len() {
            for (b, dump) in want.iter().enumerate() {
                p.goto(a).unwrap();
                p.goto(b).unwrap();
                assert_eq!(&p.model().dump(), dump, "{a} -> {b}");
                assert_eq!(p.pos(), b);
            }
        }
    }

    #[test]
    fn the_whole_way_and_back_returns_to_the_initial_model() {
        for case in ["call_recursion", "append_numbers", "add_to_field"] {
            let t = timeline_of(case);
            let mut p = Player::new(t.clone());
            p.goto(p.len()).unwrap();
            assert_eq!(p.pos(), p.len(), "{case}");
            assert_ne!(p.model(), &t.initial(), "{case}");
            p.goto(0).unwrap();
            assert_eq!(p.model(), &t.initial(), "{case}");
            assert_eq!(p.model().dump(), t.initial().dump(), "{case}");
        }
    }

    #[test]
    fn over_and_out_use_the_engines_navigation() {
        let t = timeline();
        let mut p = Player::new(t.clone());
        p.goto(1).unwrap();
        p.over().unwrap();
        assert_eq!((p.pos(), t.over(1)), (9, 9));
        p.goto(4).unwrap();
        p.out().unwrap();
        assert_eq!((p.pos(), t.out(4)), (8, 8));
        p.last().unwrap();
        p.over().unwrap();
        assert_eq!(p.pos(), p.len());
        p.out().unwrap();
        assert_eq!(p.pos(), p.len());
    }

    #[test]
    fn next_and_back_stop_at_the_ends() {
        let mut p = Player::new(timeline());
        p.back().unwrap();
        assert_eq!(p.pos(), 0);
        p.next().unwrap();
        assert_eq!(p.pos(), 1);
        p.last().unwrap();
        p.next().unwrap();
        assert_eq!(p.pos(), p.len());
        p.back().unwrap();
        assert_eq!(p.pos(), p.len() - 1);
        p.first().unwrap();
        assert_eq!(p.pos(), 0);
    }

    #[test]
    fn goto_clamps() {
        let mut p = Player::new(timeline());
        p.goto(99).unwrap();
        assert_eq!(p.pos(), p.len());
    }

    #[test]
    fn one_move_applies_only_that_steps_changes() {
        let mut p = Player::new(timeline());
        p.goto(4).unwrap();
        let before = p.applied;
        p.goto(5).unwrap();
        assert_eq!(p.applied - before, p.timeline().steps[4].changes.len());
        let before = p.applied;
        p.goto(4).unwrap();
        assert_eq!(p.applied - before, p.timeline().steps[4].changes.len());
    }

    #[test]
    fn the_caption_is_the_last_applied_steps() {
        let mut p = Player::new(timeline());
        assert_eq!(p.caption(), "");
        p.goto(3).unwrap();
        assert_eq!(p.caption(), p.timeline().steps[2].caption);
    }

    #[test]
    fn a_failing_change_names_the_step_and_stops_there() {
        let mut t = timeline();
        let frame = t
            .steps
            .iter()
            .flat_map(|s| &s.changes)
            .find_map(|c| match c {
                Change::Push(f) => Some(f.clone()),
                _ => None,
            })
            .unwrap();
        let mut frame = frame;
        frame.feature.push('?');
        t.steps[2].changes.insert(0, Change::Pop(frame));
        let mut p = Player::new(t);
        let e = p.goto(5).unwrap_err();
        assert!(e.starts_with("step 3: "), "{e}");
        assert_eq!(p.pos(), 2);
    }

    #[test]
    fn a_failing_undo_names_the_step_and_stops_there() {
        let mut p = Player::new(timeline());
        p.goto(3).unwrap();
        // A failure that was never raised cannot be taken back.
        let fail = crate::step::model::Failure {
            failure: 1,
            message: "x".into(),
        };
        p.timeline.steps[2].changes.push(Change::Fail(fail));
        let e = p.goto(0).unwrap_err();
        assert!(e.starts_with("step 3: "), "{e}");
        assert_eq!(p.pos(), 3);
    }
}
