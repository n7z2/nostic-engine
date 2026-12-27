//! Swinging an object round a hinge at its side: what the Apartment's doors will
//! swing with once the Door is written in Rust (roadmap item 49 part c).

use bevy::prelude::*;

/// Turns its object round its own up, about a hinge `hinge` metres to its side,
/// towards `angle` degrees open while `open` is true and back shut while it's false,
/// at `speed` degrees a second. Where it's shut is where play found it. What a door,
/// a gate or a lid swings with: game code sets `open`.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default)]
pub struct Swing {
    /// Swings open while true, shut while false.
    pub open: bool,
    /// Degrees it opens; less than 0 the other way.
    pub angle: f32,
    /// Degrees a second.
    pub speed: f32,
    /// Where the hinge is: metres to the side of the object's place (along its own X).
    pub hinge: f32,
    /// How far open it is now, in degrees. Only while playing.
    #[reflect(ignore)]
    pub opened: f32,
    /// Its place shut, from the first frame it swung. Only while playing.
    #[reflect(ignore)]
    shut: Option<Transform>,
}

impl Default for Swing {
    fn default() -> Self {
        Self { open: false, angle: 95.0, speed: 140.0, hinge: 0.5, opened: 0.0, shut: None }
    }
}

impl Swing {
    /// It's as far open as it opens.
    pub fn is_fully_open(&self) -> bool {
        self.open && self.opened == self.angle
    }
}

/// Moves every [`Swing`] a frame's way towards open or shut.
pub fn swing(time: Res<Time>, mut swings: Query<(&mut Swing, &mut Transform)>) {
    for (mut swing, mut transform) in &mut swings {
        let target = if swing.open { swing.angle } else { 0.0 };
        if swing.opened == target {
            continue;
        }
        let shut = *swing.shut.get_or_insert(*transform);
        let step = swing.speed.abs() * time.delta_secs();
        let left = target - swing.opened;
        swing.opened = if left.abs() <= step { target } else { swing.opened + step.copysign(left) };
        let hinge = shut.transform_point(Vec3::X * swing.hinge);
        let mut place = shut;
        place.rotate_around(hinge, Quat::from_axis_angle(*shut.up(), swing.opened.to_radians()));
        *transform = place;
    }
}
