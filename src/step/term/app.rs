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

/// Speed `S` steps a second; each 0.1 s tick adds `S` and 10 buys a step (P14).
const STEP_COST: u32 = 10;
const SCROLL: (usize, usize) = (8, 4);

pub struct App {
    playing: bool,
    speed: u32,
    acc: u32,
    follow: bool,
    scroll: (usize, usize),
    show_values: bool,
    help: bool,
    jump: Option<String>,
}

impl Default for App {
    fn default() -> App {
        App::new()
    }
}

impl App {
    pub fn new() -> App {
        App {
            playing: false,
            speed: 5,
            acc: 0,
            follow: true,
            scroll: (0, 0),
            show_values: false,
            help: false,
            jump: None,
        }
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn speed(&self) -> u32 {
        self.speed
    }

    pub fn follow(&self) -> bool {
        self.follow
    }

    pub fn scroll(&self) -> (usize, usize) {
        self.scroll
    }

    pub fn show_values(&self) -> bool {
        self.show_values
    }

    pub fn clamp_scroll(&mut self, max_col: usize, max_row: usize) {
        self.scroll = (self.scroll.0.min(max_col), self.scroll.1.min(max_row));
    }

    /// Used by follow: the position the chart was scrolled to to show the box.
    pub fn set_scroll_to(&mut self, col: usize, row: usize) {
        self.scroll = (col, row);
    }

    /// One 0.1 s read timeout: plays a step when the accumulator reaches 10.
    pub fn tick(&mut self, p: &mut Player) -> Result<Effect, String> {
        if !self.playing {
            return Ok(Effect::None);
        }
        self.acc += self.speed;
        if self.acc < STEP_COST {
            return Ok(Effect::None);
        }
        self.acc -= STEP_COST;
        p.next()?;
        self.playing = p.pos() < p.len();
        Ok(Effect::Redraw)
    }

    fn scroll_by(&mut self, dx: isize, dy: isize) {
        let at = |v: usize, d: isize, n: usize| {
            if d < 0 {
                v.saturating_sub(n)
            } else {
                v.saturating_add(d as usize * n)
            }
        };
        self.scroll = (
            at(self.scroll.0, dx, SCROLL.0),
            at(self.scroll.1, dy, SCROLL.1),
        );
        self.follow = false;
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
            Key::Tab => self.show_values = !self.show_values,
            Key::Char('f') => self.follow = true,
            Key::Char('H') => self.scroll_by(-1, 0),
            Key::Char('L') => self.scroll_by(1, 0),
            Key::Char('K') => self.scroll_by(0, -1),
            Key::Char('J') => self.scroll_by(0, 1),
            Key::Char('+') => self.speed = (self.speed + 1).min(10),
            Key::Char('-') => self.speed = (self.speed - 1).max(1),
            Key::Char(' ') => {
                if self.playing {
                    self.playing = false;
                } else {
                    if p.pos() == p.len() {
                        p.first()?;
                    }
                    (self.playing, self.acc) = (true, 0);
                }
            }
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

    fn ticks(a: &mut App, p: &mut Player, n: usize) -> Vec<usize> {
        (0..n)
            .map(|_| {
                a.tick(p).unwrap();
                p.pos()
            })
            .collect()
    }

    #[test]
    fn speed_stays_between_one_and_ten() {
        let (mut p, mut a) = (player(), App::new());
        assert_eq!(a.speed(), 5);
        for _ in 0..10 {
            assert_eq!(a.key(Key::Char('+'), &mut p), Ok(Effect::Redraw));
        }
        assert_eq!(a.speed(), 10);
        press(&mut a, &mut p, &[Key::Char('-'); 20]);
        assert_eq!(a.speed(), 1);
    }

    #[test]
    fn play_takes_a_step_per_the_accumulator() {
        let (mut p, mut a) = (player(), App::new());
        assert_eq!(a.tick(&mut p), Ok(Effect::None));
        a.key(Key::Char(' '), &mut p).unwrap();
        assert_eq!(ticks(&mut a, &mut p, 4), [0, 1, 1, 2]);
        press(&mut a, &mut p, &[Key::Char('+'); 5]);
        assert_eq!(ticks(&mut a, &mut p, 3), [3, 4, 5]);
        press(&mut a, &mut p, &[Key::Char('-'); 9]);
        p.goto(0).unwrap();
        a.acc = 0;
        let got = ticks(&mut a, &mut p, 10);
        assert_eq!(got[..9], [0; 9]);
        assert_eq!(got[9], 1);
        assert_eq!(a.tick(&mut p), Ok(Effect::None));
    }

    #[test]
    fn the_accumulator_carries_its_remainder() {
        let (mut p, mut a) = (player(), App::new());
        press(&mut a, &mut p, &[Key::Char('+'); 2]);
        assert_eq!(a.speed(), 7);
        a.key(Key::Char(' '), &mut p).unwrap();
        assert_eq!(ticks(&mut a, &mut p, 10), [0, 1, 2, 2, 3, 4, 4, 5, 6, 7]);
    }

    #[test]
    fn f_when_follow_is_already_on_keeps_it_on() {
        let (mut p, mut a) = (player(), App::new());
        assert_eq!(a.key(Key::Char('f'), &mut p), Ok(Effect::Redraw));
        assert!(a.follow());
    }

    #[test]
    fn g_while_playing_keeps_playing_until_the_next_step() {
        let (mut p, mut a) = (player(), App::new());
        a.key(Key::Char(' '), &mut p).unwrap();
        a.key(Key::Char('G'), &mut p).unwrap();
        assert_eq!((p.pos(), a.playing()), (10, true));
        press(&mut a, &mut p, &[Key::Char('+'); 5]);
        a.tick(&mut p).unwrap();
        assert_eq!((p.pos(), a.playing()), (10, false));
    }

    #[test]
    fn play_stops_at_the_last_step_and_space_there_restarts() {
        let (mut p, mut a) = (player(), App::new());
        press(&mut a, &mut p, &[Key::Char('+'); 5]);
        p.goto(9).unwrap();
        a.key(Key::Char(' '), &mut p).unwrap();
        assert_eq!(a.tick(&mut p), Ok(Effect::Redraw));
        assert_eq!((p.pos(), a.playing()), (10, false));
        assert_eq!(a.tick(&mut p), Ok(Effect::None));
        a.key(Key::Char(' '), &mut p).unwrap();
        assert_eq!((p.pos(), a.playing()), (0, true));
    }

    #[test]
    fn space_toggles_and_a_manual_move_keeps_playing() {
        let (mut p, mut a) = (player(), App::new());
        a.key(Key::Char(' '), &mut p).unwrap();
        assert!(a.playing());
        a.key(Key::Char('n'), &mut p).unwrap();
        assert!(a.playing());
        assert_eq!(a.key(Key::Char(' '), &mut p), Ok(Effect::Redraw));
        assert!(!a.playing());
    }

    #[test]
    fn scroll_keys_move_by_eight_and_four_and_turn_follow_off() {
        let (mut p, mut a) = (player(), App::new());
        assert!(a.follow());
        for (k, want) in [
            ('L', (8, 0)),
            ('J', (8, 4)),
            ('H', (0, 4)),
            ('K', (0, 0)),
            ('H', (0, 0)),
        ] {
            assert_eq!(a.key(Key::Char(k), &mut p), Ok(Effect::Redraw));
            assert_eq!((a.scroll(), a.follow()), (want, false), "{k}");
            a.follow = true;
        }
        a.follow = false;
        a.key(Key::Char('f'), &mut p).unwrap();
        assert!(a.follow());
    }

    #[test]
    fn tab_flips_the_right_column_and_clamp_pulls_scroll_back() {
        let (mut p, mut a) = (player(), App::new());
        a.key(Key::Tab, &mut p).unwrap();
        assert!(a.show_values());
        a.key(Key::Tab, &mut p).unwrap();
        assert!(!a.show_values());
        a.set_scroll_to(50, 50);
        a.clamp_scroll(10, 3);
        assert_eq!(a.scroll(), (10, 3));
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

    /// Section 11 of the language spec lists the keys in one bullet, each in backticks. Every
    /// listed key acts (its effect is not `None`), a listed name this test cannot map fails,
    /// and every printable ASCII key the bullet does not list is ignored. It does not check
    /// what each key does; the navigation tests do.
    #[test]
    fn every_key_the_spec_lists_is_handled() {
        let spec = include_str!("../../../spec/v0.md");
        let bullet = spec
            .lines()
            .find(|l| l.starts_with("- The terminal view's keys:"))
            .expect("the keys bullet");
        let tokens: Vec<&str> = bullet.split('`').skip(1).step_by(2).collect();
        assert_eq!(tokens.len(), 25, "{tokens:?}");
        for c in ' '..='~' {
            let listed = tokens.contains(&c.to_string().as_str()) || c == ' ';
            if !listed {
                let (mut p, mut a) = (player(), App::new());
                p.goto(3).unwrap();
                assert_eq!(a.key(Key::Char(c), &mut p), Ok(Effect::None), "`{c}`");
            }
        }
        for token in tokens {
            let (key, in_jump) = match token {
                "→" => (Key::Right, false),
                "←" => (Key::Left, false),
                "Enter" => (Key::Enter, true),
                "Backspace" => (Key::Backspace, true),
                "Esc" => (Key::Esc, true),
                "Tab" => (Key::Tab, false),
                "space" => (Key::Char(' '), false),
                "Ctrl-C" | "Ctrl-D" => (Key::Interrupt, false),
                one if one.chars().count() == 1 => (Key::Char(one.chars().next().unwrap()), false),
                other => panic!("the spec lists `{other}`, which this test cannot map"),
            };
            let (mut p, mut a) = (player(), App::new());
            p.goto(3).unwrap();
            if in_jump {
                a.key(Key::Char(':'), &mut p).unwrap();
            }
            let effect = a.key(key, &mut p).unwrap();
            assert_ne!(effect, Effect::None, "`{token}` does nothing");
        }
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
