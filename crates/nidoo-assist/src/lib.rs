//! French and English sentences about the house turned into plans: what to do, what to answer, what to ask.
//!
//! Pure data: no I/O, builds for wasm32.

pub mod clock;
#[cfg(any(test, feature = "fixture"))]
pub mod fixture;
pub mod house;
pub mod intent;
pub mod lang;
pub mod lexicon;
pub mod pending;
pub mod plan;
pub mod reply;
pub mod room;
pub mod shortcut;
pub mod text;
pub mod view;
pub mod voice;

pub use house::{HeatRange, House, TimerView};
pub use lang::sentence_lang;
pub use pending::{Pending, PendingAnswer, answer_text, answer_text_in};
pub use plan::{Action, Done, Plan, Request, plan, plan_request};
pub use reply::ActionResult;
pub use room::{RoomMatch, resolve_room};
