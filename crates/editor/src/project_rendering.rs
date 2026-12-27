//! Project Settings > Rendering: how levels are lit (the Lighting Method and,
//! lit per pixel, the Shadow Quality, Tone Mapping, Bloom Quality and Ambient
//! Occlusion Quality), what
//! a player's screen starts with (`project.ron`'s
//! `screen` and its render scale, until they choose otherwise in the game's
//! options), how textures and models are made ready (the PS2 switches, the
//! engine's `NosRenderSettings`), and the colour depth a new level starts with.
//! As Unreal 5.8's Project Settings > Rendering, with the screen's defaults
//! beside them (Unreal keeps those in `DefaultGameUserSettings.ini`).
//!
//! Each change goes to the window's copy of the settings, which saves it
//! (`project_settings`).

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    material::MaterialQuality,
    project::{ProjectRendering, ProjectScreen, ProjectSettings, COLOR_LEVELS_MAX, RENDER_SCALE_RANGE},
    render::{
        lighting::{LightingMethod, ShadowQuality},
        picture::EffectQuality,
    },
    settings::{clamp_frame_rate_limit, ScreenSettings, UserSettings, WindowMode, FRAME_RATE_LIMIT_RANGE, RESOLUTION_RANGE},
};

use crate::{
    asset_picker::{dropdown_button, dropdown_menu},
    number_field,
    project_settings::{is_asked_row, rows, setting},
    theme,
};

/// The window modes in their list, with the words shown.
pub const WINDOW_MODES: [(WindowMode, &str); 3] =
    [(WindowMode::Windowed, "Windowed"), (WindowMode::Borderless, "Borderless"), (WindowMode::Fullscreen, "Full Screen")];

fn window_mode_name(mode: WindowMode) -> &'static str {
    WINDOW_MODES.iter().find(|(m, _)| *m == mode).map_or("Windowed", |(_, name)| name)
}

/// Width of the Window Mode dropdown.
const DROPDOWN_WIDTH: f32 = 150.0;

/// Where a texture or model switch counts from.
const FROM_NOW_ON: &str =
    "Counts for textures and models loaded after the change; restart the editor to see it on all of them.";

/// While editing, the editor's screen settings follow the project's Screen
/// rows and Render Scale: Preview Game Resolution, Play and the frame rate
/// limit use them at once (the editor's are the project's, never a player's
/// file). A change made while playing counts after Stop, which first puts the
/// settings from before Play back.
pub fn follow_project_screen(project: Res<ProjectSettings>, mut settings: ResMut<UserSettings>) {
    if *settings.defaults() != ScreenSettings::from_project(&project) {
        *settings = UserSettings::for_editor(&project);
    }
}

/// What the Lighting Method's row says about it.
pub const LIGHTING_METHOD_HINT: &str = "How placed lights light surfaces. Per-vertex lighting: at the corners of \
     triangles, with baked light and soft shadows, the PS2 way. Per-pixel lighting: at each pixel, by real-time \
     lights, as modern games. The same lights work in both; only the chosen one runs.";

/// Width of the Lighting Method dropdowns.
pub const LIGHTING_DROPDOWN_WIDTH: f32 = 190.0;

/// A Lighting Method dropdown with a radio button for each (`id` tells
/// dropdowns apart). With `project`, a level's: "Project Setting" (`None`,
/// with the project's in brackets) comes first.
pub fn lighting_method_list(
    ui: &mut egui::Ui,
    id: &str,
    chosen: &mut Option<LightingMethod>,
    project: Option<LightingMethod>,
) {
    let popup = egui::Id::new(id);
    if is_asked_row(ui, "Lighting Method") {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    let shown = |method: Option<LightingMethod>| match (method, project) {
        (Some(method), _) => method.name().to_owned(),
        (None, Some(project)) => format!("Project Setting ({})", project.name()),
        (None, None) => LightingMethod::default().name().to_owned(),
    };
    // The button keeps it short: which method that is shows in the list.
    let on_button = if chosen.is_none() && project.is_some() { "Project Setting".to_owned() } else { shown(*chosen) };
    let button = dropdown_button(ui, popup, &on_button, theme::TEXT, LIGHTING_DROPDOWN_WIDTH);
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(LIGHTING_DROPDOWN_WIDTH + 40.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let choices = project.map(|_| None).into_iter().chain(LightingMethod::ALL.map(Some));
        for each in choices {
            if ui.radio(*chosen == each, shown(each)).clicked() {
                *chosen = each;
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

const LIGHTMAP_RESOLUTION_HINT: &str = "Lit per pixel: how many texels a metre an object's lightmaps get as lighting is \
    baked (Build > Bake Lighting), unless it has its own (Properties > Rendering). More: sharper baked shadows, a longer \
    bake and more memory. View Mode > Lightmap Texels shows them";

/// The Rendering page: Lighting, Screen, Textures and Models, New Levels.
pub fn rendering_page(ui: &mut egui::Ui, rendering: &mut ProjectRendering, screen: &mut ProjectScreen) {
    let (default_screen, default) = (ProjectScreen::default(), ProjectRendering::default());
    theme::section(ui, "Lighting", |ui| {
        rows(ui, "project lighting", |ui| {
            let hint = format!("{LIGHTING_METHOD_HINT} A level may choose otherwise in Level Settings.");
            setting(ui, "Lighting Method", &hint, &mut rendering.lighting_method, &default.lighting_method, |ui, method| {
                let mut chosen = Some(*method);
                lighting_method_list(ui, "project lighting method", &mut chosen, None);
                *method = chosen.unwrap_or_default();
            });
            setting(ui, "Shadow Quality", SHADOW_QUALITY_HINT, &mut rendering.shadow_quality, &default.shadow_quality, |ui, quality| {
                quality_list(ui, "Shadow Quality", quality, ShadowQuality::ALL.map(|q| (q, q.name())));
            });
            setting(ui, "Tone Mapping", TONE_MAPPING_HINT, &mut rendering.tone_mapping, &default.tone_mapping, |ui, on| {
                ui.checkbox(on, "");
            });
            setting(ui, "Bloom Quality", BLOOM_QUALITY_HINT, &mut rendering.bloom_quality, &default.bloom_quality, |ui, quality| {
                quality_list(ui, "Bloom Quality", quality, EffectQuality::ALL.map(|q| (q, q.name())));
            });
            let (occlusion, normal) = (&mut rendering.ambient_occlusion_quality, &default.ambient_occlusion_quality);
            setting(ui, "Ambient Occlusion Quality", AMBIENT_OCCLUSION_QUALITY_HINT, occlusion, normal, |ui, quality| {
                quality_list(ui, "Ambient Occlusion Quality", quality, EffectQuality::ALL.map(|q| (q, q.name())));
            });
            let (fog, normal) = (&mut rendering.volumetric_fog_quality, &default.volumetric_fog_quality);
            setting(ui, "Volumetric Fog Quality", VOLUMETRIC_FOG_QUALITY_HINT, fog, normal, |ui, quality| {
                quality_list(ui, "Volumetric Fog Quality", quality, EffectQuality::ALL.map(|q| (q, q.name())));
            });
            let (materials, normal) = (&mut rendering.material_quality, &default.material_quality);
            setting(ui, "Material Quality", MATERIAL_QUALITY_HINT, materials, normal, |ui, quality| {
                quality_list(ui, "Material Quality", quality, MaterialQuality::ALL.map(|q| (q, q.name())));
            });
            let (texels, normal) = (&mut rendering.lightmap_texels_per_metre, &default.lightmap_texels_per_metre);
            setting(ui, "Lightmap Resolution", LIGHTMAP_RESOLUTION_HINT, texels, normal, |ui, texels| {
                let (least, most) = nos_engine::lightmap::LIGHTMAP_TEXELS;
                ui.add(number_field::number(ui, texels, 0.25, least..=most, " texels/m"));
            });
        });
    });
    theme::section(ui, "Screen", |ui| {
        ui.label(egui::RichText::new("What a player starts with, until they choose otherwise in the game's options.").small().color(theme::TEXT_DIM));
        ui.add_space(2.0);
        rows(ui, "project screen", |ui| {
            setting(
                ui,
                "Resolution",
                "Width and height in pixels: a window's inside, or the monitor's mode in Full Screen. \
                 Borderless uses the monitor's own.",
                &mut screen.resolution,
                &default_screen.resolution,
                |ui, (width, height)| {
                    let range = RESOLUTION_RANGE.0..=RESOLUTION_RANGE.1;
                    ui.add(number_field::number(ui, width, 1.0, range.clone(), " px").max_decimals(0));
                    ui.label(egui::RichText::new("x").color(theme::TEXT_DIM));
                    ui.add(number_field::number(ui, height, 1.0, range, " px").max_decimals(0));
                },
            );
            setting(
                ui,
                "Window Mode",
                "Windowed: a window with a frame. Borderless: the whole monitor at its own resolution. Full \
                 Screen: the monitor switched to the Resolution, the game alone on it.",
                &mut screen.window_mode,
                &default_screen.window_mode,
                window_mode_list,
            );
            setting(
                ui,
                "Frame Rate Limit",
                "Frames a second at most, 5 to 1000; 0 for no limit.",
                &mut screen.frame_rate_limit,
                &default_screen.frame_rate_limit,
                |ui, fps| {
                    ui.add(number_field::number(ui, fps, 1.0, 0.0..=FRAME_RATE_LIMIT_RANGE.1, " fps").max_decimals(0));
                    *fps = clamp_frame_rate_limit(*fps);
                    if *fps == 0.0 {
                        ui.label(egui::RichText::new("No limit").color(theme::TEXT_DIM));
                    }
                },
            );
            setting(ui, "VSync", "Wait for the screen between frames, so the picture never tears.", &mut screen.vsync, &default_screen.vsync, |ui, on| {
                ui.checkbox(on, "");
            });
            setting(
                ui,
                "Render Scale",
                "The 3D picture's size as a share of the screen's, 0.1 to 1. 1 draws at the screen's own size; \
                 less gives the PS2's big pixels, sharp (0.4 at 1080p is about a PS2's 448 lines). Widgets keep \
                 their size. The editor's viewport draws at its own size: its Options > Preview Game Resolution shows this.",
                &mut rendering.render_scale,
                &default.render_scale,
                |ui, scale| {
                    ui.add(number_field::slider(ui, scale, RENDER_SCALE_RANGE.0..=RENDER_SCALE_RANGE.1, ""));
                },
            );
        });
    });
    theme::section(ui, "Textures and Models", |ui| {
        rows(ui, "project textures", |ui| {
            let hint = |what: &str| format!("{what} {FROM_NOW_ON}");
            setting(
                ui,
                "Sharp Textures",
                &hint("Texture pixels shown as sharp blocks up close instead of blurred: the PS2 look."),
                &mut rendering.force_nearest_textures,
                &default.force_nearest_textures,
                |ui, on| {
                    ui.checkbox(on, "");
                },
            );
            setting(
                ui,
                "Mipmaps",
                &hint("Smaller copies of each texture for the distance, so fine detail doesn't sparkle."),
                &mut rendering.mipmaps,
                &default.mipmaps,
                |ui, on| {
                    ui.checkbox(on, "");
                },
            );
            setting(
                ui,
                "PS2 Materials",
                &hint(
                    "Models' own materials (from Blender) swapped for the engine's, lit per vertex with fog and \
                     colour levels. Off keeps their standard material, a modern surface to compare with.",
                ),
                &mut rendering.convert_gltf_materials,
                &default.convert_gltf_materials,
                |ui, on| {
                    ui.checkbox(on, "");
                },
            );
        });
    });
    theme::section(ui, "New Levels", |ui| {
        ui.label(egui::RichText::new("What a new level starts with: an Effect Volume set to Everywhere with them, unless they're the engine's own (31, Dither on).").small().color(theme::TEXT_DIM));
        ui.add_space(2.0);
        rows(ui, "project new levels", |ui| {
            setting(
                ui,
                "Colour Levels",
                "Levels per colour channel: 31 is the PS2's 16-bit colour, 0 none (full colour).",
                &mut rendering.new_level_color_levels,
                &default.new_level_color_levels,
                |ui, levels| {
                    ui.add(number_field::slider(ui, levels, 0.0..=COLOR_LEVELS_MAX, "").max_decimals(0));
                    *levels = levels.round();
                },
            );
            setting(ui, "Dither", "A 4x4 pattern that hides the steps between colour levels.", &mut rendering.new_level_dither, &default.new_level_dither, |ui, on| {
                ui.checkbox(on, "");
            });
        });
    });
}

/// What the Shadow Quality's row says about it.
const SHADOW_QUALITY_HINT: &str = "How real-time shadows are drawn when lit per pixel. Off: none, light goes \
     through walls. Low: small shadow maps, hard edges, the sun's shadows up to 40 m away. Medium: soft edges, the \
     sun's up to 80 m. High: point lights' shadows at twice Medium's detail for four times the memory, the sun's up \
     to 150 m. The sun's also end where the fog hides everything. Which lights cast shadows is each light's Shadows \
     box, and the Directional Light's. Per-vertex lighting's baked shadows stay as they are.";

/// What the Tone Mapping's row says about it.
const TONE_MAPPING_HINT: &str = "When lit per pixel, light brighter than the screen can show is fitted in, with the \
     Exposure, Toe and Shoulder of Effect Volumes. Off: it's cut off, and those don't count. What \
     a player starts with, until they choose otherwise in the game's options. Per-vertex lighting has none.";

/// What the Bloom Quality's row says about it.
const BLOOM_QUALITY_HINT: &str = "How the glow around bright things is drawn when lit per pixel. Off: none. Low to \
     High: blurred in a bigger picture, so smoother around small lights, and costlier. How strong it is: Bloom in \
     Effect Volumes. What a player starts with, until they choose otherwise in the game's \
     options. Per-vertex lighting has none.";

/// What the Ambient Occlusion Quality's row says about it.
const AMBIENT_OCCLUSION_QUALITY_HINT: &str = "How corners and places where things touch are darkened when lit per \
     pixel, as less light from all around gets there. Off: they aren't. Low to High: looked at more closely, so finer \
     around small things, and costlier. How dark and how far: Ambient occlusion and Occlusion radius in Effect \
     Volumes. What a player starts with, until they choose otherwise in the game's options. Per-vertex \
     lighting has none.";

/// What the Material Quality's row says about it.
const MATERIAL_QUALITY_HINT: &str = "How finely materials are drawn, in either lighting method: a material's By \
     Quality blocks give what goes into their High, Medium or Low, so Low can leave out what costs (a reflection, a \
     second texture). What a player starts with, until they choose otherwise in the game's options; the editor shows \
     this one.";

/// What the Volumetric Fog Quality's row says about it.
const VOLUMETRIC_FOG_QUALITY_HINT: &str = "How air that light shows up in (shafts, cones, glows around lamps) is worked \
     out when lit per pixel, in levels that have some. Off: there's none. Low to High: in smaller cells, so sharper \
     and with less light missed in between, and costlier. How thick it is: Volumetric fog in Effect Volumes. What a player starts with, until they choose otherwise in the game's options. Per-vertex lighting has \
     none.";

/// A quality row's dropdown (`row` its name): the qualities with their names,
/// the chosen one's radio button on.
fn quality_list<Q: Copy + PartialEq, const N: usize>(ui: &mut egui::Ui, row: &str, quality: &mut Q, all: [(Q, &str); N]) {
    let popup = egui::Id::new(("project quality", row));
    if is_asked_row(ui, row) {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    let shown = all.iter().find(|(each, _)| each == quality).map_or("", |(_, name)| *name);
    let button = dropdown_button(ui, popup, shown, theme::TEXT, DROPDOWN_WIDTH);
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(DROPDOWN_WIDTH);
        for (each, name) in all {
            if ui.radio(*quality == each, name).clicked() {
                *quality = each;
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

/// Window Mode: a dropdown of the modes, the chosen one's radio button on.
fn window_mode_list(ui: &mut egui::Ui, mode: &mut WindowMode) {
    let popup = egui::Id::new("project window mode");
    if is_asked_row(ui, "Window Mode") {
        ui.memory_mut(|m| m.open_popup(popup));
    }
    let button = dropdown_button(ui, popup, window_mode_name(*mode), theme::TEXT, DROPDOWN_WIDTH);
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(DROPDOWN_WIDTH);
        for (each, name) in WINDOW_MODES {
            if ui.radio(*mode == each, name).clicked() {
                *mode = each;
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editors_screen_settings_follow_the_project_while_editing() {
        use nos_engine::EngineMode;
        let mut app = App::new();
        app.add_plugins(bevy::state::app::StatesPlugin).insert_state(EngineMode::Editing);
        let project = ProjectSettings::default();
        app.insert_resource(UserSettings::for_editor(&project)).insert_resource(project);
        app.add_systems(Update, follow_project_screen.run_if(in_state(EngineMode::Editing)));
        let render_scale = |app: &App| app.world().resource::<UserSettings>().applied().render_scale;
        app.update();
        let before = app.world().resource::<UserSettings>().clone();

        app.world_mut().resource_mut::<ProjectSettings>().rendering.render_scale = 0.4;
        app.update();
        assert_eq!(render_scale(&app), 0.4, "used at once");
        app.world_mut().resource_mut::<ProjectSettings>().rendering.bloom_quality = EffectQuality::Off;
        app.update();
        assert_eq!(app.world().resource::<UserSettings>().applied().bloom_quality, EffectQuality::Off, "the effects too");
        app.world_mut().resource_mut::<ProjectSettings>().rendering.ambient_occlusion_quality = EffectQuality::High;
        app.update();
        assert_eq!(app.world().resource::<UserSettings>().applied().ambient_occlusion_quality, EffectQuality::High);
        app.world_mut().resource_mut::<ProjectSettings>().rendering.volumetric_fog_quality = EffectQuality::Low;
        app.update();
        assert_eq!(app.world().resource::<UserSettings>().applied().volumetric_fog_quality, EffectQuality::Low);
        app.world_mut().resource_mut::<ProjectSettings>().rendering.material_quality = MaterialQuality::Medium;
        app.update();
        assert_eq!(app.world().resource::<UserSettings>().applied().material_quality, MaterialQuality::Medium, "and the materials'");

        // Changed while playing: counts after Stop, once the copy from before
        // Play is back.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        app.world_mut().resource_mut::<ProjectSettings>().screen.vsync = false;
        app.update();
        assert!(app.world().resource::<UserSettings>().applied().vsync, "not while playing");
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        app.insert_resource(before);
        app.update();
        let applied = app.world().resource::<UserSettings>().applied().clone();
        assert!(!applied.vsync && applied.render_scale == 0.4, "{applied:?}");
    }

    #[test]
    fn every_window_mode_has_its_line() {
        for index in 0..3 {
            let mode = WindowMode::from_index(index).unwrap();
            assert!(WINDOW_MODES.iter().any(|(m, _)| *m == mode), "{mode:?}");
        }
        assert_eq!(window_mode_name(WindowMode::Fullscreen), "Full Screen");
    }

    /// The page's texts, drawn once in a headless egui.
    fn page_texts(rendering: &mut ProjectRendering, screen: &mut ProjectScreen) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| rendering_page(ui, rendering, screen));
            });
            texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        texts
    }

    #[test]
    fn the_page_shows_the_screen_textures_and_new_levels() {
        let (mut rendering, mut screen) = (ProjectRendering::default(), ProjectScreen { window_mode: WindowMode::Borderless, ..Default::default() });
        let texts = page_texts(&mut rendering, &mut screen);
        for row in [
            "LIGHTING",
            "Lighting Method",
            "Per-vertex lighting",
            "Shadow Quality",
            "Medium",
            "Tone Mapping",
            "Bloom Quality",
            "Ambient Occlusion Quality",
            "SCREEN",
            "Resolution",
            "Window Mode",
            "Borderless",
            "Frame Rate Limit",
            "No limit",
            "VSync",
            "Render Scale",
            "TEXTURES AND MODELS",
            "Sharp Textures",
            "Mipmaps",
            "PS2 Materials",
            "NEW LEVELS",
            "Colour Levels",
            "Dither",
        ] {
            assert!(texts.iter().any(|t| t == row), "{row} in {texts:?}");
        }
        assert_eq!((rendering, screen.window_mode), (ProjectRendering::default(), WindowMode::Borderless), "drawing changes nothing");

        let mut rendering = ProjectRendering {
            lighting_method: LightingMethod::PerPixel,
            shadow_quality: ShadowQuality::High,
            bloom_quality: EffectQuality::Low,
            ..Default::default()
        };
        let texts = page_texts(&mut rendering, &mut screen);
        assert!(texts.iter().any(|t| t == "Per-pixel lighting"), "the chosen method: {texts:?}");
        assert!(texts.iter().any(|t| t == "High"), "the chosen shadow quality: {texts:?}");
        assert!(texts.iter().any(|t| t == "Low"), "the chosen bloom quality: {texts:?}");
    }
}
