//! The status bar along the bottom, as Unreal 5.8's level editor's: on the left
//! the Asset Tray button (Ctrl+Space) and the console's command line (Unreal's Cmd
//! box: `console_tab::command_line`); on the right the unsaved count ("1 to
//! save", Unreal's "1 Unsaved"), which saves the level and the open data assets. Only what this editor can do is on it
//! ([EDITOR.md](../../../docs/roadmap/EDITOR.md) 1). What it used to say in
//! passing (saved, baked, errors) is now said by toasts (`toast`).
//!
//! What it showed and Unreal's doesn't moved: the open level's name to the
//! window's title (with a `*` while it has unsaved changes), the frame rate to
//! the viewport's Options > Show FPS (as Unreal's), the time the light took to
//! the Bake Lighting toast; Playing / Editing is the toolbar's Play or Stop.

use bevy::{prelude::*, window::PrimaryWindow};
use bevy_egui::egui;
use nos_engine::{prelude::*, project::ProjectSettings};

use crate::{
    history::EditorHistory,
    layout::EditorLayout,
    menu::{MenuCommand, MenuContext},
    theme::{self, icons},
    ui::STATUS_BAR_HEIGHT,
};

/// The editor window's own name.
pub const EDITOR_TITLE: &str = "Nostic Engine Editor";

/// What the status bar shows besides the Content Drawer.
pub struct StatusBar<'a> {
    /// The open level's name ("" before it has one).
    pub level: &'a str,
    /// The level has changes not saved.
    pub unsaved: bool,
}

/// The status bar's command line: its state, the commands and history it offers,
/// and what was typed when Enter was pressed.
pub struct BarConsole<'a> {
    pub view: &'a mut crate::console_tab::ConsoleView,
    pub commands: &'a nos_engine::console::ConsoleCommands,
    pub history: &'a [String],
    pub ran: Option<String>,
}

/// Unreal's unsaved count: how many (the level and open data assets), its tooltip, and
/// what saves them.
pub fn unsaved_item(level: &str, unsaved: bool, now: &MenuContext) -> (usize, String, MenuCommand) {
    let level = unsaved.then(|| format!("{} (level)", shown_level(level)));
    let data = now.data.unsaved.iter().map(|name| format!("{name} (data file)"));
    let names: Vec<String> = level.into_iter().chain(data).collect();
    let (save, them) = match now.data.unsaved.len() {
        0 => (MenuCommand::SaveLevel, "it"),
        1 if !unsaved => (MenuCommand::SaveAll, "it"),
        _ => (MenuCommand::SaveAll, "them"),
    };
    let tooltip = match save.why_not(now) {
        _ if names.is_empty() => "Nothing unsaved".to_owned(),
        Some(why) => format!("{}\n{why}", names.join("\n")),
        None if now.playing && unsaved => format!("{}\nClick to save the data files (the level not while playing): {}", names.join("\n"), save.tooltip(now)),
        None => format!("{}\nClick to save {them}: {}", names.join("\n"), save.tooltip(now)),
    };
    (names.len(), tooltip, save)
}

fn shown_level(level: &str) -> &str {
    if level.is_empty() { "Untitled" } else { level }
}

/// The window's title, as Unreal's: the level, `*` if it has unsaved changes,
/// the game's name (Project Settings > Description) and the editor.
pub fn window_title(level: &str, unsaved: bool, game: &str) -> String {
    let star = if unsaved { "*" } else { "" };
    format!("{}{star} - {game} - {EDITOR_TITLE}", shown_level(level))
}

/// Draws the status bar; gives the command its unsaved count was clicked for.
pub fn draw(ctx: &egui::Context, layout: &mut EditorLayout, now: &MenuContext, bar: &StatusBar, console: &mut BarConsole) -> Option<MenuCommand> {
    let mut clicked = None;
    egui::TopBottomPanel::bottom("status_bar")
        .exact_height(STATUS_BAR_HEIGHT)
        .frame(egui::Frame::default().fill(theme::BG_DARKEST).inner_margin(egui::Margin::symmetric(8, 3)))
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // The Asset Tray button (Unreal's Content Drawer).
                let open = layout.is_drawer_open();
                let drawer = egui::RichText::new(format!("{}  Asset Tray", icons::FOLDERS)).size(12.0);
                let hint = crate::shortcuts::with_keys(ui.ctx(), "Open the Asset Tray", crate::shortcuts::Command::AssetTray);
                let button = theme::toggle(ui, open, drawer, &hint);
                layout.set_drawer_button(button.rect);
                if button.clicked() {
                    layout.content_drawer();
                }
                ui.add_space(10.0);
                console.ran = crate::console_tab::status_bar_line(ui, console.view, console.commands, console.history);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Unreal's unsaved count, at the right end.
                    let (count, tooltip, save) = unsaved_item(bar.level, bar.unsaved, now);
                    let color = if count > 0 { theme::kind::LEVEL } else { theme::TEXT_DIM };
                    let text = egui::RichText::new(format!("{}  {count} to save", icons::FLOPPY_DISK)).size(12.0).color(color);
                    let enabled = count > 0 && save.why_not(now).is_none();
                    let button = egui::Button::new(text).fill(egui::Color32::TRANSPARENT);
                    let response = ui.add_enabled(enabled, button);
                    let response = if enabled { response.on_hover_text(tooltip) } else { response.on_disabled_hover_text(tooltip) };
                    if response.clicked() {
                        clicked = Some(save);
                    }
                });
            });
        });
    clicked
}

/// Keeps the window's title on the open level and the game's name.
pub fn update_window_title(
    current: Res<CurrentLevel>,
    history: Res<EditorHistory>,
    project: Res<ProjectSettings>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let title = window_title(&current.name, history.unsaved(), &project.name());
    for mut window in &mut windows {
        if window.title != title {
            window.title = title.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unsaved_count_says_what_is_unsaved_and_saves_it() {
        let editing = MenuContext::default();
        assert_eq!(unsaved_item("Apartment", false, &editing), (0, "Nothing unsaved".into(), MenuCommand::SaveLevel));
        assert_eq!(
            unsaved_item("Apartment", true, &editing),
            (1, "Apartment (level)\nClick to save it: Save Level (Ctrl+S)".into(), MenuCommand::SaveLevel)
        );
        let playing = MenuContext { playing: true, ..default() };
        assert_eq!(unsaved_item("", true, &playing), (1, "Untitled (level)\nNot while playing".into(), MenuCommand::SaveLevel));
        // Data assets too, all with Save All.
        let data = |unsaved: &[&str]| crate::data_assets::DataNow { unsaved: unsaved.iter().map(|name| name.to_string()).collect(), ..default() };
        let now = MenuContext { data: data(&["Tape"]), ..default() };
        let one = "Tape (data file)\nClick to save it: Save All (Ctrl+Shift+S)";
        assert_eq!(unsaved_item("Hall", false, &now), (1, one.into(), MenuCommand::SaveAll));
        let now = MenuContext { data: data(&["Tape", "Key"]), level_unsaved: true, ..default() };
        let all = "Hall (level)\nTape (data file)\nKey (data file)\nClick to save them: Save All (Ctrl+Shift+S)";
        assert_eq!(unsaved_item("Hall", true, &now), (3, all.into(), MenuCommand::SaveAll));
        assert!(unsaved_item("Hall", true, &MenuContext { playing: true, ..now }).1.contains("the level not while playing"));
    }

    #[test]
    fn the_window_title_names_the_level_and_marks_it_unsaved() {
        assert_eq!(window_title("Hall", false, "Game"), "Hall - Game - Nostic Engine Editor");
        assert_eq!(window_title("Hall", true, "Game"), "Hall* - Game - Nostic Engine Editor");
        assert_eq!(window_title("", false, "Game"), "Untitled - Game - Nostic Engine Editor");
    }
}
