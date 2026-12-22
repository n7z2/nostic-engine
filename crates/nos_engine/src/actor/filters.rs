//! What game code changes of an object's collision while playing: its collision
//! filter, a response, overlap and hit events (`crate::collision`). Rays of a
//! kind are with the other rays (`looking`). Guide: `docs/manual/ActorContext.md`,
//! "physics".

use bevy::prelude::*;

use super::group::PhysicsGroup;
use crate::collision::{project_collision, CollisionFilter, CollisionResponse, ObjectCollision, ObjectRole, ProjectCollision};

impl PhysicsGroup<'_, '_> {
    /// Gives an object the collision filter called `filter` until play stops: one
    /// built in ("Solid", "No Collision", "Overlap All"...), one of Project
    /// Settings > Collision, "Default" for the one for what it is, or "Custom"
    /// for its own (a copy of what it has if it has none). A name there's no
    /// filter of is left out, said in the log. From the next frame. Unreal:
    /// `UPrimitiveComponent::SetCollisionProfileName`.
    pub fn set_collision_filter(self, of: Entity, filter: &str) {
        let world = &mut *self.ctx.ecs;
        let name = filter.trim();
        let project = project_collision(world);
        let own = matches!(name, "" | CollisionFilter::DEFAULT | CollisionFilter::CUSTOM);
        if !own && project.filter(name).is_none() {
            warn!("No collision filter called \"{name}\" (Project Settings > Collision): {of}'s left as it is");
            return;
        }
        let Some((mut settings, filter_now)) = settings_of(world, of, &project) else { return };
        settings.filter = if name == CollisionFilter::DEFAULT { String::new() } else { name.to_owned() };
        if name == CollisionFilter::CUSTOM && settings.custom.is_none() {
            settings.custom = Some(filter_now);
        }
        set_settings(world, of, settings);
    }

    /// The name of the filter an object collides as: the one it chose, the one
    /// for what it is if Default ("Solid", "Character"...), "Custom" for its own;
    /// empty if there's no such object. Unreal:
    /// `UPrimitiveComponent::GetCollisionProfileName`.
    pub fn collision_filter_of(self, of: Entity) -> String {
        let world = &*self.ctx.ecs;
        settings_of(world, of, &project_collision(world)).map(|(_, filter)| filter.name).unwrap_or_default()
    }

    /// Makes an object's filter Custom (a copy of the one it had), with
    /// `response` to the object or ray kind `kind`, until play stops. A kind
    /// there's none of is left out, said in the log. Unreal:
    /// `UPrimitiveComponent::SetCollisionResponseToChannel`.
    pub fn set_collision_response(self, of: Entity, kind: &str, response: CollisionResponse) {
        let world = &mut *self.ctx.ecs;
        let (kind, project) = (kind.trim(), project_collision(world));
        if !project.object_kind_names().iter().chain(&project.ray_kind_names()).any(|k| k == kind) {
            warn!("No object or ray kind called \"{kind}\" (Project Settings > Collision): {of}'s left as it is");
            return;
        }
        let Some((mut settings, filter)) = settings_of(world, of, &project) else { return };
        settings.custom = Some(filter.with(kind, response));
        settings.filter = CollisionFilter::CUSTOM.to_owned();
        set_settings(world, of, settings);
    }

    /// What an object's filter does with the object or ray kind `kind`; Ignore
    /// for a kind there's none of. Unreal:
    /// `UPrimitiveComponent::GetCollisionResponseToChannel`.
    pub fn collision_response_of(self, of: Entity, kind: &str) -> CollisionResponse {
        let world = &*self.ctx.ecs;
        let (kind, project) = (kind.trim(), project_collision(world));
        if !project.object_kind_names().iter().chain(&project.ray_kind_names()).any(|k| k == kind) {
            return CollisionResponse::Ignore;
        }
        settings_of(world, of, &project).map_or(CollisionResponse::Ignore, |(_, filter)| filter.response_to(kind, &project))
    }

    /// Whether an object sets off the volumes whose filter overlaps it, until
    /// play stops. Unreal: `UPrimitiveComponent::SetGenerateOverlapEvents`.
    pub fn set_overlap_events(self, of: Entity, on: bool) {
        let world = &mut *self.ctx.ecs;
        let Some((mut settings, _)) = settings_of(world, of, &project_collision(world)) else { return };
        settings.overlap_events = Some(on);
        set_settings(world, of, settings);
    }

    /// Whether it does: as set, else all but Static objects. Unreal:
    /// `UPrimitiveComponent::GetGenerateOverlapEvents`.
    pub fn overlap_events_of(self, of: Entity) -> bool {
        let world = &*self.ctx.ecs;
        world.get_entity(of).is_ok_and(|e| e.get::<ObjectCollision>().cloned().unwrap_or_default().overlap_events_for(ObjectRole::of(e)))
    }

    /// Whether an object's class hears its hits (`on_hit`), until play stops.
    /// Unreal: `UPrimitiveComponent::SetNotifyRigidBodyCollision`.
    pub fn set_hit_events(self, of: Entity, on: bool) {
        let world = &mut *self.ctx.ecs;
        let Some((mut settings, _)) = settings_of(world, of, &project_collision(world)) else { return };
        settings.hit_events = on;
        set_settings(world, of, settings);
    }

    /// Whether it does (on unless turned off). Unreal: its body instance's
    /// `bNotifyRigidBodyCollision`.
    pub fn hit_events_of(self, of: Entity) -> bool {
        let world = &*self.ctx.ecs;
        world.get_entity(of).is_ok_and(|e| e.get::<ObjectCollision>().is_none_or(|c| c.hit_events))
    }
}

/// An object's collision settings and the filter it collides as now; none if
/// there's no such object.
fn settings_of(world: &World, of: Entity, project: &ProjectCollision) -> Option<(ObjectCollision, CollisionFilter)> {
    let object = world.get_entity(of).ok()?;
    let settings = object.get::<ObjectCollision>().cloned().unwrap_or_default();
    let filter = settings.filter_for(ObjectRole::of(object), project).unwrap_or_else(|(_, fallback)| fallback);
    Some((settings, filter))
}

fn set_settings(world: &mut World, of: Entity, settings: ObjectCollision) {
    let Ok(mut object) = world.get_entity_mut(of) else { return };
    if settings.is_default() {
        object.remove::<ObjectCollision>();
    } else if object.get::<ObjectCollision>() != Some(&settings) {
        object.insert(settings);
    }
}
