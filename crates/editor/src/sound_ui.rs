//! Everything about sound in the editor: choosing one from the assets,
//! listening to it, the settings of a placed sound, the volume sliders and the
//! shapes in the viewport.

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    prelude::*,
    project::ProjectSound,
    sound::{self, SoundVolumes, Voice},
};

use crate::{
    asset_picker::{asset_picker_text, Choice, Library},
    content::ContentKind,
    details::field,
    gizmo::LightShapes,
    number_field::{number, slider},
    project_sound::group_list,
    theme::{self, icons},
    ui::EditorState,
};

/// Plays a sound in the editor, instead of the one playing now.
pub fn listen(commands: &mut Commands, sound: SoundSource, place: SoundPlace) {
    commands.queue(move |world: &mut World| {
        hush(world);
        // Files may have been added to a folder.
        world.insert_resource(sound::SoundPicker::default());
        sound::play(world, sound, place);
    });
}

fn hush(world: &mut World) {
    let mut voices = world.query::<&mut Voice>();
    voices.iter_mut(world).for_each(|mut voice| voice.stop(0.05));
}

pub fn listen_to_file(commands: &mut Commands, path: &str) {
    let sound = SoundSource { sound: path.to_owned(), ..default() };
    listen(commands, sound, SoundPlace::Everywhere);
}

/// Chooses a sound file or folder out of `sounds` with an asset picker
/// (`asset_picker`), whose thumbnail plays it. Returns true if it changed.
pub fn sound_picker(
    ui: &mut egui::Ui,
    id: &str,
    sound: &mut String,
    sounds: &[String],
    library: &Library,
    commands: &mut Commands,
) -> bool {
    let choice = Choice { kind: ContentKind::Sound, none: "None", files: sounds, required: false, data_kind: "" };
    asset_picker_text(ui, &format!("sound {id}"), sound, choice, library, commands)
}

/// The settings of a placed sound; its Group chooses from `groups` (Project
/// Settings > Sound).
#[allow(clippy::too_many_arguments)]
pub fn sound_settings(
    ui: &mut egui::Ui,
    source: &mut SoundSource,
    sounds: &[String],
    groups: &ProjectSound,
    library: &Library,
    entity: Entity,
    commands: &mut Commands,
) {
    // Not among Details' favourites, which only has rows (`details_view`).
    let extras = crate::details_view::shows_extras(ui);
    if extras {
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Listen here", icons::PLAY)).on_hover_text("From where the camera is").clicked() {
                listen(commands, source.clone(), SoundPlace::On(entity));
            }
            if ui.button(format!("{}  Stop", icons::STOP)).clicked() {
                commands.queue(hush);
            }
        });
    }
    let normal = SoundSource::default();
    egui::Grid::new("sound_grid").num_columns(2).show(ui, |ui| {
        field(ui, "Sound", "", &mut source.sound, &normal.sound, |ui, v| {
            sound_picker(ui, "placed", v, sounds, library, commands);
        });
        percent_field(ui, "Volume", "", &mut source.volume, normal.volume, 2.0);
        field(ui, "Pitch", "And speed", &mut source.pitch, &normal.pitch, |ui, v| {
            ui.add(slider(ui, v, 0.25..=3.0, ""));
        });
        let hint = "Random difference each time it plays";
        percent_field(ui, "Vary volume", hint, &mut source.vary_volume, normal.vary_volume, 1.0);
        percent_field(ui, "Vary pitch", hint, &mut source.vary_pitch, normal.vary_pitch, 0.5);
        let hint = "Off: wait for the event \"play\", for example from a trigger zone in game code";
        field(ui, "Starts with the game", hint, &mut source.auto_play, &normal.auto_play, |ui, v| drop(ui.checkbox(v, "")));
        field(ui, "Loop", "", &mut source.looping, &normal.looping, |ui, v| drop(ui.checkbox(v, "")));
        if source.looping {
            let hint = "Random silence between repeats: creaks, thunder";
            field(ui, "Pause", hint, &mut source.pause, &normal.pause, |ui, [min, max]| {
                ui.add(number(ui, min, 0.1, 0.0..=600.0, " s"));
                ui.label("to");
                ui.add(number(ui, max, 0.1, 0.0..=600.0, " s"));
            });
            source.pause[1] = source.pause[1].max(source.pause[0]);
        }
        field(ui, "Fade", "In and out", &mut source.fade, &normal.fade, |ui, v| {
            ui.add(number(ui, v, 0.05, 0.0..=60.0, " s"));
        });
        let hint = "Its sound group (Project Settings > Sound): its volume, reverb, whether it's outdoors and whether it plays in a pause";
        field(ui, "Group", hint, &mut source.group, &normal.group, |ui, group| group_list(ui, group, groups));
        let mut everywhere = source.attenuation.is_none();
        let hint = "Equally loud in the whole level: music, wind";
        field(ui, "Everywhere", hint, &mut everywhere, &normal.attenuation.is_none(), |ui, v| drop(ui.checkbox(v, "")));
        if everywhere != source.attenuation.is_none() {
            source.attenuation = (!everywhere).then(Attenuation::default);
        }
    });
    let Some(attenuation) = &mut source.attenuation else {
        return;
    };
    if extras {
        ui.separator();
    }
    let normal = Attenuation::default();
    egui::Grid::new("attenuation_grid").num_columns(2).show(ui, |ui| {
        let metres = |ui: &mut egui::Ui, v: &mut f32| drop(ui.add(number(ui, v, 0.05, 0.0..=1000.0, " m")));
        // By name, so a pasted name changes it.
        let shape_name = |shape: &SoundShape| if matches!(shape, SoundShape::Box { .. }) { "Box" } else { "Sphere" };
        let mut kind = shape_name(&attenuation.shape).to_owned();
        field(ui, "Shape", "Full volume inside it", &mut kind, &shape_name(&normal.shape).to_owned(), |ui, kind| {
            ui.horizontal(|ui| {
                for name in ["Sphere", "Box"] {
                    if ui.selectable_label(*kind == name, name).clicked() {
                        *kind = name.to_owned();
                    }
                }
            });
        });
        if kind != shape_name(&attenuation.shape) {
            match kind.as_str() {
                "Sphere" => attenuation.shape = SoundShape::Sphere { radius: 1.0 },
                "Box" => attenuation.shape = SoundShape::Box { size: [4.0, 2.7, 4.0] },
                _ => crate::property_menu::cannot_paste(ui.ctx(), "Shape", &kind),
            }
        }
        match &mut attenuation.shape {
            SoundShape::Sphere { radius } => field(ui, "Radius", "", radius, &1.0, metres),
            SoundShape::Box { size } => field(ui, "Size", "", size, &[4.0, 2.7, 4.0], |ui, size| {
                for side in size {
                    metres(ui, side);
                }
            }),
        }
        field(ui, "Falloff", "From the edge of the shape to silence", &mut attenuation.falloff, &normal.falloff, metres);
        field(ui, "Curve", "Steep: only clear up close", &mut attenuation.curve, &normal.curve, |ui, chosen| {
            egui::ComboBox::from_id_salt("sound_curve").selected_text(format!("{chosen:?}")).show_ui(ui, |ui| {
                for curve in [FalloffCurve::Linear, FalloffCurve::Natural, FalloffCurve::Steep] {
                    ui.selectable_value(chosen, curve, format!("{curve:?}"));
                }
            });
        });
        let hint = "Walls and closed doors, while playing";
        percent_field(ui, "Through walls", hint, &mut attenuation.through_walls, normal.through_walls, 1.0);
    });
}

/// A row of a part shown, copied and pasted in per cent (1 is `100%`), up to `max`.
fn percent_field(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut f32, default: f32, max: f32) {
    let mut shown = *value * 100.0;
    let old = shown;
    field(ui, label, hint, &mut shown, &(default * 100.0), |ui, v| {
        ui.add(slider(ui, v, 0.0..=max * 100.0, "%").fixed_decimals(0));
    });
    if shown != old {
        *value = shown.clamp(0.0, max * 100.0) / 100.0;
    }
}

/// Tools > Sound Volumes: everything, and each of the project's sound
/// `groups`, while working (on top of the groups' own volumes). Not saved.
pub fn volume_menu(ui: &mut egui::Ui, volumes: &mut SoundVolumes, groups: &[String], commands: &mut Commands) {
    egui::Grid::new("volumes").num_columns(2).show(ui, |ui| {
        ui.label("Everything");
        ui.add(egui::Slider::new(&mut volumes.master, 0.0..=1.0));
        ui.end_row();
        for group in groups {
            ui.label(group.as_str());
            let mut volume = volumes.group(group);
            if ui.add(egui::Slider::new(&mut volume, 0.0..=1.0)).changed() {
                volumes.set_group(group, volume);
            }
            ui.end_row();
        }
    });
    if groups.is_empty() {
        ui.label(egui::RichText::new("Sound groups: Edit > Project Settings > Sound").small().color(theme::TEXT_DIM));
    }
    if ui.button(format!("{}  Stop all sounds", icons::STOP)).clicked() {
        commands.queue(hush);
    }
}

/// A small cross where each sound is; the selected one shows how far it carries.
pub fn draw_sounds(
    state: Res<EditorState>,
    settings: Res<crate::viewport::ViewportSettings>,
    mut gizmos: Gizmos<LightShapes>,
    sounds: Query<(Entity, &SoundSource, &GlobalTransform), Without<HiddenInEditor>>,
) {
    if state.game_view || !settings.show.sounds {
        return;
    }
    for (entity, source, global) in &sounds {
        let place = global.to_isometry();
        let alpha = if state.selected.contains(entity) { 1.0 } else { 0.6 };
        let selected = state.selected.main() == Some(entity);
        let color = theme::shape::SOUND.with_alpha(alpha);
        gizmos.cross(place, 0.12, color);
        gizmos.sphere(place, 0.05, color);
        let (true, Some(attenuation)) = (selected, source.attenuation) else {
            continue;
        };
        let far = color.with_alpha(0.25);
        match attenuation.shape {
            SoundShape::Sphere { radius } => {
                gizmos.sphere(place, radius, color);
                gizmos.sphere(place, radius + attenuation.falloff, far);
            }
            SoundShape::Box { size } => {
                let cuboid = |size: Vec3| {
                    Transform::from_isometry(place).with_scale(size)
                };
                let size = Vec3::from(size);
                gizmos.cuboid(cuboid(size), color);
                gizmos.cuboid(cuboid(size + attenuation.falloff * 2.0), far);
            }
        }
    }
}
