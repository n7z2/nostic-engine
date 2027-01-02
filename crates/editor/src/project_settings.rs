//! The Project Settings window (Edit > Project Settings), as Unreal 5.8's: the
//! sections in a list on the left under a heading, the chosen section's
//! settings on the right in rows as Properties' (name, value, an arrow back to
//! the default). A change goes to the engine's [`ProjectSettings`] and is saved
//! to the game's `project.ron` at once ([`ProjectSettings::save`]), as Unreal
//! writes its `Config/Default*.ini`; the game reads that file when it starts.
//!
//! The game's own sections: Description (its name, version, icon, company and
//! copyright), Levels (the level the game
//! opens first, and the editor; the classes a level's game runs with when its
//! Level Settings > Game chooses none), Input (its keys: `project_input`), Collision
//! (object kinds, ray kinds and collision filters: `project_collision`), Physics (its
//! surface types, kept in their own `surface_types.ron`: `project_physics`), Rendering
//! (the screen's defaults, the PS2 switches: `project_rendering`), Sound (its
//! sound groups: `project_sound`) and Navigation (the walker navigation meshes are
//! made for: `project_navigation`) and Export (the kind of game Export > Export Game
//! makes and the levels it puts in it: Unreal's Packaging). A search box over the list keeps the
//! sections whose title, description or rows have what's typed, as Unreal's
//! search over its categories. A text row's text counts on Enter or when it's
//! left, as Unreal's ([`text_box`]).


use bevy::{ecs::system::InMut, prelude::*};
use bevy_egui::egui;
use nos_engine::{
    actor::{game_classes::GameClass, ActorRegistry},
    export::{BuildKind, ProjectExport},
    game_icon::is_icon_picture,
    physics::material::SurfaceTypes,
    project::{ProjectDescription, ProjectLevels, ProjectSettings, DEFAULT_VERSION},
};

use crate::{
    asset_picker::{asset_picker_text, Choice, Library},
    content::ContentKind,
    project_collision,
    project_input::{self, KeyCapture},
    project_navigation, project_physics, project_rendering, project_sound,
    theme::{self, icons},
    thumbs::Thumbnails,
    ui::EditorState,
};

/// A page of the window, chosen in its list (Unreal: a category of Project
/// Settings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Description,
    Levels,
    Input,
    Collision,
    /// The game's surface types, saved in their own file (Unreal: Physics > Physical
    /// Surface).
    Physics,
    Rendering,
    Sound,
    Navigation,
    /// What Export > Export Game puts in the game (Unreal: Packaging).
    Export,
}

impl Section {
    pub const ALL: [Self; 9] = [
        Self::Description,
        Self::Levels,
        Self::Input,
        Self::Collision,
        Self::Physics,
        Self::Rendering,
        Self::Sound,
        Self::Navigation,
        Self::Export,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Description => "Description",
            Self::Levels => "Levels",
            Self::Input => "Input",
            Self::Collision => "Collision",
            Self::Physics => "Physics",
            Self::Rendering => "Rendering",
            Self::Sound => "Sound",
            Self::Navigation => "Navigation",
            Self::Export => "Export",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Description => icons::INFO,
            Self::Levels => icons::MAP_TRIFOLD,
            Self::Input => icons::KEYBOARD,
            Self::Collision => icons::INTERSECT,
            Self::Physics => icons::ATOM,
            Self::Rendering => icons::MONITOR,
            Self::Sound => icons::SPEAKER_HIGH,
            Self::Navigation => icons::FOOTPRINTS,
            Self::Export => icons::PACKAGE,
        }
    }

    /// The line under its title: what it's for.
    fn about(self) -> &'static str {
        match self {
            Self::Description => "What the game is called, its version and icon, and who makes it.",
            Self::Levels => "Which level opens first, in the game and in the editor, and the classes a level's game runs with.",
            Self::Input => {
                "The keys the game ships with: sets of them (contexts) that game code turns on and off, each \
                 action's keys. Game code reads an action by its name; players can still change its keys."
            }
            Self::Collision => {
                "The game's kinds of object and ray, and its collision filters: what an object or volume is and what it \
                 blocks, overlaps or ignores."
            }
            Self::Physics => "The game's surface types: the kinds of surface its physics materials are, for footsteps and effects.",
            Self::Rendering => {
                "How levels are lit, the screen a player starts with, how textures and models are drawn, and a new \
                 level's colours."
            }
            Self::Sound => "The game's sound groups, each with its own volume, and the group of a sound that names none.",
            Self::Navigation => {
                "The size of the walker the levels' navigation meshes are made for, in their Navigation Bounds: \
                 where characters can find their way. And whether play builds them itself."
            }
            Self::Export => "What Export > Export Game makes: which kind of game, with which levels and assets.",
        }
    }

    /// The names of its rows and headings, which the search box finds.
    fn rows(self) -> &'static [&'static str] {
        match self {
            Self::Description => &["Game", "Name", "Version", "Icon", "Studio", "Company", "Copyright"],
            Self::Levels => &["Start Levels", "Start Level", "Editor Start Level", "Default Classes", "Rules Class", "Player Class", "HUD Class"],
            Self::Input => &["Console", "Console Key", "Contexts", "Add Context", "Name", "Priority", "On at Start", "Actions", "Add Action", "Value"],
            Self::Collision => &[
                "Object Kinds", "Add Kind", "Ray Kinds", "Add Ray Kind", "Collision Filters", "Add Filter", "Kind",
                "Static", "Movable", "Character", "Physics Object", "Sight", "Camera", "Ignore", "Overlap", "Block",
            ],
            Self::Physics => &["Surface Types", "Add Surface Type", "Default", "Surface"],
            Self::Rendering => &[
                "Lighting", "Lighting Method", "Shadow Quality", "Tone Mapping", "Bloom Quality", "Ambient Occlusion Quality", "Volumetric Fog Quality", "Lightmap Resolution", "Screen", "Resolution", "Window Mode", "Frame Rate Limit", "VSync", "Render Scale", "Textures and Models",
                "Sharp Textures", "Mipmaps", "PS2 Materials", "New Levels", "Colour Levels", "Dither",
            ],
            Self::Sound => &["Groups", "Default Group", "Sound Groups", "Add Group", "Volume", "Reverb", "Outdoors", "Plays While Paused"],
            Self::Navigation => &["Walker", "Walker Radius", "Walker Height", "Step Height", "Max Slope", "Play", "Rebuild At Play"],
            Self::Export => &["Build", "Game Build", "Development", "Final", "Levels", "Levels to Export", "Add Level", "Assets", "Always Export", "Add Path"],
        }
    }

    /// Whether the search box's `search` finds it: each of its words in the
    /// section's title, what it's for, or a row's name, any case.
    pub fn matches(self, search: &str) -> bool {
        let mut words = vec![self.title(), self.about()];
        words.extend(self.rows());
        has_every_word(&words, search)
    }

    /// `--project-settings levels`: a section by its title, any case.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.title().eq_ignore_ascii_case(name.trim()))
    }
}

/// Whether each word of `search` is in one of `texts`, any case (a settings
/// window's search box over its sections; Preferences' too).
pub(crate) fn has_every_word(texts: &[&str], search: &str) -> bool {
    let text = texts.join(" ").to_lowercase();
    search.split_whitespace().all(|word| text.contains(&word.to_lowercase()))
}

fn chosen_id() -> egui::Id {
    egui::Id::new("project settings section")
}

/// The section shown, kept while the editor runs.
fn chosen(ctx: &egui::Context) -> Section {
    ctx.data(|d| d.get_temp(chosen_id())).unwrap_or_default()
}

/// Shows `section` in the window (the list's click, and `--project-settings`).
pub fn show_section(ctx: &egui::Context, section: Section) {
    ctx.data_mut(|d| d.insert_temp(chosen_id(), section));
}

fn search_id() -> egui::Id {
    egui::Id::new("project settings search")
}

/// `--project-settings-search vsync`: types `text` in the search box over the
/// list of sections.
pub fn search_for(ctx: &egui::Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(search_id(), text.to_owned()));
}

/// The section to show while `search` is typed: `chosen` if the search finds
/// it, else the first it finds; none if it finds none.
fn shown_section(chosen: Section, search: &str) -> Option<Section> {
    if chosen.matches(search) {
        return Some(chosen);
    }
    Section::ALL.into_iter().find(|s| s.matches(search))
}

/// Width of the list of sections.
const LIST_WIDTH: f32 = 180.0;
/// Width of a row's name.
pub(crate) const NAME_WIDTH: f32 = 150.0;

/// The Project Settings tab: draws it, and saves what changed (a number being
/// dragged once it's let go of). A key box of Input that waits takes the key or
/// mouse button pressed this frame, and stops waiting when the editor's window
/// loses or gets back the focus (the click that brings it back isn't a key).
#[allow(clippy::too_many_arguments)]
pub fn ui_project_settings(
    InMut(ui): InMut<egui::Ui>,
    mut project: ResMut<ProjectSettings>,
    mut state: ResMut<EditorState>,
    mut commands: Commands,
    mut thumbs: Option<ResMut<Thumbnails>>,
    images: Option<Res<Assets<Image>>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut window_focus: EventReader<bevy::window::WindowFocused>,
    registry: Option<Res<ActorRegistry>>,
    surface_types: Option<ResMut<SurfaceTypes>>,
) {
    let levels = state.content.files_of(ContentKind::Level);
    let icon_pictures: Vec<String> = state.content.files_of(ContentKind::Image).into_iter().filter(|p| is_icon_picture(p)).collect();
    let classes: Vec<String> = registry.map(|r| r.0.keys().cloned().collect()).unwrap_or_default();
    let in_browser = state.content.selected().map(str::to_owned);
    let pictures = thumbs.as_deref_mut().zip(images.as_deref());
    let library = Library::new(in_browser, pictures);
    let mut edited = project.clone();
    let listed = surface_types.as_deref().cloned().unwrap_or_default();
    let mut surfaces = listed.clone();
    let ctx = ui.ctx().clone();
    let mut section = state.project_settings_section.take().unwrap_or_else(|| chosen(&ctx));
    let mut capture = KeyCapture::load(&ctx);
    capture.follow_focus(&ctx, window_focus.read().count() > 0);
    if capture.waiting.is_some() {
        capture.heard = keys.zip(buttons).and_then(|(keys, buttons)| project_input::heard(&keys, &buttons));
    }
    egui::SidePanel::left("project settings list")
        .resizable(false)
        .exact_width(LIST_WIDTH)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin { right: 8, ..default() }))
        .show_inside(ui, |ui| section_list(ui, &mut section));
    let search: String = ctx.data(|d| d.get_temp(search_id())).unwrap_or_default();
    let shown = shown_section(section, &search);
    egui::CentralPanel::default().frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 10, ..default() })).show_inside(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match shown {
            Some(section) => {
                let choices = Choices { levels: &levels, classes: &classes, pictures: &icon_pictures, library: &library };
                page(ui, section, &mut edited, &mut surfaces, choices, &mut commands, &mut capture)
            }
            None => {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(format!("No settings match \"{}\".", search.trim())).color(theme::TEXT_DIM));
            }
        });
    });
    capture.store(&ctx);
    show_section(&ctx, section);
    let changed = edited != *project;
    if changed {
        *project = edited;
    }
    let waiting = ctx.data(|d| d.get_temp::<bool>(unsaved_id())).unwrap_or(false);
    let (save, unsaved) = when_to_save(changed, waiting, ctx.dragged_id().is_some());
    ctx.data_mut(|d| d.insert_temp(unsaved_id(), unsaved));
    if save {
        if let Err(e) = project.save(&ProjectSettings::file()) {
            state.toasts.fail(format!("Project Settings not saved: {e}"));
        }
    }
    // The surface types in their own file, at each change (no row of them is dragged).
    if surfaces != listed {
        if let Err(e) = surfaces.save(&SurfaceTypes::file()) {
            state.toasts.fail(format!("Surface Types not saved: {e}"));
        }
        match surface_types {
            Some(mut listed) => *listed = surfaces,
            None => commands.insert_resource(surfaces),
        }
    }
}

fn unsaved_id() -> egui::Id {
    egui::Id::new("project settings unsaved")
}

/// Whether to write the file now, and whether a change is left to write: a
/// change is written at once, but while something is dragged (a number, its
/// row's name) only once it's let go of, not at every frame of the drag (as
/// Unreal sets a setting when its value is set).
pub(crate) fn when_to_save(changed: bool, unsaved: bool, dragging: bool) -> (bool, bool) {
    let due = changed || unsaved;
    (due && !dragging, due && dragging)
}

/// The list on the left: a search box, then the sections it finds under the
/// GAME heading, the one shown lit.
fn section_list(ui: &mut egui::Ui, section: &mut Section) {
    ui.add_space(4.0);
    let mut search: String = ui.data(|d| d.get_temp(search_id())).unwrap_or_default();
    theme::search_field(ui, &mut search, "Search", ui.available_width());
    ui.data_mut(|d| d.insert_temp(search_id(), search.clone()));
    ui.add_space(4.0);
    theme::menu_heading(ui, "GAME");
    let shown = shown_section(*section, &search);
    // Each row the list's whole width, its words on the left.
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
        ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
        for each in Section::ALL.into_iter().filter(|s| s.matches(&search)) {
            let text = egui::RichText::new(format!("{}  {}", each.icon(), each.title()));
            if ui.selectable_label(shown == Some(each), text).clicked() {
                *section = each;
            }
        }
        if shown.is_none() {
            ui.label(egui::RichText::new("No section matches").small().color(theme::TEXT_DIM));
        }
    });
}

/// What the window's pickers choose from: the game's levels, classes and the
/// pictures an icon can be.
struct Choices<'a, 'w> {
    levels: &'a [String],
    classes: &'a [String],
    pictures: &'a [String],
    library: &'a Library<'w>,
}

/// The chosen section: its title, what it's for, where it's saved, its settings.
fn page(
    ui: &mut egui::Ui,
    section: Section,
    project: &mut ProjectSettings,
    surfaces: &mut SurfaceTypes,
    choices: Choices,
    commands: &mut Commands,
    capture: &mut KeyCapture,
) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(section.title()).font(theme::bold(16.0)));
    ui.label(egui::RichText::new(section.about()).color(theme::TEXT_DIM));
    ui.add_space(2.0);
    // Surface types have a file of their own beside the project's.
    let file = if section == Section::Physics { SurfaceTypes::file() } else { ProjectSettings::file() };
    let shown = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    ui.label(egui::RichText::new(format!("{}  Saved with the game in {shown}", icons::FILE_TEXT)).small().color(theme::TEXT_DIM))
        .on_hover_text(file.display().to_string());
    ui.add_space(6.0);
    match section {
        Section::Description => description(ui, &mut project.description, choices.pictures, choices.library, commands),
        Section::Levels => {
            start_levels(ui, &mut project.levels, choices.levels, choices.library, commands);
            default_classes(ui, &mut project.levels, choices.classes);
        }
        Section::Input => project_input::input_page(ui, &mut project.input, capture),
        Section::Collision => project_collision::collision_page(ui, &mut project.collision),
        Section::Physics => project_physics::physics_page(ui, surfaces, commands),
        Section::Rendering => project_rendering::rendering_page(ui, &mut project.rendering, &mut project.screen),
        Section::Sound => project_sound::sound_page(ui, &mut project.sound),
        Section::Navigation => project_navigation::navigation_page(ui, &mut project.navigation),
        Section::Export => export_page(ui, &mut project.export, choices.levels, choices.library, commands),
    }
}

/// Export's Build: the kind of game exported (Unreal: Packaging's Build
/// Configuration); its Levels: the levels the exported game has, each chosen from
/// the game's; none listed, every level (Unreal: Packaging's List of maps to include
/// in a packaged build); its Assets: the files and folders always exported besides
/// what's used (Unreal: Packaging's Additional Asset Directories to Cook).
fn export_page(ui: &mut egui::Ui, export: &mut ProjectExport, files: &[String], library: &Library, commands: &mut Commands) {
    theme::section(ui, "Build", |ui| {
        rows(ui, "project export build", |ui| {
            let hint = "The kind of game Export Game makes, as the Export dropdown's Game Build chooses: \
                        Development to try the export out, Final to hand it out.";
            setting(ui, "Game Build", hint, &mut export.build, &BuildKind::default(), |ui, build| {
                for kind in BuildKind::ALL {
                    ui.radio_value(build, kind, kind.name()).on_hover_text(crate::toolbar::build_hint(kind));
                }
            });
        });
    });
    theme::section(ui, "Levels", |ui| {
        let about = "The levels the exported game has. None listed: every level of the game. The Start Level \
                     (Levels) is always in.";
        ui.label(egui::RichText::new(about).small().color(theme::TEXT_DIM));
        ui.add_space(2.0);
        rows(ui, "project export", |ui| {
            let label = ui.label("Levels to Export").on_hover_text("The levels Export Game puts in the game; none: every level.");
            if is_asked_row(ui, "Levels to Export") {
                label.scroll_to_me(Some(egui::Align::Center));
            }
            ui.vertical(|ui| {
                let mut remove = None;
                for (i, level) in export.levels.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let choice = Choice { kind: ContentKind::Level, none: "None", files, required: true, data_kind: "" };
                        asset_picker_text(ui, &format!("project export level {i}"), level, choice, library, commands);
                        if theme::icon_button(ui, icons::TRASH, "Leave this level out of the list").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    export.levels.remove(i);
                }
                if export.levels.is_empty() {
                    ui.label(egui::RichText::new("Every level").color(theme::TEXT_DIM));
                }
                let add = egui::Button::new(format!("{}  Add Level", icons::PLUS));
                if ui.add(add).on_hover_text("A level for the list: the first one listed means only those listed go in").clicked() {
                    export.levels.push(String::new());
                }
            });
            ui.end_row();
        });
    });
    theme::section(ui, "Assets", |ui| {
        let about = "Only the files the game uses go in: what the exported levels, these settings, the data assets and \
                     the classes' defaults name, and what those name, with their import settings and credits. A file or \
                     folder game code opens by a path of its own goes in this list. The Console and the export's \
                     assets_left_out.txt say what was left out.";
        ui.label(egui::RichText::new(about).small().color(theme::TEXT_DIM));
        ui.add_space(2.0);
        rows(ui, "project export assets", |ui| {
            let hint = "Files and folders of the game's assets that always go in, with what they name: a folder with \
                        everything in it. Levels go in by Levels to Export.";
            let label = ui.label("Always Export").on_hover_text(hint);
            if is_asked_row(ui, "Always Export") {
                label.scroll_to_me(Some(egui::Align::Center));
            }
            ui.vertical(|ui| {
                let mut remove = None;
                for (i, path) in export.always_export.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let field = egui::TextEdit::singleline(path).id_salt(("project export always", i)).hint_text("Music").desired_width(220.0);
                        ui.add(field).on_hover_text("A file or folder in the game's assets, as a path from there");
                        if theme::icon_button(ui, icons::TRASH, "Take this path out of the list").clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    export.always_export.remove(i);
                }
                if export.always_export.is_empty() {
                    ui.label(egui::RichText::new("Only what's used").color(theme::TEXT_DIM));
                }
                let add = egui::Button::new(format!("{}  Add Path", icons::PLUS));
                if ui.add(add).on_hover_text("A file or folder that always goes in").clicked() {
                    export.always_export.push(String::new());
                }
            });
            ui.end_row();
        });
    });
}

/// Description's Game (Unreal: Description > About, Project Name and Version, and
/// Platforms > Windows > Game Icon) and Studio (Unreal: Publisher's Company Name,
/// Legal's Copyright Notice).
fn description(ui: &mut egui::Ui, description: &mut ProjectDescription, pictures: &[String], library: &Library, commands: &mut Commands) {
    let default = ProjectDescription::default();
    theme::section(ui, "Game", |ui| {
        rows(ui, "project description", |ui| {
            let folder = ProjectSettings::default().name();
            setting(
                ui,
                "Name",
                "The game's name: the title of its window, its exported program's name and file information, and \
                 the folder each player's own settings are kept in. Empty: the name of the game's folder.",
                &mut description.name,
                &default.name,
                |ui, name| {
                    text_box(ui, egui::Id::new("project name"), name, &folder, 220.0);
                },
            );
            setting(
                ui,
                "Version",
                "The game's version, numbers with dots between (up to 4, \"1.2\"; words after a number are kept \
                 in the text): in its exported program's file information (Windows: Properties).",
                &mut description.version,
                &default.version,
                |ui, version| {
                    text_box(ui, egui::Id::new("project version"), version, DEFAULT_VERSION, 120.0);
                },
            );
            setting(
                ui,
                "Icon",
                "The game's icon, a square picture (PNG, JPEG, TGA or BMP; 256 by 256 is the largest Windows \
                 shows): on its window, and its exported program's in Explorer and on the taskbar. None: the \
                 system's own.",
                &mut description.icon,
                &default.icon,
                |ui, icon| {
                    let choice = Choice { kind: ContentKind::Image, none: "None", files: pictures, required: false, data_kind: "" };
                    asset_picker_text(ui, "project icon", icon, choice, library, commands);
                },
            );
        });
    });
    theme::section(ui, "Studio", |ui| {
        rows(ui, "project publisher", |ui| {
            setting(
                ui,
                "Company",
                "Who makes the game: in its exported program's file information (Windows: Properties).",
                &mut description.company,
                &default.company,
                |ui, company| {
                    text_box(ui, egui::Id::new("project company"), company, "None", 220.0);
                },
            );
            setting(
                ui,
                "Copyright",
                "The game's copyright line (\"© 2027 Your Name\"): in its exported program's file information (Windows: Properties).",
                &mut description.copyright,
                &default.copyright,
                |ui, copyright| {
                    text_box(ui, egui::Id::new("project copyright"), copyright, "None", 220.0);
                },
            );
        });
    });
}

fn start_levels(ui: &mut egui::Ui, levels: &mut ProjectLevels, files: &[String], library: &Library, commands: &mut Commands) {
    let default = ProjectLevels::default();
    theme::section(ui, "Start Levels", |ui| {
        rows(ui, "project levels", |ui| {
            setting(
                ui,
                "Start Level",
                "The level the game opens when it starts (a --level file on its command line comes first).",
                &mut levels.start_level,
                &default.start_level,
                |ui, path| {
                    let choice = Choice { kind: ContentKind::Level, none: "None", files, required: false, data_kind: "" };
                    asset_picker_text(ui, "project start level", path, choice, library, commands);
                },
            );
            setting(
                ui,
                "Editor Start Level",
                "The level the editor opens when there's none from your last session. None: the Start Level.",
                &mut levels.editor_start_level,
                &default.editor_start_level,
                |ui, path| {
                    let choice = Choice { kind: ContentKind::Level, none: "Same as Start Level", files, required: false, data_kind: "" };
                    asset_picker_text(ui, "project editor start level", path, choice, library, commands);
                },
            );
        });
    });
}

/// Levels' Default Classes: those a level's game runs with when its Level
/// Settings > Game doesn't choose its own (Unreal: Maps & Modes' Default
/// GameMode, with its Default Pawn Class and HUD Class).
fn default_classes(ui: &mut egui::Ui, levels: &mut ProjectLevels, classes: &[String]) {
    theme::section(ui, "Default Classes", |ui| {
        rows(ui, "project game classes", |ui| {
            for (which, name, hint) in [
                (GameClass::Rules, "Rules Class", "The class that holds a level's rules, made on an object of its own as play starts."),
                (GameClass::Player, "Player Class", "The class of a level's Player when it has none of its own."),
                (GameClass::Hud, "HUD Class", "The class that shows what's on the screen over the view, made on an object of its own as play starts."),
            ] {
                let hint = format!("{hint} For each level that doesn't choose its own in Level Settings > Game.");
                setting(ui, name, &hint, levels.default_class_mut(which), &String::new(), |ui, class| {
                    crate::details::class_list(ui, ("project game class", name), class, classes);
                });
            }
        });
    });
}

/// A one-line text box whose text counts on Enter or when it's left, not at
/// each key (Unreal's text rows); Esc gives the old text back. `id` stays the
/// same from frame to frame. Gives true when `value` changed.
pub(crate) fn text_box(ui: &mut egui::Ui, id: egui::Id, value: &mut String, hint: &str, width: f32) -> bool {
    let draft = id.with("draft");
    let typing = ui.memory(|m| m.has_focus(id));
    let mut text = match typing {
        true => ui.data(|d| d.get_temp::<String>(draft)).unwrap_or_else(|| value.clone()),
        false => value.clone(),
    };
    let field = ui.add(egui::TextEdit::singleline(&mut text).id(id).hint_text(hint).desired_width(width));
    if field.has_focus() {
        ui.data_mut(|d| d.insert_temp(draft, text));
        return false;
    }
    ui.data_mut(|d| d.remove::<String>(draft));
    let kept = field.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) && text != *value;
    if kept {
        *value = text;
    }
    kept
}

fn asked_row_id() -> egui::Id {
    egui::Id::new("project settings asked row")
}

/// `--project-settings-row "Window Mode"`: the row of that name is brought into
/// view whenever it's drawn, its dropdown open if it has one (for screenshots).
pub fn ask_for_row(ctx: &egui::Context, name: &str) {
    ctx.data_mut(|d| d.insert_temp(asked_row_id(), name.trim().to_owned()));
}

/// Whether `--project-settings-row` asked for the row `name`.
pub(crate) fn is_asked_row(ui: &egui::Ui, name: &str) -> bool {
    ui.data(|d| d.get_temp::<String>(asked_row_id())).is_some_and(|asked| asked.eq_ignore_ascii_case(name))
}

/// A grid of settings, names in a column of their own.
pub(crate) fn rows(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).min_col_width(NAME_WIDTH).spacing(egui::vec2(12.0, 6.0)).show(ui, add);
}

/// A row: its name (its hint on hover), its value, and an arrow back to the
/// default when it isn't that, as Properties' rows.
pub(crate) fn setting<T: Clone + PartialEq>(
    ui: &mut egui::Ui,
    name: &str,
    hint: &str,
    value: &mut T,
    default: &T,
    widget: impl FnOnce(&mut egui::Ui, &mut T),
) {
    let label = ui.label(name).on_hover_text(hint);
    if is_asked_row(ui, name) {
        label.scroll_to_me(Some(egui::Align::Center));
    }
    ui.horizontal(|ui| {
        widget(ui, value);
        if value != default {
            let arrow = egui::RichText::new(icons::ARROW_COUNTER_CLOCKWISE).size(12.0).color(theme::TEXT_DIM);
            if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Reset to Default").clicked() {
                *value = default.clone();
            }
        }
    });
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_saved_once_let_go_of() {
        assert_eq!(when_to_save(true, false, false), (true, false), "a click or a typed value: at once");
        assert_eq!(when_to_save(true, false, true), (false, true), "dragging: waits");
        assert_eq!(when_to_save(false, true, true), (false, true), "still dragging");
        assert_eq!(when_to_save(false, true, false), (true, false), "let go of: saved");
        assert_eq!(when_to_save(false, false, true), (false, false), "nothing changed");
    }

    #[test]
    fn sections_are_found_by_name() {
        assert_eq!(Section::named("levels"), Some(Section::Levels));
        assert_eq!(Section::named(" Description "), Some(Section::Description));
        assert_eq!(Section::named("input"), Some(Section::Input));
        assert_eq!(Section::named("Rendering"), Some(Section::Rendering));
        assert_eq!(Section::named("collision"), Some(Section::Collision));
        assert_eq!(Section::named("sound"), Some(Section::Sound));
        assert_eq!(Section::named("export"), Some(Section::Export));
        assert_eq!(Section::named("physics"), Some(Section::Physics));
        assert_eq!(Section::named("Maps"), None);
        assert_eq!(Section::default(), Section::Description, "the first one shows first");
    }

    #[test]
    fn a_row_asked_for_is_known_by_its_name() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(!is_asked_row(ui, "Dither"), "none asked");
                ask_for_row(ui.ctx(), " dither ");
                assert!(is_asked_row(ui, "Dither") && !is_asked_row(ui, "Mipmaps"));
            });
        });
    }

    /// Draws the window's page once in a headless egui, with `project`.
    fn draw(section: Section, project: &mut ProjectSettings, files: &[String]) -> Vec<String> {
        draw_with(section, project, &mut SurfaceTypes { names: vec!["Wood".into()] }, files)
    }

    /// [`draw`], with the game's surface types.
    fn draw_with(section: Section, project: &mut ProjectSettings, surfaces: &mut SurfaceTypes, files: &[String]) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let mut texts = Vec::new();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        let world = World::new();
        let mut commands = Commands::new(&mut queue, &world);
        let library = Library::default();
        for _ in 0..2 {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                let pictures = ["Icons/hall.png".to_owned()];
                let choices = Choices { levels: files, classes: &["Hero".to_owned()], pictures: &pictures, library: &library };
                egui::CentralPanel::default().show(ctx, |ui| page(ui, section, project, surfaces, choices, &mut commands, &mut KeyCapture::default()));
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
    fn each_section_shows_its_settings() {
        let files = vec!["levels/Hall.level.ron".to_owned()];
        let mut project = ProjectSettings::default();
        let texts = draw(Section::Description, &mut project, &files);
        for row in ["Name", "Version", "Icon", "STUDIO", "Company", "Copyright"] {
            assert!(texts.iter().any(|t| t == row), "{row} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t == "1.0.0.0"), "the version a new project has: {texts:?}");
        project.description.icon = "Icons/hall.png".into();
        let texts = draw(Section::Description, &mut project, &files);
        assert!(texts.iter().any(|t| t.contains("hall")), "the icon chosen: {texts:?}");
        assert_eq!(project.description.icon, "Icons/hall.png", "drawing changes nothing");
        assert!(texts.iter().any(|t| t.contains("Saved with the game in project.ron")), "{texts:?}");

        project.levels.start_level = "levels/Hall.level.ron".into();
        let texts = draw(Section::Levels, &mut project, &files);
        for row in ["Start Level", "Editor Start Level", "Hall", "Same as Start Level", "DEFAULT CLASSES", "Rules Class", "Player Class", "HUD Class"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }
        assert_eq!(project.levels.start_level, "levels/Hall.level.ron", "drawing changes nothing");
        assert_eq!(texts.iter().filter(|t| *t == "None").count(), 3, "no default classes: {texts:?}");
        project.levels.player_class = "Hero".into();
        let texts = draw(Section::Levels, &mut project, &files);
        assert!(texts.iter().any(|t| t == "Hero"), "{texts:?}");

        project.input.contexts.push(nos_engine::project::ProjectInputContext { name: "Walking".into(), ..default() });
        let texts = draw(Section::Input, &mut project, &files);
        for row in ["Input", "Add Context", "Walking", "On at Start"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }

        let texts = draw(Section::Collision, &mut project, &files);
        for row in ["Collision", "OBJECT KINDS", "RAY KINDS", "COLLISION FILTERS", "Add Filter", "Overlap Characters"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }

        project.sound.groups.push(nos_engine::project::ProjectSoundGroup { name: "Ambience".into(), ..default() });
        let texts = draw(Section::Sound, &mut project, &files);
        for row in ["Sound", "Default Group", "SOUND GROUPS", "Ambience", "Volume"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }

        let mut surfaces = SurfaceTypes { names: vec!["Wood".into(), "Carpet".into()] };
        let texts = draw_with(Section::Physics, &mut project, &mut surfaces, &files);
        for row in ["Physics", "SURFACE TYPES", "Add Surface Type", "Default", "built in", "Surface 1", "Wood", "Surface 2", "Carpet"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }
        assert!(texts.iter().any(|t| t.contains("Saved with the game in surface_types.ron")), "its own file: {texts:?}");
        assert_eq!(surfaces.names, ["Wood", "Carpet"], "drawing changes nothing");

        let texts = draw(Section::Navigation, &mut project, &files);
        for row in ["Navigation", "WALKER", "Walker Radius", "Step Height", "Max Slope"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }

        // Export: every level while none is listed, else each listed one.
        let texts = draw(Section::Export, &mut project, &files);
        for row in ["Export", "BUILD", "Game Build", "Development", "Final", "LEVELS", "Levels to Export", "Every level", "Add Level", "ASSETS", "Always Export", "Only what's used", "Add Path"] {
            assert!(texts.iter().any(|t| t.contains(row)), "{row} in {texts:?}");
        }
        project.export.levels = vec!["levels/Hall.level.ron".into()];
        let texts = draw(Section::Export, &mut project, &files);
        assert!(texts.iter().any(|t| t.contains("Hall")) && !texts.iter().any(|t| t == "Every level"), "{texts:?}");
        assert_eq!(project.export.levels, ["levels/Hall.level.ron"], "drawing changes nothing");
        project.export.always_export = vec!["Sounds/Voice".into()];
        let texts = draw(Section::Export, &mut project, &files);
        assert!(!texts.iter().any(|t| t == "Only what's used"), "{texts:?}");
        assert_eq!(project.export.always_export, ["Sounds/Voice"]);
    }

    #[test]
    fn search_finds_sections_by_their_rows() {
        let found = |search: &str| Section::ALL.into_iter().filter(|s| s.matches(search)).collect::<Vec<_>>();
        assert_eq!(found("vsync"), [Section::Rendering]);
        assert_eq!(found("REVERB"), [Section::Sound], "any case");
        assert_eq!(found("slope"), [Section::Navigation]);
        assert_eq!(found("surface types"), [Section::Physics]);
        assert_eq!(found("rebuild at play"), [Section::Navigation]);
        assert_eq!(found("game build"), [Section::Export]);
        assert_eq!(found("always export"), [Section::Export]);
        assert_eq!(found("editor start"), [Section::Levels], "every word");
        assert_eq!(found(""), Section::ALL, "nothing typed: all of them");
        assert!(found("teleport").is_empty());
        assert_eq!(shown_section(Section::Input, "vsync"), Some(Section::Rendering), "the first found when the chosen isn't");
        assert_eq!(shown_section(Section::Rendering, "screen"), Some(Section::Rendering), "the chosen one if it's found");
        assert_eq!(shown_section(Section::Input, "teleport"), None);
    }

    #[test]
    fn every_search_word_is_on_its_page() {
        use nos_engine::project::{ProjectInputContext, ProjectKeyBinding, ProjectSoundGroup, PLAIN_PRESS};
        let mut project = ProjectSettings::default();
        let binding = ProjectKeyBinding::new("Jump", "Space", PLAIN_PRESS);
        project.input.contexts.push(ProjectInputContext { name: "Walking".into(), bindings: vec![binding], ..default() });
        project.sound.groups.push(ProjectSoundGroup { name: "Ambience".into(), ..default() });
        for section in Section::ALL {
            let texts = draw(section, &mut project, &[]).join("\n").to_lowercase();
            for row in section.rows() {
                assert!(texts.contains(&row.to_lowercase()), "{row} on the {} page: {texts}", section.title());
            }
        }
    }
}
