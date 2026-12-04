//! The key state machine of the terminal view (P12 to P14, P24).
//!
//! `key` returns what the event loop must do. An `Err` is a failing `Player`
//! move: fatal to the viewer, so the loop prints it and returns status 3 after
//! the restore (P24).

use super::keys::Key;
use super::player::Player;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Redraw,
    Quit,
}

#[derive(Default)]
pub struct App;

impl App {
    pub fn new() -> App {
        App
    }

    pub fn key(&mut self, key: Key, p: &mut Player) -> Result<Effect, String> {
        match key {
            Key::Char('q') | Key::Interrupt => return Ok(Effect::Quit),
            Key::Char('n') | Key::Right => p.next()?,
            Key::Char('b') | Key::Left => p.back()?,
            Key::Char('o') => p.over()?,
            Key::Char('u') => p.out()?,
            Key::Char('g') => p.first()?,
            Key::Char('G') => p.last()?,
            _ => return Ok(Effect::None),
        }
        Ok(Effect::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::step::{Change, Frame, Timeline};

    fn timeline() -> Timeline {
        let case = format!(
            "{}/tests/trace_cases/call_recursion",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(format!("{case}.gloss")).unwrap();
        let trace = std::fs::read_to_string(format!("{case}.trace")).unwrap();
        crate::check_program(&text)
            .1
            .unwrap()
            .timeline(&trace)
            .unwrap()
    }

    fn player() -> Player {
        Player::new(timeline())
    }

    #[test]
    fn the_navigation_keys_land_where_the_engine_says() {
        let (mut p, mut a) = (player(), App::new());
        for (key, from, to) in [
            ('n', 0, 1),
            ('b', 1, 0),
            ('o', 1, 9),
            ('u', 4, 8),
            ('g', 7, 0),
            ('G', 3, 10),
        ] {
            p.goto(from).unwrap();
            assert_eq!(a.key(Key::Char(key), &mut p), Ok(Effect::Redraw));
            assert_eq!(p.pos(), to, "{key} from {from}");
        }
        p.goto(2).unwrap();
        assert_eq!(a.key(Key::Right, &mut p), Ok(Effect::Redraw));
        assert_eq!(p.pos(), 3);
        a.key(Key::Left, &mut p).unwrap();
        assert_eq!(p.pos(), 2);
    }

    #[test]
    fn q_and_ctrl_c_quit() {
        let (mut p, mut a) = (player(), App::new());
        assert_eq!(a.key(Key::Char('q'), &mut p), Ok(Effect::Quit));
        assert_eq!(a.key(Key::Interrupt, &mut p), Ok(Effect::Quit));
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let (mut p, mut a) = (player(), App::new());
        for k in [Key::Char('z'), Key::Esc, Key::Backspace, Key::Enter] {
            assert_eq!(a.key(k, &mut p), Ok(Effect::None));
        }
        assert_eq!(p.pos(), 0);
    }

    #[test]
    fn a_failing_move_is_an_error_for_the_loop() {
        let mut t = timeline();
        let mut frame: Frame = t
            .steps
            .iter()
            .flat_map(|s| &s.changes)
            .find_map(|c| match c {
                Change::Push(f) => Some(f.clone()),
                _ => None,
            })
            .unwrap();
        frame.feature.push('?');
        t.steps[0].changes.insert(0, Change::Pop(frame));
        let (mut p, mut a) = (Player::new(t), App::new());
        let e = a.key(Key::Char('n'), &mut p).unwrap_err();
        assert!(e.starts_with("step 1: "), "{e}");
    }
}
