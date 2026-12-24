//! Project Settings > Navigation: the size of the walker the levels' navigation
//! meshes are made for (`project.ron`'s `navigation`): how wide and tall, how high
//! a step it walks up, how steep a slope. As Unreal 5.8's Project Settings >
//! Navigation Mesh > Agents (Agent Radius, Agent Height, Agent Max Step Height,
//! Agent Max Slope). A change has the open level's mesh built again
//! (`nos_engine::nav::editing`). Then whether play builds each level's mesh itself
//! rather than starting with the one kept beside the level (Rebuild At Play;
//! Unreal: Navigation Mesh > Runtime Generation).
//!
//! Each change goes to the window's copy of the settings, which saves it
//! (`project_settings`).

use bevy_egui::egui;
use nos_engine::nav::ProjectNavigation;

use crate::{
    number_field,
    project_settings::{rows, setting},
    theme,
};

/// The Navigation page: the walker, then play.
pub fn navigation_page(ui: &mut egui::Ui, navigation: &mut ProjectNavigation) {
    let default = ProjectNavigation::default();
    theme::section(ui, "Walker", |ui| {
        ui.label(
            egui::RichText::new(
                "Where characters sent with nav.move_to can go: the mesh keeps this far from walls, under what's this \
                 low, and off what's steeper. A character's own size by default.",
            )
            .small()
            .color(theme::TEXT_DIM),
        );
        ui.add_space(2.0);
        rows(ui, "project navigation", |ui| {
            setting(
                ui,
                "Walker Radius",
                "How far from walls and edges the mesh keeps, 0.05 to 10 m: half the widest character's width.",
                &mut navigation.walker_radius,
                &default.walker_radius,
                |ui, radius| {
                    ui.add(number_field::number(ui, radius, 0.01, 0.05..=10.0, " m"));
                },
            );
            setting(
                ui,
                "Walker Height",
                "The room a character needs above the floor, 0.1 to 20 m: there's no mesh under what's lower.",
                &mut navigation.walker_height,
                &default.walker_height,
                |ui, height| {
                    ui.add(number_field::number(ui, height, 0.01, 0.1..=20.0, " m"));
                },
            );
            let most = navigation.walker_height;
            setting(
                ui,
                "Step Height",
                "The highest step walked up, at most the Walker Height: higher is a wall.",
                &mut navigation.step_height,
                &default.step_height,
                |ui, step| {
                    ui.add(number_field::number(ui, step, 0.01, 0.0..=most, " m"));
                },
            );
            setting(
                ui,
                "Max Slope",
                "The steepest slope walked on, 0 to 85 degrees: steeper is a wall.",
                &mut navigation.max_slope_degrees,
                &default.max_slope_degrees,
                |ui, slope| {
                    ui.add(number_field::number(ui, slope, 1.0, 0.0..=85.0, "°"));
                },
            );
        });
    });
    theme::section(ui, "Play", |ui| {
        rows(ui, "project navigation play", |ui| {
            setting(
                ui,
                "Rebuild At Play",
                "Play builds each level's mesh itself as it starts, instead of starting with the one the editor keeps \
                 beside the level: for a game whose classes move solid things in Begin Play. Characters wait for it.",
                &mut navigation.rebuild_at_play,
                &default.rebuild_at_play,
                |ui, on| {
                    ui.checkbox(on, "");
                },
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page's texts, drawn twice in a headless egui.
    fn page_texts(navigation: &mut ProjectNavigation) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut texts = Vec::new();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| navigation_page(ui, navigation));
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
    fn the_page_shows_the_walker_and_changes_nothing_by_itself() {
        let mut navigation = ProjectNavigation::default();
        let texts = page_texts(&mut navigation);
        for row in ["WALKER", "Walker Radius", "Walker Height", "Step Height", "Max Slope", "PLAY", "Rebuild At Play"] {
            assert!(texts.iter().any(|t| t == row), "{row} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t.contains("0.4") && t.contains('m')), "the radius: {texts:?}");
        assert_eq!(navigation, ProjectNavigation::default(), "drawing changes nothing");

        // A changed value shows, with its arrow back to the default.
        let mut navigation = ProjectNavigation { max_slope_degrees: 30.0, ..Default::default() };
        let texts = page_texts(&mut navigation);
        assert!(texts.iter().any(|t| t.contains("30")), "the slope: {texts:?}");
        assert!(texts.iter().any(|t| t == theme::icons::ARROW_COUNTER_CLOCKWISE), "Reset to Default: {texts:?}");
    }
}
