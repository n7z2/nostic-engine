//! Project Settings > Physics: the game's surface types (the engine's [`SurfaceTypes`],
//! kept in `surface_types.ron` beside `project.ron`), as Unreal 5.8's Project Settings >
//! Physics > Physical Surface: Default first, built in and greyed out, then the game's
//! own, each a name with a bin beside it, and Add Surface Type. A physics material's
//! Surface Type is chosen from them (`physics_material_tab`).
//!
//! Each change goes to the window's copy of the list, which saves it to its own file
//! (`project_settings`).

use bevy_egui::egui;
use nos_engine::physics::material::{SurfaceTypes, DEFAULT_SURFACE};

use crate::{
    project_collision::{name_is_free, refused_name_hint},
    project_input::unique_name,
    project_settings::{rows, text_box},
    theme::{self, icons},
};

/// Where the name a Name box refused is kept, to say why.
fn refused_id(row: usize) -> egui::Id {
    egui::Id::new(("surface type refused name", row))
}

/// Adds a surface type named NewSurface, NewSurface2...
pub fn add_surface(surfaces: &mut SurfaceTypes) {
    let mut taken: Vec<&str> = surfaces.names.iter().map(|name| name.trim()).collect();
    taken.push(DEFAULT_SURFACE);
    let name = unique_name("NewSurface", &taken);
    surfaces.names.push(name);
}

/// The names `row`'s can't be: the others', and Default.
fn taken_by_others(surfaces: &SurfaceTypes, row: usize) -> Vec<String> {
    let others = surfaces.names.iter().enumerate().filter(|(at, _)| *at != row).map(|(_, name)| name.trim().to_owned());
    others.chain([DEFAULT_SURFACE.to_owned()]).collect()
}

/// The Physics page: its Surface Types.
pub fn physics_page(ui: &mut egui::Ui, surfaces: &mut SurfaceTypes) {
    theme::section(ui, "Surface Types", |ui| {
        let about = "The kinds of surface a physics material can be (Wood, Metal, Carpet). Rays, hits and a \
                     character's floor tell game code the name, so footsteps and effects can follow the surface. \
                     Physics materials name one by its name: renamed or removed here, theirs stays as it was \
                     (said in the Console at Play).";
        ui.label(egui::RichText::new(about).small().color(theme::TEXT_DIM));
        ui.add_space(4.0);
        if ui.add(egui::Button::new(format!("{}  Add Surface Type", icons::PLUS))).on_hover_text("A new surface type, for physics materials' Surface Type").clicked() {
            add_surface(surfaces);
        }
        ui.add_space(4.0);
        let (mut renamed, mut remove) = (None, None);
        rows(ui, "surface types", |ui| {
            ui.label(egui::RichText::new(DEFAULT_SURFACE).color(theme::TEXT_DIM))
                .on_hover_text("What has no physics material, or one of no surface type of the game's");
            ui.label(egui::RichText::new("built in").small().color(theme::TEXT_DIM));
            ui.end_row();
            for (row, name) in surfaces.names.iter().enumerate() {
                ui.label(format!("Surface {}", row + 1)).on_hover_text("What physics materials and game code call it. Not the name of another.");
                ui.horizontal(|ui| {
                    let mut typed = name.clone();
                    if text_box(ui, egui::Id::new(("surface type name", row)), &mut typed, "Name", 220.0) {
                        if name_is_free(&taken_by_others(surfaces, row), &typed) {
                            renamed = Some((row, typed.trim().to_owned()));
                            ui.data_mut(|d| d.remove::<String>(refused_id(row)));
                        } else {
                            ui.data_mut(|d| d.insert_temp(refused_id(row), typed.trim().to_owned()));
                        }
                    }
                    if theme::icon_button(ui, icons::TRASH, "Remove this surface type").clicked() {
                        remove = Some(row);
                    }
                });
                ui.end_row();
                if let Some(refused) = ui.data(|d| d.get_temp::<String>(refused_id(row))) {
                    ui.label("");
                    ui.label(egui::RichText::new(refused_name_hint("surface type", &refused)).small().color(theme::WARNING));
                    ui.end_row();
                }
            }
        });
        if let Some((row, name)) = renamed {
            surfaces.names[row] = name;
        }
        if let Some(row) = remove {
            surfaces.names.remove(row);
            // The names refused from there on belong to other rows now.
            ui.data_mut(|d| (row..=surfaces.names.len()).for_each(|at| d.remove::<String>(refused_id(at))));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_type_added_has_a_name_of_its_own() {
        let mut surfaces = SurfaceTypes { names: vec!["NewSurface".into()] };
        add_surface(&mut surfaces);
        add_surface(&mut surfaces);
        assert_eq!(surfaces.names, ["NewSurface", "NewSurface2", "NewSurface3"]);
        let taken = taken_by_others(&surfaces, 1);
        assert!(!name_is_free(&taken, "NewSurface") && !name_is_free(&taken, " Default ") && !name_is_free(&taken, ""));
        assert!(name_is_free(&taken, "NewSurface2"), "its own name is free to it");
        assert!(name_is_free(&taken, "Wood"));
    }
}
