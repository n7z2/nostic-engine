//! The Console tab (Unreal 5.8's Output Log, rule 15's name): every line the engine,
//! the editor and the game said (`nos_engine::console::OutputLog`), with its time,
//! category and message, warnings and errors in their colours; a search box, the
//! Filters dropdown (Messages, Warnings, Errors and each category, check boxes),
//! Clear; lines chosen with a click (Ctrl to add one, Shift for those between) and
//! copied with Ctrl+C or the right-click menu. Along its bottom, and in the status bar,
//! the console's command line ([`command_line`]): Enter runs what's typed
//! (`ConsoleInput::run`), the commands whose names fit are listed above it while the
//! name is typed (Up and Down choose, Tab or a click fills it in), and with nothing to
//! list Up and Down go through the commands run before.
//!
//! The stats `stats fps` and `stats times` ask for are drawn over the viewport here
//! ([`draw_stats`]); Options > Show FPS is `stats fps`.
//!
//! For pictures: `--console-search "text"`, `--console-filter "warnings,errors"`
//! (the levels left shown) and `--console-type "sta"` (typed into the tab's line, which
//! has the keys); with `--open-tab Console` and the engine's `--run-commands`.

use std::collections::BTreeSet;

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    actor::LogLevel,
    console::{stat_lines, ConsoleCommands, ConsoleInput, LogLine, OutputLog, ShownStats, StatNumbers, StatRating},
    frame_timing::FrameTimes,
};

use crate::{
    theme::{self, icons},
    viewport::ViewportSettings,
};

/// The console's command line: what's typed, and where Up went to.
#[derive(Default)]
pub struct CommandLine {
    pub text: String,
    /// How far back in the history Up went (1: the last line run).
    back: usize,
    /// The command chosen in the list with Up and Down.
    chosen: Option<usize>,
    /// The list was under the mouse: kept while it's clicked.
    list_hovered: bool,
}

/// Which lines the Console shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ConsoleFilter {
    /// Words the line's message or category has, any case.
    pub search: String,
    pub messages: bool,
    pub warnings: bool,
    pub errors: bool,
    /// Categories left out.
    pub hidden: BTreeSet<String>,
}

impl Default for ConsoleFilter {
    fn default() -> Self {
        Self { search: String::new(), messages: true, warnings: true, errors: true, hidden: BTreeSet::new() }
    }
}

impl ConsoleFilter {
    /// Whether `line` is shown.
    pub fn shows(&self, line: &LogLine, search: &str) -> bool {
        let level = match line.level {
            LogLevel::Info => self.messages,
            LogLevel::Warning => self.warnings,
            LogLevel::Error => self.errors,
        };
        level
            && !self.hidden.contains(&line.category)
            && (search.is_empty() || line.message.to_lowercase().contains(search) || line.category.to_lowercase().contains(search))
    }
}

/// One row of the tab: a line of the log (by number) or one of its message's lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub number: u64,
    /// Which line of the message (0: the first, with the time and category).
    pub part: usize,
}

/// The rows of the lines `filter` shows, oldest first.
pub fn shown_rows(log: &OutputLog, filter: &ConsoleFilter) -> Vec<Row> {
    let mut rows = Vec::new();
    add_rows(&mut rows, log.lines().iter(), filter);
    rows
}

/// Adds the rows of those of `lines` that `filter` shows.
fn add_rows<'a>(rows: &mut Vec<Row>, lines: impl Iterator<Item = &'a LogLine>, filter: &ConsoleFilter) {
    let search = filter.search.trim().to_lowercase();
    for line in lines.filter(|line| filter.shows(line, &search)) {
        let parts = line.message.lines().count().max(1);
        rows.extend((0..parts).map(|part| Row { number: line.number, part }));
    }
}

/// The Console's state, kept while the editor runs.
#[derive(Resource, Default)]
pub struct ConsoleView {
    pub filter: ConsoleFilter,
    /// The lines chosen, by number, and the one a Shift+click goes from.
    selected: BTreeSet<u64>,
    anchor: Option<u64>,
    /// The rows worked out for the filter as it was, up to the line numbered
    /// `rows_to` (not counted).
    rows: Vec<Row>,
    rows_for: Option<ConsoleFilter>,
    rows_to: u64,
    /// The tab's command line and the status bar's.
    pub tab_line: CommandLine,
    pub bar_line: CommandLine,
    /// The tab's line is given the keys when next drawn (`--console-type`).
    focus_line: bool,
}

impl ConsoleView {
    /// Starts with what `--console-search` and `--console-filter` say.
    pub fn from_args(args: &[String]) -> Self {
        let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
        let mut view = Self::default();
        if let Some(search) = after("--console-search") {
            view.filter.search = search;
        }
        if let Some(levels) = after("--console-filter") {
            let has = |word: &str| levels.split(',').any(|l| l.trim().eq_ignore_ascii_case(word));
            view.filter.messages = has("messages");
            view.filter.warnings = has("warnings");
            view.filter.errors = has("errors");
        }
        if let Some(typed) = after("--console-type") {
            view.tab_line.text = typed;
            view.focus_line = true;
        }
        view
    }

    /// Brings the rows up to date: those of new lines added, those of lines let
    /// go of or cleared taken out; all again when the filter changed.
    fn update_rows(&mut self, log: &OutputLog) {
        if self.rows_for.as_ref() != Some(&self.filter) {
            self.rows = shown_rows(log, &self.filter);
            self.rows_for = Some(self.filter.clone());
        } else {
            let first = log.lines().front().map_or(log.next_number(), |l| l.number);
            let gone = self.rows.iter().take_while(|r| r.number < first).count();
            self.rows.drain(..gone);
            add_rows(&mut self.rows, log.since(self.rows_to), &self.filter);
        }
        self.rows_to = log.next_number();
    }

    /// Clicked on line `number` (with Ctrl: it's added or taken out; with Shift:
    /// those from the last one clicked to it, as `rows` shows them).
    pub fn click(&mut self, number: u64, ctrl: bool, shift: bool, rows: &[Row]) {
        match (self.anchor.filter(|_| shift), ctrl) {
            (Some(anchor), _) => {
                let place = |n: u64| rows.iter().position(|r| r.number == n);
                if let (Some(a), Some(b)) = (place(anchor), place(number)) {
                    let (a, b) = (a.min(b), a.max(b));
                    if !ctrl {
                        self.selected.clear();
                    }
                    self.selected.extend(rows[a..=b].iter().map(|r| r.number));
                }
            }
            (None, true) => {
                if !self.selected.remove(&number) {
                    self.selected.insert(number);
                }
                self.anchor = Some(number);
            }
            (None, false) => {
                self.selected = BTreeSet::from([number]);
                self.anchor = Some(number);
            }
        }
    }

    #[cfg(test)]
    fn selected(&self) -> &BTreeSet<u64> {
        &self.selected
    }
}

/// `seconds` since the program started as `m:ss.mmm` (`h:mm:ss.mmm` past an hour).
pub fn time_text(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, ms) = (millis / 3_600_000, millis / 60_000 % 60, millis / 1000 % 60, millis % 1000);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{ms:03}") } else { format!("{m}:{s:02}.{ms:03}") }
}

/// The lines numbered `numbers` as they're copied: one a line, `[time] category: message`.
pub fn copied_text(log: &OutputLog, numbers: impl IntoIterator<Item = u64>) -> String {
    let lines: Vec<String> = numbers
        .into_iter()
        .filter_map(|n| log.line(n))
        .map(|line| format!("[{}] {}: {}", time_text(line.seconds), line.category, line.message))
        .collect();
    lines.join("\n")
}

/// The colour of a line's message.
fn level_colour(level: LogLevel) -> egui::Color32 {
    match level {
        LogLevel::Info => theme::TEXT,
        LogLevel::Warning => theme::ACCENT,
        LogLevel::Error => theme::STOP,
    }
}

/// What a line's right-click menu was clicked for.
enum LineAction {
    /// The chosen lines, or this one if none is.
    Copy(u64),
    SelectAll,
    Clear,
}

const ROW_HEIGHT: f32 = 17.0;
const TIME_WIDTH: f32 = 72.0;
const CATEGORY_WIDTH: f32 = 96.0;

/// The Console tab.
pub fn console_tab(ui: &mut egui::Ui, world: &mut World) {
    world.resource_scope(|world, mut view: Mut<ConsoleView>| {
        world.resource_scope(|world, mut log: Mut<OutputLog>| {
            let commands = world.resource::<ConsoleCommands>();
            let history = world.resource::<ConsoleInput>().history().to_vec();
            let ran = draw_tab(ui, &mut view, &mut log, commands, &history);
            if let Some(line) = ran {
                world.resource_mut::<ConsoleInput>().run(&line);
            }
        });
    });
}

fn draw_tab(ui: &mut egui::Ui, view: &mut ConsoleView, log: &mut OutputLog, commands: &ConsoleCommands, history: &[String]) -> Option<String> {
    ui.add_space(4.0);
    let mut clear = false;
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        theme::search_field(ui, &mut view.filter.search, "Search the console", 240.0);
        let filter = &mut view.filter;
        ui.menu_button(format!("{}  Filters", icons::FUNNEL), |ui| {
            // Kept by the log as lines come in: nothing worked out while the menu is shut.
            let categories = log.categories();
            ui.set_min_width(200.0);
            theme::menu_heading(ui, "SHOW");
            ui.checkbox(&mut filter.messages, "Messages");
            ui.checkbox(&mut filter.warnings, "Warnings");
            ui.checkbox(&mut filter.errors, "Errors");
            ui.separator();
            theme::menu_heading(ui, "CATEGORIES");
            if ui.button("Show All").clicked() {
                filter.hidden.clear();
            }
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for category in categories.iter().chain(filter.hidden.clone().iter().filter(|c| !categories.contains(*c))) {
                    let mut on = !filter.hidden.contains(category);
                    if ui.checkbox(&mut on, category).changed() {
                        if on {
                            filter.hidden.remove(category);
                        } else {
                            filter.hidden.insert(category.clone());
                        }
                    }
                }
            });
        })
        .response
        .on_hover_text("Which lines are shown: by how bad they are and by category");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(6.0);
            if ui.button(format!("{}  Clear", icons::TRASH)).on_hover_text("Takes every line away").clicked() {
                clear = true;
            }
            view.update_rows(log);
            let count = view.rows.iter().filter(|r| r.part == 0).count();
            let shown = if count == log.lines().len() { format!("{count} lines") } else { format!("{count} of {} lines", log.lines().len()) };
            ui.label(egui::RichText::new(shown).color(theme::TEXT_DIM));
        });
    });
    ui.add_space(4.0);
    ui.separator();
    if clear {
        log.clear();
        view.selected.clear();
        view.anchor = None;
    }

    // The command line, along the bottom.
    let line_height = ui.spacing().interact_size.y + 10.0;
    let list_height = (ui.available_height() - line_height).max(ROW_HEIGHT);
    view.update_rows(log);
    // Put back below.
    let rows = std::mem::take(&mut view.rows);
    let mut clicked = None;
    let mut action = None;
    let list = egui::ScrollArea::vertical().id_salt("console lines").auto_shrink([false, false]).max_height(list_height).stick_to_bottom(true);
    let shown = list.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for row in &rows[range] {
            let Some(line) = log.line(row.number) else { continue };
            let size = egui::vec2(ui.available_width(), ROW_HEIGHT);
            let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
            let chosen = view.selected.contains(&row.number);
            let painter = ui.painter();
            if chosen {
                painter.rect_filled(rect, 0.0, theme::SELECTED);
            } else if response.hovered() {
                painter.rect_filled(rect, 0.0, theme::BG_HOVER);
            }
            let font = egui::FontId::monospace(11.5);
            let middle = rect.center().y;
            if row.part == 0 {
                painter.text(egui::pos2(rect.left() + 6.0, middle), egui::Align2::LEFT_CENTER, time_text(line.seconds), font.clone(), theme::TEXT_DIM);
                let colour = theme::ACCENT_LIGHT.gamma_multiply(0.75);
                let category = theme::fitted(ui, &line.category, font.clone(), colour, CATEGORY_WIDTH - 8.0, 1);
                painter.galley(egui::pos2(rect.left() + 6.0 + TIME_WIDTH, middle - category.size().y / 2.0), category, colour);
            }
            let text = line.message.lines().nth(row.part).unwrap_or_default();
            let at = egui::pos2(rect.left() + 6.0 + TIME_WIDTH + CATEGORY_WIDTH, middle);
            painter.text(at, egui::Align2::LEFT_CENTER, text, font, level_colour(line.level));
            if response.clicked() || (response.secondary_clicked() && !chosen) {
                clicked = Some(row.number);
            }
            response.context_menu(|ui| {
                if theme::menu_row(ui, icons::COPY, "Copy", "Ctrl+C", true).clicked() {
                    action = Some(LineAction::Copy(row.number));
                }
                if theme::menu_row(ui, icons::SELECTION_ALL, "Select All", "", true).clicked() {
                    action = Some(LineAction::SelectAll);
                }
                ui.separator();
                if theme::menu_row(ui, icons::TRASH, "Clear Console", "", true).clicked() {
                    action = Some(LineAction::Clear);
                }
            });
        }
    });
    if let Some(number) = clicked {
        let modifiers = ui.input(|i| i.modifiers);
        view.click(number, modifiers.command, modifiers.shift, &rows);
    }
    match action {
        Some(LineAction::Copy(number)) => {
            let numbers: Vec<u64> = if view.selected.is_empty() { vec![number] } else { view.selected.iter().copied().collect() };
            ui.ctx().copy_text(copied_text(log, numbers));
        }
        Some(LineAction::SelectAll) => view.selected = rows.iter().map(|r| r.number).collect(),
        Some(LineAction::Clear) => {
            log.clear();
            view.selected.clear();
            view.anchor = None;
        }
        None => {}
    }
    view.rows = rows;
    // Ctrl+C over the lines, while no field has the keys.
    let over = shown.inner_rect.contains(ui.input(|i| i.pointer.hover_pos()).unwrap_or(egui::Pos2::new(-1.0, -1.0)));
    let copy = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
    if copy && over && !view.selected.is_empty() && !ui.ctx().wants_keyboard_input() {
        ui.ctx().copy_text(copied_text(log, view.selected.iter().copied()));
    }

    ui.separator();
    let mut ran = None;
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(icons::TERMINAL_WINDOW).size(15.0).color(theme::TEXT_DIM));
        let id = egui::Id::new("console tab command line");
        if std::mem::take(&mut view.focus_line) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let width = ui.available_width() - 8.0;
        ran = command_line(ui, id, &mut view.tab_line, commands, history, width);
    });
    ran
}

/// How many commands the list above a command line shows.
const LISTED: usize = 8;

/// A command line, `width` wide: gives what's typed when Enter is pressed.
pub fn command_line(ui: &mut egui::Ui, id: egui::Id, line: &mut CommandLine, commands: &ConsoleCommands, history: &[String], width: f32) -> Option<String> {
    let focused = ui.memory(|m| m.has_focus(id));
    // While the command's name is typed: those that fit.
    let naming = !line.text.trim().is_empty() && !line.text.trim_start().contains(' ');
    let fits: Vec<(String, String)> = if naming {
        commands.matching(&line.text).into_iter().take(LISTED).map(|c| (c.name.clone(), c.help.clone())).collect()
    } else {
        Vec::new()
    };
    if line.chosen.is_some_and(|c| c >= fits.len()) {
        line.chosen = None;
    }
    if focused {
        let (up, down, tab) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
            )
        });
        if !fits.is_empty() {
            // The list is above: Up goes up it from the bottom.
            if up {
                line.chosen = Some(line.chosen.map_or(0, |c| (c + 1).min(fits.len() - 1)));
            }
            if down {
                line.chosen = line.chosen.and_then(|c| c.checked_sub(1));
            }
            if tab {
                line.text = format!("{} ", fits[line.chosen.unwrap_or(0)].0);
                line.chosen = None;
                set_cursor_to_end(ui, id, &line.text);
            }
        } else if up || down {
            line.back = if up { (line.back + 1).min(history.len()) } else { line.back.saturating_sub(1) };
            line.text = if line.back == 0 { String::new() } else { history[history.len() - line.back].clone() };
            set_cursor_to_end(ui, id, &line.text);
        }
    }
    let hint = format!("Console command ({})", if history.is_empty() { "help lists them" } else { "Up for the last" });
    let edit = egui::TextEdit::singleline(&mut line.text).id(id).hint_text(hint).desired_width(width).font(egui::TextStyle::Monospace);
    let response = ui.add(edit);
    let mut ran = None;
    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        if let Some(chosen) = line.chosen.and_then(|c| fits.get(c)) {
            line.text = chosen.0.clone();
        }
        let typed = std::mem::take(&mut line.text);
        line.back = 0;
        line.chosen = None;
        response.request_focus();
        if !typed.trim().is_empty() {
            ran = Some(typed.trim().to_owned());
        }
    }
    if response.changed() {
        line.back = 0;
    }
    // The list above the line.
    let shown = !fits.is_empty() && (focused || line.list_hovered) && ran.is_none();
    line.list_hovered = false;
    if shown {
        let area = egui::Area::new(id.with("fits"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(response.rect.left_top() - egui::vec2(0.0, 2.0));
        let picked = area
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .show(ui, |ui| {
                        ui.set_min_width(response.rect.width().min(520.0));
                        let mut picked = None;
                        // The first nearest the line.
                        for (i, (name, help)) in fits.iter().enumerate().rev() {
                            let lit = line.chosen == Some(i);
                            let row = ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(name).monospace().color(if lit { egui::Color32::WHITE } else { theme::TEXT }));
                                ui.add(egui::Label::new(egui::RichText::new(help).color(theme::TEXT_DIM)).truncate());
                            });
                            let row = ui.interact(row.response.rect, id.with(("fit", i)), egui::Sense::click());
                            if lit || row.hovered() {
                                ui.painter().rect_filled(row.rect.expand(2.0), 3.0, theme::BG_HOVER.gamma_multiply(0.6));
                            }
                            if row.clicked() {
                                picked = Some(name.clone());
                            }
                        }
                        picked
                    })
                    .inner
            });
        line.list_hovered = picked.response.contains_pointer();
        if let Some(name) = picked.inner {
            line.text = format!("{name} ");
            line.chosen = None;
            ui.memory_mut(|m| m.request_focus(id));
            set_cursor_to_end(ui, id, &line.text);
        }
    }
    ran
}

/// The text cursor after the last letter, as after typing.
fn set_cursor_to_end(ui: &egui::Ui, id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
        let end = egui::text::CCursor::new(text.chars().count());
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ui.ctx(), id);
    }
}

/// The status bar's command line: gives what was typed when Enter was pressed.
pub fn status_bar_line(ui: &mut egui::Ui, view: &mut ConsoleView, commands: &ConsoleCommands, history: &[String]) -> Option<String> {
    ui.label(egui::RichText::new(icons::TERMINAL_WINDOW).size(13.0).color(theme::TEXT_DIM));
    command_line(ui, egui::Id::new("status bar command line"), &mut view.bar_line, commands, history, 300.0)
}

/// The stats over the viewport, in its top right corner below `top`: gives where
/// they are. Nothing without frames or stats asked for.
pub fn draw_stats(ui: &egui::Ui, picture: egui::Rect, shown: &ShownStats, times: Option<&FrameTimes>, numbers: Option<&StatNumbers>) -> Option<egui::Rect> {
    let lines = stat_lines(shown, times?, &numbers.cloned().unwrap_or_default());
    if lines.is_empty() {
        return None;
    }
    let font = egui::FontId::monospace(12.0);
    let painter = ui.painter();
    let mut rect: Option<egui::Rect> = None;
    let mut at = picture.right_top() + egui::vec2(-10.0, 8.0);
    for line in lines {
        let colour = match line.rating {
            StatRating::Good => theme::GOOD,
            StatRating::Slow => theme::ACCENT,
            StatRating::TooSlow => theme::STOP,
            StatRating::Plain => theme::TEXT,
            StatRating::Heading => theme::TEXT_DIM,
        };
        let text = format!("{}  {}", line.name, line.value);
        let drawn = painter.text(at, egui::Align2::RIGHT_TOP, text.trim_end(), font.clone(), colour);
        rect = Some(rect.map_or(drawn, |r| r.union(drawn)));
        at.y = drawn.bottom() + 1.0;
    }
    rect
}

/// Options > Show FPS and `stats fps` are one: a change to either is the other's.
pub fn show_fps_is_stats_fps(mut settings: ResMut<ViewportSettings>, mut shown: ResMut<ShownStats>, mut was: Local<Option<(bool, bool)>>) {
    let now = (settings.show_fps, shown.fps);
    match *was {
        None if shown.fps != settings.show_fps => shown.fps = settings.show_fps,
        Some((setting, _)) if setting != now.0 => shown.fps = settings.show_fps,
        Some((_, stat)) if stat != now.1 && settings.show_fps != shown.fps => settings.show_fps = shown.fps,
        _ => {}
    }
    *was = Some((settings.show_fps, shown.fps));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> OutputLog {
        let mut log = OutputLog::default();
        log.push(1.5, LogLevel::Info, "sound", "Loaded hum.ogg");
        log.push(2.0, LogLevel::Warning, "game", "Door: no key\nset one in Properties");
        log.push(65.25, LogLevel::Error, "bake", "Bake failed");
        log.push(3725.0, LogLevel::Info, "console", "> stats fps");
        log
    }

    #[test]
    fn rows_are_the_lines_the_filter_shows_a_row_a_line_of_message() {
        let log = log();
        let all = shown_rows(&log, &ConsoleFilter::default());
        let rows: Vec<(u64, usize)> = all.iter().map(|r| (r.number, r.part)).collect();
        assert_eq!(rows, [(0, 0), (1, 0), (1, 1), (2, 0), (3, 0)]);
        let only = |filter: ConsoleFilter| shown_rows(&log, &filter).iter().filter(|r| r.part == 0).map(|r| r.number).collect::<Vec<_>>();
        assert_eq!(only(ConsoleFilter { messages: false, ..default() }), [1, 2]);
        assert_eq!(only(ConsoleFilter { warnings: false, errors: false, ..default() }), [0, 3]);
        assert_eq!(only(ConsoleFilter { search: " PROPERTIES ".into(), ..default() }), [1], "any case, in any line");
        assert_eq!(only(ConsoleFilter { search: "bak".into(), ..default() }), [2], "the category too");
        assert_eq!(only(ConsoleFilter { hidden: BTreeSet::from(["game".to_owned(), "console".to_owned()]), ..default() }), [0, 2]);
    }

    #[test]
    fn rows_follow_new_lines_and_lines_let_go_of() {
        let mut log = log();
        let mut view = ConsoleView::default();
        view.update_rows(&log);
        assert_eq!(view.rows.len(), 5);
        log.push(4.0, LogLevel::Info, "game", "one\ntwo");
        view.update_rows(&log);
        assert_eq!(view.rows, shown_rows(&log, &view.filter), "the new line's two rows added");
        view.filter.warnings = false;
        view.update_rows(&log);
        assert_eq!(view.rows, shown_rows(&log, &view.filter), "all again for another filter");
        log.clear();
        log.push(5.0, LogLevel::Error, "game", "after");
        view.update_rows(&log);
        assert_eq!(view.rows, [Row { number: 5, part: 0 }]);
    }

    #[test]
    fn lines_are_chosen_with_ctrl_and_shift_and_copied_with_their_time() {
        let log = log();
        let rows = shown_rows(&log, &ConsoleFilter::default());
        let mut view = ConsoleView::default();
        view.click(1, false, false, &rows);
        view.click(3, false, true, &rows);
        assert_eq!(view.selected().iter().copied().collect::<Vec<_>>(), [1, 2, 3]);
        view.click(2, true, false, &rows);
        assert_eq!(view.selected().iter().copied().collect::<Vec<_>>(), [1, 3], "Ctrl takes one out");
        view.click(0, false, false, &rows);
        assert_eq!(view.selected().iter().copied().collect::<Vec<_>>(), [0]);
        assert_eq!(
            copied_text(&log, [0, 1, 3]),
            "[0:01.500] sound: Loaded hum.ogg\n[0:02.000] game: Door: no key\nset one in Properties\n[1:02:05.000] console: > stats fps"
        );
        assert_eq!(time_text(65.25), "1:05.250");
    }

    #[test]
    fn pictures_set_the_search_filter_and_line() {
        let args: Vec<String> = ["editor", "--console-search", "door", "--console-filter", "Warnings,errors", "--console-type", "sta"].iter().map(|s| s.to_string()).collect();
        let view = ConsoleView::from_args(&args);
        assert_eq!(view.filter, ConsoleFilter { search: "door".into(), messages: false, ..default() });
        assert_eq!(view.tab_line.text, "sta");
        assert!(view.focus_line && !ConsoleView::from_args(&[]).focus_line, "nothing typed: the line isn't given the keys");
    }

    #[test]
    fn show_fps_and_stats_fps_are_one() {
        let mut app = App::new();
        app.insert_resource(ViewportSettings { show_fps: true, ..default() }).init_resource::<ShownStats>().add_systems(Update, show_fps_is_stats_fps);
        app.update();
        assert!(app.world().resource::<ShownStats>().fps, "the saved setting first");
        app.world_mut().resource_mut::<ShownStats>().fps = false;
        app.update();
        assert!(!app.world().resource::<ViewportSettings>().show_fps, "stats fps turned it off");
        app.world_mut().resource_mut::<ViewportSettings>().show_fps = true;
        app.update();
        assert!(app.world().resource::<ShownStats>().fps, "Options > Show FPS turned it on");
        app.update();
        assert!(app.world().resource::<ShownStats>().fps && app.world().resource::<ViewportSettings>().show_fps);
    }
}
