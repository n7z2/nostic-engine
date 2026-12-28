//! Swinging an object round a hinge at its side: what the Apartment's doors will
//! swing with once the Door is written in Rust (roadmap item 49 part c).

use bevy::prelude::*;
use nos_engine::prelude::*;

use crate::Lock;

/// Turns its object round its own up, about a hinge `hinge` metres to its side,
/// towards `angle` degrees open while `open` is true and back shut while it's false,
/// at `speed` degrees a second, `sound` heard as it starts to and each of `creaks` as
/// it passes its angle; `partner`, another swing, opens and shuts with it. Where it's shut is where play found it. What a door,
/// a gate or a lid swings with: game code sets `open`.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default)]
pub struct Swing {
    /// Swings open while true, shut while false.
    pub open: bool,
    /// How far it opens; less than 0 the other way.
    #[reflect(@Unit::Degrees, @-180.0..=180.0)]
    pub angle: f32,
    /// How fast it swings.
    #[reflect(@Unit::DegreesPerSecond, @0.0..)]
    pub speed: f32,
    /// Where the hinge is: to the side of the object's place (along its own X).
    #[reflect(@Unit::Metres, @ShownAs("Hinge Offset"))]
    pub hinge: f32,
    /// How it slows as it comes to a stop, open or shut.
    pub ease: SwingEase,
    /// Heard from it as it starts to swing, open or shut: a sound file, or a folder of
    /// them (a different one each time). None for silence.
    #[reflect(@AssetKind::Sound)]
    pub sound: String,
    /// Sounds heard from it as it passes an angle, opening or shutting: a creak halfway.
    pub creaks: Vec<SwingCreak>,
    /// Another object's swing that opens and shuts with this one: the other half of a
    /// double door. None for none.
    #[reflect(@OnlyWith("Swing"))]
    pub partner: Option<Entity>,
    /// How far open it is now, in degrees. Only while playing.
    #[reflect(ignore)]
    pub opened: f32,
    /// It's on its way, open or shut. Only while playing.
    #[reflect(ignore)]
    swinging: bool,
    /// Its place shut, from the first frame it swung. Only while playing.
    #[reflect(ignore)]
    shut: Option<Transform>,
    /// What `open` was last frame, to tell its partner when it changes. Only while
    /// playing.
    #[reflect(ignore)]
    pub(crate) was_open: bool,
}

impl Default for Swing {
    fn default() -> Self {
        Self {
            open: false,
            angle: 95.0,
            speed: 140.0,
            hinge: 0.5,
            ease: SwingEase::Steady,
            sound: String::new(),
            creaks: Vec::new(),
            partner: None,
            opened: 0.0,
            swinging: false,
            shut: None,
            was_open: false,
        }
    }
}

/// How a [`Swing`] comes to a stop, open or shut.
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
pub enum SwingEase {
    /// At its speed all the way, stopping at once.
    Steady,
    /// Slowing down over its last degrees, to a quarter of its speed.
    SlowDown {
        /// Over how many of its last degrees it slows.
        #[reflect(@Unit::Degrees, @0.0..=180.0)]
        over: f32,
    },
}

/// A sound a [`Swing`] makes as it passes an angle, either way.
#[derive(Reflect, Clone, Debug, PartialEq)]
#[reflect(Default)]
pub struct SwingCreak {
    /// How far open it is as it's heard; less than 0 for a swing the other way.
    #[reflect(@Unit::Degrees, @-180.0..=180.0)]
    pub at: f32,
    /// A sound file, or a folder of them (a different one each time). None for silence.
    #[reflect(@AssetKind::Sound)]
    pub sound: String,
}

impl Default for SwingCreak {
    fn default() -> Self {
        Self { at: 45.0, sound: String::new() }
    }
}

impl SwingEase {
    /// How much of its speed it swings at with `left` degrees to go.
    fn part_of_speed(self, left: f32) -> f32 {
        match self {
            SwingEase::SlowDown { over } if over > 0.0 => (left.abs() / over).clamp(0.25, 1.0),
            _ => 1.0,
        }
    }
}

impl Swing {
    /// It's as far open as it opens.
    pub fn is_fully_open(&self) -> bool {
        self.open && self.opened == self.angle
    }
}

/// Moves every [`Swing`] a frame's way towards open or shut, starting its sound as it
/// sets off and a creak's as it passes its angle. One opened or shut since last frame
/// opens or shuts its partner too, but never opens a partner whose [`Lock`] is locked
/// (the unlocked half of a double door opens alone).
pub fn swing(time: Res<Time>, mut swings: Query<(Entity, &mut Swing, &mut Transform)>, locks: Query<&Lock>, mut commands: Commands) {
    let mut told = Vec::new();
    for (_, mut swing, _) in &mut swings {
        if swing.open != swing.was_open {
            swing.was_open = swing.open;
            told.extend(swing.partner.map(|partner| (partner, swing.open)));
        }
    }
    let locked = |partner: Entity| locks.get(partner).is_ok_and(|lock| lock.locked);
    for (partner, open) in told.into_iter().filter(|&(partner, open)| !(open && locked(partner))) {
        if let Ok((_, mut swing, _)) = swings.get_mut(partner) {
            (swing.open, swing.was_open) = (open, open);
        }
    }
    for (object, mut swing, mut transform) in &mut swings {
        let target = if swing.open { swing.angle } else { 0.0 };
        if swing.opened == target {
            swing.swinging = false;
            continue;
        }
        let mut heard = Vec::new();
        if !swing.swinging {
            swing.swinging = true;
            heard.push(swing.sound.clone());
        }
        let shut = *swing.shut.get_or_insert(*transform);
        let left = target - swing.opened;
        let step = swing.speed.abs() * swing.ease.part_of_speed(left) * time.delta_secs();
        let was = swing.opened;
        swing.opened = if left.abs() <= step { target } else { swing.opened + step.copysign(left) };
        // Passed since last frame, or reached: from shut, not at it.
        let passed = |at: f32| at != was && (at - was) * (at - swing.opened) <= 0.0;
        heard.extend(swing.creaks.iter().filter(|creak| passed(creak.at)).map(|creak| creak.sound.clone()));
        for sound in heard.into_iter().filter(|sound| !sound.is_empty()) {
            let sound = SoundSource::once(sound);
            commands.queue(move |world: &mut World| {
                nos_engine::sound::play(world, sound, SoundPlace::On(object));
            });
        }
        let hinge = shut.transform_point(Vec3::X * swing.hinge);
        let mut place = shut;
        place.rotate_around(hinge, Quat::from_axis_angle(*shut.up(), swing.opened.to_radians()));
        *transform = place;
    }
}
