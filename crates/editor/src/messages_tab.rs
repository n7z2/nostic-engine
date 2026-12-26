//! The Messages tab (Unreal's Message Log): its pages are the level's problems
//! (Map Check, with what opening, baking, navigation and imports said: the
//! engine's [`LevelProblems`]), the C++ build's errors and warnings, and
//! everything the build said.
//!
//! The level is checked as it opens, as it's saved and when asked (the page's
//! Check Level, Build > Check Level), never every frame. Each line's object is a
//! link that selects it in the Scene and the viewport and looks at it; a file's
//! shows it in Assets.

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::{
    actor::cpp::{CppHotReloadReport, CppReloadOutcome},
    level::{
        checks::{check_open_level, LevelProblem, LevelProblems, ProblemSource, Severity},
        level_object_entities, CurrentLevel, InLevel, ListOrder,
    },
    EngineMode,
};

use crate::{
    build_cpp,
    theme::{self, icons},
    ui::EditorState,
};

/// A page of the Messages tab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessagesPage {
    /// The level's problems. Unreal: the Message Log's Map Check (and Load Errors,
    /// Lighting Results).
    #[default]
    Level,
    /// The C++ build's errors, warnings and notes. Unreal: its Compiler Log.
    Build,
    /// Everything the C++ build said.
    BuildOutput,
}

/// What started the last check of the level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckedOn {
    Opening,
    Saving,
    Asking,
}

/// The Messages tab's own state (in [`EditorState`]).
#[derive(Debug, Default)]
pub struct MessagesTab {
    pub page: MessagesPage,
    /// What started the last check, none before the first.
    pub checked_on: Option<CheckedOn>,
}

/// Checks the open level now ([`check_open_level`]), as `on` asks.
pub fn check_level(world: &mut World, on: CheckedOn) {
    check_open_level(world);
    world.resource_mut::<EditorState>().messages.checked_on = Some(on);
}

/// Build > Check Level and the page's button: checks the level and shows its page.
pub fn check_level_and_show(world: &mut World) {
    if world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing) {
        world.resource_mut::<EditorState>().toasts.info("The level is checked when play stops");
        return;
    }
    check_level(world, CheckedOn::Asking);
    let mut state = world.resource_mut::<EditorState>();
    state.messages.page = MessagesPage::Level;
    state.open_tab = Some(crate::layout::EditorTab::Messages);
}

/// Checks the level as one opens and as it's saved (the level's counts in
/// [`CurrentLevel`] changed), while editing; errors found say so in a toast.
/// Unreal runs Map Check as a level is opened and saved, too. Each frame it only
/// compares two numbers; the check runs after, as a command.
pub fn check_on_open_or_save(
    current: Res<CurrentLevel>,
    mode: Option<Res<State<EngineMode>>>,
    mut seen: Local<Option<(u32, u32)>>,
    mut commands: Commands,
) {
    if mode.is_some_and(|mode| *mode.get() != EngineMode::Editing) {
        return; // the game's own levels: checked as play stops, if they changed
    }
    let counts = (current.saves, current.generation);
    let before = seen.replace(counts);
    let on = match before {
        Some(before) if before == counts => return,
        Some(before) if before.0 != counts.0 && before.1 == counts.1 => CheckedOn::Saving,
        _ if counts.1 == 0 => return, // nothing opened yet
        _ => CheckedOn::Opening,
    };
    commands.queue(move |world: &mut World| {
        check_level(world, on);
        let errors = world.resource::<LevelProblems>().checked.iter().filter(|p| p.severity == Severity::Error).count();
        if errors > 0 {
            let s = if errors == 1 { "" } else { "s" };
            world.resource_mut::<EditorState>().toasts.fail(format!("The level has {errors} error{s}: see Messages"));
        }
    });
}

/// Checks the level again as the game's C++ is reloaded while editing: its classes
/// may be there now, or gone.
pub fn check_after_hot_reload(mut reports: EventReader<CppHotReloadReport>, mode: Option<Res<State<EngineMode>>>, mut commands: Commands) {
    let reloaded = reports.read().filter(|report| matches!(report.outcome, CppReloadOutcome::Reloaded { .. })).count() > 0;
    if reloaded && mode.is_none_or(|mode| *mode.get() == EngineMode::Editing) {
        commands.queue(|world: &mut World| {
            let on = world.resource::<EditorState>().messages.checked_on.unwrap_or(CheckedOn::Opening);
            check_level(world, on);
        });
    }
}

/// The Messages tab: its pages, and the one chosen.
pub fn ui_messages(InMut(ui): InMut<egui::Ui>, mut state: ResMut<EditorState>, problems: Res<LevelProblems>, mut commands: Commands) {
    ui.add_space(4.0);
    // Wrapped, so a narrow tab (floating, or beside another) lays its lines out at its width.
    ui.horizontal_wrapped(|ui| {
        ui.add_space(6.0);
        let mut page = state.messages.page;
        theme::segmented(
            ui,
            &mut page,
            &[
                (MessagesPage::Level, "Level", "The level's problems: what checking it found, and what opening, baking and importing said"),
                (MessagesPage::Build, "C++ Build", "The C++ build's errors, warnings and notes"),
                (MessagesPage::BuildOutput, "Build Output", "Everything the C++ build said"),
            ],
        );
        state.messages.page = page;
        ui.add_space(10.0);
        match page {
            MessagesPage::Level => {
                let check = egui::Button::new(format!("{}  Check Level", icons::CHECK_CIRCLE));
                if ui.add(check).on_hover_text("Checks the level again (Build > Check Level)").clicked() {
                    commands.queue(check_level_and_show);
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new(level_summary(&problems, state.messages.checked_on)).color(theme::TEXT));
            }
            MessagesPage::Build | MessagesPage::BuildOutput => build_cpp::build_status(ui, &state.cpp_build),
        }
    });
    ui.add_space(4.0);
    ui.separator();
    match state.messages.page {
        MessagesPage::Level => level_page(ui, &problems, &mut commands),
        page => build_cpp::ui_build_page(ui, &mut state, page == MessagesPage::BuildOutput),
    }
}

/// The Level page's top line: whose problems, how many, when checked.
pub fn level_summary(problems: &LevelProblems, on: Option<CheckedOn>) -> String {
    if problems.checks == 0 {
        return "Not checked yet".to_owned();
    }
    let counts = [(Severity::Error, "error"), (Severity::Warning, "warning"), (Severity::Info, "note")]
        .map(|(severity, word)| plural(problems.count(severity), word))
        .join(", ");
    let name = if problems.checked_level.is_empty() { "Untitled" } else { &problems.checked_level };
    let when = match on {
        Some(CheckedOn::Opening) => "as it opened",
        Some(CheckedOn::Saving) => "as it was saved",
        Some(CheckedOn::Asking) | None => "just now",
    };
    format!("{name}: {counts} (checked {when})")
}

fn plural(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

/// What a click on a line's link asks for.
enum Follow {
    /// Its name, and its place in the level's list if known.
    Object(String, Option<usize>),
    Asset(String),
}

/// The level's problems: what the check found, then what the engine said.
fn level_page(ui: &mut egui::Ui, problems: &LevelProblems, commands: &mut Commands) {
    let mut follow = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(2.0);
        if problems.checks == 0 && problems.reported.is_empty() {
            let hint = "Check Level (or Build > Check Level) lists the level's problems here: missing files and classes, objects named that are gone, things outside the level or placed twice.";
            ui.label(egui::RichText::new(hint).color(theme::TEXT_DIM));
        } else if problems.checked.is_empty() && problems.reported.is_empty() {
            ui.label(egui::RichText::new("No problems found.").color(theme::TEXT_DIM));
        }
        for (i, problem) in problems.all().enumerate() {
            if let Some(clicked) = problem_row(ui, i, problem) {
                follow = Some(clicked);
            }
        }
    });
    match follow {
        Some(Follow::Object(name, at)) => commands.queue(move |world: &mut World| select_object(world, at, &name)),
        Some(Follow::Asset(path)) => commands.queue(move |world: &mut World| world.resource_mut::<EditorState>().content.reveal(&path)),
        None => {}
    }
}

/// One problem: its icon, what found it if not the check, its object and its file
/// as links, what's wrong. What was clicked.
fn problem_row(ui: &mut egui::Ui, index: usize, problem: &LevelProblem) -> Option<Follow> {
    let (icon, colour) = match problem.severity {
        Severity::Error => (icons::X_CIRCLE, theme::STOP),
        Severity::Warning => (icons::WARNING, theme::ACCENT),
        Severity::Info => (icons::INFO, theme::TEXT_DIM),
    };
    let mut clicked = None;
    let fill = if index % 2 == 1 { theme::BG_THUMB } else { egui::Color32::TRANSPARENT };
    egui::Frame::new().fill(fill).inner_margin(egui::Margin::symmetric(0, 3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(icon).size(15.0).color(colour));
            if problem.source != ProblemSource::Check {
                ui.label(egui::RichText::new(problem.source.label()).color(theme::TEXT_DIM));
            }
            if let Some(object) = &problem.object {
                if ui.link(object).on_hover_text("Select it in the Scene and the viewport").clicked() {
                    clicked = Some(Follow::Object(object.clone(), problem.object_at));
                }
            }
            if let Some(asset) = &problem.asset {
                if ui.link(asset).on_hover_text("Show it in Assets").clicked() {
                    clicked = Some(Follow::Asset(asset.clone()));
                }
            }
            ui.label(egui::RichText::new(&problem.text).color(theme::TEXT));
        });
    });
    clicked
}

/// Selects a line's object and looks at it: the `at`-th of the level's list
/// ([`LevelProblem::object_at`]) while it's still called `name`, else (the level
/// changed since the check) the first called `name` in the Scene's order, as play
/// finds a name; says so if none is.
pub fn select_object(world: &mut World, at: Option<usize>, name: &str) {
    let listed = at.and_then(|at| level_object_entities(world).get(at).copied());
    let entity = listed.filter(|e| world.get::<Name>(*e).is_some_and(|n| n.as_str() == name)).or_else(|| first_named(world, name));
    let Some(entity) = entity else {
        world.resource_mut::<EditorState>().toasts.info(format!("\"{name}\" isn't in the level any more: Check Level again"));
        return;
    };
    world.resource_mut::<EditorState>().selected.set([entity]);
    crate::camera::focus_on(world, &[entity]);
}

/// The level's first object called `name` in the Scene's order.
fn first_named(world: &mut World, name: &str) -> Option<Entity> {
    let mut objects = world.query_filtered::<(Entity, &Name, Option<&ListOrder>), InLevel>();
    let mut named: Vec<(Option<ListOrder>, Entity)> =
        objects.iter(world).filter(|(_, n, _)| n.as_str() == name).map(|(e, _, order)| (order.copied(), e)).collect();
    named.sort();
    named.first().map(|(_, e)| *e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::level::{LevelObjectData, ObjectKind};

    #[test]
    fn the_summary_says_how_many_of_each_and_when() {
        let mut problems = LevelProblems::default();
        assert_eq!(level_summary(&problems, None), "Not checked yet");
        problems.checks = 1;
        problems.checked_level = "Apartment".into();
        assert_eq!(level_summary(&problems, Some(CheckedOn::Opening)), "Apartment: 0 errors, 0 warnings, 0 notes (checked as it opened)");
        let problem = |severity| LevelProblem { severity, source: ProblemSource::Check, object: None, object_at: None, asset: None, text: String::new() };
        problems.checked = vec![problem(Severity::Error), problem(Severity::Warning), problem(Severity::Warning)];
        problems.reported = vec![problem(Severity::Info)];
        assert_eq!(level_summary(&problems, Some(CheckedOn::Saving)), "Apartment: 1 error, 2 warnings, 1 note (checked as it was saved)");
    }

    fn app() -> App {
        let mut app = nos_engine::testing::test_app_with(60.0, nos_engine::level::LevelPlugin);
        app.insert_resource(EditorState::default()).init_resource::<nos_engine::bake::BakeCountdown>();
        nos_engine::testing::stop(&mut app);
        app
    }

    #[test]
    fn a_level_is_checked_as_it_opens_and_is_saved_not_each_frame() {
        let mut app = app();
        let file = std::env::temp_dir().join(format!("nos_messages_{}.level.ron", std::process::id()));
        let mut broken = nos_engine::level::Level::empty("Broken");
        let lamp = ObjectKind::Model { path: "Meshes/not_there.glb".into(), animated: false, autoplay: None };
        broken.objects.push(LevelObjectData::new("Lamp", Transform::IDENTITY, lamp));
        broken.save(&file).unwrap();
        app.add_systems(Update, check_on_open_or_save);
        app.update();
        assert_eq!(app.world().resource::<LevelProblems>().checks, 0, "nothing opened");
        app.world_mut().send_event(nos_engine::level::LevelCommand::Load(file.clone()));
        app.update();
        let checks = |app: &App| app.world().resource::<LevelProblems>().checks;
        assert_eq!(checks(&app), 1);
        assert_eq!(app.world().resource::<EditorState>().messages.checked_on, Some(CheckedOn::Opening));
        let problems = app.world().resource::<LevelProblems>();
        assert_eq!(problems.checked[0].line(), "\"Lamp\" uses Meshes/not_there.glb, which isn't in the game's assets");
        app.update();
        app.update();
        assert_eq!(checks(&app), 1, "not again until something happens");
        app.world_mut().send_event(nos_engine::level::LevelCommand::Save(file.clone()));
        app.update();
        assert_eq!((checks(&app), app.world().resource::<EditorState>().messages.checked_on), (2, Some(CheckedOn::Saving)));
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_lines_object_is_the_one_it_is_about_of_several_of_its_name() {
        let mut app = app();
        let lamp = |x| LevelObjectData::new("Lamp", Transform::from_xyz(x, 1.0, 0.0), ObjectKind::Empty);
        let first = nos_engine::level::spawn_object(app.world_mut(), &lamp(3.0));
        let second = nos_engine::level::spawn_object(app.world_mut(), &lamp(0.0));
        let twin = nos_engine::level::spawn_object(app.world_mut(), &lamp(0.0));
        app.update();
        nos_engine::level::checks::check_open_level(app.world_mut());
        let problems = app.world().resource::<LevelProblems>();
        let placed_twice = problems.checked.iter().find(|p| p.text.contains("placed twice")).expect("the later twin's").clone();
        assert_eq!(placed_twice.object_at, Some(2));
        select_object(app.world_mut(), placed_twice.object_at, "Lamp");
        assert_eq!(app.world().resource::<EditorState>().selected.all(), [twin], "the one it's about, not the first Lamp");
        select_object(app.world_mut(), Some(1), "Lamp");
        assert_eq!(app.world().resource::<EditorState>().selected.all(), [second]);
        // Renamed since: the first of the name.
        app.world_mut().entity_mut(twin).insert(Name::new("Bulb"));
        select_object(app.world_mut(), Some(2), "Lamp");
        assert_eq!(app.world().resource::<EditorState>().selected.all(), [first]);
        select_object(app.world_mut(), None, "Gone");
        assert_eq!(app.world().resource::<EditorState>().selected.all(), [first], "kept");
    }

    #[test]
    fn a_hot_reload_checks_the_level_again() {
        use nos_engine::actor::cpp::{CppHotReloadReport, CppReloadOutcome};
        let mut app = app();
        app.add_event::<CppHotReloadReport>().add_systems(Update, check_after_hot_reload);
        let report = |outcome| CppHotReloadReport { file: "Game.dll".into(), by_hand: false, outcome };
        app.world_mut().send_event(report(CppReloadOutcome::WaitsForFile));
        app.update();
        assert_eq!(app.world().resource::<LevelProblems>().checks, 0, "not reloaded yet");
        let reloaded = CppReloadOutcome::Reloaded {
            classes: vec![],
            data_kinds: vec![],
            note: None,
            fields_gone: vec![],
            classes_gone: vec![],
            data_kinds_gone: vec![],
            left_out: vec![],
        };
        app.world_mut().send_event(report(reloaded));
        app.update();
        assert_eq!(app.world().resource::<LevelProblems>().checks, 1);
    }
}
