//! The Apartment's game code written as plain Bevy (roadmap item 49): components the
//! level's objects have, saved with the level and set in Properties, and the systems
//! that move them while playing. Its C++ classes beside it (`*.h`, `*.cpp`) are the
//! rest of the game until they're rewritten here.

use bevy::prelude::*;
use nos_engine::prelude::*;

pub mod lamp_moods;
pub mod light_pattern;
pub mod lock;
pub mod swing;

pub use lamp_moods::LampMoods;
pub use light_pattern::{LightPattern, LightStep};
pub use lock::Lock;
pub use swing::{Swing, SwingCreak, SwingEase};

/// Everything of the Apartment's that's written in Rust: add it to the app as any
/// Bevy plugin.
pub struct ApartmentPlugin;

impl Plugin for ApartmentPlugin {
    fn build(&self, app: &mut App) {
        app.register_game_component::<Swing>()
            .register_game_component::<Lock>()
            .register_game_component::<LightPattern>()
            // LampMoods holds its steps in a map, whose values Bevy 0.16 doesn't register with it.
            .register_type::<LightStep>()
            .register_game_component::<LampMoods>()
            .add_systems(
                Update,
                ((lock::hold_shut, swing::swing).chain(), light_pattern::light_pattern, lamp_moods::lamp_moods)
                    .in_set(nos_engine::actor::PlaySet::Actors)
                    .run_if(nos_engine::pause::not_paused)
                    .run_if(nos_engine::level::opening::level_loaded),
            );
    }
}
