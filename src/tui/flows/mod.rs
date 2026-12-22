//! What the panel's commands do, each in a dialog of its own.

mod account;
mod help;
mod security;
mod settings;
mod transfer;

use super::Panel;

pub use account::new_account;
pub use settings::idle_reason;
