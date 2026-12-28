//! A lamp going through steps of light: what the Apartment's failing bulbs and strobes
//! are made with, in its own code (rule 13), from the engine's placed light.

use bevy::prelude::*;
use nos_engine::prelude::*;

/// Takes its object's lamp (a placed light whose Mobility is Dynamic or Both: a Baked
/// one's light is in the level and stays as it is) through `steps` in turn, `step_time`
/// seconds each (or as long as the next of `holds` says) and round again from the first:
/// on as placed, off, or dimmed to a share
/// of its brightness; at each step in the next of `colours` (none: its own colour) and
/// at the next of `offsets` from where play found it (none: it stays put). What a failing
/// bulb, a strobe or a lamp swinging on its wire does. Stop puts the lamp back as placed.
/// Turn the lamp's own Flickers (Properties) off: both set its brightness.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default)]
pub struct LightPattern {
    /// How long each step lasts.
    #[reflect(@Unit::Seconds, @0.01..)]
    pub step_time: f32,
    /// How long each step lasts, in turn, round again after the last: none (or no holds)
    /// for Step Time. A long dark between quick flickers.
    #[reflect(@Unit::Seconds, @0.01..)]
    pub holds: Vec<Option<f32>>,
    /// What the lamp does at each step, in turn, round again after the last. None: it
    /// stays as placed.
    pub steps: Vec<LightStep>,
    /// The colour it shines at each step, in turn. None for its own.
    pub colours: Vec<Color>,
    /// Where it is at each step, in turn, from where play found it. None and it stays put.
    #[reflect(@Unit::Metres, @-2.0..=2.0)]
    pub offsets: Vec<Vec3>,
    /// How long it's been going, in seconds. Only while playing.
    #[reflect(ignore)]
    pub going: f32,
    /// Its place, colour and brightness as play found them, from its first frame. Only
    /// while playing.
    #[reflect(ignore)]
    placed: Option<(Vec3, Color, f32)>,
}

impl Default for LightPattern {
    fn default() -> Self {
        Self { step_time: 0.1, holds: Vec::new(), steps: Vec::new(), colours: Vec::new(), offsets: Vec::new(), going: 0.0, placed: None }
    }
}

/// What a [`LightPattern`]'s lamp does for one step.
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
pub enum LightStep {
    /// As bright as it's placed.
    On,
    /// Out.
    Off,
    /// Dimmed.
    Dim {
        /// The share of its brightness it shines at.
        #[reflect(@0.0..=1.0)]
        share: f32,
    },
}

impl LightStep {
    /// The share of its brightness a lamp shines at.
    pub fn share(self) -> f32 {
        match self {
            LightStep::On => 1.0,
            LightStep::Off => 0.0,
            LightStep::Dim { share } => share.clamp(0.0, 1.0),
        }
    }
}

impl LightPattern {
    /// How long step `step` lasts: the hold it's at, or Step Time where that's none.
    pub fn hold_of(&self, step: usize) -> f32 {
        let hold = match self.holds.len() {
            0 => None,
            count => self.holds[step % count],
        };
        hold.unwrap_or(self.step_time).max(0.01)
    }

    /// The step it's at now, counted on past the last: the first while it's just begun.
    pub fn step_now(&self) -> usize {
        let count = self.holds.len();
        if count == 0 {
            return (self.going / self.step_time.max(0.01)) as usize;
        }
        // Whole rounds of the holds, then the steps of this one.
        let round: f32 = (0..count).map(|step| self.hold_of(step)).sum();
        let rounds = (self.going / round) as usize;
        let mut left = self.going - rounds as f32 * round;
        let mut step = 0;
        while step + 1 < count && left >= self.hold_of(step) {
            left -= self.hold_of(step);
            step += 1;
        }
        rounds * count + step
    }
}

/// Takes each [`LightPattern`]'s lamp a frame further through its steps.
pub fn light_pattern(time: Res<Time>, mut lamps: Query<(&mut LightPattern, &mut NosPointLight, &mut Transform)>) {
    for (mut pattern, mut lamp, mut transform) in &mut lamps {
        if lamp.mode == LightMobility::Baked {
            continue;
        }
        let (place, colour, brightness) = *pattern.placed.get_or_insert((transform.translation, lamp.color, lamp.intensity));
        let step = pattern.step_now();
        let nth = |count: usize| step % count.max(1);
        let share = pattern.steps.get(nth(pattern.steps.len())).map_or(1.0, |step| step.share());
        let shines = pattern.colours.get(nth(pattern.colours.len())).copied().unwrap_or(colour);
        if lamp.intensity != brightness * share || lamp.color != shines {
            (lamp.intensity, lamp.color) = (brightness * share, shines);
        }
        if let Some(offset) = pattern.offsets.get(nth(pattern.offsets.len())) {
            if transform.translation != place + *offset {
                transform.translation = place + *offset;
            }
        }
        pattern.going += time.delta_secs();
    }
}
