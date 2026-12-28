//! A lamp's moods by name: how the Apartment's lights change as a scene does (calm, a
//! power cut, the stalker near), in its own code (rule 13), from the engine's placed
//! light.

use std::collections::BTreeMap;

use bevy::prelude::*;
use nos_engine::prelude::*;

use crate::LightStep;

/// Its object's lamp (a placed light whose Mobility is Dynamic or Both: a Baked one's
/// light is in the level and stays as it is) shines as the entry of `moods` that `mood`
/// names says: on as placed, off, or dimmed to a share of its brightness; as placed while
/// `mood` names none of them. Game code changes `mood` as the scene changes. Stop puts the
/// lamp back as placed. Not with a `LightPattern` on the same lamp: both set its
/// brightness.
#[derive(Component, Reflect, Clone, Debug, PartialEq, Default)]
#[reflect(Component, Default)]
pub struct LampMoods {
    /// The mood it's in now, by its name in Moods. One it hasn't got: as placed.
    pub mood: String,
    /// How it shines in each mood, by the mood's name.
    pub moods: BTreeMap<String, LightStep>,
    /// Its brightness as play found it, from its first frame. Only while playing.
    #[reflect(ignore)]
    placed: Option<f32>,
}

impl LampMoods {
    /// The share of its brightness the lamp shines at in the mood it's in.
    pub fn share_now(&self) -> f32 {
        self.moods.get(&self.mood).map_or(1.0, |step| step.share())
    }
}

/// Sets each [`LampMoods`]' lamp as bright as its mood says.
pub fn lamp_moods(mut lamps: Query<(&mut LampMoods, &mut NosPointLight)>) {
    for (mut moods, mut lamp) in &mut lamps {
        if lamp.mode == LightMobility::Baked {
            continue;
        }
        let brightness = *moods.placed.get_or_insert(lamp.intensity);
        let shines = brightness * moods.share_now();
        if lamp.intensity != shines {
            lamp.intensity = shines;
        }
    }
}
