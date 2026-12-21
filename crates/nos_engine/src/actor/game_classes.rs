//! Which classes run the game in a level: the one that holds its rules, the
//! player's, and the one that shows what's on the screen over the view. Chosen
//! in Level Settings > Game ([`GameClasses`], saved as the level's `game`),
//! else the project's own (Project Settings > Levels:
//! [`ProjectLevels`](crate::project::ProjectLevels)). Unreal: the game mode
//! (`AWorldSettings::DefaultGameMode`, Project Settings > Maps & Modes > Default
//! GameMode) and its `DefaultPawnClass` and `HUDClass`.
//!
//! As play starts (and as another level opens while playing) the rules class
//! and the HUD class are each made on an object of their own, named for the
//! class, until play stops: [`world.game_rules`](super::group::WorldGroup::game_rules)
//! and [`world.hud`](super::group::WorldGroup::hud) find them. The player class
//! goes on the level's Player objects that have no class of their own (one
//! that has keeps it, as a character placed in an Unreal level that the player
//! takes over). What they do is the game's (rule 13): the engine only makes them.

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::{ActorData, ActorRegistry, SpawnedInPlay};
use crate::{
    level::{spawn_object, CurrentLevel, LevelObject, LevelObjectData, ObjectKind},
    player::PlayerController,
    project::ProjectSettings,
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<GameClasses>().add_systems(OnExit(EngineMode::Playing), end_game_classes);
}

/// On Stop: started again at the next Play, and no Player marked as given its
/// class (the class itself goes with what Stop puts back).
fn end_game_classes(mut commands: Commands, given: Query<Entity, With<ClassFromGame>>) {
    commands.remove_resource::<StartedFor>();
    for e in &given {
        commands.entity(e).remove::<ClassFromGame>();
    }
}

/// Level Settings > Game: the classes this level's game runs with. Each is the
/// level's own when set (an empty name: none), else the project's (Project
/// Settings > Levels). Unreal: World Settings' GameMode Override, with its
/// `DefaultPawnClass` and `HUDClass`.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameClasses {
    /// The class that holds the level's rules, made on an object of its own as
    /// play starts. Unreal: `AGameModeBase` (the GameMode Override itself).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules_class: Option<String>,
    /// The class of a Player object without one of its own. Unreal:
    /// `AGameModeBase::DefaultPawnClass`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_class: Option<String>,
    /// The class that shows what's on the screen over the view, made on an
    /// object of its own as play starts. Unreal: `AGameModeBase::HUDClass`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hud_class: Option<String>,
}

/// One of the classes of [`GameClasses`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameClass {
    Rules,
    Player,
    Hud,
}

impl GameClass {
    pub const ALL: [Self; 3] = [Self::Rules, Self::Player, Self::Hud];
}

impl GameClasses {
    /// The level's own choice for `which`: none follows the project; an empty
    /// name is none of its own.
    pub fn own(&self, which: GameClass) -> &Option<String> {
        match which {
            GameClass::Rules => &self.rules_class,
            GameClass::Player => &self.player_class,
            GameClass::Hud => &self.hud_class,
        }
    }

    /// [`Self::own`], to change: Level Settings > Game's tick box and list.
    pub fn own_mut(&mut self, which: GameClass) -> &mut Option<String> {
        match which {
            GameClass::Rules => &mut self.rules_class,
            GameClass::Player => &mut self.player_class,
            GameClass::Hud => &mut self.hud_class,
        }
    }

    /// The class used for `which`: the level's own, else the project's; none
    /// if that's empty.
    pub fn used<'a>(&'a self, which: GameClass, project: Option<&'a ProjectSettings>) -> Option<&'a str> {
        let name = match self.own(which) {
            Some(own) => own.as_str(),
            None => project.map_or("", |p| p.levels.default_class(which)),
        };
        Some(name.trim()).filter(|name| !name.is_empty())
    }

    /// Nothing of its own: as a level that doesn't say, written as nothing.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// On the object made for the level's rules class.
#[derive(Component)]
pub(crate) struct GameRulesObject;

/// On the object made for the HUD class.
#[derive(Component)]
pub(crate) struct HudObject;

/// On a Player given the player class as play started: the class isn't its own,
/// so what's kept of it after play ([`object_as_placed`](super::object_as_placed))
/// has none.
#[derive(Component)]
pub(crate) struct ClassFromGame;

/// The game's classes were started for this level (its
/// [`CurrentLevel::generation`]) in this play.
#[derive(Resource)]
struct StartedFor(u32);

/// As play starts, and as another level opens while playing: the rules and HUD
/// classes are made, and Player objects without a class get the player class,
/// before classes are created for the frame (`create_actors`). A class there's
/// none of is left out, with a warning.
pub(crate) fn start_game_classes(world: &mut World) {
    let generation = world.get_resource::<CurrentLevel>().map_or(0, |level| level.generation);
    if world.get_resource::<StartedFor>().is_some_and(|started| started.0 == generation) {
        return;
    }
    world.insert_resource(StartedFor(generation));
    let own = world.get_resource::<GameClasses>().cloned().unwrap_or_default();
    let project = world.get_resource::<ProjectSettings>();
    let chosen: Vec<(GameClass, String)> = GameClass::ALL
        .into_iter()
        .filter_map(|which| own.used(which, project).map(|class| (which, class.to_owned())))
        .collect();
    for (which, class) in chosen {
        if !world.resource::<ActorRegistry>().0.contains_key(&class) {
            warn!("Level Settings > Game: there is no class \"{class}\" ({which:?}); is it registered with `add_actor`?");
            continue;
        }
        match which {
            GameClass::Player => {
                let mut players = world.query_filtered::<Entity, (With<PlayerController>, With<LevelObject>, Without<ActorData>)>();
                let players: Vec<Entity> = players.iter(world).collect();
                for player in players {
                    world.entity_mut(player).insert((ActorData::new(&class), ClassFromGame));
                }
            }
            GameClass::Rules | GameClass::Hud => {
                let data = LevelObjectData::new(&class, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new(&class));
                let made = spawn_object(world, &data);
                let mut made = world.entity_mut(made);
                made.insert(SpawnedInPlay);
                match which {
                    GameClass::Rules => made.insert(GameRulesObject),
                    _ => made.insert(HudObject),
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ClassFields},
        level::{replace_level, Level},
        testing::{run, stop, test_app_with},
    };

    /// Counts its ticks; says whether the world finds it as the rules or the HUD.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Keeper {
        #[serde(skip)]
        ticks: u32,
        #[serde(skip)]
        is_rules: bool,
        #[serde(skip)]
        is_hud: bool,
    }

    impl Actor for Keeper {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let me = ctx.me();
            self.is_rules = ctx.world().game_rules() == Some(me);
            self.is_hud = ctx.world().hud() == Some(me);
        }

        fn on_tick(&mut self, _ctx: &mut ActorContext, _dt: f32) {
            self.ticks += 1;
        }
    }

    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    struct Walker {}

    impl Actor for Walker {}

    fn app() -> App {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.add_actor::<Keeper>().add_actor::<Walker>();
        });
        app.init_resource::<CurrentLevel>().init_resource::<crate::bake::BakeCountdown>();
        app
    }

    fn named(app: &mut App, name: &str) -> Vec<Entity> {
        let mut query = app.world_mut().query::<(Entity, &Name)>();
        query.iter(app.world()).filter(|(_, n)| n.as_str() == name).map(|(e, _)| e).collect()
    }

    fn class_of(app: &App, e: Entity) -> Option<String> {
        app.world().get::<ActorData>(e).map(|data| data.class.clone())
    }

    fn level(game: GameClasses) -> Level {
        let mut level = Level::empty("Game");
        level.game = game;
        level.objects.push(LevelObjectData::new("Player", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Player));
        let own = LevelObjectData::new("Other Player", Transform::from_xyz(3.0, 1.0, 0.0), ObjectKind::Player).with_actor(ActorData::new("Keeper"));
        level.objects.push(own);
        level
    }

    #[test]
    fn a_level_that_says_nothing_writes_nothing() {
        assert_eq!(ron::to_string(&GameClasses::default()).unwrap(), "()");
        let level = Level::from_ron("(name: \"Old\", objects: [])").unwrap();
        assert!(level.game.is_default());
        let own = GameClasses { rules_class: Some("Keeper".into()), player_class: Some(String::new()), hud_class: None };
        let back: GameClasses = ron::from_str(&ron::to_string(&own).unwrap()).unwrap();
        assert_eq!(back, own);
    }

    /// The level's own, else the project's; an empty name is none, for the
    /// level's own too.
    #[test]
    fn the_levels_own_classes_come_before_the_projects() {
        let mut project = ProjectSettings::default();
        project.levels.player_class = "Walker".into();
        project.levels.hud_class = "Keeper".into();
        let own = GameClasses { rules_class: Some("Keeper".into()), player_class: None, hud_class: Some(" ".into()) };
        assert_eq!(own.used(GameClass::Rules, Some(&project)), Some("Keeper"));
        assert_eq!(own.used(GameClass::Player, Some(&project)), Some("Walker"), "the project's");
        assert_eq!(own.used(GameClass::Hud, Some(&project)), None, "the level's own: none");
        assert_eq!(GameClasses::default().used(GameClass::Player, None), None);
    }

    #[test]
    fn play_makes_the_rules_and_hud_and_gives_the_player_its_class_until_stop() {
        let mut app = app();
        let mut project = ProjectSettings::default();
        project.levels.player_class = "Walker".into();
        app.insert_resource(project);
        let game = GameClasses { rules_class: Some("Keeper".into()), hud_class: Some("Keeper".into()), player_class: None };
        replace_level(app.world_mut(), &level(game));
        run(&mut app, 0.2);
        let keepers = named(&mut app, "Keeper");
        assert_eq!(keepers.len(), 2, "the rules' and the HUD's");
        let said: Vec<(bool, bool)> = keepers.iter().map(|e| {
            let keeper = app.world().get::<Keeper>(*e).unwrap();
            assert!(keeper.ticks > 5, "they run");
            (keeper.is_rules, keeper.is_hud)
        }).collect();
        assert!(said.contains(&(true, false)) && said.contains(&(false, true)), "{said:?}");
        let (player, other) = (named(&mut app, "Player")[0], named(&mut app, "Other Player")[0]);
        assert_eq!(class_of(&app, player).as_deref(), Some("Walker"), "the project's player class");
        assert!(app.world().get::<Walker>(player).is_some());
        assert_eq!(class_of(&app, other).as_deref(), Some("Keeper"), "its own kept");
        // As placed (what Keep Changes keeps): the class given isn't its own.
        let placed = |app: &App, e: Entity| crate::actor::object_as_placed(app.world(), e).unwrap().actor.map(|a| a.class);
        assert_eq!((placed(&app, player), placed(&app, other).as_deref()), (None, Some("Keeper")));

        // Only once in a play.
        run(&mut app, 0.2);
        assert_eq!(named(&mut app, "Keeper").len(), 2);

        stop(&mut app);
        assert!(named(&mut app, "Keeper").is_empty(), "gone on Stop");
        assert_eq!(class_of(&app, player), None, "the Player as placed");
        assert!(app.world().get::<Walker>(player).is_none());
        assert!(app.world().get::<ClassFromGame>(player).is_none(), "nor marked");
        assert_eq!(class_of(&app, other).as_deref(), Some("Keeper"));

        // And again as play starts again.
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(&mut app, 0.2);
        assert_eq!(named(&mut app, "Keeper").len(), 2);
    }

    /// Another level opened while playing runs with its own classes; one there's
    /// none of is left out.
    #[test]
    fn another_level_opened_while_playing_has_its_own() {
        let mut app = app();
        replace_level(app.world_mut(), &level(GameClasses { rules_class: Some("Keeper".into()), ..default() }));
        run(&mut app, 0.2);
        assert_eq!(named(&mut app, "Keeper").len(), 1);
        let game = GameClasses { hud_class: Some("Walker".into()), rules_class: Some("Nothing".into()), player_class: Some("Keeper".into()) };
        replace_level(app.world_mut(), &level(game));
        run(&mut app, 0.2);
        assert_eq!(named(&mut app, "Walker").len(), 1, "its HUD");
        assert!(named(&mut app, "Nothing").is_empty(), "no such class");
        let rules = named(&mut app, "Keeper");
        assert!(rules.is_empty(), "the other level's rules went with it");
        let player = named(&mut app, "Player")[0];
        assert_eq!(class_of(&app, player).as_deref(), Some("Keeper"));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: player };
        assert_eq!(ctx.world().game_rules(), None);
        assert!(ctx.world().hud().is_some());
    }
}
