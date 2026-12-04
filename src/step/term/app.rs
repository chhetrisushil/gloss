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

/// The longest number the jump prompt takes; more digits are ignored.
const JUMP_DIGITS: usize = 12;

#[derive(Default)]
pub struct App {
    help: bool,
    jump: Option<String>,
}

impl App {
    pub fn new() -> App {
        App::default()
    }

    pub fn help(&self) -> bool {
        self.help
    }

    pub fn jump(&self) -> Option<&str> {
        self.jump.as_deref()
    }

    pub fn key(&mut self, key: Key, p: &mut Player) -> Result<Effect, String> {
        if key == Key::Interrupt {
            return Ok(Effect::Quit);
        }
        if self.help {
            self.help = false;
            return Ok(if key == Key::Char('q') {
                Effect::Quit
            } else {
                Effect::Redraw
            });
        }
        if let Some(buf) = &mut self.jump {
            return match key {
                Key::Char(c) if c.is_ascii_digit() => Ok(if buf.len() < JUMP_DIGITS {
                    buf.push(c);
                    Effect::Redraw
                } else {
                    Effect::None
                }),
                Key::Backspace => {
                    buf.pop();
                    Ok(Effect::Redraw)
                }
                Key::Enter | Key::Esc => {
                    let text = std::mem::take(buf);
                    self.jump = None;
                    if key == Key::Enter && !text.is_empty() {
                        p.goto(text.parse().unwrap_or(usize::MAX))?;
                    }
                    Ok(Effect::Redraw)
                }
                _ => Ok(Effect::None),
            };
        }
        match key {
            Key::Char(':') => self.jump = Some(String::new()),
            Key::Char('?') => self.help = true,
            Key::Char('q') => return Ok(Effect::Quit),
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

    fn press(a: &mut App, p: &mut Player, keys: &[Key]) -> Effect {
        let mut last = Effect::None;
        for k in keys {
            last = a.key(*k, p).unwrap();
        }
        last
    }

    #[test]
    fn jumping_by_number() {
        let (mut p, mut a) = (player(), App::new());
        let c = Key::Char;
        press(&mut a, &mut p, &[c(':'), c('7'), Key::Enter]);
        assert_eq!((p.pos(), a.jump()), (7, None));
        press(&mut a, &mut p, &[c(':'), c('9'), c('9'), Key::Enter]);
        assert_eq!(p.pos(), 10);
        press(&mut a, &mut p, &[c(':'), c('3'), Key::Esc]);
        assert_eq!((p.pos(), a.jump()), (10, None));
        assert_eq!(press(&mut a, &mut p, &[c(':'), c('x')]), Effect::None);
        assert_eq!(a.jump(), Some(""));
        press(
            &mut a,
            &mut p,
            &[c('1'), Key::Backspace, c('4'), Key::Enter],
        );
        assert_eq!(p.pos(), 4);
        press(&mut a, &mut p, &[c(':'), Key::Enter]);
        assert_eq!((p.pos(), a.jump()), (4, None));
        press(&mut a, &mut p, &[c(':'), c('n')]);
        assert_eq!((p.pos(), a.jump()), (4, Some("")));
        press(&mut a, &mut p, &[Key::Esc, c(':')]);
        for _ in 0..30 {
            a.key(c('9'), &mut p).unwrap();
        }
        assert_eq!(a.jump().map(str::len), Some(JUMP_DIGITS));
        a.key(Key::Enter, &mut p).unwrap();
        assert_eq!(p.pos(), 10);
    }

    #[test]
    fn q_in_the_jump_prompt_does_not_quit_but_ctrl_c_does() {
        let (mut p, mut a) = (player(), App::new());
        a.key(Key::Char(':'), &mut p).unwrap();
        assert_eq!(a.key(Key::Char('q'), &mut p), Ok(Effect::None));
        assert_eq!(a.jump(), Some(""));
        assert_eq!(a.key(Key::Interrupt, &mut p), Ok(Effect::Quit));
    }

    #[test]
    fn help_closes_on_any_key_without_moving_and_q_still_quits() {
        let (mut p, mut a) = (player(), App::new());
        assert_eq!(a.key(Key::Char('?'), &mut p), Ok(Effect::Redraw));
        assert!(a.help());
        assert_eq!(a.key(Key::Char('n'), &mut p), Ok(Effect::Redraw));
        assert!(!a.help());
        assert_eq!(p.pos(), 0);
        a.key(Key::Char('?'), &mut p).unwrap();
        assert_eq!(a.key(Key::Char('q'), &mut p), Ok(Effect::Quit));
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
