//! Properties > Perception: what an object whose class is a pawn sees and hears while
//! playing, its class told as something is sensed and lost (`on_perception_changed`).
//! As Unreal's AI Perception component's Senses Config, where a Sight and a Hearing
//! config are added with their settings: here a tick for each sense, its rows shown
//! once it's on. Saved with the level (`LevelObjectData::perception`).

use nos_engine::{
    actor::{ActorRegistry, HearingSense, SightSense},
    level::LevelObjectData,
};

use super::{field, grid, note, number, part, Panel};

impl Panel<'_, '_> {
    /// Shown for objects whose class is a pawn (a C++ `nos::Pawn` or `nos::Character`),
    /// and for any that has a sense already.
    pub(super) fn perception(&mut self, object: &mut LevelObjectData, classes: &ActorRegistry) {
        let pawn = object.actor.as_ref().and_then(|actor| classes.0.get(&actor.class)).is_some_and(|class| class.pawn);
        if !pawn && object.perception.is_none() {
            return;
        }
        let perception = &mut object.perception;
        self.section("Perception", "sight see seen view cone angle distance light dark hearing hear noise sense ai", |ui, files| {
            if files.playing {
                note(ui, "Its settings as placed. Changes count from the next Play.");
            }
            grid(ui, "perception", |ui| {
                let mut sees = perception.sight.is_some();
                let hint = "It sees pawns in front of it, and its class is told as one comes into view and as it leaves \
                            it (on_perception_changed)";
                field(ui, "Sight", hint, &mut sees, &false, |ui, v| drop(ui.checkbox(v, "")));
                if !sees {
                    perception.sight = None;
                } else if perception.sight.is_none() {
                    perception.sight = Some(SightSense::default());
                }
                if let Some(sight) = &mut perception.sight {
                    sight_rows(ui, sight);
                }
                let mut hears = perception.hearing.is_some();
                let hint = "It hears noises game code makes (hearing.emit), and its class is told of each, and as it \
                            hears nothing more of what made them";
                field(ui, "Hearing", hint, &mut hears, &false, |ui, v| drop(ui.checkbox(v, "")));
                if !hears {
                    perception.hearing = None;
                } else if perception.hearing.is_none() {
                    perception.hearing = Some(HearingSense::default());
                }
                if let Some(hearing) = &mut perception.hearing {
                    hearing_rows(ui, hearing);
                }
            });
        });
    }
}

fn sight_rows(ui: &mut bevy_egui::egui::Ui, sight: &mut SightSense) {
    let usual = SightSense::default();
    let metres = |ui: &mut bevy_egui::egui::Ui, v: &mut f32| drop(ui.add(number(ui, v, 0.1, 0.0..=1000.0, " m")));
    field(ui, "Sight Distance", "How far it sees a pawn", &mut sight.distance, &usual.distance, metres);
    let hint = "How far it keeps seeing a pawn it sees, before it's lost (never less than Sight Distance)";
    field(ui, "Loses Sight At", hint, &mut sight.lose_distance, &usual.lose_distance, metres);
    let hint = "How far it sees to either side of straight ahead (180° all round)";
    field(ui, "View Angle", hint, &mut sight.angle, &usual.angle, |ui, v| drop(ui.add(number(ui, v, 0.5, 0.0..=180.0, "°"))));
    let hint = "It doesn't see through what blocks Sight (walls, closed doors)";
    field(ui, "Needs Line Of Sight", hint, &mut sight.line_of_sight, &usual.line_of_sight, |ui, v| drop(ui.checkbox(v, "")));
    let hint = "How lit a pawn must be to be seen as far as Sight Distance (a white lamp of Intensity 1 right at it \
                is about 1); less light, less far. 0: light makes no difference";
    field(ui, "Needs Light", hint, &mut sight.needs_light, &usual.needs_light, |ui, v| drop(ui.add(number(ui, v, 0.01, 0.0..=10.0, ""))));
    if sight.needs_light > 0.0 {
        field(ui, "Dark Distance", "How far it sees a pawn in the dark", &mut sight.dark_distance, &usual.dark_distance, metres);
    }
}

fn hearing_rows(ui: &mut bevy_egui::egui::Ui, hearing: &mut HearingSense) {
    let usual = HearingSense::default();
    let hint = "How far it hears a noise of loudness 1 with nothing solid between";
    field(ui, "Hearing Range", hint, &mut hearing.range, &usual.range, |ui, v| drop(ui.add(number(ui, v, 0.1, 0.0..=1000.0, " m"))));
    let hint = "How much of its range is left through a wall or a closed door: 0 none, 1 walls make no difference";
    field(ui, "Hears Through Walls", hint, &mut hearing.through_walls, &usual.through_walls, part);
    let hint = "How long after the last noise from something it's lost";
    field(ui, "Remembers For", hint, &mut hearing.remember_for, &usual.remember_for, |ui, v| drop(ui.add(number(ui, v, 0.1, 0.0..=600.0, " s"))));
}
