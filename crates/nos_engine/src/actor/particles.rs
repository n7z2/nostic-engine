//! The `particles` group: particle systems (`.particles.ron` files of emitters) played
//! where game code says, at a place or attached to an object, and any particles (a
//! Particles object or component of the level, or a system spawned) started and
//! stopped. Like Unreal's `UNiagaraFunctionLibrary::SpawnSystemAtLocation` /
//! `SpawnSystemAttached` and `UNiagaraComponent::Activate` / `Deactivate` / `IsActive`
//! (rule 14).

use bevy::prelude::*;

use super::{group::ParticlesGroup, SpawnedInPlay};
use crate::{level::opening::MadeBy, particles};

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
        spawn(self.ctx, system, at, "particles.spawn_at")
    }

    /// Plays `system` as [`spawn_at`](Self::spawn_at) does, attached to `to` at `point`
    /// (a bone or point of its model by name, as `transform.attach_to`; "" for the
    /// object itself) and `offset` from there: it moves and turns with it, its
    /// particles out staying where they were given off. If `to` is destroyed it's let
    /// go of where it is, and goes once done. None (said in the log) if the file can't
    /// be read or has no emitters, `to` isn't there or has no such point. Unreal:
    /// `UNiagaraFunctionLibrary::SpawnSystemAttached` (`KeepRelativeOffset`).
    pub fn spawn_attached(self, system: &str, to: Entity, point: &str, offset: Transform) -> Option<Entity> {
        if !super::attach::is_there(self.ctx.ecs, to) {
            self.ctx.log().warning(&format!("particles.spawn_attached: no object to attach {system} to"));
            return None;
        }
        let made = spawn(self.ctx, system, Transform::IDENTITY, "particles.spawn_attached")?;
        match super::attach::attach_made(self.ctx.ecs, made, to, point, offset) {
            Ok(()) => {
                // Where it is from its first frame, not where it was made.
                let place = super::looking::world_transform(self.ctx.ecs, made);
                self.ctx.ecs.entity_mut(made).insert(GlobalTransform::from(place));
                Some(made)
            }
            Err(why) => {
                self.ctx.ecs.despawn(made);
                let why = why.unwrap_or_else(|| "its place isn't one".into());
                self.ctx.log().warning(&format!("particles.spawn_attached: {system} not played, as {why}"));
                None
            }
        }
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
}

/// [`ParticlesGroup::spawn_at`], called as `called` (what a refusal's warning names).
fn spawn(ctx: &mut super::ActorContext, system: &str, at: Transform, called: &str) -> Option<Entity> {
    match particles::spawn_system(ctx.ecs, system, at) {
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
        particles::{particle_places, particles_out, Particles, ParticlesPlugin, SpawnedParticles},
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

        // Not particles: nothing.
        with(&mut app, someone, |ctx| ctx.particles().activate(someone, true));
        with(&mut app, someone, |ctx| ctx.particles().deactivate(someone));
        assert!(!with(&mut app, someone, |ctx| ctx.particles().is_active(someone)));
        assert!(app.world().get::<particles::ParticleSource>(someone).is_none());
    }
}
