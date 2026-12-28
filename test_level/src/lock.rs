//! A lock holding a swing shut: what the Apartment's locked doors will have once the
//! Door is written in Rust (roadmap item 49 part c), the key being one of its items.

use bevy::prelude::*;
use nos_engine::prelude::*;

use crate::Swing;

/// Holds its object's [`Swing`] shut while `locked`, whatever game code sets its
/// `open` to: a locked door, a padlocked lid. `key` is the item that opens it, for the
/// game code that unlocks it (sets `locked` to false) when the player has it.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default)]
pub struct Lock {
    /// Holds it shut while true.
    pub locked: bool,
    /// The item that opens it: one of the game's Item files. None for one no key opens.
    #[reflect(@DataOf("Item"))]
    pub key: String,
}

impl Default for Lock {
    fn default() -> Self {
        Self { locked: true, key: String::new() }
    }
}

/// Keeps each locked [`Lock`]'s [`Swing`] shut: before [`swing`](crate::swing::swing)
/// moves it, and without its partner being told (it was never opened, as far as the
/// swing knows).
pub fn hold_shut(mut locks: Query<(&Lock, &mut Swing)>) {
    for (lock, mut swing) in &mut locks {
        if lock.locked && (swing.open || swing.was_open) {
            (swing.open, swing.was_open) = (false, false);
        }
    }
}
