//! VibeKey typing engine.
//!
//! Pure Rust, no I/O, no platform code, no `unsafe`. Feed it the characters a
//! user types; it tells you how to edit the text on screen.
//!
//! ```
//! use vibekey_engine::{Action, Config, Engine};
//!
//! // Simulate a text box: apply each action to a String.
//! let mut engine = Engine::new(Config::default());
//! let mut screen = String::new();
//! for c in "Vieetj".chars() {
//!     match engine.key(c) {
//!         Action::Pass => screen.push(c),
//!         Action::Replace { backspaces, text, .. } => {
//!             for _ in 0..backspaces { screen.pop(); }
//!             screen.push_str(text);
//!         }
//!     }
//! }
//! assert_eq!(screen, "Việt");
//! ```

#![forbid(unsafe_code)]

mod engine;
mod glyph;
mod macros;
mod method;
mod ortho;
mod types;
mod word;

pub use engine::{Action, Engine, MAX_WORD};
pub use macros::{EntryError, MAX_ENTRIES, MAX_KEY_CHARS, MAX_TEXT_CHARS, MacroTable, check_entry};
pub use types::{Config, InputMethod, ToneStyle};
