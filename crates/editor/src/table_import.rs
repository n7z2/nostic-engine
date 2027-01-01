//! A spreadsheet's CSV imported as a data table. Import (the button in Assets, a folder's
//! Import Here..., files dropped on the window) of a `.csv` asks in the **Import Data
//! Table** window which kind of data its rows are, showing what the CSV makes of that
//! kind and what it leaves out, then makes `Name.table.ron` in the folder. The CSV isn't
//! copied: where it is is kept for Reimport, which the Data Table tab does
//! (`table_tab::reimport`): by the table itself ([`DataTable::source`]) where the CSV is in
//! `assets/`, else in `.editor/` as the other imports' files are (a path on this person's
//! computer means nothing to another, and would go out with the game). (Unreal: importing
//! a CSV, the DataTable Options dialog and its row type; the CSV stays where it is.)
//!
//! - The kind chosen at first is the one whose fields the CSV's columns name most.
//! - Several CSVs are asked about one after the other.
//! - Its name is the CSV's, or with a number after it where that's taken (as a
//!   duplicate's, `Foes2`): Reimport is for reading a table's CSV again.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::actor::{DataRegistry, DataTable, TABLE_EXTENSION};

use crate::{
    content::{copy_name, join},
    theme::{self, icons},
    toast::ToastKind,
    ui::EditorState,
};

/// How many of what an import leaves out a toast lists.
const SAID: usize = 8;

/// A CSV being asked about.
pub struct Asked {
    /// Where it is.
    from: PathBuf,
    /// The folder of Assets it goes into.
    folder: String,
    /// Its text; why not, if it can't be read.
    read: Result<String, String>,
    /// The kind of data chosen for its rows.
    kind: String,
    /// What it makes of the kind it was last made as: the table and what it left out.
    made: Option<(String, Result<(DataTable, Vec<String>), String>)>,
}

/// The CSVs being imported.
#[derive(Default)]
pub struct CsvImports {
    asked: Vec<Asked>,
}

impl CsvImports {
    /// Its window is open.
    pub fn has_window(&self) -> bool {
        !self.asked.is_empty()
    }
}

/// Whether `path` is a CSV, to be imported as a data table.
pub fn is_csv(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("csv"))
}

/// Asks about each of `files` (CSVs) in its turn, to be made into tables in `folder`.
pub(crate) fn ask(world: &mut World, files: &[PathBuf], folder: &str) {
    for from in files {
        let read = std::fs::read(from).map_err(|e| e.to_string()).and_then(|bytes| {
            String::from_utf8(bytes).map_err(|_| "it isn't UTF-8 text: save it from the spreadsheet as \"CSV UTF-8\"".to_owned())
        });
        let kind = read.as_ref().ok().and_then(|text| likely_kind(world.get_resource(), text)).unwrap_or_default();
        let asked = Asked { from: from.clone(), folder: folder.to_owned(), read, kind, made: None };
        let imports = &mut world.resource_mut::<EditorState>().into_inner().importing.tables;
        if !imports.asked.iter().any(|other| other.from == asked.from) {
            imports.asked.push(asked);
        }
    }
}

/// The kind of data whose fields the first line of `csv` names most; the first by name of
/// those that name as many.
fn likely_kind(registry: Option<&DataRegistry>, csv: &str) -> Option<String> {
    let registry = registry?;
    let header = csv.lines().next().unwrap_or("");
    let named = |(name, kind): (&String, &nos_engine::actor::DataKind)| {
        let (_, problems) = DataTable::from_csv(header, name, kind).ok()?;
        let unknown = problems.iter().filter(|problem| problem.starts_with("Column")).count();
        let columns = header.split(',').count().saturating_sub(1);
        Some((columns.saturating_sub(unknown), name.clone()))
    };
    // The most named; of those, the first by name.
    registry.0.iter().filter_map(named).fold(None, |best: Option<(usize, String)>, one| match &best {
        Some((most, _)) if *most >= one.0 => best,
        _ => Some(one),
    }).map(|(_, name)| name)
}

/// Where the table of `asked` goes in `root`: the CSV's name in its folder, with a number
/// after it if that's taken.
fn table_path(root: &Path, asked: &Asked) -> String {
    let stem = asked.from.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let name = crate::import::clean_name(&format!("{stem}.{TABLE_EXTENSION}"));
    let path = join(&asked.folder, &name);
    let taken = |path: &str| root.join(path).exists();
    if taken(&path) { copy_name(&path, taken) } else { path }
}

/// The Import Data Table window of the first CSV asked about.
pub fn dialog(ctx: &egui::Context, world: &mut World, root: &Path) {
    if !world.resource::<EditorState>().importing.tables.has_window() {
        return;
    }
    let kinds: Vec<String> = world.get_resource::<DataRegistry>().map_or_else(Vec::new, |registry| registry.0.keys().cloned().collect());
    let mut imports = std::mem::take(&mut world.resource_mut::<EditorState>().into_inner().importing.tables);
    let asked = &mut imports.asked[0];
    if asked.made.as_ref().is_none_or(|(kind, _)| *kind != asked.kind) {
        let made = match (&asked.read, world.get_resource::<DataRegistry>().and_then(|registry| registry.0.get(&asked.kind))) {
            (Err(why), _) => Err(format!("It can't be read: {why}")),
            (Ok(_), None) => Err("Choose the kind of data its rows are.".to_owned()),
            (Ok(text), Some(kind)) => DataTable::from_csv(text, &asked.kind, kind),
        };
        asked.made = Some((asked.kind.clone(), made));
    }
    let to = table_path(root, asked);
    let (answer, kind) = window(ctx, asked, &kinds, &to);
    asked.kind = kind;
    match answer {
        None => {}
        Some(false) => drop(imports.asked.remove(0)),
        Some(true) => {
            let asked = imports.asked.remove(0);
            make(world, root, asked, &to);
        }
    }
    world.resource_mut::<EditorState>().importing.tables = imports;
}

/// Its window: gives whether to import it, once that's chosen, and the kind chosen.
fn window(ctx: &egui::Context, asked: &Asked, kinds: &[String], to: &str) -> (Option<bool>, String) {
    let (mut open, mut answer, mut chosen) = (true, None, asked.kind.clone());
    let made = asked.made.as_ref().map(|(_, made)| made);
    egui::Window::new("Import Data Table")
        // Over the Asset Tray too.
        .order(egui::Order::Foreground)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(460.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let name = asked.from.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            ui.label(egui::RichText::new(format!("{}  {name}", icons::FILE_CSV)).strong());
            ui.weak(format!("from {}", asked.from.display()));
            ui.add_space(6.0);
            egui::Grid::new("import table").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                ui.label("Row Kind").on_hover_text("The kind of data of each row: one the game declares (GameData, NOS_DATA)");
                ui.add_enabled_ui(!kinds.is_empty(), |ui| {
                    let shown = if chosen.is_empty() { "Choose...".to_owned() } else { chosen.clone() };
                    egui::ComboBox::from_id_salt("import table kind").width(240.0).selected_text(shown).show_ui(ui, |ui| {
                        for kind in kinds {
                            if ui.radio(chosen == *kind, kind).clicked() {
                                chosen = kind.clone();
                            }
                        }
                    });
                });
                ui.end_row();
                ui.label("Made As");
                ui.label(format!("{}  Assets/{to}", icons::TABLE));
                ui.end_row();
            });
            if kinds.is_empty() {
                note(ui, "The game has no kinds of data. Declare one in code (GameData, NOS_DATA) and build it first.", theme::WARNING);
            }
            ui.add_space(6.0);
            match made {
                Some(Ok((table, problems))) => {
                    let count = table.rows.len();
                    let names: Vec<&str> = table.rows.iter().take(6).map(|row| row.name.as_str()).collect();
                    let more = if count > names.len() { format!(", and {} more", count - names.len()) } else { String::new() };
                    ui.label(format!("{count} row{}{}{}{more}", if count == 1 { "" } else { "s" }, if count == 0 { "" } else { ": " }, names.join(", ")));
                    if problems.is_empty() {
                        note(ui, "Everything in it is read.", theme::TEXT_DIM);
                    } else {
                        ui.label(egui::RichText::new(format!("LEFT OUT ({})", problems.len())).font(theme::bold(11.0)).color(theme::TEXT_DIM));
                        egui::ScrollArea::vertical().id_salt("left out").max_height(160.0).show(ui, |ui| {
                            for problem in problems {
                                note(ui, &format!("{}  {problem}", icons::WARNING), theme::WARNING);
                            }
                        });
                    }
                }
                Some(Err(why)) => note(ui, why, theme::WARNING),
                None => {}
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can = matches!(made, Some(Ok(_)));
                let import = ui.add_enabled_ui(can, |ui| theme::tool_button(ui, "Import", theme::ACCENT_FILL, true)).inner;
                if import.on_hover_text("Makes the table; the CSV stays where it is, for Reimport").clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").on_hover_text("Nothing is imported").clicked() {
                    answer = Some(false);
                }
            });
        });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        answer = Some(false);
    }
    (answer, chosen)
}

fn note(ui: &mut egui::Ui, text: &str, colour: egui::Color32) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
}

/// Makes the table of `asked` at `to` in `root`, shown in Assets; says what was left out.
fn make(world: &mut World, root: &Path, asked: Asked, to: &str) {
    let Some((_, Ok((mut table, problems)))) = asked.made else { return };
    let inside = table.set_source(root, &asked.from);
    let saved = table.save(&root.join(to));
    if saved.is_ok() {
        // One from elsewhere: where it is stays on this computer, for Reimport.
        crate::import::remember_origin(world, to, (!inside).then_some(asked.from.as_path()));
    }
    let state = &mut *world.resource_mut::<EditorState>();
    match saved {
        Err(why) => drop(state.toasts.push(ToastKind::Fail, format!("Couldn't import {}", asked.from.display()), why)),
        Ok(()) => {
            state.content.look_again();
            state.content.reveal(to);
            let (kind, said) = match problems.len() {
                0 => (ToastKind::Success, String::new()),
                n => (ToastKind::Info, left_out(n, &problems)),
            };
            state.toasts.push(kind, format!("Imported {to}"), said);
        }
    }
}

/// What an import left out, for a toast: how many, and the first of them.
pub fn left_out(count: usize, problems: &[String]) -> String {
    let mut lines = vec![format!("{count} thing{} left out:", if count == 1 { "" } else { "s" })];
    lines.extend(problems.iter().take(SAID).cloned());
    if problems.len() > SAID {
        lines.push(format!("and {} more", problems.len() - SAID));
    }
    lines.join("\n")
}
