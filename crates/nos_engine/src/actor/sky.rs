//! The sky and the wind from game code: the time of day
//! ([`crate::render::time_of_day`]), how hard the wind blows and where to
//! ([`crate::render::wind`]), until play stops. Like Unreal's directional light
//! turned from code with the sky following it. How fast time goes by is the
//! game's: it sets the time as often as it wants (rule 13). The sun itself is
//! the level's Directional Light, changed with the `light` functions.

use bevy::prelude::*;

use super::{group::SkyGroup, StopSet};
use crate::{
    level::{LevelObject, ObjectKind},
    render::{sky::Sky, time_of_day::{time_of, within_a_day}, wind::{clamp_wind, Wind}, NosEnvironment},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.add_systems(OnExit(EngineMode::Playing), put_back.in_set(StopSet::Cleanup));
}

/// Level Settings' Wind as it was before game code changed it. Taken away with
/// the level it belongs to (`level::replace_level`).
#[derive(Resource)]
pub(crate) struct BeforeGame {
    wind: Wind,
}

/// The level's Wind as it was before game code changed it, if it did: what the
/// level's own settings are (`level::opening`, another level opened while playing).
pub(crate) fn wind_before_game(world: &World) -> Option<Wind> {
    world.get_resource::<BeforeGame>().map(|before| before.wind)
}

/// The skies' time goes back with their objects (`restore_level`).
fn put_back(mut commands: Commands, before: Option<Res<BeforeGame>>, mut env: ResMut<NosEnvironment>) {
    if let Some(before) = before {
        env.wind = before.wind;
        commands.remove_resource::<BeforeGame>();
    }
}

/// The level's settings, to change its wind until play stops.
fn change(world: &mut World) -> Mut<'_, NosEnvironment> {
    let before = BeforeGame { wind: world.resource::<NosEnvironment>().wind };
    if !world.contains_resource::<BeforeGame>() {
        world.insert_resource(before);
    }
    world.resource_mut::<NosEnvironment>()
}

impl SkyGroup<'_, '_> {
    /// Sets the time of day in hours, 0 to 24 (18.5 is half past six in the
    /// evening; more or less goes round: 25 is 1), until play stops: the sky's
    /// sun or moon, colours and stars, and the level's sun, ambient light, fog
    /// and clouds are those of that time from the next frame. Every Sky object
    /// of the level gets it, so one shown later has it too. How fast time goes
    /// by is the game's: call it as often as it should change. Lit per vertex,
    /// the light baked into static objects stays as it was baked; the sky, the
    /// fog, moving objects and what isn't baked follow; lit per pixel, a sun
    /// whose light is baked (its Mobility Baked) doesn't turn either, and says
    /// so once (`light.mobility` reads Baked). False if the level has
    /// no Sky, or `hours` isn't a number. Unreal: the directional light's
    /// `SetActorRotation` with the sky following it, or the Sun and Sky actor's
    /// Solar Time.
    pub fn set_time_of_day(self, hours: f32) -> bool {
        if !hours.is_finite() {
            return false;
        }
        let time = Some(within_a_day(hours));
        let mut found = false;
        let mut objects = self.ctx.ecs.query::<(Entity, &mut LevelObject)>();
        let mut skies = Vec::new();
        for (entity, mut object) in objects.iter_mut(self.ctx.ecs) {
            let ObjectKind::Sky(Sky { time: now, .. }) = &object.0 else { continue };
            found = true;
            skies.push(entity);
            // Changed only if it is: others look at objects that changed.
            if *now != time {
                if let ObjectKind::Sky(sky) = &mut object.0 {
                    sky.time = time;
                }
            }
        }
        if let Some(sky) = skies.first() {
            super::light::warn_sun_stays_baked(self.ctx.ecs, *sky);
        }
        found
    }

    /// The time of day in hours, 0 up to 24: the one set, or the Sky's own
    /// (Properties > Time of day). `None` if it has none, or the level has no
    /// Sky. Unreal: the Sun and Sky actor's Solar Time.
    pub fn time_of_day(self) -> Option<f32> {
        let mut objects = self.ctx.ecs.query::<(&LevelObject, Option<&InheritedVisibility>)>();
        let mut hidden = None;
        for (object, visible) in objects.iter(self.ctx.ecs) {
            let ObjectKind::Sky(sky) = &object.0 else { continue };
            if visible.is_some_and(|v| v.get()) {
                return time_of(sky);
            }
            hidden = hidden.or(Some(sky));
        }
        hidden.and_then(time_of)
    }

    /// How hard the wind blows, 0 (still air) to 10, until play stops: Level
    /// Settings' Wind strength; 1 is an ordinary wind, 3 a storm. Grass, trees
    /// and whatever else is set to sway lean and swing as much more. Set it a
    /// little more each frame for a storm that rises. What isn't a number counts
    /// as 0. Unreal: `UWindDirectionalSourceComponent::SetStrength`.
    pub fn set_wind_strength(self, strength: f32) {
        let strength = clamp_wind(strength);
        let world = &mut *self.ctx.ecs;
        if world.resource::<NosEnvironment>().wind.strength != strength {
            change(world).wind.strength = strength;
        }
    }

    /// Unreal: `UWindDirectionalSourceComponent::Strength`.
    pub fn wind_strength(self) -> f32 {
        self.ctx.ecs.resource::<NosEnvironment>().wind.strength()
    }

    /// Where the wind blows to, as a direction in the world, until play stops:
    /// Level Settings' Wind direction. Only its way along the ground counts. False,
    /// and nothing changes, if it has none (zero, straight up or down) or isn't
    /// numbers. Unreal: `SetActorRotation` of the Wind Directional Source.
    pub fn set_wind_direction(self, towards: Vec3) -> bool {
        let Some(direction) = Wind::direction_of(towards) else { return false };
        let world = &mut *self.ctx.ecs;
        if world.resource::<NosEnvironment>().wind.direction != direction {
            change(world).wind.direction = direction;
        }
        true
    }

    /// Where the wind blows to: a unit vector along the ground. Unreal:
    /// `GetActorForwardVector` of the Wind Directional Source.
    pub fn wind_direction(self) -> Vec3 {
        self.ctx.ecs.resource::<NosEnvironment>().wind.towards()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::ActorContext,
        level::{collect_level, replace_level, spawn_object, LevelObjectData},
        testing::{run, stop, test_app},
    };

    fn sky(name: &str, sky: Sky) -> LevelObjectData {
        LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Sky(sky))
    }

    #[test]
    fn the_time_is_set_on_the_levels_skies_and_put_back_on_stop() {
        let mut app = test_app(60.0);
        let other = LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty);
        let thing = spawn_object(app.world_mut(), &other);
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert!(!ctx.sky().set_time_of_day(6.0), "no sky");
        assert_eq!(ctx.sky().time_of_day(), None);
        let odd = spawn_object(app.world_mut(), &sky("Odd", Sky { time: Some(f32::NAN), ..Sky::day() }));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert_eq!(ctx.sky().time_of_day(), None, "not a number, as written by hand in a file");
        app.world_mut().despawn(odd);

        spawn_object(app.world_mut(), &sky("Sky", Sky::day()));
        let later = spawn_object(app.world_mut(), &sky("Later", Sky { time: Some(3.0), ..Sky::dusk() }));
        app.world_mut().entity_mut(later).insert(Visibility::Hidden);
        run(&mut app, 0.1);
        let before = collect_level(app.world_mut(), "").objects;
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: thing };
        assert_eq!(ctx.sky().time_of_day(), None, "the one shown has none");
        assert!(ctx.sky().set_time_of_day(25.5));
        assert_eq!(ctx.sky().time_of_day(), Some(1.5), "goes round");
        assert!(!ctx.sky().set_time_of_day(f32::NAN));
        assert_eq!(ctx.sky().time_of_day(), Some(1.5));
        let times: Vec<Option<f32>> = collect_level(app.world_mut(), "")
            .objects
            .iter()
            .filter_map(|o| if let ObjectKind::Sky(sky) = &o.kind { Some(sky.time) } else { None })
            .collect();
        assert_eq!(times, [Some(1.5); 2]);

        stop(&mut app);
        assert_eq!(collect_level(app.world_mut(), "").objects, before);
    }

    #[test]
    fn the_wind_is_changed_and_put_back_on_stop() {
        let thing = LevelObjectData::new("Thing", Transform::IDENTITY, ObjectKind::Empty);
        let mut app = test_app(60.0);
        let id = spawn_object(app.world_mut(), &thing);
        let level = Wind { strength: 0.5, direction: 180.0 };
        app.world_mut().resource_mut::<NosEnvironment>().wind = level;
        run(&mut app, 0.1);
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: id };
        assert!(ctx.sky().wind_direction().abs_diff_eq(Vec3::Z, 1e-6));
        for (set, kept) in [(3.0, 3.0), (-1.0, 0.0), (f32::NAN, 0.0), (1000.0, 10.0)] {
            ctx.sky().set_wind_strength(set);
            assert_eq!(ctx.sky().wind_strength(), kept, "{set}");
        }
        assert!(ctx.sky().set_wind_direction(Vec3::new(-5.0, 3.0, 0.0)));
        for nowhere in [Vec3::ZERO, Vec3::Y, Vec3::NAN, Vec3::splat(f32::INFINITY)] {
            assert!(!ctx.sky().set_wind_direction(nowhere), "{nowhere}");
        }
        assert!(ctx.sky().wind_direction().abs_diff_eq(Vec3::NEG_X, 1e-6));
        stop(&mut app);
        assert_eq!(app.world().resource::<NosEnvironment>().wind, level, "as the level says");

        // Another level opened meanwhile keeps its own.
        let mut app = test_app(60.0);
        let id = spawn_object(app.world_mut(), &thing);
        run(&mut app, 0.1);
        ActorContext { ecs: app.world_mut(), entity: id }.sky().set_wind_strength(4.0);
        let mut next = crate::level::Level::empty("Next");
        next.environment.wind.strength = 2.0;
        app.init_resource::<crate::level::CurrentLevel>();
        app.init_resource::<crate::bake::BakeCountdown>();
        replace_level(app.world_mut(), &next);
        stop(&mut app);
        assert_eq!(app.world().resource::<NosEnvironment>().wind.strength, 2.0);
    }
}
