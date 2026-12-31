//! The `particles` group: particle systems (`.particles.ron` files of emitters) played
//! where game code says, at a place or attached to an object, and any particles (a
//! Particles object or component of the level, or a system spawned) started and
//! stopped, and a system's user parameters set on what plays it. Like Unreal's
//! `UNiagaraFunctionLibrary::SpawnSystemAtLocation` / `SpawnSystemAttached` and
//! `UNiagaraComponent::Activate` / `Deactivate` / `IsActive` / `SetVariableFloat` /
//! `SetVariableLinearColor` (rule 14).

use bevy::prelude::*;

use super::{group::ParticlesGroup, SpawnedInPlay};
use crate::{
    level::opening::MadeBy,
    particles::{self, ParameterValue, ParticleSpawnOptions},
};

impl ParticlesGroup<'_, '_> {
    /// Plays the particle system `system` (a `.particles.ron` file of `assets/`, best a
    /// class's field of `AssetKind::ParticleSystem`) at `at`: its emitters give off
    /// particles from there, turned and scaled with it. It goes by itself once it's
    /// done (every emitter's duration over and its last particles gone; one that gives
    /// them off for as long as it's on: once deactivated and its last gone), with the
    /// old level when another opens, and when play stops. Gives it, for
    /// [`activate`](Self::activate) and the others; none (said in the log) if the file
    /// can't be read or has no emitters. Unreal:
    /// `UNiagaraFunctionLibrary::SpawnSystemAtLocation` with Auto Destroy; Unity:
    /// `Instantiate` of a particle system; Godot: a `GPUParticles3D` with One Shot.
    pub fn spawn_at(self, system: &str, at: Transform) -> Option<Entity> {
        spawn(self.ctx, system, at, ParticleSpawnOptions::default(), "particles.spawn_at")
    }

    /// Plays `system` at `at` as [`spawn_at`](Self::spawn_at) does, as `options` say:
    /// without Auto Destroy it stays once done ([`is_active`](Self::is_active) false), to
    /// be [`activate`](Self::activate)d again, until the level closes, play stops or
    /// `world.despawn` destroys it (Unreal: `DestroyComponent`);
    /// without Auto Activate it gives off nothing until activated (and isn't done, or
    /// gone, before that). Unreal: `UNiagaraFunctionLibrary::SpawnSystemAtLocation`'s
    /// `bAutoDestroy` and `bAutoActivate`; Unity: Stop Action Destroy and Play On Awake.
    pub fn spawn_at_with(self, system: &str, at: Transform, options: ParticleSpawnOptions) -> Option<Entity> {
        spawn(self.ctx, system, at, options, "particles.spawn_at_with")
    }

    /// Plays `system` as [`spawn_at`](Self::spawn_at) does, attached to `to` at `point`
    /// (a bone or point of its model by name, as `transform.attach_to`; "" for the
    /// object itself) and `offset` from there: it moves and turns with it, its
    /// particles out staying where they were given off. If `to` is destroyed it's let
    /// go of where it is, and goes once done. None (said in the log) if the file can't
    /// be read or has no emitters, `to` isn't there or has no such point. Unreal:
    /// `UNiagaraFunctionLibrary::SpawnSystemAttached` (`KeepRelativeOffset`).
    pub fn spawn_attached(self, system: &str, to: Entity, point: &str, offset: Transform) -> Option<Entity> {
        spawn_attached(self.ctx, system, to, point, offset, ParticleSpawnOptions::default(), "particles.spawn_attached")
    }

    /// Plays `system` attached to `to` as [`spawn_attached`](Self::spawn_attached) does,
    /// as `options` say (as [`spawn_at_with`](Self::spawn_at_with)). Unreal:
    /// `UNiagaraFunctionLibrary::SpawnSystemAttached`'s `bAutoDestroy` and
    /// `bAutoActivate`.
    pub fn spawn_attached_with(self, system: &str, to: Entity, point: &str, offset: Transform, options: ParticleSpawnOptions) -> Option<Entity> {
        spawn_attached(self.ctx, system, to, point, offset, options, "particles.spawn_attached_with")
    }

    /// Starts `particles` giving off particles again: a Particles object or component
    /// of the level, or a system [`spawn_at`](Self::spawn_at) gave. If it was off (or
    /// done) it starts from its beginning, its delay and burst again; with `reset` it
    /// does so when it's on too, and the particles it has out go at once. Nothing for
    /// what isn't particles. Unreal: `UNiagaraComponent::Activate(bReset)`.
    pub fn activate(self, particles: Entity, reset: bool) {
        if let Some(mut source) = particles::source_mut(self.ctx.ecs, particles) {
            source.activate(reset);
        }
    }

    /// Stops `particles` giving off new ones; those out live on and die as they would.
    /// [`activate`](Self::activate) starts it again; one [`spawn_at`](Self::spawn_at)
    /// gave goes once its last are gone. Play starting and stopping turns every
    /// Particles object back on. Unreal: `UNiagaraComponent::Deactivate`.
    pub fn deactivate(self, particles: Entity) {
        if let Some(mut source) = particles::source_mut(self.ctx.ecs, particles) {
            source.inactive = true;
        }
    }

    /// Whether `particles` is on: giving off particles or waiting for its delay, until
    /// it's deactivated or every emitter is done (its duration over, without repeating,
    /// and its last particles gone). False for what isn't particles. Unreal:
    /// `UNiagaraComponent::IsActive`.
    pub fn is_active(self, particles: Entity) -> bool {
        particles::source_mut(self.ctx.ecs, particles).is_some_and(|source| !source.inactive)
    }

    /// Sets the number `name`, a user parameter of the particle system `particles` plays
    /// (a Particles object or component of the level, or a system spawned), to `value`
    /// there: the emitter settings it scales (its Rate, Burst, Life, Size or Speed) follow
    /// it from the next frame, for as long as it plays or until set again; play stopping
    /// gives every one its default again. Nothing (said in the log) if it plays no particle
    /// system, its system has no number of that name, or `value` isn't a number. Unreal:
    /// `UNiagaraComponent::SetVariableFloat`; Unity: `VisualEffect.SetFloat` (a VFX Graph's
    /// exposed property).
    pub fn set_number(self, particles: Entity, name: &str, value: f32) {
        set(self.ctx, particles, name, ParameterValue::Number(value), "particles.set_number");
    }

    /// Sets the colour `name`, a user parameter of the particle system `particles` plays,
    /// to `colour` there, as [`set_number`](Self::set_number) does a number: the
    /// particles' colour it tints (times each of red, green, blue and alpha) follows it.
    /// Unreal: `UNiagaraComponent::SetVariableLinearColor`; Unity: `VisualEffect.SetVector4`.
    pub fn set_colour(self, particles: Entity, name: &str, colour: Color) {
        let colour = colour.to_srgba();
        set(self.ctx, particles, name, ParameterValue::Colour([colour.red, colour.green, colour.blue, colour.alpha]), "particles.set_colour");
    }
}

/// [`ParticlesGroup::set_number`] and `set_colour`, called as `called`.
fn set(ctx: &mut super::ActorContext, particles: Entity, name: &str, value: ParameterValue, called: &str) {
    let finite = match value {
        ParameterValue::Number(number) => number.is_finite(),
        ParameterValue::Colour(colour) => colour.iter().all(|c| c.is_finite()),
    };
    let done = if finite { particles::set_parameter(ctx.ecs, particles, name, value) } else { Err("its value isn't a number".into()) };
    if let Err(why) = done {
        ctx.log().warning(&format!("{called}: {name:?} not set, as {why}"));
    }
}

/// [`ParticlesGroup::spawn_attached_with`], called as `called`.
fn spawn_attached(ctx: &mut super::ActorContext, system: &str, to: Entity, point: &str, offset: Transform, options: ParticleSpawnOptions, called: &str) -> Option<Entity> {
    if !super::attach::is_there(ctx.ecs, to) {
        ctx.log().warning(&format!("{called}: no object to attach {system} to"));
        return None;
    }
    let made = spawn(ctx, system, Transform::IDENTITY, options, called)?;
    match super::attach::attach_made(ctx.ecs, made, to, point, offset) {
        Ok(()) => {
            // Where it is from its first frame, not where it was made.
            let place = super::looking::world_transform(ctx.ecs, made);
            ctx.ecs.entity_mut(made).insert(GlobalTransform::from(place));
            Some(made)
        }
        Err(why) => {
            ctx.ecs.despawn(made);
            let why = why.unwrap_or_else(|| "its place isn't one".into());
            ctx.log().warning(&format!("{called}: {system} not played, as {why}"));
            None
        }
    }
}

/// [`ParticlesGroup::spawn_at_with`], called as `called` (what a refusal's warning names).
fn spawn(ctx: &mut super::ActorContext, system: &str, at: Transform, options: ParticleSpawnOptions, called: &str) -> Option<Entity> {
    match particles::spawn_system(ctx.ecs, system, at, options) {
        Ok(made) => {
            ctx.ecs.entity_mut(made).insert((SpawnedInPlay, MadeBy(ctx.entity)));
            Some(made)
        }
        Err(why) => {
            ctx.log().warning(&format!("{called}: {system:?} not played: {why}"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::ActorContext,
        level::{spawn_object, LevelObjectData, ObjectKind},
        particles::{particle_places, particles_out, Particles, ParticlesPlugin, SpawnedParticles, UserParameter},
        testing::{run, stop, test_app_with},
    };

    const SPARKS: &str = r#"(emitters: [
        (name: "Sparks", particles: (rate: 0.0, burst: 12, duration: 0.2, life: (0.5, 0.5), area: (0.0, 0.0, 0.0), spread: 0.0, speed: (0.0, 0.0, 0.0), wander: 0.0, gravity: 0.0)),
        (name: "Smoke", particles: (rate: 20.0, duration: 0.5, life: (0.4, 0.4))),
    ])"#;

    fn file(name: &str, text: &str) -> String {
        let folder = std::env::temp_dir().join(format!("nos_particles_group_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn app() -> (App, Entity) {
        let mut app = test_app_with(60.0, ParticlesPlugin);
        let someone = spawn_object(app.world_mut(), &LevelObjectData::new("Someone", Transform::IDENTITY, ObjectKind::Empty));
        run(&mut app, 0.1);
        (app, someone)
    }

    fn with<R>(app: &mut App, someone: Entity, f: impl FnOnce(&mut ActorContext) -> R) -> R {
        f(&mut ActorContext { ecs: app.world_mut(), entity: someone })
    }

    fn spawned(app: &mut App) -> usize {
        app.world_mut().query::<&SpawnedParticles>().iter(app.world()).count()
    }

    /// Played at a place: its emitters there, gone once both are done; none for a
    /// file that can't be read; gone at Stop.
    #[test]
    fn a_system_spawned_at_a_place_plays_there_and_goes_once_done() {
        let (mut app, someone) = app();
        let sparks = file("Sparks.particles.ron", SPARKS);
        let there = Transform::from_xyz(2.0, 1.0, -3.0);
        let made = with(&mut app, someone, |ctx| ctx.particles().spawn_at(&sparks, there)).expect("played");
        assert!(with(&mut app, someone, |ctx| ctx.particles().is_active(made)));
        run(&mut app, 0.1);
        assert!(particles_out(app.world(), made) >= 12, "the burst and the smoke");
        assert!(particle_places(app.world(), made).iter().any(|at| at.abs_diff_eq(there.translation, 1e-4)), "there");
        run(&mut app, 0.3);
        assert!(with(&mut app, someone, |ctx| ctx.particles().is_active(made)), "the smoke isn't done");
        run(&mut app, 0.8);
        assert!(app.world().get_entity(made).is_err(), "gone once done");
        assert_eq!(spawned(&mut app), 0);
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(made)));

        for nothing in ["No Such.particles.ron".to_owned(), file("Empty.particles.ron", "(emitters: [])"), file("Broken.particles.ron", "(emitters: [")] {
            assert_eq!(with(&mut app, someone, |ctx| ctx.particles().spawn_at(&nothing, there)), None, "{nothing}");
        }
        let nowhere = Transform::from_xyz(f32::NAN, 0.0, 0.0);
        assert_eq!(with(&mut app, someone, |ctx| ctx.particles().spawn_at(&sparks, nowhere)), None);

        // Steady smoke, on until deactivated; then gone with its last.
        let steady = file("Steady.particles.ron", r#"(emitters: [(name: "Smoke", particles: (rate: 30.0, life: (0.3, 0.3)))])"#);
        let smoke = with(&mut app, someone, |ctx| ctx.particles().spawn_at(&steady, there)).unwrap();
        run(&mut app, 2.0);
        assert!(particles_out(app.world(), smoke) > 3, "on");
        with(&mut app, someone, |ctx| ctx.particles().deactivate(smoke));
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(smoke)));
        run(&mut app, 0.6);
        assert!(app.world().get_entity(smoke).is_err(), "gone with its last");
        // Gone at Stop, with what it was showing.
        with(&mut app, someone, |ctx| ctx.particles().spawn_at(&steady, there)).unwrap();
        run(&mut app, 0.2);
        stop(&mut app);
        run(&mut app, 0.1);
        assert_eq!(spawned(&mut app), 0);
        let clouds = app.world_mut().query::<&crate::shadows::Effect>().iter(app.world()).count();
        assert_eq!(clouds, 0, "its clouds too");
    }

    /// Attached: it moves with what it's on, at its point; refused for what isn't there.
    #[test]
    fn a_system_spawned_attached_moves_with_its_object() {
        let (mut app, someone) = app();
        let steady = file("Attached.particles.ron", r#"(emitters: [(name: "Smoke", particles: (rate: 60.0, life: (1.0, 1.0), area: (0.0, 0.0, 0.0), speed: (0.0, 0.0, 0.0), spread: 0.0, wander: 0.0))])"#);
        let cart = spawn_object(app.world_mut(), &LevelObjectData::new("Cart", Transform::from_xyz(1.0, 0.0, 0.0), ObjectKind::Empty));
        run(&mut app, 0.1);
        let offset = Transform::from_xyz(0.0, 2.0, 0.0);
        let made = with(&mut app, someone, |ctx| ctx.particles().spawn_attached(&steady, cart, "", offset)).expect("played");
        run(&mut app, 0.2);
        assert!(particle_places(app.world(), made).iter().all(|at| at.abs_diff_eq(Vec3::new(1.0, 2.0, 0.0), 1e-3)));
        app.world_mut().get_mut::<Transform>(cart).unwrap().translation.x = 5.0;
        run(&mut app, 0.2);
        let places = particle_places(app.world(), made);
        assert!(places.iter().any(|at| at.abs_diff_eq(Vec3::new(5.0, 2.0, 0.0), 1e-3)), "new ones where it is now");
        assert!(places.iter().any(|at| at.abs_diff_eq(Vec3::new(1.0, 2.0, 0.0), 1e-3)), "those out stay where they were");

        let gone = Entity::from_raw(9999);
        assert_eq!(with(&mut app, someone, |ctx| ctx.particles().spawn_attached(&steady, gone, "", offset)), None);
        assert_eq!(with(&mut app, someone, |ctx| ctx.particles().spawn_attached(&steady, cart, "No Such Point", offset)), None, "no such point");
        assert_eq!(spawned(&mut app), 1, "nothing left of those refused");
    }

    /// Without Auto Destroy it stays once done, to be activated again; without Auto
    /// Activate it waits, not done or gone, until activated; attached too; all gone at Stop.
    #[test]
    fn spawned_without_auto_destroy_stays_and_without_auto_activate_waits() {
        let (mut app, someone) = app();
        let sparks = file("Options.particles.ron", SPARKS);
        let there = Transform::from_xyz(1.0, 0.0, 0.0);
        let kept = ParticleSpawnOptions { auto_destroy: false, ..default() };
        let kept = with(&mut app, someone, |ctx| ctx.particles().spawn_at_with(&sparks, there, kept)).expect("played");
        run(&mut app, 0.1);
        assert!(particles_out(app.world(), kept) >= 12, "on at once");
        run(&mut app, 1.5);
        assert!(app.world().get_entity(kept).is_ok(), "done, and there");
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(kept)) && particles_out(app.world(), kept) == 0);
        with(&mut app, someone, |ctx| ctx.particles().activate(kept, false));
        run(&mut app, 0.1);
        assert!(particles_out(app.world(), kept) >= 12 && with(&mut app, someone, |ctx| ctx.particles().is_active(kept)), "again from its beginning");
        // Destroyed by game code (hidden until Stop, as every object): its clouds go.
        let clouds = |app: &mut App| app.world_mut().query::<&crate::shadows::Effect>().iter(app.world()).count();
        assert!(clouds(&mut app) > 0 && spawned(&mut app) == 1);
        with(&mut app, someone, |ctx| ctx.world().despawn(kept));
        run(&mut app, 0.1);
        assert!(spawned(&mut app) == 0 && clouds(&mut app) == 0, "world.despawn takes it and its clouds");

        let waits = ParticleSpawnOptions { auto_activate: false, ..default() };
        let waiting = with(&mut app, someone, |ctx| ctx.particles().spawn_at_with(&sparks, there, waits)).expect("played");
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(waiting)));
        run(&mut app, 1.0);
        assert!(app.world().get_entity(waiting).is_ok() && particles_out(app.world(), waiting) == 0, "waiting, not done");
        with(&mut app, someone, |ctx| ctx.particles().activate(waiting, false));
        run(&mut app, 0.1);
        assert!(particles_out(app.world(), waiting) >= 12, "activated");
        run(&mut app, 1.5);
        assert!(app.world().get_entity(waiting).is_err(), "then gone once done, as Auto Destroy says");

        let neither = ParticleSpawnOptions { auto_destroy: false, auto_activate: false };
        let up = Transform::from_xyz(0.0, 1.0, 0.0);
        let attached = with(&mut app, someone, |ctx| ctx.particles().spawn_attached_with(&sparks, someone, "", up, neither)).expect("played");
        run(&mut app, 1.0);
        assert!(app.world().get_entity(attached).is_ok() && particles_out(app.world(), attached) == 0);
        let gone = Entity::from_raw(9999);
        assert_eq!(with(&mut app, someone, |ctx| ctx.particles().spawn_attached_with(&sparks, gone, "", up, neither)), None);
        assert_eq!(with(&mut app, someone, |ctx| ctx.particles().spawn_at_with("No Such.particles.ron", up, neither)), None);
        stop(&mut app);
        run(&mut app, 0.1);
        assert_eq!(spawned(&mut app), 0, "gone at Stop");
    }

    /// A system with an Amount bound to its burst and a Tint to its colour.
    const AMOUNT: &str = r#"(
        parameters: [(name: "Amount", value: Number(1.0)), (name: "Tint", value: Colour((1.0, 1.0, 1.0, 1.0)))],
        emitters: [(name: "Sparks", particles: (rate: 0.0, burst: 10, duration: 0.2, life: (0.5, 0.5)),
            bindings: [(setting: Burst, parameter: "Amount"), (setting: Colour, parameter: "Tint")])],
    )"#;

    /// User parameters set from code: what they scale follows, on a spawned system and a
    /// Particles object of the level; what can't be set isn't; forgotten as play stops.
    #[test]
    fn user_parameters_set_from_code_change_what_plays() {
        let (mut app, someone) = app();
        let amount = file("Amount.particles.ron", AMOUNT);
        let made = with(&mut app, someone, |ctx| ctx.particles().spawn_at(&amount, Transform::IDENTITY)).expect("played");
        with(&mut app, someone, |ctx| {
            ctx.particles().set_number(made, "Amount", 2.5);
            ctx.particles().set_colour(made, "Tint", Color::srgba(1.0, 0.5, 0.0, 1.0));
        });
        run(&mut app, 0.05);
        assert_eq!(particles_out(app.world(), made), 25, "its burst times 2.5");
        let tint = ParameterValue::Colour([1.0, 0.5, 0.0, 1.0]);
        assert_eq!(particles::parameter_value(app.world(), made, "Tint"), Some(tint));
        // Not set: no such name, the other kind, not a number; what isn't particles, or plays no system.
        let own = spawn_object(app.world_mut(), &LevelObjectData::new("Own", Transform::IDENTITY, ObjectKind::Particles(Particles::sparks())));
        with(&mut app, someone, |ctx| {
            ctx.particles().set_number(made, "Nothing", 3.0);
            ctx.particles().set_number(made, "Tint", 3.0);
            ctx.particles().set_colour(made, "Amount", Color::WHITE);
            ctx.particles().set_number(made, "Amount", f32::NAN);
            ctx.particles().set_number(made, "Amount", f32::INFINITY);
            ctx.particles().set_number(someone, "Amount", 1.0);
            ctx.particles().set_number(own, "Amount", 1.0);
            ctx.particles().set_number(Entity::from_raw(9999), "Amount", 1.0);
        });
        assert_eq!(particles::parameter_value(app.world(), made, "Amount"), Some(ParameterValue::Number(2.5)));
        assert_eq!(particles::parameter_value(app.world(), made, "Tint"), Some(tint));
        assert_eq!(particles::parameter_value(app.world(), made, "Nothing"), None);
        assert!(app.world().get::<particles::ParticleSource>(someone).is_none(), "nothing made on what isn't particles");
        assert_eq!(particles::parameter_value(app.world(), own, "Amount"), None);
        // A Particles object of the level playing it: none from its burst, from its first frame.
        let placed = Particles { system: Some(amount.clone()), ..Particles::dust() };
        let placed = spawn_object(app.world_mut(), &LevelObjectData::new("Placed", Transform::IDENTITY, ObjectKind::Particles(placed)));
        with(&mut app, someone, |ctx| ctx.particles().set_number(placed, "Amount", 0.0));
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), placed), 0);
        // Forgotten as play stops: its default again.
        stop(&mut app);
        assert_eq!(particles::parameter_value(app.world(), placed, "Amount"), Some(ParameterValue::Number(1.0)));
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), placed), 10, "its own burst again");
    }

    /// The level's values (Properties > Particles) count from the first frame, game code's
    /// over them; Stop forgets only game code's.
    #[test]
    fn the_levels_parameter_values_count_under_game_codes_and_stay_through_stop() {
        let (mut app, someone) = app();
        let amount = file("LevelAmount.particles.ron", AMOUNT);
        let values = vec![UserParameter { name: "Amount".into(), value: ParameterValue::Number(2.0) }];
        let placed = Particles { system: Some(amount.clone()), parameter_values: values, ..Particles::dust() };
        let placed = spawn_object(app.world_mut(), &LevelObjectData::new("Placed", Transform::IDENTITY, ObjectKind::Particles(placed)));
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), placed), 20, "its burst times the level's 2");
        assert_eq!(particles::parameter_value(app.world(), placed, "Amount"), Some(ParameterValue::Number(2.0)));
        assert_eq!(particles::parameter_value(app.world(), placed, "Tint"), Some(ParameterValue::Colour([1.0; 4])), "not set there: the default");
        app.world_mut().resource_mut::<NextState<crate::EngineMode>>().set(crate::EngineMode::Playing);
        run(&mut app, 0.05);
        with(&mut app, someone, |ctx| ctx.particles().set_number(placed, "Amount", 0.5));
        assert_eq!(particles::parameter_value(app.world(), placed, "Amount"), Some(ParameterValue::Number(0.5)), "game code's over the level's");
        with(&mut app, someone, |ctx| ctx.particles().activate(placed, true));
        run(&mut app, 0.05);
        assert_eq!(particles_out(app.world(), placed), 5);
        stop(&mut app);
        assert_eq!(particles::parameter_value(app.world(), placed, "Amount"), Some(ParameterValue::Number(2.0)), "the level's again after Stop");
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), placed), 20);
        // A component of an object, too.
        let mut holder = LevelObjectData::new("Holder", Transform::IDENTITY, ObjectKind::Empty);
        let mut component = crate::level::ObjectComponentData::new("Particles", "Sparks").unwrap();
        let values = vec![UserParameter { name: "Amount".into(), value: ParameterValue::Number(0.3) }];
        component.kind = ObjectKind::Particles(Particles { system: Some(amount), parameter_values: values, ..Particles::dust() });
        holder.components.push(component);
        spawn_object(app.world_mut(), &holder);
        run(&mut app, 0.1);
        let world = app.world_mut();
        let parts: Vec<Entity> = world.query_filtered::<Entity, With<crate::level::ObjectComponent>>().iter(world).collect();
        let out: usize = parts.iter().map(|part| particles_out(app.world(), *part)).sum();
        assert_eq!(out, 3, "its burst times the component's 0.3");
    }

    /// A level saved with a Particles object's own parameter values reads back the same;
    /// with none, the field is left out of the file.
    #[test]
    fn the_levels_parameter_values_are_saved_and_read_back() {
        use crate::level::Level;
        let values = vec![
            UserParameter { name: "Amount".into(), value: ParameterValue::Number(0.5) },
            UserParameter { name: "Tint".into(), value: ParameterValue::Colour([0.8, 0.86, 1.0, 1.0]) },
        ];
        let mut level = Level::empty("Values");
        let set = Particles { system: Some("Dust.particles.ron".into()), parameter_values: values.clone(), ..Particles::dust() };
        level.objects.push(LevelObjectData::new("Set", Transform::IDENTITY, ObjectKind::Particles(set)));
        level.objects.push(LevelObjectData::new("Plain", Transform::IDENTITY, ObjectKind::Particles(Particles::dust())));
        let path = std::env::temp_dir().join(format!("nos_level_values_{}.level.ron", std::process::id()));
        level.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("parameter_values").count(), 1, "only where there are some: {text}");
        let read = Level::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let kinds: Vec<&ObjectKind> = read.objects.iter().filter(|object| object.name == "Set" || object.name == "Plain").map(|object| &object.kind).collect();
        match kinds[..] {
            [ObjectKind::Particles(set), ObjectKind::Particles(plain)] => {
                assert_eq!(set.parameter_values, values);
                assert!(plain.parameter_values.is_empty());
            }
            _ => panic!("{kinds:?}"),
        }
    }

    /// On and off from code: a Particles object of the level, and what isn't particles.
    #[test]
    fn particles_of_the_level_are_deactivated_and_activated() {
        let (mut app, someone) = app();
        let pop = Particles { rate: 0.0, burst: 8, duration: 0.2, life: [0.3, 0.3], ..Particles::sparks() };
        let pops = spawn_object(app.world_mut(), &LevelObjectData::new("Pops", Transform::IDENTITY, ObjectKind::Particles(pop)));
        with(&mut app, someone, |ctx| ctx.particles().deactivate(pops));
        run(&mut app, 0.2);
        assert_eq!(particles_out(app.world(), pops), 0, "off from the start: no burst");
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(pops)));
        with(&mut app, someone, |ctx| ctx.particles().activate(pops, false));
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), pops), 8, "from its beginning: its burst");
        with(&mut app, someone, |ctx| ctx.particles().activate(pops, false));
        run(&mut app, 0.05);
        assert_eq!(particles_out(app.world(), pops), 8, "on already: nothing more");
        with(&mut app, someone, |ctx| ctx.particles().activate(pops, true));
        run(&mut app, 0.05);
        assert_eq!(particles_out(app.world(), pops), 8, "reset: those out gone, a new burst");
        run(&mut app, 0.6);
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(pops)), "done");
        // Stop turns it on again (and Play would).
        stop(&mut app);
        assert!(with(&mut app, someone, |ctx| ctx.particles().is_active(pops)));

        // Destroyed by game code while playing: its clouds go; back at Stop, it plays again.
        let steady = spawn_object(app.world_mut(), &LevelObjectData::new("Steady", Transform::IDENTITY, ObjectKind::Particles(Particles::smoke())));
        app.world_mut().resource_mut::<NextState<crate::EngineMode>>().set(crate::EngineMode::Playing);
        run(&mut app, 0.5);
        assert!(particles_out(app.world(), steady) > 0);
        with(&mut app, someone, |ctx| ctx.world().despawn(steady));
        run(&mut app, 0.1);
        assert_eq!(particles_out(app.world(), steady), 0, "its clouds gone");
        stop(&mut app);
        run(&mut app, 0.5);
        assert!(particles_out(app.world(), steady) > 0, "giving off particles again after Stop");

        // Not particles: nothing.
        with(&mut app, someone, |ctx| ctx.particles().activate(someone, true));
        with(&mut app, someone, |ctx| ctx.particles().deactivate(someone));
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(someone)));
        assert!(app.world().get::<particles::ParticleSource>(someone).is_none());
    }
}
