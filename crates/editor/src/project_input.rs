//! Project Settings > Input: the keys the game ships with (`project.ron`'s
//! `input`, the engine's [`ProjectInput`]), edited as in Unreal 5.8's input
//! settings and its mapping assets. Each context is a fold with its Name,
//! Priority and On at Start, then its actions, each action's keys under it: a
//! key box, the value it gives the action, a bin. A key box waits for a key when
//! clicked, as Unreal's key selector: the next key or mouse button pressed is its
//! key, Esc keeps the old one; while it waits the editor's own shortcuts are off
//! (it holds the keyboard) and a click anywhere is the key's. The arrow beside it
//! lists every key, the mouse's movement too (which can't be pressed).
//!
//! Each change goes to the window's copy of the settings, which saves it
//! (`project_settings`).

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    input_actions::{InputKey, MouseAxis, ALL_KEYS},
    project::{ProjectInput, ProjectInputContext, ProjectKeyBinding, PLAIN_PRESS},
};

use crate::{
    asset_picker::{dropdown_button, dropdown_menu},
    details::xyz,
    project_settings::{rows, setting, text_box, NAME_WIDTH},
    theme::{self, icons},
};

/// A key box: the place of its context and of its key in their lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBox {
    pub context: usize,
    pub binding: usize,
}

/// What was pressed while a key box waited.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// A key or mouse button, by the name the engine reads ("E", "MouseRight").
    Key(String),
    /// Esc: the box keeps its key.
    Cancel,
}

/// The key box waiting for a key, kept between frames in egui's memory
/// ([`load`](Self::load), [`store`](Self::store)). Each window has its own
/// (its `scope`): Project Settings > Input's key boxes, Preferences >
/// Shortcuts' (`shortcuts`).
#[derive(Clone, Debug)]
pub struct KeyCapture {
    /// The box waiting, if one is.
    pub waiting: Option<KeyBox>,
    /// What was pressed this frame, for the box waiting.
    pub heard: Option<Heard>,
    /// The box waiting was drawn this frame (one not drawn stops waiting).
    pub(crate) drawn: bool,
    /// A box asked to wait once it's drawn, by its context's and action's names
    /// (`--project-settings-listen Player/Jump`; for a shortcut, its name).
    pub(crate) asked: Option<(String, String)>,
    /// The box asked to wait is brought into view.
    pub(crate) scroll: bool,
    /// Whose boxes these are: the start of the ids it keeps in egui's memory.
    scope: &'static str,
}

/// The scope of Project Settings > Input's key boxes.
pub const PROJECT_INPUT: &str = "project input";

impl Default for KeyCapture {
    fn default() -> Self {
        Self::new(PROJECT_INPUT)
    }
}

fn asked_id(scope: &str) -> egui::Id {
    egui::Id::new(format!("{scope} asked to wait"))
}

impl KeyCapture {
    /// Nothing waiting, in `scope`.
    pub fn new(scope: &'static str) -> Self {
        Self { waiting: None, heard: None, drawn: false, asked: None, scroll: false, scope }
    }

    fn capture_id(&self) -> egui::Id {
        egui::Id::new(format!("{} key capture", self.scope))
    }

    /// The id of a key box of this scope.
    pub fn box_id(&self, at: KeyBox) -> egui::Id {
        egui::Id::new((format!("{} key", self.scope), at.context, at.binding))
    }

    /// Project Settings > Input's box that was waiting: [`Self::load_in`].
    pub fn load(ctx: &egui::Context) -> Self {
        Self::load_in(ctx, PROJECT_INPUT)
    }

    /// The box of `scope` that was waiting, unless the window wasn't drawn for
    /// a while (closed and opened again: nothing waits).
    pub fn load_in(ctx: &egui::Context, scope: &'static str) -> Self {
        let mut capture = Self::new(scope);
        let now = ctx.cumulative_pass_nr();
        let kept: Option<(KeyBox, u64)> = ctx.data(|d| d.get_temp(capture.capture_id()));
        capture.waiting = kept.filter(|(_, pass)| now <= pass + 2).map(|(at, _)| at);
        capture.asked = ctx.data(|d| d.get_temp(asked_id(scope)));
        capture
    }

    /// Stops the box waiting when the editor's window isn't focused, or when its
    /// focus changed this frame (`focus_changed`): the click that brings the
    /// window back mustn't be taken as its key (Unreal's key selector ends on
    /// losing the focus). The box gives back the keyboard.
    pub fn follow_focus(&mut self, ctx: &egui::Context, focus_changed: bool) {
        let Some(at) = self.waiting else { return };
        if focus_changed || !ctx.input(|i| i.focused) {
            self.waiting = None;
            ctx.memory_mut(|m| m.surrender_focus(self.box_id(at)));
        }
    }

    /// Keeps the box waiting for the next frame, while the window is shown;
    /// while one waits, a click anywhere is the key's, not the widget's under it.
    pub fn store(self, ctx: &egui::Context) {
        let waiting = self.waiting.filter(|_| self.drawn);
        let now = ctx.cumulative_pass_nr(); // not inside `data_mut`, which locks the context
        let (capture_id, asked_id) = (self.capture_id(), asked_id(self.scope));
        ctx.data_mut(|d| match waiting {
            Some(at) => d.insert_temp(capture_id, (at, now)),
            None => d.remove::<(KeyBox, u64)>(capture_id),
        });
        ctx.data_mut(|d| match self.asked {
            Some(asked) => d.insert_temp(asked_id, asked),
            None => d.remove::<(String, String)>(asked_id),
        });
        if waiting.is_some() {
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new(format!("{} click catcher", self.scope)))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| ui.allocate_rect(screen, egui::Sense::click_and_drag()));
        }
    }
}

/// `--project-settings-listen Player/Jump`: the first key box of the action Jump
/// in the context Player waits for a key once it's drawn.
pub fn ask_to_wait(ctx: &egui::Context, place: &str) {
    let (context, action) = place.split_once('/').unwrap_or((place, ""));
    ask_to_wait_in(ctx, PROJECT_INPUT, context, action);
}

/// A box of `scope` named by `first` and `second` waits for a key once it's drawn.
pub fn ask_to_wait_in(ctx: &egui::Context, scope: &str, first: &str, second: &str) {
    let asked = (first.trim().to_owned(), second.trim().to_owned());
    ctx.data_mut(|d| d.insert_temp(asked_id(scope), asked));
}

/// What a key box waiting would take from what was pressed this frame: Esc
/// gives up, else a key, else a mouse button (by the engine's name for it).
pub fn heard(keys: &ButtonInput<KeyCode>, buttons: &ButtonInput<MouseButton>) -> Option<Heard> {
    if keys.just_pressed(KeyCode::Escape) {
        return Some(Heard::Cancel);
    }
    let key = keys.get_just_pressed().find(|k| !matches!(k, KeyCode::Unidentified(_)));
    let key = key.map(|k| InputKey::Key(*k)).or_else(|| buttons.get_just_pressed().next().map(|b| InputKey::Mouse(*b)));
    key.map(|k| Heard::Key(k.name()))
}

/// Every key a key box's list offers, the mouse first: its movement (the
/// axes, which can't be pressed), its buttons, then the keyboard's keys.
fn mouse_keys() -> Vec<String> {
    let axes = [MouseAxis::XY, MouseAxis::X, MouseAxis::Y].map(InputKey::MouseAxis);
    let buttons = [MouseButton::Left, MouseButton::Right, MouseButton::Middle, MouseButton::Back, MouseButton::Forward]
        .map(InputKey::Mouse);
    axes.into_iter().chain(buttons).map(InputKey::name).collect()
}

fn keyboard_keys() -> Vec<String> {
    ALL_KEYS.iter().map(|k| InputKey::Key(*k).name()).collect()
}

/// The actions of `bindings` in the order they first come, each with the
/// places of its keys.
pub fn actions(bindings: &[ProjectKeyBinding]) -> Vec<(String, Vec<usize>)> {
    let mut found: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, binding) in bindings.iter().enumerate() {
        match found.iter_mut().find(|(name, _)| *name == binding.action) {
            Some((_, keys)) => keys.push(i),
            None => found.push((binding.action.clone(), vec![i])),
        }
    }
    found
}

/// `base`, or `base2`, `base3`... whichever `taken` doesn't have.
pub(crate) fn unique_name(base: &str, taken: &[&str]) -> String {
    (1..)
        .map(|n| if n == 1 { base.to_owned() } else { format!("{base}{n}") })
        .find(|name| !taken.contains(&name.as_str()))
        .unwrap_or_default()
}

/// Adds a context (on at start, priority 0, no keys) named NewContext, or
/// NewContext2...
pub fn add_context(input: &mut ProjectInput) {
    let taken: Vec<&str> = input.contexts.iter().map(|c| c.name.as_str()).collect();
    let name = unique_name("NewContext", &taken);
    input.contexts.push(ProjectInputContext { name, ..default() });
}

/// Adds an action without a key yet to `context`, named NewAction, or
/// NewAction2...
pub fn add_action(context: &mut ProjectInputContext) {
    let taken: Vec<&str> = context.bindings.iter().map(|b| b.action.as_str()).collect();
    let name = unique_name("NewAction", &taken);
    context.bindings.push(ProjectKeyBinding::new(&name, "", PLAIN_PRESS));
}

/// Adds a key (none yet, a plain press) to `action`, after its others.
pub fn add_key(context: &mut ProjectInputContext, action: &str) {
    let at = context.bindings.iter().rposition(|b| b.action == action).map_or(context.bindings.len(), |i| i + 1);
    context.bindings.insert(at, ProjectKeyBinding::new(action, "", PLAIN_PRESS));
}

/// Takes the key at `binding` off its action; an action's last key becomes
/// none instead, so the action stays listed (as Unreal's).
pub fn remove_key(context: &mut ProjectInputContext, binding: usize) {
    let Some(action) = context.bindings.get(binding).map(|b| b.action.clone()) else { return };
    if context.bindings.iter().filter(|b| b.action == action).count() > 1 {
        context.bindings.remove(binding);
    } else {
        context.bindings[binding] = ProjectKeyBinding::new(&action, "", PLAIN_PRESS);
    }
}

/// Renames the action `from` to `to` in each of its keys.
pub fn rename_action(context: &mut ProjectInputContext, from: &str, to: &str) {
    for binding in context.bindings.iter_mut().filter(|b| b.action == from) {
        binding.action = to.to_owned();
    }
}

/// The id of the name box of the `action`th action of the `context`th context.
pub fn action_name_id(context: usize, action: usize) -> egui::Id {
    egui::Id::new(("project input action", context, action))
}

/// The id of the key box of the `binding`th key of the `context`th context.
pub fn key_box_id(at: KeyBox) -> egui::Id {
    KeyCapture::default().box_id(at)
}

/// Width of a key box.
const KEY_WIDTH: f32 = 150.0;
/// Width of the arrow opening a key box's list.
const LIST_ARROW_WIDTH: f32 = 24.0;
/// Width of a key's value, its three boxes and their reset arrow.
const VALUE_WIDTH: f32 = 230.0;
/// Width of the reset arrow after a key's value.
const RESET_WIDTH: f32 = 16.0;

/// The Console Key's box (no context's).
pub const CONSOLE_KEY_BOX: KeyBox = KeyBox { context: usize::MAX, binding: 0 };

/// The Input page: the Console Key, a button adding a context, then each context.
pub fn input_page(ui: &mut egui::Ui, input: &mut ProjectInput, capture: &mut KeyCapture) {
    theme::menu_heading(ui, "CONSOLE");
    rows(ui, "project input console", |ui| {
        let default = ProjectInput::default();
        setting(
            ui,
            "Console Key",
            "Opens the game's console while playing, for commands such as stats fps (the editor's are in its Console \
             tab and status bar). None: the game has no console.",
            &mut input.console_key,
            &default.console_key,
            |ui, key| {
                key_box(ui, CONSOLE_KEY_BOX, key, capture);
            },
        );
    });
    ui.add_space(6.0);
    ui.separator();
    theme::menu_heading(ui, "CONTEXTS");
    let add = egui::Button::new(format!("{}  Add Context", icons::PLUS));
    if ui.add(add).on_hover_text("A new set of keys, which game code turns on and off by its name").clicked() {
        add_context(input);
    }
    ui.add_space(4.0);
    let mut remove = None;
    for (c, context) in input.contexts.iter_mut().enumerate() {
        let title = if context.name.trim().is_empty() { "(no name)" } else { context.name.as_str() };
        let title = egui::RichText::new(format!("{}  {title}", icons::KEYBOARD)).font(theme::bold(12.5));
        egui::CollapsingHeader::new(title).id_salt(("project input context", c)).default_open(true).icon(theme::tree_arrow).show(ui, |ui| {
            if context_rows(ui, c, context) {
                remove = Some(c);
            }
            ui.add_space(4.0);
            action_list(ui, c, context, capture);
        });
        ui.separator();
    }
    if let Some(c) = remove {
        input.contexts.remove(c);
    }
}

/// A context's Name (and its bin), Priority and On at Start; true when its bin
/// was clicked.
fn context_rows(ui: &mut egui::Ui, c: usize, context: &mut ProjectInputContext) -> bool {
    let default = ProjectInputContext::default();
    let mut remove = false;
    rows(ui, &format!("project input context rows {c}"), |ui| {
        ui.label("Name").on_hover_text("What game code calls it: input.add_context(\"Player\", 0).");
        ui.horizontal(|ui| {
            text_box(ui, egui::Id::new(("project input context name", c)), &mut context.name, "Name", 220.0);
            remove = theme::icon_button(ui, icons::TRASH, "Remove this context and its keys").clicked();
        });
        ui.end_row();
        let on = context.on_at_start;
        setting(
            ui,
            "Priority",
            "Where a key is in several contexts that are on, the one with the highest priority has it. Only \
             counts with On at Start: game code turning the context on gives its own.",
            &mut context.priority,
            &default.priority,
            |ui, priority| {
                let field = ui.add_enabled(on, egui::DragValue::new(priority).speed(0.1));
                if !on {
                    let _ = field.on_disabled_hover_text("Only counts with On at Start: game code turning it on gives its own.");
                }
            },
        );
        setting(
            ui,
            "On at Start",
            "On as play starts. Off: game code turns it on when it's needed (a menu's keys).",
            &mut context.on_at_start,
            &default.on_at_start,
            |ui, on| {
                ui.checkbox(on, "");
            },
        );
    });
    remove
}

/// The context's actions, each with its keys, and a button adding one.
fn action_list(ui: &mut egui::Ui, c: usize, context: &mut ProjectInputContext, capture: &mut KeyCapture) {
    theme::menu_heading(ui, "ACTIONS");
    let mut change: Option<Change> = None;
    for (a, (action, keys)) in actions(&context.bindings).into_iter().enumerate() {
        ui.horizontal(|ui| {
            let mut name = action.clone();
            if text_box(ui, action_name_id(c, a), &mut name, "Action", NAME_WIDTH) {
                change = Some(Change::Rename(action.clone(), name));
            }
            if theme::icon_button(ui, icons::PLUS, "Add a key to this action").clicked() {
                change = Some(Change::AddKey(action.clone()));
            }
            if theme::icon_button(ui, icons::TRASH, "Remove this action and its keys").clicked() {
                change = Some(Change::RemoveAction(action.clone()));
            }
        });
        if capture.asked.as_ref().is_some_and(|(asked_context, asked_action)| {
            *asked_context == context.name && *asked_action == action
        }) {
            capture.asked = None;
            capture.waiting = Some(KeyBox { context: c, binding: keys[0] });
            capture.scroll = true;
        }
        let only_one = keys.len() == 1;
        for b in keys {
            ui.horizontal(|ui| {
                ui.add_space(theme::INDENT);
                let binding = &mut context.bindings[b];
                key_box(ui, KeyBox { context: c, binding: b }, &mut binding.key, capture);
                key_value(ui, &mut binding.value);
                let nothing_to_remove = only_one && binding.key.is_empty() && binding.value == PLAIN_PRESS;
                let bin = ui.add_enabled_ui(!nothing_to_remove, |ui| theme::icon_button(ui, icons::TRASH, "Remove this key"));
                if bin.inner.clicked() {
                    change = Some(Change::RemoveKey(b));
                }
            });
        }
    }
    ui.add_space(2.0);
    if ui.button(format!("{}  Add Action", icons::PLUS)).on_hover_text("A new action without a key, read by its name in game code").clicked() {
        change = Some(Change::AddAction);
    }
    match change {
        Some(Change::Rename(from, to)) => rename_action(context, &from, &to),
        Some(Change::AddKey(action)) => add_key(context, &action),
        Some(Change::RemoveAction(action)) => context.bindings.retain(|b| b.action != action),
        Some(Change::RemoveKey(b)) => remove_key(context, b),
        Some(Change::AddAction) => add_action(context),
        None => {}
    }
}

/// A change to a context's list, made once it's drawn.
enum Change {
    Rename(String, String),
    AddKey(String),
    RemoveAction(String),
    RemoveKey(usize),
    AddAction,
}

/// A key box and the arrow of its list. Clicked, it waits for a key; while it
/// waits it holds the keyboard (the editor's shortcuts are off) and takes what
/// [`KeyCapture::heard`] says.
pub fn key_box(ui: &mut egui::Ui, at: KeyBox, key: &mut String, capture: &mut KeyCapture) -> egui::Response {
    let id = key_box_id(at);
    let mut waiting = capture.waiting == Some(at);
    let mut just_heard = false;
    if waiting {
        if let Some(heard) = capture.heard.take() {
            if let Heard::Key(name) = heard {
                *key = name;
            }
            capture.waiting = None;
            waiting = false;
            just_heard = true;
            ui.memory_mut(|m| m.surrender_focus(id));
        }
    }
    let size = egui::vec2(KEY_WIDTH, ui.spacing().interact_size.y);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let response = ui.interact(rect, id, egui::Sense::click());
    let known = InputKey::from_name(key.trim()).is_some();
    let (text, colour) = match () {
        _ if waiting => ("Press a key...".to_owned(), theme::ACCENT_LIGHT),
        _ if key.trim().is_empty() => ("None".to_owned(), theme::TEXT_DIM),
        _ if !known => (key.clone(), theme::WARNING),
        _ => (key.clone(), theme::TEXT),
    };
    if ui.is_rect_visible(rect) {
        let look = if waiting { &ui.visuals().widgets.open } else { ui.style().interact(&response) };
        let stroke = if waiting { egui::Stroke::new(1.0_f32, theme::ACCENT) } else { look.bg_stroke };
        let painter = ui.painter();
        painter.rect(rect, look.corner_radius, look.weak_bg_fill, stroke, egui::StrokeKind::Inside);
        let pad = ui.spacing().button_padding.x;
        let font = egui::TextStyle::Button.resolve(ui.style());
        let icon_at = egui::pos2(rect.left() + pad, rect.center().y);
        let icon_colour = if waiting { theme::ACCENT } else { theme::TEXT_DIM };
        painter.text(icon_at, egui::Align2::LEFT_CENTER, icons::KEYBOARD, font.clone(), icon_colour);
        let left = pad + 20.0;
        let galley = theme::fitted(ui, &text, font, colour, rect.width() - left - pad, 1);
        painter.galley(egui::pos2(rect.left() + left, rect.center().y - galley.size().y / 2.0), galley, colour);
    }
    let hint = if known || key.trim().is_empty() {
        "Click, then press the key or mouse button (Esc keeps this one). The arrow lists every key, the mouse's \
         movement too."
            .to_owned()
    } else {
        format!("No key is called \"{}\": the game leaves it out. Click, then press a key.", key.trim())
    };
    let response = response.on_hover_text(hint);
    if response.clicked() && !waiting && !just_heard {
        capture.waiting = Some(at);
        waiting = true;
    }
    if waiting {
        if std::mem::take(&mut capture.scroll) {
            response.scroll_to_me(Some(egui::Align::Center));
        }
        capture.drawn = true;
        response.request_focus();
        let all = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, all));
    }
    key_list(ui, id, key);
    response
}

/// The arrow beside a key box and its list of every key: None, the mouse, the
/// keyboard, the chosen one's radio button on.
fn key_list(ui: &mut egui::Ui, box_id: egui::Id, key: &mut String) {
    let popup = box_id.with("list");
    let button = dropdown_button(ui, popup, "", theme::TEXT, LIST_ARROW_WIDTH).on_hover_text("Choose from every key");
    let chosen = InputKey::from_name(key.trim());
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(180.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            if ui.radio(key.trim().is_empty(), "None").clicked() {
                key.clear();
                ui.memory_mut(|m| m.close_popup());
            }
            for (heading, names) in [("MOUSE", mouse_keys()), ("KEYBOARD", keyboard_keys())] {
                ui.add_space(4.0);
                theme::menu_heading(ui, heading);
                for name in names {
                    let on = chosen.is_some() && InputKey::from_name(&name) == chosen;
                    if ui.radio(on, &name).clicked() {
                        *key = name;
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
            }
        });
    });
}

/// What a key gives its action while held, x y z, with an arrow back to a
/// plain press.
fn key_value(ui: &mut egui::Ui, value: &mut [f32; 3]) {
    ui.label(egui::RichText::new("Value").color(theme::TEXT_DIM)).on_hover_text(
        "What the key adds to the action while it's held, X Y Z; for the mouse's movement, times how far it \
         moved. 1 0 0 is a plain press; -1 0 0 turns it the other way, 0 1 0 puts it on Y, 2 0 0 doubles it.",
    );
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(egui::vec2(VALUE_WIDTH, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        xyz(ui, value, 0.01, f32::MIN..=f32::MAX, "");
        // The arrow's place is kept when it's not there, so the bins line up.
        let size = egui::vec2(RESET_WIDTH, ui.spacing().interact_size.y);
        if *value != PLAIN_PRESS {
            let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
            let reset = ui.add_sized(size, egui::Button::new(arrow).frame(false));
            if reset.on_hover_text("Reset to Default: 1 0 0, a plain press").clicked() {
                *value = PLAIN_PRESS;
            }
        } else {
            ui.allocate_exact_size(size, egui::Sense::hover());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> ProjectInputContext {
        let binding = ProjectKeyBinding::new;
        ProjectInputContext {
            name: "Player".into(),
            bindings: vec![
                binding("Move", "W", [0.0, 1.0, 0.0]),
                binding("Jump", "Space", PLAIN_PRESS),
                binding("Move", "S", [0.0, -1.0, 0.0]),
            ],
            ..default()
        }
    }

    #[test]
    fn keys_are_listed_under_their_actions() {
        let found = actions(&context().bindings);
        assert_eq!(found, [("Move".to_owned(), vec![0, 2]), ("Jump".to_owned(), vec![1])]);
    }

    #[test]
    fn actions_and_keys_are_added_renamed_and_removed() {
        let mut player = context();
        add_key(&mut player, "Move");
        assert_eq!(player.bindings[3], ProjectKeyBinding::new("Move", "", PLAIN_PRESS), "after its last key");
        add_action(&mut player);
        add_action(&mut player);
        let names: Vec<_> = actions(&player.bindings).into_iter().map(|(a, _)| a).collect();
        assert_eq!(names, ["Move", "Jump", "NewAction", "NewAction2"]);

        rename_action(&mut player, "Move", "Walk");
        assert_eq!(player.bindings.iter().filter(|b| b.action == "Walk").count(), 3, "each of its keys");

        remove_key(&mut player, 0);
        assert_eq!(player.bindings[0].key, "Space", "W went");
        let jump = player.bindings.iter().position(|b| b.action == "Jump").unwrap();
        remove_key(&mut player, jump);
        assert_eq!(player.bindings[jump], ProjectKeyBinding::new("Jump", "", PLAIN_PRESS), "its last key: none, still listed");

        let mut input = ProjectInput { contexts: vec![player], ..default() };
        add_context(&mut input);
        add_context(&mut input);
        let names: Vec<_> = input.contexts.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Player", "NewContext", "NewContext2"]);
        assert!(input.contexts[1].on_at_start && input.contexts[1].bindings.is_empty());
    }

    #[test]
    fn a_waiting_box_hears_keys_buttons_and_esc() {
        let mut keys = ButtonInput::<KeyCode>::default();
        let mut buttons = ButtonInput::<MouseButton>::default();
        assert_eq!(heard(&keys, &buttons), None, "nothing pressed");
        keys.press(KeyCode::ShiftLeft);
        assert_eq!(heard(&keys, &buttons), Some(Heard::Key("Shift".into())));
        keys.clear();
        assert_eq!(heard(&keys, &buttons), None, "held, not pressed again");
        buttons.press(MouseButton::Right);
        assert_eq!(heard(&keys, &buttons), Some(Heard::Key("MouseRight".into())));
        keys.press(KeyCode::Escape);
        assert_eq!(heard(&keys, &buttons), Some(Heard::Cancel), "Esc gives up, whatever else");
    }

    #[test]
    fn every_key_in_the_list_is_one_the_engine_reads() {
        let all: Vec<String> = mouse_keys().into_iter().chain(keyboard_keys()).collect();
        for name in &all {
            assert!(InputKey::from_name(name).is_some(), "{name}");
        }
        for axis in ["MouseX", "MouseY", "MouseXY"] {
            assert!(all.iter().any(|n| n == axis), "{axis} can be chosen");
        }
        assert!(all.iter().any(|n| n == "Escape"), "Esc, which can't be pressed into a box");
    }

    /// Runs one pass of a key box in a headless egui.
    fn pass(ctx: &egui::Context, input: egui::RawInput, key: &mut String, capture: &mut KeyCapture) -> egui::Rect {
        let mut rect = egui::Rect::NOTHING;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                rect = key_box(ui, KeyBox { context: 0, binding: 0 }, key, capture).rect;
            });
        });
        rect
    }

    fn click_at(at: egui::Pos2, pressed: bool) -> egui::RawInput {
        let button = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        egui::RawInput { events: vec![egui::Event::PointerMoved(at), button], ..default() }
    }

    #[test]
    fn a_clicked_key_box_waits_holding_the_keys_then_takes_the_key() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let (mut key, mut capture) = ("E".to_owned(), KeyCapture::default());
        let rect = pass(&ctx, default(), &mut key, &mut capture);
        pass(&ctx, click_at(rect.center(), true), &mut key, &mut capture);
        pass(&ctx, click_at(rect.center(), false), &mut key, &mut capture);
        assert_eq!(capture.waiting, Some(KeyBox { context: 0, binding: 0 }), "clicked: waits");
        pass(&ctx, default(), &mut key, &mut capture);
        assert!(ctx.wants_keyboard_input(), "the editor's shortcuts are off while it waits");

        // Esc (to egui too) keeps the old key and lets the keys go.
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        capture.heard = Some(Heard::Cancel);
        pass(&ctx, egui::RawInput { events: vec![esc], ..default() }, &mut key, &mut capture);
        assert_eq!((key.as_str(), capture.waiting), ("E", None));
        pass(&ctx, default(), &mut key, &mut capture);
        assert!(!ctx.wants_keyboard_input(), "given back");

        // Clicked again, a mouse button pressed is its key.
        capture.waiting = Some(KeyBox { context: 0, binding: 0 });
        pass(&ctx, default(), &mut key, &mut capture);
        capture.heard = Some(Heard::Key("MouseRight".into()));
        pass(&ctx, default(), &mut key, &mut capture);
        assert_eq!((key.as_str(), capture.waiting), ("MouseRight", None));
    }

    #[test]
    fn a_box_not_drawn_stops_waiting() {
        let ctx = egui::Context::default();
        let mut capture = KeyCapture { waiting: Some(KeyBox { context: 0, binding: 1 }), ..default() };
        capture.drawn = true;
        let _ = ctx.run(default(), |ctx| capture.clone().store(ctx));
        assert!(KeyCapture::load(&ctx).waiting.is_some(), "kept while drawn");
        let _ = ctx.run(default(), |ctx| KeyCapture::load(ctx).store(ctx)); // not drawn this time
        assert!(KeyCapture::load(&ctx).waiting.is_none());
    }

    #[test]
    fn a_box_stops_waiting_when_the_window_loses_its_focus() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let at = KeyBox { context: 0, binding: 0 };
        let (mut key, mut capture) = ("E".to_owned(), KeyCapture { waiting: Some(at), ..default() });
        pass(&ctx, default(), &mut key, &mut capture);
        pass(&ctx, default(), &mut key, &mut capture);
        assert!(ctx.wants_keyboard_input(), "waiting");

        // Another window comes to the front, then a click brings the editor back.
        let away = egui::RawInput { focused: false, ..default() };
        let _ = ctx.run(away, |ctx| capture.follow_focus(ctx, true));
        assert_eq!(capture.waiting, None);
        capture.heard = Some(Heard::Key("MouseLeft".into()));
        pass(&ctx, default(), &mut key, &mut capture);
        assert_eq!(key, "E", "the click that brings the window back isn't its key");
        assert!(!ctx.wants_keyboard_input(), "the keyboard given back");

        // Focused again in the same frame as a click: stops waiting too.
        capture.waiting = Some(at);
        let _ = ctx.run(default(), |ctx| capture.follow_focus(ctx, true));
        assert_eq!(capture.waiting, None);
        // Nothing changed: it keeps waiting.
        capture.waiting = Some(at);
        let _ = ctx.run(default(), |ctx| capture.follow_focus(ctx, false));
        assert_eq!(capture.waiting, Some(at));
    }

    /// Draws the page once with `input`, giving its texts.
    fn page_texts(ctx: &egui::Context, events: Vec<egui::Event>, input: &mut ProjectInput) -> Vec<String> {
        let mut capture = KeyCapture::default();
        let output = ctx.run(egui::RawInput { events, ..default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| input_page(ui, input, &mut capture));
        });
        output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_page_shows_contexts_actions_and_keys() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut menu = ProjectInputContext { name: "Menu".into(), on_at_start: false, ..default() };
        add_action(&mut menu);
        let mut input = ProjectInput { contexts: vec![context(), menu], ..default() };
        let before = input.clone();
        let texts = page_texts(&ctx, vec![], &mut input);
        for text in ["Add Context", "Priority", "On at Start", "ACTIONS", "W", "Space", "None", "Value", "Add Action"] {
            assert!(texts.iter().any(|t| t.contains(text)), "{text} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t.ends_with("Player")) && texts.iter().any(|t| t.ends_with("Menu")), "{texts:?}");
        assert_eq!(input, before, "drawing changes nothing");
    }

    #[test]
    fn an_action_is_renamed_on_enter_not_at_each_key() {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut input = ProjectInput { contexts: vec![context()], ..default() };
        page_texts(&ctx, vec![], &mut input);
        ctx.memory_mut(|m| m.request_focus(action_name_id(0, 0)));
        page_texts(&ctx, vec![], &mut input);
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        page_texts(&ctx, vec![key(egui::Key::End), egui::Event::Text("Walk".into())], &mut input);
        assert_eq!(input.contexts[0].bindings[0].action, "Move", "still typing");
        page_texts(&ctx, vec![key(egui::Key::Enter)], &mut input);
        let renamed: Vec<_> = input.contexts[0].bindings.iter().map(|b| b.action.as_str()).collect();
        assert_eq!(renamed, ["MoveWalk", "Jump", "MoveWalk"]);
    }
}
