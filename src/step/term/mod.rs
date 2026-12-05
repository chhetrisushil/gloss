//! The terminal seam (D84) and its doubles.
//!
//! Public: what the integration tests and `cli::run_in` use (`fake`, `grid`, `keys`, `run`,
//! `screen`, `session`, `tty`, `viewer`). The rest is `pub(crate)` (M8).

pub(crate) mod app;
#[doc(hidden)]
pub mod fake;
pub mod grid;
pub mod keys;
pub(crate) mod panels;
pub(crate) mod player;
pub mod run;
pub mod screen;
pub mod session;
#[allow(unsafe_code)]
mod signals;
pub(crate) mod std_tty;
pub mod tty;
pub(crate) mod values;
pub mod viewer;

pub use viewer::Viewer;
