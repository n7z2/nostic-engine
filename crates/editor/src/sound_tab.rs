//! Sounds opened in the editor: the **Sound** tab, with the open ones in a strip at its top.
//! (Unreal: the Sound Wave editor, with its wave.)
//!
//! - On the left its wave, a lane per channel (`nos_engine::sound::wave`), made from its file
//!   on another thread, so a long one doesn't hold the editor up: fit (F), zoomed in time by
//!   the wheel where the mouse is, to the sample, moved by a drag with the right or middle
//!   button.
//! - A click or a drag puts the marker there: Play plays it from there, through the engine's
//!   mixer (`sound::play_from`), with the marker going along, round its loop region or once
//!   to its end. Where the editor has no sound (tests, hidden runs for pictures) nothing is
//!   heard. It stops when the tab closes or is hidden, when Play starts, and never plays
//!   while the game does.
//! - Its loop region on the band under the numbers: its ends dragged there or on the wave,
//!   all of it moved by its middle, a new one dragged where it has none. The same settings
//!   rows and undo as the Import Settings tab (`import_settings`) beside it, what it is
//!   (length, channels, rate, its file and what it takes in memory) and what uses it.
//! - Its subtitle lines under Subtitles (added, removed, their text, time and seconds), each
//!   drawn along the bottom of the wave for as long as it's shown.
//! - Nothing is made again while nothing changes: its wave when its file does, the lanes'
//!   columns when the view does.

use std::{path::Path, time::SystemTime};

use bevy::{
    prelude::*,
    tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task},
};
use bevy_egui::egui;
use nos_engine::{
    import::{ImportSettings, LoopRegion, SoundImport},
    sound::{
        self,
        wave::{SoundHeader, SoundWave},
        SoundPicker, SoundPlace, SoundSource, Voice,
    },
    EngineMode,
};

use crate::{
    content::{after_move, shown_name, ContentKind},
    details::{self, Files, Panel},
    details_view::DetailsViewOptions,
    import_settings::{self, Shown},
    layout::EditorTab,
    model_tab::{bytes, grouped},
    property_menu,
    references::{describe, is_in, referencers},
    shortcuts::{self, Command as Key},
    theme::{self, icons},
    ui::{assets_root, EditorState},
};

/// What part of it is shown, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    /// All of it, wherever the tab's size goes.
    fit: bool,
    /// At the left edge.
    start: f64,
    /// From the left edge to the right.
    span: f64,
}

impl Default for View {
    fn default() -> Self {
        Self { fit: true, start: 0.0, span: 1.0 }
    }
}

/// What a drag with the left button does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// Moves the marker: where it plays from.
    Marker,
    /// One end of the loop region.
    Start,
    End,
    /// All of it.
    Region,
    /// A new one, from here to the mouse.
    New { from: f64 },
}

/// What the left button was pressed on, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grab {
    drag: Drag,
    /// Where it was pressed, across the tab.
    x: f32,
    /// The loop region then: what's dragged moves from it by as much as the mouse did.
    was: Option<LoopRegion>,
    /// Moved further than a click (egui's): till then nothing but the marker changes.
    moved: bool,
}

/// A sound's file as it was looked at: its size and when it was written.
type Stamp = Option<(u64, SystemTime)>;

/// The lanes' columns, and what they're of: the view, the width, the wave.
struct Columns {
    of: (u64, u64, usize, u32),
    lanes: Vec<Vec<[f32; 2]>>,
}

/// A sound open in the tab.
struct OpenSound {
    settings: Shown,
    /// As its file was when it was last looked at.
    stamp: Stamp,
    /// When its file was last looked at, by the tab's clock.
    looked: f64,
    header: Option<SoundHeader>,
    wave: Option<SoundWave>,
    /// Goes up with each wave made.
    made: u32,
    /// A wave being made of its file as it was at the last look.
    making: Option<Task<Result<SoundWave, String>>>,
    /// Why its wave can't be made.
    failed: Option<String>,
    /// What used it as it was opened: a name and more about it.
    used_by: Vec<(String, String)>,
    view: View,
    /// Where it plays from, in seconds: where it was last clicked or dragged to.
    from: f64,
    /// Played round its loop region (all of it, if it has none), not once.
    looping: bool,
    drag: Option<Grab>,
    /// The right or middle button moves it.
    moving: bool,
    columns: Option<Columns>,
    /// Where its lanes, numbers and band were last drawn.
    drawn_at: egui::Rect,
}

/// The one sound played from the tab.
struct Preview {
    path: String,
    voice: Entity,
}

/// The sounds open in the editor.
#[derive(Default)]
pub struct OpenSounds {
    open: Vec<OpenSound>,
    /// The one shown, of `open`.
    shown: usize,
    search: String,
    /// The tab was clicked last: Undo, Redo and its keys are its own.
    focused: bool,
    preview: Option<Preview>,
}

/// The tab's own keys while it has them: not the level's then, nor the game's.
pub const KEYS: [Key; 1] = [Key::FocusSelected];

impl OpenSounds {
    fn shown(&self) -> Option<&OpenSound> {
        self.open.get(self.shown)
    }

    /// The sound the keys are for, while the tab has them.
    pub fn with_keys(&self) -> Option<&str> {
        self.shown().filter(|_| self.focused).map(|one| one.settings.path.as_str())
    }

    pub fn lose_keys(&mut self) {
        self.focused = false;
    }

    /// The import settings shown of the sound at `path`, if it's open.
    pub(crate) fn settings_of(&mut self, path: &str) -> Option<&mut Shown> {
        self.open.iter_mut().map(|one| &mut one.settings).find(|settings| settings.path == path)
    }
}

/// The tab isn't drawn: what was typed counts, what's dragged is dropped, what plays stops.
pub fn not_drawn(world: &mut World) {
    let_go(world, &assets_root());
    stop(world);
    let sounds = &mut world.resource_mut::<EditorState>().into_inner().sounds;
    sounds.focused = false;
    sounds.open.iter_mut().for_each(|one| (one.drag, one.moving) = (None, false));
}

/// The editor closes, or opens another level: what's typed and isn't written yet is kept.
pub fn keep_typed(world: &mut World) {
    let_go(world, &assets_root());
    stop(world);
}

fn let_go(world: &mut World, root: &Path) {
    let open = &mut world.resource_mut::<EditorState>().into_inner().sounds.open;
    let changed: Vec<_> = open.iter_mut().filter_map(|one| Some((one.settings.let_go()?, one.settings.path.clone()))).collect();
    for ((label, settings), path) in changed {
        import_settings::change(world, root, &path, label, &settings);
    }
}

/// Opens the sound at `path` in `assets/` in the Sound tab, or shows it if it's open.
pub fn open(world: &mut World, path: &str) {
    open_in(world, &assets_root(), path);
}

fn open_in(world: &mut World, root: &Path, path: &str) {
    let_go(world, root);
    if world.resource_mut::<EditorState>().sounds.settings_of(path).is_none() {
        if !matches!(ImportSettings::usual(path), Some(ImportSettings::Sound(_))) || !root.join(path).is_file() {
            world.resource_mut::<EditorState>().toasts.fail(format!("{path} isn't a sound that's there"));
            return;
        }
        let Some(settings) = Shown::read(root, path, 0.0) else { return };
        let used_by = referencers(world, root, path).iter().map(describe).collect();
        let one = OpenSound {
            settings,
            stamp: None,
            looked: f64::NEG_INFINITY,
            header: None,
            wave: None,
            made: 0,
            making: None,
            failed: None,
            used_by,
            view: default(),
            from: 0.0,
            looping: true,
            drag: None,
            moving: false,
            columns: None,
            drawn_at: egui::Rect::NOTHING,
        };
        world.resource_mut::<EditorState>().sounds.open.push(one);
    }
    // Another shown: what the one before played stops, as from the strip.
    if world.resource::<EditorState>().sounds.preview.as_ref().is_some_and(|preview| preview.path != path) {
        stop(world);
    }
    let state = &mut *world.resource_mut::<EditorState>();
    state.sounds.shown = state.sounds.open.iter().position(|one| one.settings.path == path).unwrap_or(0);
    // Shown, it has the keys.
    state.level_has_keys();
    state.content.lose_keys();
    state.sounds.focused = true;
    state.open_tab = Some(EditorTab::Sound);
}

fn close(world: &mut World, path: &str) {
    if world.resource::<EditorState>().sounds.preview.as_ref().is_some_and(|preview| preview.path == path) {
        stop(world);
    }
    let sounds = &mut world.resource_mut::<EditorState>().into_inner().sounds;
    let Some(at) = sounds.open.iter().position(|one| one.settings.path == path) else { return };
    sounds.open.remove(at);
    if sounds.shown > at || sounds.shown == sounds.open.len() {
        sounds.shown = sounds.shown.saturating_sub(1);
    }
}

/// After a file or folder was moved or renamed in Assets.
pub fn follow_move(world: &mut World, from: &str, to: &str) {
    stop(world);
    for one in &mut world.resource_mut::<EditorState>().sounds.open {
        if let Some(path) = after_move(&one.settings.path, from, to) {
            one.settings.path = path;
        }
    }
}

/// Closes those that were deleted: `path`, or in the folder `path`.
pub fn close_deleted(world: &mut World, path: &str) {
    let sounds = &world.resource::<EditorState>().sounds;
    let gone: Vec<String> = sounds.open.iter().map(|one| one.settings.path.clone()).filter(|one| is_in(one, path)).collect();
    gone.iter().for_each(|one| close(world, one));
}

/// For screenshots: the seconds shown (`--sound-view "1.5,2.5"`), and played from a time
/// (`--sound-play 0.4`, round its loop region; silent in a hidden run).
pub fn set_up(world: &mut World, view: Option<(f64, f64)>, play_from: Option<f64>) {
    let sounds = &mut world.resource_mut::<EditorState>().into_inner().sounds;
    let Some(one) = sounds.open.get_mut(sounds.shown) else { return };
    if let Some((start, end)) = view {
        one.view = View { fit: false, start, span: (end - start).max(1e-4) };
    }
    if let Some(from) = play_from {
        one.from = from.max(0.0);
        let path = one.settings.path.clone();
        play(world, &path, None);
    }
}

// ---------------------------------------------------------------------------
// Playing
// ---------------------------------------------------------------------------

/// Stops what the tab plays.
fn stop(world: &mut World) {
    if let Some(preview) = world.resource_mut::<EditorState>().sounds.preview.take() {
        // (Its track fades out in the mixer.)
        if world.get::<Voice>(preview.voice).is_some() {
            world.despawn(preview.voice);
        }
    }
}

/// Why the tab can't play now, if it can't.
fn why_not_play(world: &World) -> Option<&'static str> {
    if world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing) {
        return Some("Not while the game plays: Stop first");
    }
    let sound = world.contains_resource::<SoundPicker>() && world.contains_resource::<AssetServer>();
    (!sound).then_some("The editor has no sound here")
}

/// Plays the sound at `path` from `at` seconds (where its marker is if none), round its loop
/// region or once.
fn play(world: &mut World, path: &str, at: Option<f64>) {
    stop(world);
    if why_not_play(world).is_some() {
        return;
    }
    let sounds = &world.resource::<EditorState>().sounds;
    let Some(one) = sounds.open.iter().find(|one| one.settings.path == path) else { return };
    let source = SoundSource { sound: path.to_owned(), looping: one.looping, auto_play: false, attenuation: None, ..default() };
    let from = at.unwrap_or(one.from) as f32;
    if let Some(voice) = sound::play_from(world, source, SoundPlace::Everywhere, from) {
        world.resource_mut::<EditorState>().sounds.preview = Some(Preview { path: path.to_owned(), voice });
    }
}

/// Where what the tab plays of `path` is, in seconds, while it plays.
fn playing_at(world: &World, preview: Option<&Preview>, path: &str) -> Option<f64> {
    let preview = preview.filter(|preview| preview.path == path)?;
    world.get::<Voice>(preview.voice).map(|voice| f64::from(voice.time()))
}

// ---------------------------------------------------------------------------
// The tab
// ---------------------------------------------------------------------------

/// This panel's name for what's kept between frames (`property_menu`, `details_view`).
const PANEL: &str = "sound";

/// How wide the side with its settings is at first.
const SIDE: f32 = 330.0;

/// The numbers along the top, and the band of the loop region under them, in points.
const RULER: f32 = 18.0;
const BAND: f32 = 14.0;

/// How near an end of the loop region the mouse grabs it, in points.
const GRAB: f32 = 5.0;

/// The least a loop region is, in seconds (as its rows in Import Settings).
const LEAST: f64 = 0.001;

/// The fewest samples shown across.
const FEWEST: f64 = 8.0;

/// How often its file is looked at, in seconds.
const LOOK_EVERY: f64 = 0.5;

/// What the tab's own buttons do, after it's drawn.
enum Act {
    Show(usize),
    Close(String),
    Reveal,
    Reimport,
    StartOver,
    /// From that time, or the marker.
    Play(Option<f64>),
    Stop,
}

/// The Sound tab.
pub fn sound_tab(ui: &mut egui::Ui, world: &mut World) {
    tab_in(ui, world, &assets_root());
}

fn tab_in(ui: &mut egui::Ui, world: &mut World, root: &Path) {
    property_menu::start_frame_of(ui.ctx(), PANEL, || world.get_resource_mut::<bevy_egui::EguiClipboard>()?.get_text());
    // What it played is over (once, at its end), or stopped (Play started).
    let over = world.resource::<EditorState>().sounds.preview.as_ref().is_some_and(|preview| world.get::<Voice>(preview.voice).is_none());
    if over || why_not_play(world).is_some() {
        stop(world);
    }
    let mut sounds = std::mem::take(&mut world.resource_mut::<EditorState>().sounds);
    crate::data_assets::take_focus(ui, &mut sounds.focused);
    let (mut act, mut change) = (None, None);
    if sounds.open.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.weak("No sound is open.\nDouble-click one in Assets."));
    } else {
        act = strip(ui, &sounds);
        let (focused, shown) = (sounds.focused, sounds.shown);
        let one = &mut sounds.open[shown];
        let time = ui.input(|i| i.time);
        one.follow(root, time);
        world.resource_mut::<EditorState>().import_settings.look_again(root, &mut one.settings, time);
        let playing = playing_at(world, sounds.preview.as_ref(), &one.settings.path);
        let before = one.settings.now.clone();
        act = bar(ui, one, playing, why_not_play(world)).or(act);
        if import_settings::notices(ui, world, &one.settings) {
            act = Some(Act::StartOver);
        }
        let side = egui::SidePanel::right("sound_side").default_width(SIDE).width_range(220.0..=560.0);
        side.frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..egui::Margin::ZERO })).show_inside(ui, |ui| rows(ui, one, &mut sounds.search, world));
        let mut replay = false;
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(ui, |ui| replay = one.draw(ui, world, playing, focused));
        if replay && playing.is_some() {
            act = Some(Act::Play(None));
        }
        if playing.is_some() {
            ui.ctx().request_repaint(); // the marker goes on
        }
        let dragged = import_settings::is_dragging_in(ui);
        one.settings.hold(before, dragged);
        // Once it's let go of.
        let busy = dragged || import_settings::is_typing_in(ui) || ui.input(|i| i.pointer.any_down());
        change = if busy { None } else { one.settings.changed() };
    }
    let path = sounds.shown().map(|one| one.settings.path.clone()).unwrap_or_default();
    world.resource_mut::<EditorState>().sounds = sounds;
    if let Some((label, settings)) = change {
        import_settings::change(world, root, &path, label, &settings);
    }
    match act {
        Some(Act::Show(at)) => {
            stop(world);
            world.resource_mut::<EditorState>().sounds.shown = at;
        }
        Some(Act::Close(path)) => close(world, &path),
        Some(Act::Reveal) => world.resource_mut::<EditorState>().content.reveal(&path),
        Some(Act::Reimport) => crate::import::reimport_asset(world, &path),
        Some(Act::StartOver) => import_settings::start_over(world, root, &path),
        Some(Act::Play(at)) => play(world, &path, at),
        Some(Act::Stop) => stop(world),
        None => {}
    }
    if let Some(failed) = property_menu::end_frame(ui.ctx()) {
        world.resource_mut::<EditorState>().toasts.fail(failed);
    }
}

/// The open ones, the shown one lit.
fn strip(ui: &mut egui::Ui, sounds: &OpenSounds) -> Option<Act> {
    let mut act = None;
    ui.horizontal_wrapped(|ui| {
        for (at, one) in sounds.open.iter().enumerate() {
            let path = &one.settings.path;
            let name = format!("{}  {}", ContentKind::Sound.icon(), shown_name(path, Some(ContentKind::Sound)));
            let chip = theme::toggle(ui, at == sounds.shown, name, path);
            if chip.clicked() {
                act = Some(Act::Show(at));
            }
            if chip.middle_clicked() {
                act = Some(Act::Close(path.clone()));
            }
        }
    });
    act
}

/// What can be done with it: play, stop, loop; how it's shown.
fn bar(ui: &mut egui::Ui, one: &mut OpenSound, playing: Option<f64>, why_not: Option<&str>) -> Option<Act> {
    let mut act = None;
    theme::panel_bar(ui, |ui| {
        if theme::icon_button(ui, icons::X, "Close").clicked() {
            act = Some(Act::Close(one.settings.path.clone()));
        }
        if theme::icon_button(ui, icons::MAGNIFYING_GLASS, "Show in Assets").clicked() {
            act = Some(Act::Reveal);
        }
        if theme::icon_button(ui, icons::DOWNLOAD_SIMPLE, "Reimport: read its file again, from where it was imported if it's still there").clicked() {
            act = Some(Act::Reimport);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let (icon, hint, then) = match playing {
                Some(_) => (icons::STOP, "Stop", Act::Stop),
                None => (icons::PLAY, "Play from the marker: a click on the wave puts it there", Act::Play(None)),
            };
            let button = ui.add_enabled_ui(why_not.is_none(), |ui| switch(ui, playing.is_some(), egui::RichText::new(icon).size(15.0), hint)).inner;
            if button.on_disabled_hover_text(why_not.unwrap_or_default()).clicked() {
                act = Some(then);
            }
            let hint = "Loop: round its loop region, as where it loops in the game (all of it, if it has none). Off: once, to its end";
            if switch(ui, one.looping, egui::RichText::new(icons::REPEAT).size(15.0), hint).clicked() {
                one.looping ^= true;
                if playing.is_some() {
                    act = Some(Act::Play(playing)); // on from where it is; the marker stays
                }
            }
            ui.add_space(6.0);
            let at = playing.unwrap_or(one.from);
            let length = one.length().map_or_else(String::new, |length| format!(" / {}", seconds(length)));
            ui.label(egui::RichText::new(format!("{}{length}", seconds(at))).size(11.5).color(theme::TEXT)).on_hover_text("Where the marker is (where Play plays from, also when it's out of view), or where it plays; of how long it is");
            ui.separator();
            let fit = shortcuts::with_keys(ui.ctx(), "Fit: all of it", Key::FocusSelected);
            if switch(ui, one.view.fit, egui::RichText::new(icons::CORNERS_OUT).size(15.0), &fit).clicked() {
                one.view = View::default();
            }
            ui.add_space(6.0);
            // (Enough decimals for a few ms.)
            let decimals = ((-one.view.span.log10()).ceil() as i32 + 2).clamp(3, 6) as usize;
            let shown = match one.view.span {
                span if span >= 60.0 => format!("{} shown", seconds(span)),
                span => format!("{span:.decimals$} s shown"),
            };
            ui.label(egui::RichText::new(shown).size(11.5).color(theme::TEXT_DIM)).on_hover_text("Of its time: the wheel zooms, a drag with the right or middle button moves it");
            ui.separator();
            ui.add(egui::Label::new(egui::RichText::new(&one.settings.path).size(11.5).color(theme::TEXT_DIM)).truncate());
        });
    });
    act
}

/// One of the bar's switches: a button when it's off too, lit when it's on.
fn switch(ui: &mut egui::Ui, on: bool, text: impl Into<egui::RichText>, hint: &str) -> egui::Response {
    let colour = if on { egui::Color32::WHITE } else { theme::TEXT };
    let fill = if on { theme::SELECTED } else { ui.visuals().widgets.inactive.weak_bg_fill };
    ui.add(egui::Button::new(text.into().color(colour)).fill(fill)).on_hover_text(hint)
}

/// Seconds as the tab says them: to the millisecond, or minutes and seconds.
fn seconds(at: f64) -> String {
    match at {
        at if at >= 60.0 => format!("{}:{:06.3}", (at / 60.0).floor(), at % 60.0),
        at => format!("{at:.3} s"),
    }
}

/// Its settings, what it is and what uses it.
fn rows(ui: &mut egui::Ui, one: &mut OpenSound, search: &mut String, world: &mut World) {
    let mut options = world.get_resource_or_init::<DetailsViewOptions>().clone();
    let readable = one.settings.unreadable.is_none();
    let path = one.settings.path.clone();
    let mut sound = one.sound();
    let before = sound.clone();
    let length = one.length();
    ui.add_enabled_ui(readable, |ui| {
        ui.push_id(&path, |ui| {
            details::settings(ui, PANEL, search, &mut options, &Files::default(), &mut |panel: &mut Panel| {
                import_settings::sound_rows(panel, &mut sound, length);
                about(panel, one, &sound);
                used_by(panel, one);
                false
            })
        })
    });
    if sound != before {
        one.settings.now = ImportSettings::Sound(sound);
    }
    world.get_resource_or_init::<DetailsViewOptions>().set_if_neq(options);
}

/// How long it is, its channels and rate, its file and what it takes in memory (Unreal's
/// in its Details: Duration, Num Channels, Sample Rate, Resource Size).
fn about(panel: &mut Panel, one: &OpenSound, sound: &SoundImport) {
    panel.section("About", "length duration channels mono stereo rate hertz file memory size", |ui, _| {
        let line = |ui: &mut egui::Ui, name: &str, value: String, hint: &str| {
            ui.label(name).on_hover_text(hint);
            ui.add(egui::Label::new(egui::RichText::new(&value).color(theme::TEXT_DIM)).truncate()).on_hover_text(value);
            ui.end_row();
        };
        details::grid(ui, "about sound", |ui| {
            let reading = || "Reading…".to_owned();
            let rate = one.header.map(|header| header.rate).or(one.wave.as_ref().map(SoundWave::rate));
            let length = match (one.length(), rate) {
                (Some(length), Some(rate)) => format!("{}, {} samples", seconds(length), grouped((length * f64::from(rate)).round() as usize)),
                _ => reading(),
            };
            line(ui, "Length", length, "How long it is, played at its own speed");
            let channels = match one.header.map(|header| header.channels).or(one.wave.as_ref().map(|wave| wave.channels() as u16)) {
                Some(1) => "Mono".to_owned(),
                Some(_) => "Stereo".to_owned(),
                None => reading(),
            };
            line(ui, "Channels", channels, "One the same from both speakers, or one for each (in the level both come from where the sound is)");
            line(ui, "Rate", rate.map_or_else(reading, |rate| format!("{} Hz", grouped(rate as usize))), "Its samples a second");
            let disk = one.stamp.map(|(size, _)| size);
            if let Some(disk) = disk {
                line(ui, "File", bytes(disk), "Its file's size");
            }
            let memory = one.header.zip(disk).and_then(|(header, disk)| header.memory(sound.decoding, disk)).or(one.wave.as_ref().map(SoundWave::memory_unpacked));
            let hint = "What it takes in memory while it's used, unpacked as its settings say (Unpacked): all of it ready to be heard, or its file as it is";
            line(ui, "Memory", memory.map_or_else(reading, bytes), hint);
        });
    });
}

/// What used it as it was opened: levels, prefabs, data files, classes.
fn used_by(panel: &mut Panel, one: &OpenSound) {
    panel.section("Used By", "used referenced levels prefabs sounds", |ui, _| {
        if one.used_by.is_empty() {
            ui.weak("Nothing uses it");
        }
        for (name, about) in &one.used_by {
            ui.add(egui::Label::new(name).truncate()).on_hover_text(about);
        }
    });
}

// ---------------------------------------------------------------------------
// The wave
// ---------------------------------------------------------------------------

impl OpenSound {
    fn sound(&self) -> SoundImport {
        match &self.settings.now {
            ImportSettings::Sound(sound) => sound.clone(),
            _ => default(),
        }
    }

    /// How long it is, once that's known: as unpacked once its wave is made (a file may say
    /// otherwise in its header), till then as its header says.
    fn length(&self) -> Option<f64> {
        self.wave.as_ref().map(SoundWave::length).or(self.header.and_then(|header| header.length))
    }

    /// Takes the wave made by now, and has it made again, on another thread, when its file
    /// changed (looked at now and then): it's shown as it was until then.
    fn follow(&mut self, root: &Path, time: f64) {
        // (One written meanwhile is seen at the next look, and made then.)
        if let Some(done) = self.making.as_mut().and_then(|task| block_on(future::poll_once(task))) {
            self.making = None;
            match done {
                Ok(wave) => (self.wave, self.failed) = (Some(wave), None),
                Err(why) => (self.wave, self.failed) = (None, Some(why)),
            }
            self.made += 1;
        }
        if self.making.is_some() || time - self.looked < LOOK_EVERY {
            return;
        }
        self.looked = time;
        let full = root.join(&self.settings.path);
        let stamp = std::fs::metadata(&full).ok().and_then(|about| Some((about.len(), about.modified().ok()?)));
        if stamp == self.stamp && (self.wave.is_some() || self.failed.is_some()) {
            return;
        }
        self.stamp = stamp;
        self.header = SoundHeader::read(&full);
        // Read and unpacked there: a long one takes a while.
        let task = AsyncComputeTaskPool::get_or_init(default).spawn(async move { SoundWave::read(std::fs::read(&full).map_err(|why| why.to_string())?) });
        self.making = Some(task);
    }

    /// Draws its lanes where `ui` has room, with the numbers, the loop region and the
    /// marker, and takes the mouse and the keys there. Gives whether it's to be played
    /// again from the marker (it was moved while it plays).
    fn draw(&mut self, ui: &mut egui::Ui, world: &World, playing: Option<f64>, focused: bool) -> bool {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        self.drawn_at = rect;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::BG_THUMB);
        let say = |text: &str| _ = painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), theme::TEXT_DIM);
        let Some(length) = self.length().filter(|length| *length > 0.0) else {
            say(self.failed.as_deref().unwrap_or("Reading…"));
            return false;
        };
        let rate = self.header.map(|header| header.rate).or(self.wave.as_ref().map(SoundWave::rate)).unwrap_or(48_000);
        let fewest = FEWEST / f64::from(rate);
        if focused && !ui.ctx().wants_keyboard_input() && !game_has_keys(world) && shortcuts::keymap(ui.ctx()).consume(Key::FocusSelected, ui.ctx()) {
            self.view = View::default();
        }
        if self.view.fit {
            (self.view.start, self.view.span) = (0.0, length);
        }
        self.view.span = self.view.span.clamp(fewest.min(length), length);
        self.view.start = self.view.start.clamp(0.0, (length - self.view.span).max(0.0));
        let replay = self.mouse(ui, &response, rect, length, fewest);
        let scale = Scale::of(self.view, rect);
        let x = |at: f64| scale.x(at);
        let ruler = rect.with_max_y(rect.top() + RULER);
        let band = egui::Rect::from_min_max(egui::pos2(rect.left(), ruler.bottom()), egui::pos2(rect.right(), ruler.bottom() + BAND));
        let lanes = rect.with_min_y(band.bottom() + 2.0);
        self.numbers(&painter, ruler, length, scale);
        // The sound's own time, lighter than what's past its end.
        let own = egui::Rect::from_x_y_ranges(x(0.0).max(rect.left())..=x(length).min(rect.right()), lanes.y_range());
        painter.rect_filled(own, 0.0, theme::BG_PANEL);
        match &self.wave {
            Some(_) => self.lanes(&painter, lanes, length),
            None => _ = painter.text(lanes.center(), egui::Align2::CENTER_CENTER, self.failed.as_deref().unwrap_or("Making its wave…"), egui::FontId::proportional(13.0), theme::TEXT_DIM),
        }
        self.region(&painter, band, lanes, scale);
        self.lines(&painter, lanes, length, scale);
        // Where it plays from, and where it is.
        let marker = |at: f64, colour: egui::Color32, wide: f32| {
            let x = x(at);
            painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(wide, colour));
            let top = [(-5.0, 0.0), (5.0, 0.0), (0.0, 7.0)].map(|(x_off, y)| egui::pos2(x + x_off, rect.top() + y));
            painter.add(egui::Shape::convex_polygon(top.to_vec(), colour, egui::Stroke::NONE));
        };
        if let Some(at) = playing {
            marker(self.from, theme::PLAYHEAD.gamma_multiply(0.65), 1.0);
            marker(at, theme::PLAYHEAD, 1.5);
        } else {
            marker(self.from, theme::PLAYHEAD, 1.5);
        }
        replay
    }

    /// The left button puts the marker where it's pressed and dragged, or drags the loop
    /// region; the right or middle one moves the time shown, the wheel zooms where the mouse
    /// is. Gives whether the marker was let go of somewhere.
    fn mouse(&mut self, ui: &egui::Ui, response: &egui::Response, rect: egui::Rect, length: f64, fewest: f64) -> bool {
        let scale = Scale::of(self.view, rect);
        let (x, at_x) = (|at: f64| scale.x(at), |x: f32| scale.at(x));
        let mut sound = self.sound();
        let editable = self.settings.unreadable.is_none();
        let band = rect.top() + RULER..=rect.top() + RULER + BAND;
        let pressed = response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        if let (true, Some(at), None) = (pressed, ui.input(|i| i.pointer.press_origin()), self.drag) {
            let near = |end: f64| (x(end) - at.x).abs() <= GRAB;
            let drag = match sound.loop_region {
                Some(region) if editable && near(region.end) => Drag::End,
                Some(region) if editable && near(region.start) => Drag::Start,
                Some(region) if editable && band.contains(&at.y) && (region.start..region.end).contains(&at_x(at.x)) => Drag::Region,
                _ if editable && band.contains(&at.y) => Drag::New { from: at_x(at.x).clamp(0.0, length) },
                _ => Drag::Marker,
            };
            self.drag = Some(Grab { drag, x: at.x, was: sound.loop_region, moved: false });
        }
        let mut let_go = false;
        if let (Some(mut grab), Some(mouse)) = (self.drag, ui.input(|i| i.pointer.interact_pos())) {
            grab.moved |= ui.input(|i| i.pointer.is_decidedly_dragging());
            let at = at_x(mouse.x).clamp(0.0, length);
            // By as much as the mouse moved: nothing where it didn't.
            let moved = f64::from(mouse.x - grab.x) / f64::from(rect.width().max(1.0)) * self.view.span;
            sound.loop_region = match (grab.drag, grab.was) {
                (Drag::Marker, _) => {
                    self.from = at;
                    sound.loop_region
                }
                (_, was) if !grab.moved || moved == 0.0 && !matches!(grab.drag, Drag::New { .. }) => was,
                (Drag::Start, Some(was)) => Some(LoopRegion { start: (was.start + moved).clamp(0.0, (was.end - LEAST).max(0.0)), ..was }),
                (Drag::End, Some(was)) => Some(LoopRegion { end: (was.end + moved).clamp(was.start + LEAST, length.max(was.start + LEAST)), ..was }),
                (Drag::Region, Some(was)) => {
                    // As long as it was, within the sound where it can be.
                    let moved = moved.clamp(-was.start, (length - was.end).max(0.0));
                    Some(LoopRegion { start: was.start + moved, end: was.end + moved })
                }
                (Drag::New { from }, _) if (at - from).abs() >= LEAST => Some(LoopRegion { start: from.min(at), end: from.max(at) }),
                (_, was) => was,
            };
            if ui.input(|i| i.pointer.primary_down()) {
                self.drag = Some(grab);
            } else {
                // Only clicked, wherever: the marker goes there.
                if !grab.moved && grab.drag != Drag::Marker {
                    self.from = at_x(grab.x).clamp(0.0, length);
                }
                let_go = grab.drag == Drag::Marker || !grab.moved;
                self.drag = None;
            }
        }
        if sound != self.sound() {
            self.settings.now = ImportSettings::Sound(sound);
        }
        // The time shown.
        if response.drag_started_by(egui::PointerButton::Secondary) || response.drag_started_by(egui::PointerButton::Middle) {
            self.moving = true;
        }
        let (delta, any_down) = ui.input(|i| (i.pointer.delta(), i.pointer.secondary_down() || i.pointer.middle_down()));
        if self.moving && any_down {
            if delta.x != 0.0 {
                self.view.start -= f64::from(delta.x) / f64::from(rect.width().max(1.0)) * self.view.span;
                self.view.fit = false;
            }
        } else {
            self.moving = false;
        }
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        let (wheel, sideways) = ui.input(|i| (i.smooth_scroll_delta.y, i.smooth_scroll_delta.x));
        if let (Some(at), true) = (over, wheel != 0.0) {
            // What's under the mouse stays there.
            let under = at_x(at.x);
            let span = (self.view.span * 1.25f64.powf(-f64::from(wheel) / 50.0)).clamp(fewest.min(length), length);
            self.view.start = under - (under - self.view.start) * span / self.view.span;
            (self.view.span, self.view.fit) = (span, false);
        }
        if over.is_some() && sideways != 0.0 {
            self.view.start -= f64::from(sideways) / f64::from(rect.width().max(1.0)) * self.view.span;
            self.view.fit = false;
        }
        let near_end = over.is_some_and(|at| editable && sound_region_near(&self.sound(), at.x, Scale::of(self.view, rect)));
        if near_end || self.drag.is_some_and(|grab| matches!(grab.drag, Drag::Start | Drag::End)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let_go
    }

    /// The seconds along the top.
    fn numbers(&self, painter: &egui::Painter, ruler: egui::Rect, length: f64, scale: Scale) {
        let x = |at: f64| scale.x(at);
        painter.rect_filled(ruler, 0.0, theme::BG_BAR);
        let per_point = self.view.span / f64::from(ruler.width().max(1.0));
        // A number every 90 points or more, at a round step.
        let steps = [0.0001, 0.0002, 0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0];
        let step = steps.into_iter().find(|step| step / per_point >= 90.0).unwrap_or(600.0);
        let decimals = (-step.log10()).ceil().max(0.0) as usize;
        let first = (self.view.start / step).floor() as i64;
        let last = ((self.view.start + self.view.span).min(length) / step).ceil() as i64;
        for nth in first..=last {
            let at = nth as f64 * step;
            let x = x(at);
            if at < 0.0 || at > length || x < ruler.left() - 1.0 {
                continue;
            }
            painter.line_segment([egui::pos2(x, ruler.top() + RULER * 0.45), egui::pos2(x, ruler.bottom() + BAND)], egui::Stroke::new(1.0_f32, theme::BG_HOVER));
            let text = match at {
                _ if length >= 60.0 => format!("{}:{:0w$.d$}", (at / 60.0).floor(), at % 60.0, w = if decimals > 0 { decimals + 3 } else { 2 }, d = decimals),
                at => format!("{at:.decimals$} s"),
            };
            painter.text(egui::pos2(x + 3.0, ruler.top() + 2.0), egui::Align2::LEFT_TOP, text, egui::FontId::proportional(10.5), theme::TEXT_DIM);
        }
        let end = x(length);
        painter.line_segment([egui::pos2(end, ruler.top()), egui::pos2(end, ruler.bottom() + BAND)], egui::Stroke::new(1.0_f32, theme::TEXT_DIM));
    }

    /// A lane per channel: the lowest and highest sample of each column, joined to the
    /// next, with a line where it's silent.
    fn lanes(&mut self, painter: &egui::Painter, lanes: egui::Rect, length: f64) {
        let Some(wave) = &self.wave else { return };
        let count = lanes.width().max(1.0) as usize;
        let of = (self.view.start.to_bits(), self.view.span.to_bits(), count, self.made);
        if self.columns.as_ref().is_none_or(|columns| columns.of != of) {
            let end = self.view.start + self.view.span;
            let lanes = (0..wave.channels()).map(|channel| wave.columns(channel, self.view.start, end, count)).collect();
            self.columns = Some(Columns { of, lanes });
        }
        let Some(columns) = &self.columns else { return };
        let high = lanes.height() / columns.lanes.len().max(1) as f32;
        let names = if columns.lanes.len() == 2 { ["L", "R"] } else { ["", ""] };
        let per = self.view.span / count as f64;
        let pixel = 1.0 / painter.ctx().pixels_per_point();
        for (nth, lane) in columns.lanes.iter().enumerate() {
            let area = egui::Rect::from_min_size(egui::pos2(lanes.left(), lanes.top() + nth as f32 * high), egui::vec2(lanes.width(), high));
            let middle = area.center().y;
            let half = (high / 2.0 - 3.0).max(1.0);
            painter.line_segment([egui::pos2(area.left(), middle), egui::pos2(area.right(), middle)], egui::Stroke::new(1.0_f32, theme::BG_HOVER));
            if nth > 0 {
                painter.line_segment([area.left_top(), area.right_top()], egui::Stroke::new(1.0_f32, theme::BG_DARKEST));
            }
            // A column a point wide each, side by side (lines would leave gaps between them).
            let mut mesh = egui::Mesh::default();
            let mut before: Option<[f32; 2]> = None;
            for (column, [low, high]) in lane.iter().copied().enumerate() {
                let at = self.view.start + (column as f64 + 0.5) * per;
                if !(0.0..length).contains(&at) {
                    before = None;
                    continue;
                }
                // Joined to the one before, so a wave zoomed in to its samples is a line.
                let (low, high) = before.map_or((low, high), |[was_low, was_high]| (low.min(was_high), high.max(was_low)));
                before = Some(lane[column]);
                let x = lanes.left() + column as f32;
                let top = middle - high.clamp(-1.0, 1.0) * half;
                let bottom = (middle - low.clamp(-1.0, 1.0) * half).max(top + pixel);
                mesh.add_colored_rect(egui::Rect::from_x_y_ranges(x..=x + 1.0, top..=bottom), theme::kind::SOUND);
            }
            painter.add(mesh);
            if !names[nth].is_empty() {
                painter.text(area.left_top() + egui::vec2(6.0, 4.0), egui::Align2::LEFT_TOP, names[nth], egui::FontId::proportional(11.0), theme::TEXT_DIM);
            }
        }
    }

    /// The loop region: on the band, and over the lanes.
    fn region(&self, painter: &egui::Painter, band: egui::Rect, lanes: egui::Rect, scale: Scale) {
        let x = |at: f64| scale.x(at);
        painter.rect_filled(band, 0.0, theme::BG_BAR.gamma_multiply(0.8));
        let Some(region) = self.sound().loop_region else {
            painter.text(band.left_center() + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, "No loop region: drag here for one", egui::FontId::proportional(10.0), theme::TEXT_DIM.gamma_multiply(0.7));
            return;
        };
        let (start, end) = (x(region.start), x(region.end));
        let on_band = egui::Rect::from_x_y_ranges(start..=end, band.y_range()).intersect(band);
        if on_band.width() >= 0.0 {
            painter.rect_filled(on_band.expand2(egui::vec2(0.0, -2.0)), 2.0, theme::ACCENT_FILL);
        }
        if on_band.width() > 40.0 {
            painter.text(on_band.left_center() + egui::vec2(5.0, 0.0), egui::Align2::LEFT_CENTER, "Loop Region", egui::FontId::proportional(10.0), theme::ACCENT_LIGHT);
        }
        let over = egui::Rect::from_x_y_ranges(start..=end, lanes.y_range()).intersect(lanes);
        if over.is_positive() {
            painter.rect_filled(over, 0.0, theme::ACCENT.gamma_multiply(0.15));
        }
        for edge in [start, end] {
            if (band.left()..=band.right()).contains(&edge) {
                painter.line_segment([egui::pos2(edge, band.top()), egui::pos2(edge, lanes.bottom())], egui::Stroke::new(1.5_f32, theme::ACCENT));
            }
        }
    }

    /// Its subtitle lines along the bottom of the lanes, each from its time for as long
    /// as it's shown, with its text (as the Timeline's Subtitles track draws a line).
    fn lines(&self, painter: &egui::Painter, lanes: egui::Rect, length: f64, scale: Scale) {
        let mut lines = self.sound().subtitles;
        lines.sort_by(|a, b| a.time.total_cmp(&b.time));
        let strip = lanes.with_min_y(lanes.bottom() - 22.0).shrink2(egui::vec2(0.0, 2.0));
        for (nth, line) in lines.iter().enumerate() {
            let next = lines.get(nth + 1).map_or(length as f32, |next| next.time);
            let (from, to) = (scale.x(f64::from(line.time)), scale.x(f64::from(line.ends(next))));
            let shown = egui::Rect::from_x_y_ranges(from..=to.max(from + 4.0), strip.y_range());
            if !shown.intersects(lanes) {
                continue;
            }
            let colour = theme::kind::DATA;
            painter.rect(shown, 2.0, colour.gamma_multiply(0.35), egui::Stroke::new(1.0_f32, colour), egui::StrokeKind::Inside);
            let clip = painter.with_clip_rect(shown.shrink(1.0).intersect(lanes));
            let text = if line.text.is_empty() { "(no text)".to_owned() } else { format!("\u{201c}{}\u{201d}", line.text) };
            clip.text(shown.left_center() + egui::vec2(5.0, 0.0), egui::Align2::LEFT_CENTER, text, egui::FontId::proportional(11.0), theme::TEXT);
        }
    }
}

/// Whether the mouse at `x` is near an end of the sound's loop region.
fn sound_region_near(sound: &SoundImport, mouse: f32, scale: Scale) -> bool {
    sound.loop_region.is_some_and(|region| [region.start, region.end].iter().any(|end| (scale.x(*end) - mouse).abs() <= GRAB))
}

/// From seconds to points across the tab, and back.
#[derive(Clone, Copy)]
struct Scale {
    left: f32,
    width: f64,
    view: View,
}

impl Scale {
    fn of(view: View, rect: egui::Rect) -> Self {
        Self { left: rect.left(), width: f64::from(rect.width().max(1.0)), view }
    }

    fn x(self, at: f64) -> f32 {
        self.left + ((at - self.view.start) / self.view.span * self.width) as f32
    }

    fn at(self, x: f32) -> f64 {
        self.view.start + f64::from(x - self.left) / self.width * self.view.span
    }
}

/// Whether the keys are the game's that plays, however the tab was clicked before: it has
/// the mouse.
fn game_has_keys(world: &World) -> bool {
    nos_engine::player::is_mouse_captured(world) && !nos_engine::detached_view::is_view_detached(world)
}

#[cfg(test)]
#[path = "sound_tab_tests.rs"]
mod tests;
