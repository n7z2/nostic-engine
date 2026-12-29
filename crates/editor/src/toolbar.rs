//! The editor's top bar, our own layout (rule 15): one bar where Unreal 5.8 has
//! a menu row and a toolbar row. The menus on the left; in the middle the Play
//! group (Play, Simulate and Play's options while editing; Pause or Resume, Step, Detach or
//! Back to Player, Stop and the options while playing); on the right Save, Build (the game's C++:
//! Unreal's Compile button), Create (Unreal's Quick Add), Select (the mode
//! selector) and Export (Unreal's Platforms: Export Game, its settings). Only what
//! this editor can do is on it (what Unreal has and we don't yet:
//! [EDITOR.md](../../../docs/roadmap/EDITOR.md) 1).
//!
//! The buttons run the menus' commands ([`MenuCommand`]), so a button, its
//! menu line and its shortcut can't drift apart; their tooltips give the
//! command's name and shortcut, as Unreal's.

use bevy_egui::egui;
use nos_engine::export::BuildKind;

use crate::{
    menu::{self, MenuCommand, MenuContext},
    own_program::PlayIn,
    theme::{self, icons},
};

/// A button or dropdown of the top bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Save Level.
    Save,
    /// Build C++ (a spinner while it builds).
    Build,
    /// The mode selector (Unreal's "Selection Mode"; ours is Select).
    Mode,
    /// Create (Unreal's Quick Add): everything that can be put in the level
    /// without a file.
    Create,
    /// Export (Unreal's Platforms): Export Game and its settings.
    Export,
    Play,
    /// Play without a player, the editor's camera staying.
    Simulate,
    Stop,
    /// Pause, or Resume while the game is held.
    Pause,
    /// One frame of the held game.
    Step,
    /// Detach, or Back to Player while detached (Control Player while simulating).
    Detach,
    /// Play's options: the play modes.
    PlayOptions,
}

impl Tool {
    /// The command a button runs; `None` for a dropdown.
    pub fn command(self) -> Option<MenuCommand> {
        match self {
            Self::Save => Some(MenuCommand::SaveLevel),
            Self::Build => Some(MenuCommand::BuildCpp),
            Self::Play => Some(MenuCommand::Play),
            Self::Simulate => Some(MenuCommand::Simulate),
            Self::Stop => Some(MenuCommand::Stop),
            Self::Pause => Some(MenuCommand::Pause),
            Self::Step => Some(MenuCommand::Step),
            Self::Detach => Some(MenuCommand::Detach),
            Self::Mode | Self::Create | Self::Export | Self::PlayOptions => None,
        }
    }

    /// `--top-bar-menu select` (create, play-options): a dropdown by name.
    pub fn named(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "select" | "mode" => Some(Self::Mode),
            "create" | "add" => Some(Self::Create),
            "export" => Some(Self::Export),
            "play-options" | "play" => Some(Self::PlayOptions),
            _ => None,
        }
    }
}

/// The middle of the top bar: Play, Simulate and Play's options; while playing
/// Pause, Step, Detach and Stop in their place.
pub fn play_group(playing: bool) -> &'static [Tool] {
    if playing {
        &[Tool::Pause, Tool::Step, Tool::Detach, Tool::Stop, Tool::PlayOptions]
    } else {
        &[Tool::Play, Tool::Simulate, Tool::PlayOptions]
    }
}

/// The right of the top bar, from left to right.
pub const RIGHT_GROUP: [Tool; 5] = [Tool::Save, Tool::Build, Tool::Create, Tool::Mode, Tool::Export];

/// Every button and dropdown of the top bar from left to right (after the
/// menus): the Play group, then the right group.
#[cfg(test)]
pub fn tools(playing: bool) -> Vec<Tool> {
    play_group(playing).iter().copied().chain(RIGHT_GROUP).collect()
}

/// The editor's modes (Unreal's Selection, Landscape, Foliage...): only
/// Select so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorMode {
    #[default]
    Select,
}

impl EditorMode {
    pub const ALL: [Self; 1] = [Self::Select];

    pub fn name(self) -> &'static str {
        match self {
            Self::Select => "Select",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Select => icons::CURSOR,
        }
    }
}

/// A choice in a toolbar dropdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Mode(EditorMode),
    Play(PlayIn),
    /// Export's Game Build (Unreal: Platforms > Binary Configuration).
    Build(BuildKind),
}

/// A line of a toolbar dropdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// A section's name in grey capitals.
    Heading(&'static str),
    /// One of several, of which one is chosen: a radio button.
    Radio(Choice),
    /// A command, as a line of the menus (a line between it and radio buttons
    /// above it).
    Command(MenuCommand),
    /// The Create menu (`add::add_menu`).
    CreateMenu,
}

/// What a dropdown holds, as Unreal's.
pub fn dropdown(tool: Tool) -> Vec<Line> {
    match tool {
        Tool::Mode => EditorMode::ALL.map(|m| Line::Radio(Choice::Mode(m))).to_vec(),
        Tool::PlayOptions => {
            let mut lines = vec![Line::Heading("PLAY IN")];
            lines.extend(PlayIn::ALL.map(|m| Line::Radio(Choice::Play(m))));
            lines.push(Line::Command(MenuCommand::ResetGameWindow));
            lines
        }
        Tool::Create => vec![Line::CreateMenu],
        Tool::Export => {
            let mut lines = vec![Line::Command(MenuCommand::ExportGame), Line::Heading("GAME BUILD")];
            lines.extend(BuildKind::ALL.map(|kind| Line::Radio(Choice::Build(kind))));
            lines.push(Line::Command(MenuCommand::ExportSettings));
            lines
        }
        Tool::Save | Tool::Build | Tool::Play | Tool::Simulate | Tool::Stop | Tool::Pause | Tool::Step | Tool::Detach => Vec::new(),
    }
}

/// What's chosen in the toolbar's dropdowns.
#[derive(Clone, Copy, Debug, Default)]
pub struct ToolbarChoices {
    pub mode: EditorMode,
    /// Kept in Preferences.
    pub play_in: PlayIn,
    /// Kept in the project's settings (Project Settings > Export).
    pub build: BuildKind,
}

impl ToolbarChoices {
    fn is_chosen(&self, choice: Choice) -> bool {
        match choice {
            Choice::Mode(mode) => self.mode == mode,
            Choice::Play(place) => self.play_in == place,
            Choice::Build(kind) => self.build == kind,
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Mode(mode) => self.mode = mode,
            Choice::Play(place) => self.play_in = place,
            Choice::Build(kind) => self.build = kind,
        }
    }
}

/// Width and height of a button, so the Play group's width is known to centre it.
const BUTTON: egui::Vec2 = egui::vec2(34.0, 30.0);
const GAP: f32 = 2.0;

/// Draws the top bar at the top of the window; gives the command of a button
/// clicked. `menus` draws the menus (File, Edit...) on its left, in a `Ui` of
/// their own (the menus' bar: one open at a time). `quick_add` draws the Create
/// menu. `forced` opens a dropdown once, for `--top-bar-menu`.
pub fn draw(
    ctx: &egui::Context,
    now: &MenuContext,
    choices: &mut ToolbarChoices,
    menus: &mut dyn FnMut(&mut egui::Ui),
    quick_add: &mut dyn FnMut(&mut egui::Ui),
    forced: Option<Tool>,
) -> Option<MenuCommand> {
    let mut clicked = None;
    let mut dropdowns = Vec::new();
    egui::TopBottomPanel::top("top_bar")
        .frame(egui::Frame::default().fill(theme::BG_BAR).inner_margin(egui::Margin::symmetric(8, 3)))
        .show(ctx, |ui| {
            let whole = ui.max_rect();
            let row = egui::vec2(ui.available_width(), BUTTON.y);
            ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                // The menus, as egui's menu bar draws them (flat buttons).
                ui.scope(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(2.0, 0.0);
                    flat(ui);
                    menus(ui);
                });
                flat(ui);
                ui.spacing_mut().item_spacing.x = GAP;
                // The Play group in the middle of the bar, or after the menus
                // if the window is too narrow.
                let group = play_group(now.playing);
                let width = group.iter().map(|t| size(*t).x).sum::<f32>() + (group.len() as f32 - 1.0) * GAP;
                let start = (whole.center().x - width / 2.0).max(ui.cursor().left() + 16.0);
                ui.add_space(start - ui.cursor().left());
                for &tool in group {
                    draw_tool(ui, tool, now, choices, quick_add, &mut clicked, &mut dropdowns);
                }
                // The right group against the right edge, drawn from the right.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for tool in RIGHT_GROUP.into_iter().rev() {
                        if tool == Tool::Save {
                            ui.add_space(6.0);
                        }
                        draw_tool(ui, tool, now, choices, quick_add, &mut clicked, &mut dropdowns);
                    }
                });
            });
        });
    if let Some((parent, button)) = forced.and_then(|f| dropdowns.into_iter().find(|(t, _, _)| *t == f).map(|(_, p, b)| (p, b))) {
        menu::force_open(ctx, parent, &button);
    }
    clicked
}

/// The least size of a button (Play's options are narrow, as Unreal's).
fn size(tool: Tool) -> egui::Vec2 {
    if tool == Tool::PlayOptions { egui::vec2(22.0, BUTTON.y) } else { BUTTON }
}

/// Buttons without a frame until hovered, as Unreal's toolbar.
fn flat(ui: &mut egui::Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
    widgets.inactive.bg_stroke = egui::Stroke::NONE;
    widgets.hovered.bg_stroke = egui::Stroke::NONE;
    widgets.active.bg_stroke = egui::Stroke::NONE;
}

/// A line of text in the toolbar's dropdown buttons, centred on the icons.
fn format(size: f32, color: egui::Color32) -> egui::TextFormat {
    egui::TextFormat { valign: egui::Align::Center, ..egui::TextFormat::simple(egui::FontId::proportional(size), color) }
}

/// The filled icons of the Play group: Play's (and Resume's) green triangle and
/// Stop's red square, as Unreal's colours; Pause's two bars, Step's triangle
/// against a bar.
fn paint_play_icon(ui: &egui::Ui, command: MenuCommand, held: bool, rect: egui::Rect, enabled: bool) {
    let fade = |c: egui::Color32| if enabled { c } else { c.gamma_multiply(0.35) };
    let middle = rect.center();
    let triangle = |x: f32, half: f32, colour| {
        let corners = [(x, -half), (x + half * 1.75, 0.0), (x, half)];
        let corners = corners.map(|(x, y)| middle + egui::vec2(x, y)).to_vec();
        egui::Shape::convex_polygon(corners, fade(colour), egui::Stroke::NONE)
    };
    let block = |x: f32, size: egui::Vec2, colour| {
        egui::Shape::rect_filled(egui::Rect::from_center_size(middle + egui::vec2(x, 0.0), size), 1.0, fade(colour))
    };
    let bar = egui::vec2(4.0, 14.0);
    match command {
        MenuCommand::Pause if !held => {
            ui.painter().extend([block(-4.0, bar, theme::TEXT), block(4.0, bar, theme::TEXT)]);
        }
        MenuCommand::Step => {
            ui.painter().extend([triangle(-7.0, 6.0, theme::TEXT), block(6.0, egui::vec2(3.0, 12.0), theme::TEXT)]);
        }
        MenuCommand::Stop => {
            ui.painter().add(block(0.0, egui::vec2(13.0, 13.0), theme::STOP));
        }
        _ => {
            ui.painter().add(triangle(-6.0, 8.0, theme::PLAY));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tool(
    ui: &mut egui::Ui,
    tool: Tool,
    now: &MenuContext,
    choices: &mut ToolbarChoices,
    quick_add: &mut dyn FnMut(&mut egui::Ui),
    clicked: &mut Option<MenuCommand>,
    dropdowns: &mut Vec<(Tool, egui::Id, egui::Response)>,
) {
    if let Some(command) = tool.command() {
        let enabled = command.why_not(now).is_none();
        let painted = matches!(tool, Tool::Play | Tool::Stop | Tool::Pause | Tool::Step);
        let icon = if painted { "" } else { command.shown(now).1 };
        let button = egui::Button::new(egui::RichText::new(icon).size(19.0).color(theme::TEXT)).min_size(BUTTON);
        let building = tool == Tool::Build && now.building;
        // While building: a spinner where the hammer was, greyed (a second
        // click starts nothing; the tooltip says how to cancel).
        let button = if building { egui::Button::new("").min_size(BUTTON) } else { button };
        let response = ui.add_enabled(enabled, button);
        if painted {
            paint_play_icon(ui, command, now.held, response.rect, enabled);
        }
        if building {
            let spinner = egui::Rect::from_center_size(response.rect.center(), egui::vec2(16.0, 16.0));
            ui.put(spinner, egui::Spinner::new().size(16.0).color(theme::ACCENT));
        }
        let tip = command.tooltip(now);
        let response = if enabled { response.on_hover_text(tip) } else { response.on_disabled_hover_text(tip) };
        if response.clicked() {
            *clicked = Some(command);
        }
        return;
    }
    let caret = |text: &mut egui::text::LayoutJob| text.append(icons::CARET_DOWN, 4.0, format(10.0, theme::TEXT_DIM));
    let mut text = egui::text::LayoutJob::default();
    let big = |color| format(19.0, color);
    let (hint, enabled) = match tool {
        Tool::Mode => {
            text.append(choices.mode.icon(), 0.0, big(theme::TEXT));
            text.append(choices.mode.name(), 6.0, format(13.0, theme::TEXT));
            caret(&mut text);
            ("Choose the editor's mode", !now.playing)
        }
        Tool::Create => {
            text.append(icons::PLUS_SQUARE, 0.0, big(theme::PLAY));
            text.append("Create", 6.0, format(13.0, theme::TEXT));
            caret(&mut text);
            ("Create: put something in the level", !now.playing)
        }
        Tool::Export => {
            text.append(icons::PACKAGE, 0.0, big(theme::TEXT));
            text.append("Export", 6.0, format(13.0, theme::TEXT));
            caret(&mut text);
            ("Export: make the game into a folder to hand out", true)
        }
        _ => {
            text.append(icons::DOTS_THREE_VERTICAL, 0.0, big(theme::TEXT));
            ("Play options", true)
        }
    };
    let button = egui::Button::new(text).min_size(size(tool));
    let mut parent = ui.id();
    let shown = ui
        .add_enabled_ui(enabled, |ui| {
            // The menu's state is kept under the id of the `Ui` its button is in.
            parent = ui.id();
            egui::menu::menu_custom_button(ui, button, |ui| {
                let mut after_radios = false;
                for (i, line) in dropdown(tool).into_iter().enumerate() {
                    match line {
                        Line::Heading(text) => {
                            // A section after the lines above it.
                            if i > 0 {
                                ui.separator();
                            }
                            theme::menu_heading(ui, text);
                        }
                        Line::Radio(choice) => {
                            let clicked = match choice {
                                Choice::Mode(mode) => ui.radio(choices.is_chosen(choice), mode.name()).clicked(),
                                Choice::Play(place) => place.line(ui, choices.play_in),
                                Choice::Build(kind) => ui.radio(choices.is_chosen(choice), kind.name()).on_hover_text(build_hint(kind)).clicked(),
                            };
                            if clicked {
                                choices.choose(choice);
                                ui.close_menu();
                            }
                            after_radios = true;
                        }
                        Line::Command(command) => {
                            if std::mem::take(&mut after_radios) {
                                ui.separator();
                            }
                            if menu::command_line(ui, command, now) {
                                *clicked = Some(command);
                            }
                        }
                        Line::CreateMenu => quick_add(ui),
                    }
                }
            })
        })
        .inner;
    let response = if enabled { shown.response.on_hover_text(hint) } else { shown.response.on_disabled_hover_text("Not while playing") };
    dropdowns.push((tool, parent, response));
}

/// What Export's Game Build choice does, as its radio button's hint.
pub fn build_hint(kind: BuildKind) -> &'static str {
    match kind {
        BuildKind::Development => "The game's program beside the editor, and its C++ as Build C++ last made it: quick, to try the export out",
        BuildKind::Final => {
            "The game built to hand out first: its program optimised, its C++ in Release, no game console \
             (minutes the first time, then only what changed)"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_in_the_middle_and_save_create_select_export_on_the_right() {
        use Tool::*;
        assert_eq!(play_group(false), [Play, Simulate, PlayOptions]);
        assert_eq!(RIGHT_GROUP, [Save, Build, Create, Mode, Export]);
        assert_eq!(tools(false), [Play, Simulate, PlayOptions, Save, Build, Create, Mode, Export]);
        // While playing, Pause, Step, Detach and Stop stand where Play was; Play isn't there.
        assert_eq!(tools(true), [Pause, Step, Detach, Stop, PlayOptions, Save, Build, Create, Mode, Export]);
        assert_eq!(Tool::named("create"), Some(Create));
        assert_eq!(Tool::named("export"), Some(Export));
        assert_eq!(Tool::named("play-options"), Some(PlayOptions));
        assert_eq!(Tool::named("select"), Some(Mode));
        assert_eq!(Tool::named("mode"), Some(Mode), "its old name still works");
    }

    #[test]
    fn each_button_runs_its_command_from_the_menus_table() {
        assert_eq!(Tool::Save.command(), Some(MenuCommand::SaveLevel));
        assert_eq!(Tool::Play.command(), Some(MenuCommand::Play));
        assert_eq!(Tool::Stop.command(), Some(MenuCommand::Stop));
        assert_eq!(Tool::Build.command(), Some(MenuCommand::BuildCpp));
        assert_eq!((Tool::Pause.command(), Tool::Step.command()), (Some(MenuCommand::Pause), Some(MenuCommand::Step)));
        for tool in [Tool::Mode, Tool::Create, Tool::Export, Tool::PlayOptions] {
            assert_eq!(tool.command(), None, "{tool:?} is a dropdown");
            assert!(!dropdown(tool).is_empty());
        }
        // Each command is one of the table's, so it has its shortcut.
        for playing in [false, true] {
            for command in tools(playing).iter().filter_map(|t| t.command()) {
                assert!(MenuCommand::ALL.contains(&command));
                // Step ships without one (as Unreal's).
                assert_eq!(command.shortcut_text(&default()).is_empty(), command == MenuCommand::Step, "{command:?}");
            }
        }
    }

    #[test]
    fn tooltips_give_the_name_and_shortcut() {
        let editing = MenuContext::default();
        assert_eq!(MenuCommand::SaveLevel.tooltip(&editing), "Save Level (Ctrl+S)");
        assert_eq!(MenuCommand::Play.tooltip(&editing), "Play (Alt+P)");
        let elsewhere = MenuContext { play_in: PlayIn::OwnProgram, ..default() };
        assert_eq!(MenuCommand::Play.tooltip(&elsewhere), "Play In Its Own Program (Alt+P)");
        assert_eq!(MenuCommand::Simulate.tooltip(&editing), "Simulate (Alt+S)");
        let playing = MenuContext { playing: true, ..default() };
        assert_eq!(MenuCommand::Stop.tooltip(&playing), "Stop (Esc)");
        assert_eq!(MenuCommand::Pause.tooltip(&playing), "Pause (Pause)");
        assert_eq!(MenuCommand::Step.tooltip(&playing), "Step\nPause first: it then goes on a frame at a time");
        assert_eq!(MenuCommand::Detach.tooltip(&playing), "Detach (F8)");
        assert_eq!(MenuCommand::Detach.tooltip(&MenuContext { detached: true, ..playing.clone() }), "Back to Player (F8)");
        let simulating = MenuContext { detached: true, simulating: true, ..playing.clone() };
        assert_eq!(MenuCommand::Detach.tooltip(&simulating), "Control Player (F8)");
        assert_eq!(MenuCommand::SaveLevel.tooltip(&playing), "Save Level (Ctrl+S)\nNot while playing");
        let building = MenuContext { building: true, can_build: true, ..default() };
        assert_eq!(MenuCommand::BuildCpp.tooltip(&building), "Build C++ (Ctrl+Alt+F11)\nAlready building: Build > Cancel Build stops it");
    }

    #[test]
    fn play_modes_and_editor_modes_are_radio_buttons() {
        let play = dropdown(Tool::PlayOptions);
        assert_eq!(play[0], Line::Heading("PLAY IN"));
        for place in PlayIn::ALL {
            assert!(play.contains(&Line::Radio(Choice::Play(place))), "{place:?}");
        }
        assert_eq!(play[PlayIn::ALL.len() + 1..], [Line::Command(MenuCommand::ResetGameWindow)]);
        assert_eq!(dropdown(Tool::Mode), [Line::Radio(Choice::Mode(EditorMode::Select))]);
        // One is chosen, and choosing one is what's chosen.
        let mut choices = ToolbarChoices::default();
        assert!(choices.is_chosen(Choice::Play(PlayIn::Viewport)));
        assert!(choices.is_chosen(Choice::Mode(EditorMode::Select)));
        choices.choose(Choice::Play(PlayIn::OwnProgram));
        assert!(choices.is_chosen(Choice::Play(PlayIn::OwnProgram)) && !choices.is_chosen(Choice::Play(PlayIn::Viewport)));
        assert_eq!(dropdown(Tool::Create), [Line::CreateMenu]);
    }

    #[test]
    fn export_holds_export_game_and_its_settings_as_unreals_platforms() {
        assert_eq!(
            dropdown(Tool::Export),
            [
                Line::Command(MenuCommand::ExportGame),
                Line::Heading("GAME BUILD"),
                Line::Radio(Choice::Build(BuildKind::Development)),
                Line::Radio(Choice::Build(BuildKind::Final)),
                Line::Command(MenuCommand::ExportSettings),
            ]
        );
        // The game build is one of two, as Unreal's Binary Configuration.
        let mut choices = ToolbarChoices::default();
        assert!(choices.is_chosen(Choice::Build(BuildKind::Development)));
        choices.choose(Choice::Build(BuildKind::Final));
        assert!(choices.is_chosen(Choice::Build(BuildKind::Final)) && !choices.is_chosen(Choice::Build(BuildKind::Development)));
        assert!(build_hint(BuildKind::Final).contains("no game console"));
        assert_eq!(MenuCommand::ExportGame.label(), "Export Game...");
        assert_eq!(MenuCommand::ExportGame.tooltip(&MenuContext::default()), "Export Game...");
        let exporting = MenuContext { exporting: true, ..default() };
        assert_eq!(MenuCommand::ExportGame.why_not(&exporting), Some("Already exporting the game"));
        // The files as saved: while playing too.
        let playing = MenuContext { playing: true, ..default() };
        assert_eq!((MenuCommand::ExportGame.why_not(&playing), MenuCommand::ExportSettings.why_not(&playing)), (None, None));
    }

    #[test]
    fn stop_only_while_playing_and_play_only_while_editing() {
        let editing = MenuContext::default();
        let playing = MenuContext { playing: true, ..default() };
        assert!(!tools(false).contains(&Tool::Stop));
        assert!(!tools(true).contains(&Tool::Play));
        assert_eq!(MenuCommand::Stop.why_not(&editing), Some("Not playing"));
        assert_eq!(MenuCommand::Play.why_not(&playing), Some("Already playing"));
        assert_eq!(MenuCommand::Stop.why_not(&playing), None);
        assert_eq!(MenuCommand::Play.why_not(&editing), None);
    }

    fn default<T: Default>() -> T {
        T::default()
    }

    /// What the top bar draws in a window `width` wide: each text with its
    /// middle, Play's triangle's middle, and the bar's height.
    fn top_bar(width: f32, playing: bool) -> (Vec<(String, egui::Pos2)>, Option<egui::Pos2>, f32) {
        let ctx = egui::Context::default();
        let mut bar = 0.0;
        let mut frame = |time: f64| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0))),
                time: Some(time),
                ..Default::default()
            };
            let now = MenuContext { playing, ..default() };
            let mut choices = ToolbarChoices::default();
            let mut menus = |ui: &mut egui::Ui| {
                for menu in menu::Menu::ALL {
                    ui.menu_button(menu.name(), |_| {});
                }
            };
            ctx.run(input, |ctx| {
                draw(ctx, &now, &mut choices, &mut menus, &mut |_| {}, None);
                bar = ctx.available_rect().top();
            })
        };
        frame(0.0);
        let output = frame(0.1);
        let mut texts = Vec::new();
        let mut play = None;
        for shape in &output.shapes {
            match &shape.shape {
                egui::Shape::Text(t) => texts.push((t.galley.text().to_owned(), t.pos + t.galley.size() / 2.0)),
                egui::Shape::Path(path) if path.fill == theme::PLAY && path.closed => {
                    let sum = path.points.iter().fold(egui::Vec2::ZERO, |sum, p| sum + p.to_vec2());
                    play = Some((sum / path.points.len() as f32).to_pos2());
                }
                _ => {}
            }
        }
        (texts, play, bar)
    }

    /// Where the rightmost text holding `text` is across (the Select menu and
    /// the Select mode both say Select).
    fn x_of(texts: &[(String, egui::Pos2)], text: &str) -> f32 {
        let found = texts.iter().filter(|(t, _)| t.contains(text)).map(|(_, at)| at.x);
        found.max_by(f32::total_cmp).unwrap_or_else(|| panic!("{text} in {texts:?}"))
    }

    /// Where the menu called `name` is across.
    fn menu_x(texts: &[(String, egui::Pos2)], name: &str) -> f32 {
        texts.iter().find(|(t, _)| t == name).unwrap_or_else(|| panic!("{name} in {texts:?}")).1.x
    }

    #[test]
    fn one_top_bar_menus_left_play_in_the_middle_save_create_select_export_right() {
        let (texts, play, bar) = top_bar(1600.0, false);
        // One bar: the menus and the buttons in it, no second row.
        assert!(bar > 30.0 && bar < 44.0, "one bar {bar} high");
        for (text, at) in &texts {
            assert!(at.y > 0.0 && at.y < bar, "{text} in the bar ({at:?})");
        }
        // The menus on the left, in their order.
        let menus: Vec<f32> = menu::Menu::ALL.iter().map(|m| menu_x(&texts, m.name())).collect();
        assert!(menus.windows(2).all(|w| w[0] < w[1]), "{menus:?}");
        assert!(menus[0] < 60.0);
        // Play in the middle.
        let play = play.expect("Play's triangle");
        assert!((play.x - 800.0).abs() < 40.0, "Play at {play:?}");
        let simulate = x_of(&texts, MenuCommand::Simulate.icon());
        assert!(play.x < simulate && (simulate - 800.0).abs() < 20.0, "beside it: {simulate}");
        assert!(*menus.last().unwrap() < play.x);
        // Save, Build, Create, Select and Export on the right, in that order.
        let save = x_of(&texts, MenuCommand::SaveLevel.icon());
        let build = x_of(&texts, MenuCommand::BuildCpp.icon());
        let create = x_of(&texts, "Create");
        let select = x_of(&texts, "Select");
        let export = x_of(&texts, "Export");
        assert!(play.x < save && save < build && build < create && create < select && select < export, "{save} {build} {create} {select} {export}");
        assert!(export > 1500.0, "against the right edge: {export}");
        // While playing, Stop in Play's place and no Play.
        let (_, play, _) = top_bar(1600.0, true);
        assert!(play.is_none(), "Stop, not Play");
    }

    #[test]
    fn a_narrow_window_keeps_play_after_the_menus() {
        let (texts, play, _) = top_bar(700.0, false);
        let last_menu = menu_x(&texts, menu::Menu::ALL.last().unwrap().name());
        assert!(play.expect("Play").x > last_menu, "not over the menus");
    }
}
