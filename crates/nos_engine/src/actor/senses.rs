//! What an actor can tell about being seen and seeing: whether the renderer
//! drew an object lately, like Unreal's `AActor::WasRecentlyRendered`, and
//! whether nothing solid is between a pawn's eyes and another object, like
//! Unreal's `AController::LineOfSightTo` (rule 14), and whether an object
//! casts shadows and which lights light it, like Unreal's
//! `UPrimitiveComponent::SetCastShadow` and `SetLightingChannels`. None
//! knows about any mechanic: a monster that only moves unseen is game code
//! built from the first two.
//! Guide: `docs/manual/ActorContext.md`, "sight" and "rendering".

use bevy::{
    ecs::entity::EntityHashSet,
    prelude::*,
    render::view::{VisibilitySystems, VisibleEntities},
};

use super::{
    group::{RenderingGroup, SightGroup},
    looking, remember_part, ActorContext, StopSet,
};
use crate::{
    actor::attach::is_there,
    character::Character,
    level::{set_marker, set_material_slots, set_shown, LevelObject},
    material::{is_material_file, slots_of, EverySlot, MaterialAsset, MaterialFiles, MaterialSlots, MaterialValue, MaterialValues, MATERIAL_EXTENSION},
    render::{lighting::CastsNoShadow, LightGroups},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    // Only while playing: the editor's view is the same camera, and what it
    // showed before Play mustn't count as drawn in the game.
    app.add_systems(
        PostUpdate,
        note_drawn
            .after(VisibilitySystems::CheckVisibility)
            .run_if(in_state(EngineMode::Playing)),
    )
    .add_systems(OnEnter(EngineMode::Playing), forget_drawn)
    .add_systems(OnExit(EngineMode::Playing), (forget_drawn, forget_material_values).in_set(StopSet::Cleanup));
}

/// Play ends with every object showing its materials as the others do again: their own
/// copies with game code's values are dropped.
fn forget_material_values(changed: Query<Entity, With<MaterialValues>>, mut commands: Commands) {
    for e in &changed {
        commands.entity(e).remove::<(MaterialValues, crate::material::ValueCopies)>();
    }
}

/// Play starts and ends with nothing drawn yet.
fn forget_drawn(drawn: Query<Entity, With<DrawnAt>>, mut commands: Commands) {
    for e in &drawn {
        commands.entity(e).remove::<DrawnAt>();
    }
}

/// When the renderer last drew one of this level object's meshes, in
/// `Time::elapsed_secs_f64` (Unreal: a primitive's last render time on screen,
/// also in double precision: an f32 clock loses the frame after a few seconds).
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct DrawnAt(pub(crate) f64);

/// Writes down which level objects the 3D cameras draw this frame, from the
/// lists the renderer draws from: each active `Camera3d`'s `VisibleEntities`,
/// filled by Bevy's visibility check (in the view, not hidden). A mesh counts
/// for the nearest level object it belongs to, so a thing attached to another
/// counts for itself only. 2D cameras (widgets, the picture on the window) see
/// no level, so they're left out.
fn note_drawn(
    time: Res<Time>,
    cameras: Query<(&Camera, &VisibleEntities), With<Camera3d>>,
    objects: Query<(), With<LevelObject>>,
    parents: Query<&ChildOf>,
    mut drawn: Query<&mut DrawnAt>,
    mut commands: Commands,
) {
    let now = time.elapsed_secs_f64();
    let mut done = EntityHashSet::default();
    for (camera, visible) in &cameras {
        if !camera.is_active {
            continue;
        }
        for &mesh in visible.entities.values().flatten() {
            let mut at = mesh;
            while !objects.contains(at) {
                let Ok(child_of) = parents.get(at) else { break };
                at = child_of.parent();
            }
            if !objects.contains(at) || !done.insert(at) {
                continue;
            }
            match drawn.get_mut(at) {
                Ok(mut drawn) => drawn.0 = now,
                Err(_) => {
                    commands.entity(at).try_insert(DrawnAt(now));
                }
            }
        }
    }
}

/// [`RenderingGroup::set_visible`], for the engine's own events (`show`, `hide`).
pub(super) fn show(world: &mut World, of: Entity, visible: bool, with_attached: bool) -> bool {
    if !is_there(world, of) {
        return false;
    }
    let mut all = vec![of];
    if with_attached {
        all.extend(super::attach::all_attached_to(world, of));
    }
    for object in all {
        let mut object = world.entity_mut(object);
        if !object.contains::<LevelObject>() {
            remember_part(&mut object);
        }
        set_shown(&mut object, visible);
    }
    true
}

impl RenderingGroup<'_, '_> {
    /// Shows or hides an object, until play stops (Hidden in game in its
    /// Properties). Hidden, it isn't drawn in any view and stops no light lit per
    /// pixel; if it's a light it gives none, and a panel can't be pressed. All else
    /// goes on: it's solid, rays hit it, physics moves it, its class runs, its
    /// sounds play, and what's baked (per vertex, and per pixel in lightmaps) stays
    /// until the next bake: its shadow, and the light a Baked lamp left on the walls.
    /// What's attached to it is shown or hidden with it if `with_attached`, else it
    /// stays as it is. A part of an object can be hidden by itself. False if `of` is
    /// gone. Unreal: `AActor::SetActorHiddenInGame`, and
    /// `USceneComponent::SetHiddenInGame` with bPropagateToChildren; Unity:
    /// `Renderer.enabled`.
    pub fn set_visible(self, of: Entity, visible: bool, with_attached: bool) -> bool {
        show(self.ctx.ecs, of, visible, with_attached)
    }

    /// Whether it's shown: not hidden by [`RenderingGroup::set_visible`] or Hidden
    /// in game, nor the object it's a part of; false if it's gone. Not whether
    /// anyone sees it: that's [`RenderingGroup::was_drawn_of`]. A light that's
    /// switched off is `light.is_visible`. Unreal: `AActor::IsHidden`, the other way
    /// round.
    pub fn is_visible(self, of: Entity) -> bool {
        let world = &*self.ctx.ecs;
        is_there(world, of) && !crate::widget::world::is_hidden(world, of)
    }

    /// Whether the renderer drew this object in the last `within` seconds,
    /// from any 3D camera (the player's view, a security camera on screen).
    /// What it drew last frame always counts, even with `within` 0 (as in
    /// Unreal, at least one frame); 0.2 is Unreal's default. Being
    /// in the view is enough: one hidden behind a wall is still drawn, so ask
    /// [`SightGroup::has_line_to`] too when that matters. Unreal:
    /// `AActor::WasRecentlyRendered(Tolerance)`.
    pub fn was_drawn(self, within: f32) -> bool {
        let me = self.ctx.entity;
        self.was_drawn_of(me, within)
    }

    /// The same for another object; false if it's gone. Unreal:
    /// `Other->WasRecentlyRendered(Tolerance)`.
    pub fn was_drawn_of(self, of: Entity, within: f32) -> bool {
        let Some(DrawnAt(at)) = self.ctx.get::<DrawnAt>(of).copied() else { return false };
        let time = self.ctx.ecs.resource::<Time>();
        // Actors read what was drawn last frame, so a frame is always allowed
        // (Unreal: DeltaTimeSeconds + KINDA_SMALL_NUMBER).
        time.elapsed_secs_f64() - at <= f64::from(within).max(time.delta_secs_f64() + 1e-4)
    }

    /// Whether an object stops lights' light, leaving a shadow: its meshes and
    /// those of everything attached to it, until play stops (a placed object:
    /// its Blocks light in Properties; every object does but the Player's
    /// stand-in body). Off for a game's own player model, with the view inside
    /// it, or a thin plant. Lit per pixel, as real-time shadows; lit per
    /// vertex, a static object's shadows are baked, so they change with the
    /// next bake. False if `of` is gone. Unreal:
    /// `UPrimitiveComponent::SetCastShadow`.
    pub fn set_cast_shadows(self, of: Entity, on: bool) -> bool {
        let Ok(mut entity) = self.ctx.ecs.get_entity_mut(of) else { return false };
        remember_part(&mut entity);
        set_marker(&mut entity, CastsNoShadow, !on);
        true
    }

    /// Whether it stops lights' light, leaving a shadow (nothing it's
    /// attached to says not); false if it's gone. Unreal:
    /// `UPrimitiveComponent::CastShadow`.
    pub fn casts_shadows(self, of: Entity) -> bool {
        let world = &*self.ctx.ecs;
        if world.get_entity(of).is_err() {
            return false;
        }
        let mut at = of;
        loop {
            if world.entity(at).contains::<CastsNoShadow>() {
                return false;
            }
            match world.get::<ChildOf>(at) {
                Some(up) => at = up.parent(),
                None => return true,
            }
        }
    }

    /// The Light groups an object is in, 1, 2 and 3, with all its parts, until
    /// play stops (a placed object: its Light groups in Properties): only lights
    /// that share one with it light it (`light.set_groups`), in both lighting
    /// methods. In none only the level's sun and the light from all around do,
    /// and lit per vertex the light that surfaces near it give back, whatever
    /// lit them. Every object and light is in group 1 alone until set. What's
    /// attached to it has its own. It still stops the light of the others, leaving a
    /// shadow (`set_cast_shadows`). Lit per vertex, a static object's light
    /// changes with the next bake. False if `of` is gone. Unreal:
    /// `UPrimitiveComponent::SetLightingChannels`.
    pub fn set_light_groups(self, of: Entity, one: bool, two: bool, three: bool) -> bool {
        let Ok(mut entity) = self.ctx.ecs.get_entity_mut(of) else { return false };
        remember_part(&mut entity);
        let groups = LightGroups::new(one, two, three);
        // A part's are its object's unless it has its own, so group 1 has to be
        // said there.
        if groups.is_default() && entity.contains::<LevelObject>() {
            entity.remove::<LightGroups>();
        } else {
            entity.insert(groups);
        }
        true
    }

    /// Whether it's in this Light group, 1 to 3 (false for any other number), or
    /// the object it's a part of is; only in 1 unless set; false if it's gone.
    /// Unreal: `UPrimitiveComponent::LightingChannels`.
    pub fn in_light_group(self, of: Entity, group: i32) -> bool {
        let world = &*self.ctx.ecs;
        if world.get_entity(of).is_err() {
            return false;
        }
        let mut at = of;
        loop {
            if let Some(groups) = world.get::<LightGroups>(at) {
                return groups.has(group);
            }
            match world.get::<ChildOf>(at) {
                Some(up) if !world.entity(at).contains::<LevelObject>() => at = up.parent(),
                _ => return LightGroups::default().has(group),
            }
        }
    }
}

impl RenderingGroup<'_, '_> {
    /// Shows the material file `material` (a path in `assets/`, `.material.ron`) in a slot
    /// of an object, in place of what the slot had: until play stops, or until it's set
    /// again. `slot` is the name of a material its model has from Blender, or "Material"
    /// for a shape's one ([`RenderingGroup::material_slots`]); "" for every slot it has.
    /// `material` "" gives the slot its own back: Blender's, or the shape's own settings.
    /// Its Material settings in Properties change the file's as they did its own. Lit per
    /// vertex, a static object's baked light follows with the next bake. A part of an
    /// object stands for its object. False if `of` is gone, or `material` isn't a
    /// material's file (said in the log); a slot it hasn't counts once its model has it.
    /// With no slot before its model is there (play's first frames), it goes in every slot
    /// as the model comes, and [`RenderingGroup::material_of`] says it meanwhile.
    /// Unreal: `UPrimitiveComponent::SetMaterialByName` (`SetMaterial` for one element).
    pub fn set_material(self, of: Entity, slot: &str, material: &str) -> bool {
        let Some(object) = object_of_part(self.ctx.ecs, of) else { return false };
        let material = material.trim().replace('\\', "/");
        if !material.is_empty() && !is_material_file(&material) {
            self.ctx.log().warning(&format!("rendering.set_material: \"{material}\" isn't a material's file (.{MATERIAL_EXTENSION})"));
            return false;
        }
        let world = &mut *self.ctx.ecs;
        let mut now = world.get::<MaterialSlots>(object).map(|slots| slots.0.clone()).unwrap_or_default();
        let every = world.get::<EverySlot>(object).cloned();
        let slots = match slot.is_empty() {
            // Every slot its own again: those it doesn't have yet too.
            true if material.is_empty() => now.keys().cloned().collect(),
            true => slots_of(world, object),
            false => vec![slot.to_owned()],
        };
        // No model there yet: put in each of its slots as it comes, over all it showed; a
        // slot set meanwhile keeps what it's set to.
        let waits = slot.is_empty() && !material.is_empty() && slots.is_empty();
        if waits {
            now.clear();
        }
        for slot in slots {
            match material.is_empty() {
                true => drop(now.remove(&slot)),
                false => drop(now.insert(slot, material.clone())),
            }
        }
        let mut entity = world.entity_mut(object);
        // Its own values were for what it showed (Unreal: a dynamic instance replaced).
        if let Some(mut values) = entity.get_mut::<MaterialValues>() {
            match slot.is_empty() {
                true => values.0.clear(),
                false => drop(values.0.remove(slot)),
            }
        }
        set_material_slots(&mut entity, &now);
        match (waits, every) {
            (true, _) => drop(entity.insert(EverySlot(material))),
            (false, Some(every)) if !slot.is_empty() => drop(entity.insert(every)),
            _ => {}
        }
        true
    }

    /// The material file shown in a slot of an object (or of the object a part is of): ""
    /// where it shows its own, or it's gone. Unreal: `UPrimitiveComponent::GetMaterialByName`.
    pub fn material_of(self, of: Entity, slot: &str) -> String {
        let world = &*self.ctx.ecs;
        let Some(object) = object_of_part(world, of) else { return String::new() };
        let set = world.get::<MaterialSlots>(object).and_then(|slots| slots.0.get(slot).cloned());
        // Asked for in every slot, and its model not there yet.
        set.or_else(|| world.get::<EverySlot>(object).map(|every| every.0.clone())).unwrap_or_default()
    }

    /// The slots of an object's model (or of the object a part is of): the names of the
    /// materials its parts have from Blender, each once, in the order of its parts;
    /// "Material" for a shape's one. None until its model is there, or if it's gone.
    /// Unreal: `UPrimitiveComponent::GetMaterialSlotNames`.
    pub fn material_slots(self, of: Entity) -> Vec<String> {
        let world = &*self.ctx.ecs;
        object_of_part(world, of).map(|object| slots_of(world, object)).unwrap_or_default()
    }

    /// Sets the number parameter `name` (a Glow, Roughness or Metal its material names) of
    /// the material file a slot of an object shows, for that object alone: it's given its
    /// own copy of the material, the other objects showing the file untouched, until play
    /// stops or the slot is given another material. `slot` as in
    /// [`RenderingGroup::set_material`], "" for every slot whose material has the
    /// parameter. A Glow of 0 is no glow. False if `of` is gone, the slot shows its own
    /// material (that has no parameters) or its material has no parameter of that name
    /// for a number; a file still being read takes it as it comes. Unreal:
    /// `UMaterialInstanceDynamic::SetScalarParameterValue` (on a component's materials,
    /// `SetScalarParameterValueOnMaterials`).
    pub fn set_material_number(self, of: Entity, slot: &str, name: &str, value: f32) -> bool {
        self.set_material_value(of, slot, name, MaterialValue::Number(value))
    }

    /// Sets the colour parameter `name` of an object's material as
    /// [`RenderingGroup::set_material_number`] does: a Colour (with how solid it is), or a
    /// Tiling or Moves its first two numbers. Unreal:
    /// `UMaterialInstanceDynamic::SetVectorParameterValue`.
    pub fn set_material_colour(self, of: Entity, slot: &str, name: &str, colour: Color) -> bool {
        let colour = colour.to_srgba();
        self.set_material_value(of, slot, name, MaterialValue::Colour([colour.red, colour.green, colour.blue, colour.alpha]))
    }

    /// Sets the texture parameter `name` of an object's material as
    /// [`RenderingGroup::set_material_number`] does: an image in `assets/`, "" for none.
    /// Unreal: `UMaterialInstanceDynamic::SetTextureParameterValue`.
    pub fn set_material_texture(self, of: Entity, slot: &str, name: &str, texture: &str) -> bool {
        self.set_material_value(of, slot, name, MaterialValue::Texture(texture.trim().replace('\\', "/")))
    }

    /// The number parameter `name` of the material a slot of an object shows, as it is for
    /// that object (its own value, else its material's); 0 if it hasn't that parameter
    /// for a number, the slot shows its own, its file isn't read yet or it's gone. `slot`
    /// "" for the first slot whose material has it. Unreal:
    /// `UMaterialInstanceDynamic::GetScalarParameterValue`.
    pub fn material_number(self, of: Entity, slot: &str, name: &str) -> f32 {
        match self.material_value(of, slot, name) {
            Some(MaterialValue::Number(number)) => number,
            _ => 0.0,
        }
    }

    /// The colour parameter `name` as [`RenderingGroup::material_number`] gives a number
    /// (a pair's two numbers first, then 0 and 0); none (all 0) if it hasn't one. Unreal:
    /// `UMaterialInstanceDynamic::GetVectorParameterValue`.
    pub fn material_colour(self, of: Entity, slot: &str, name: &str) -> Color {
        match self.material_value(of, slot, name) {
            Some(MaterialValue::Colour([r, g, b, a])) => Color::srgba(r, g, b, a),
            Some(MaterialValue::Pair([x, y])) => Color::srgba(x, y, 0.0, 0.0),
            _ => Color::NONE,
        }
    }

    /// The texture parameter `name` as [`RenderingGroup::material_number`] gives a number:
    /// its image's path in `assets/`, "" for none or if it hasn't one. Unreal:
    /// `UMaterialInstanceDynamic::GetTextureParameterValue`.
    pub fn material_texture(self, of: Entity, slot: &str, name: &str) -> String {
        match self.material_value(of, slot, name) {
            Some(MaterialValue::Texture(texture)) => texture,
            _ => String::new(),
        }
    }

    /// [`RenderingGroup::set_material_number`] and the others.
    fn set_material_value(self, of: Entity, slot: &str, name: &str, value: MaterialValue) -> bool {
        let world = &mut *self.ctx.ecs;
        let Some(object) = object_of_part(world, of) else { return false };
        let shown = world.get::<MaterialSlots>(object).map(|slots| slots.0.clone()).unwrap_or_default();
        let mut set = false;
        let mut values = world.get::<MaterialValues>(object).cloned().unwrap_or_default();
        for (at, path) in shown.iter().filter(|(at, _)| slot.is_empty() || at.as_str() == slot) {
            // Its file read: only a parameter it has, of this kind. Not yet: as it comes.
            let fits = match material_shown(world, path) {
                Some(mut material) => material.set_value(name, &value),
                None => is_material_file(path),
            };
            if fits {
                values.0.entry(at.clone()).or_default().insert(name.to_owned(), value.clone());
                set = true;
            }
        }
        if set {
            let mut entity = world.entity_mut(object);
            if entity.get::<MaterialValues>() != Some(&values) {
                entity.insert(values);
            }
        }
        set
    }

    /// A parameter of the material a slot of an object shows, as it is for that object.
    fn material_value(self, of: Entity, slot: &str, name: &str) -> Option<MaterialValue> {
        let world = &*self.ctx.ecs;
        let object = object_of_part(world, of)?;
        let shown = world.get::<MaterialSlots>(object)?;
        let own = world.get::<MaterialValues>(object);
        shown.0.iter().filter(|(at, _)| slot.is_empty() || at.as_str() == slot).find_map(|(at, path)| {
            let mut material = material_shown(world, path)?;
            for (name, value) in own.and_then(|own| own.0.get(at)).into_iter().flatten() {
                material.set_value(name, value);
            }
            material.value_of(name)
        })
    }
}

/// The material file at `path` as it's drawn now, if it's been read.
fn material_shown(world: &World, path: &str) -> Option<MaterialAsset> {
    world.get_resource::<MaterialFiles>()?.resolved_now(path, world.get_resource()?)
}

/// The object `of` is, or is a part of; none if it's gone.
fn object_of_part(world: &World, of: Entity) -> Option<Entity> {
    if !is_there(world, of) {
        return None;
    }
    let up = |e: Entity| world.get::<ChildOf>(e).map(ChildOf::parent);
    Some(crate::physics::object_of(of, up, |e| world.get::<LevelObject>(e).is_some()))
}

impl SightGroup<'_, '_> {
    /// Nothing solid between this pawn's eyes and `target`: its eyes, or else
    /// its middle. Leaves out the two of them; doesn't look at which way it
    /// faces. False if either is gone. Unreal: `AController::LineOfSightTo(Other)`.
    pub fn has_line_to(self, target: Entity) -> bool {
        let me = self.ctx.entity;
        match self.ctx.eyes(me) {
            Some(from) => self.has_line_from(from, target),
            None => false,
        }
    }

    /// The same from another place, such as a camera: Unreal's `ViewPoint`
    /// argument. Unreal: `AController::LineOfSightTo(Other, ViewPoint)`.
    pub fn has_line_from(self, from: Vec3, target: Entity) -> bool {
        let Some(eyes) = self.ctx.eyes(target) else { return false };
        if !from.is_finite() {
            return false;
        }
        let middle = self.ctx.middle(target).unwrap_or(eyes);
        self.ctx.clear_line(from, eyes, target) || (middle != eyes && self.ctx.clear_line(from, middle, target))
    }
}

impl ActorContext<'_> {
    /// Where an object's eyes are: a character's eye height above its feet, or
    /// where it is if it has none (Unreal: `APawn::GetPawnViewLocation`).
    fn eyes(&self, of: Entity) -> Option<Vec3> {
        let height = self.get::<Character>(of).map_or(0.0, |c| c.eye_height);
        Some(self.get::<Transform>(of)?.translation + Vec3::Y * height)
    }

    /// Halfway up a character, or where any other object is (Unreal: the
    /// actor's location, the middle of a character's capsule).
    fn middle(&self, of: Entity) -> Option<Vec3> {
        let height = self.get::<Character>(of).map_or(0.0, |c| c.height * 0.5);
        Some(self.get::<Transform>(of)?.translation + Vec3::Y * height)
    }

    /// No collision between two points, not counting this actor and `other`
    /// (any of their colliders: meshes, a character's body) and what they carry, nor
    /// removed ones.
    fn clear_line(&mut self, from: Vec3, to: Vec3, other: Entity) -> bool {
        let Ok((direction, length)) = Dir3::new_and_length(to - from) else {
            return true;
        };
        let mut left_out = vec![self.entity, other];
        for who in [self.entity, other] {
            left_out.extend(super::attach::carried_by(self.ecs, who));
        }
        looking::cast(self.ecs, from, *direction, length, &left_out, crate::collision::SIGHT_LAYER).is_none()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;

    use super::*;
    use crate::{
        actor::PartBeforePlay,
        level::{apply_object, object_data, spawn_object, LevelObjectData, ObjectKind, Shape},
        testing::{floor, player_camera, run, solid, stop, test_app},
    };

    fn ctx(app: &mut App, entity: Entity) -> ActorContext<'_> {
        ActorContext { ecs: app.world_mut(), entity }
    }

    fn mannequin(name: &str, at: Vec3) -> LevelObjectData {
        LevelObjectData::new(name, Transform::from_translation(at), ObjectKind::Mannequin)
    }

    /// A camera at 1.5 m looking down -Z, a mannequin ahead of it, one behind.
    fn scene() -> (App, Entity, Entity, Entity) {
        let mut app = test_app(60.0);
        let view = app.world_mut().spawn(player_camera()).id();
        app.world_mut().entity_mut(view).insert(Transform::from_xyz(0.0, 1.5, 0.0));
        spawn_object(app.world_mut(), &floor());
        let ahead = spawn_object(app.world_mut(), &mannequin("Ahead", Vec3::new(0.0, 0.0, -6.0)));
        let behind = spawn_object(app.world_mut(), &mannequin("Behind", Vec3::new(0.0, 0.0, 6.0)));
        run(&mut app, 0.2);
        (app, view, ahead, behind)
    }

    #[test]
    fn objects_cast_shadows_until_told_not_to() {
        let (mut app, _, ahead, behind) = scene();
        let body = app.world().get::<Children>(ahead).unwrap()[0];
        assert!(ctx(&mut app, ahead).rendering().casts_shadows(ahead));
        assert!(ctx(&mut app, ahead).rendering().set_cast_shadows(ahead, false));
        assert!(!ctx(&mut app, behind).rendering().casts_shadows(ahead));
        assert!(!ctx(&mut app, ahead).rendering().casts_shadows(body), "nor its meshes");
        assert!(ctx(&mut app, behind).rendering().casts_shadows(behind), "others still do");
        assert!(ctx(&mut app, ahead).rendering().set_cast_shadows(ahead, true));
        assert!(ctx(&mut app, ahead).rendering().casts_shadows(body));
        assert!(!ctx(&mut app, ahead).rendering().set_cast_shadows(Entity::PLACEHOLDER, false), "gone");
        assert!(!ctx(&mut app, ahead).rendering().casts_shadows(Entity::PLACEHOLDER));

        // Put back as the level has it when play stops.
        ctx(&mut app, ahead).rendering().set_cast_shadows(ahead, false);
        let saved = object_data(app.world().entity(ahead)).map(|d| LevelObjectData { casts_shadow: None, ..d }).unwrap();
        assert!(apply_object(app.world_mut(), ahead, &saved));
        assert!(ctx(&mut app, ahead).rendering().casts_shadows(ahead));
    }

    #[test]
    fn objects_are_in_light_group_1_until_told() {
        let (mut app, _, ahead, behind) = scene();
        let body = app.world().get::<Children>(ahead).unwrap()[0];
        let groups = |app: &mut App, of: Entity| [0, 1, 2, 3, 4].map(|group| ctx(app, behind).rendering().in_light_group(of, group));
        assert_eq!(groups(&mut app, ahead), [false, true, false, false, false]);
        assert!(ctx(&mut app, behind).rendering().set_light_groups(ahead, false, true, true));
        for part in [ahead, body] {
            assert_eq!(groups(&mut app, part), [false, false, true, true, false], "with its meshes");
        }
        assert_eq!(groups(&mut app, behind), [false, true, false, false, false], "others as they were");
        // Something attached to it has its own; a part only once it's set.
        app.world_mut().entity_mut(behind).insert(ChildOf(ahead));
        assert_eq!(groups(&mut app, behind), [false, true, false, false, false], "attached");
        assert!(ctx(&mut app, ahead).rendering().set_light_groups(body, true, false, false));
        assert_eq!(groups(&mut app, body), [false, true, false, false, false], "its own");
        assert!(ctx(&mut app, ahead).rendering().set_light_groups(ahead, false, false, false));
        assert_eq!(groups(&mut app, ahead), [false; 5], "in none");
        assert!(!ctx(&mut app, ahead).rendering().set_light_groups(Entity::PLACEHOLDER, true, true, true), "gone");
        assert_eq!(groups(&mut app, Entity::PLACEHOLDER), [false; 5]);

        // Put back as the level has it when play stops.
        let saved = object_data(app.world().entity(ahead)).unwrap();
        assert_eq!(saved.light_groups, LightGroups::new(false, false, false));
        let saved = LevelObjectData { light_groups: default(), ..saved };
        assert!(apply_object(app.world_mut(), ahead, &saved));
        assert_eq!(groups(&mut app, ahead), [false, true, false, false, false]);
        assert!(app.world().get::<LightGroups>(ahead).is_none(), "nothing kept for the usual");
    }

    #[test]
    fn stop_puts_back_what_was_set_on_a_part() {
        let (mut app, _, ahead, behind) = scene();
        let [plain, own] = [ahead, behind].map(|of| app.world().get::<Children>(of).unwrap()[0]);
        // One with settings of its own before play changes it (a mesh's copies have).
        let before = LightGroups::new(false, true, false);
        app.world_mut().entity_mut(own).insert((CastsNoShadow, before));
        for part in [plain, own] {
            let casts = part == own;
            for groups in [[false, false, true], [true, false, false]] {
                assert!(ctx(&mut app, ahead).rendering().set_light_groups(part, groups[0], groups[1], groups[2]));
            }
            assert!(ctx(&mut app, ahead).rendering().set_cast_shadows(part, casts));
            assert_eq!(app.world().entity(part).contains::<CastsNoShadow>(), !casts, "set");
            assert_eq!(app.world().get::<LightGroups>(part), Some(&LightGroups::default()), "its own");
        }
        stop(&mut app);
        let set = |app: &App, part: Entity| (app.world().entity(part).contains::<CastsNoShadow>(), app.world().get::<LightGroups>(part).copied());
        assert_eq!(set(&app, plain), (false, None), "as its object's");
        assert_eq!(set(&app, own), (true, Some(before)));
        assert!(!app.world().entity(plain).contains::<PartBeforePlay>(), "forgotten, for the next play");
    }

    #[test]
    fn drawn_is_what_the_camera_drew_lately() {
        let (mut app, view, ahead, behind) = scene();
        assert!(ctx(&mut app, ahead).rendering().was_drawn(0.2), "in the view");
        assert!(!ctx(&mut app, behind).rendering().was_drawn(0.2), "behind the camera");
        assert!(ctx(&mut app, behind).rendering().was_drawn_of(ahead, 0.2), "asked by another");
        assert!(!ctx(&mut app, ahead).rendering().was_drawn_of(Entity::PLACEHOLDER, 1.0), "gone");
        // Its mesh is a child: the level object itself counts, not the child.
        let body = app.world().get::<Children>(ahead).unwrap()[0];
        assert!(app.world().get::<DrawnAt>(body).is_none());

        // Turned around: drawn until `within` runs out, then not.
        app.world_mut().entity_mut(view).insert(Transform::from_xyz(0.0, 1.5, 0.0).looking_to(Vec3::Z, Vec3::Y));
        run(&mut app, 0.1);
        assert!(ctx(&mut app, ahead).rendering().was_drawn(0.2), "lately");
        assert!(!ctx(&mut app, ahead).rendering().was_drawn(0.05));
        assert!(ctx(&mut app, behind).rendering().was_drawn(0.0), "last frame counts, even with 0");
        assert!(ctx(&mut app, behind).rendering().was_drawn(0.2), "now in the view");
        run(&mut app, 0.3);
        assert!(!ctx(&mut app, ahead).rendering().was_drawn(0.2));

        // Hidden, or the camera off: nothing is drawn.
        app.world_mut().entity_mut(behind).insert(Visibility::Hidden);
        run(&mut app, 0.3);
        assert!(!ctx(&mut app, behind).rendering().was_drawn(0.2), "hidden");
        app.world_mut().entity_mut(behind).insert(Visibility::Inherited);
        app.world_mut().get_mut::<Camera>(view).unwrap().is_active = false;
        run(&mut app, 0.3);
        assert!(!ctx(&mut app, behind).rendering().was_drawn(0.2), "camera off");
    }

    #[test]
    fn last_frame_counts_on_a_late_clock() {
        let (mut app, _, ahead, _) = scene();
        // One frame 100 s long: an f32 clock's steps are then 60 times f32::EPSILON,
        // so last frame's time and this one's differ from `delta` by more than it.
        // (Not longer: the fixed-step physics catches up every step.)
        app.world_mut().resource_mut::<Time<Virtual>>().set_max_delta(Duration::from_secs(200));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(100)));
        app.update();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / 60.0)));
        assert!(app.world().resource::<Time>().elapsed_secs_f64() > 100.0);
        for frame in 0..30 {
            app.update();
            assert!(ctx(&mut app, ahead).rendering().was_drawn(0.0), "frame {frame}");
        }
    }

    #[test]
    fn only_drawn_in_play() {
        let (mut app, view, ahead, _) = scene();
        assert!(ctx(&mut app, ahead).rendering().was_drawn(0.2));
        // Stop: forgotten, and the editor's view (the same camera) notes nothing.
        stop(&mut app);
        run(&mut app, 0.3);
        assert!(app.world().get::<DrawnAt>(ahead).is_none(), "not while editing");
        // Even if something was noted before Play, Play starts with nothing drawn.
        let now = app.world().resource::<Time>().elapsed_secs_f64();
        app.world_mut().entity_mut(ahead).insert(DrawnAt(now));
        app.world_mut().entity_mut(view).insert(Transform::from_xyz(0.0, 1.5, 0.0).looking_to(Vec3::Z, Vec3::Y));
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        app.update();
        assert!(!ctx(&mut app, ahead).rendering().was_drawn(1.0), "what the editor showed doesn't count");
    }

    #[test]
    fn only_3d_cameras_draw_the_level() {
        let mut app = test_app(60.0);
        // A widget's 2D camera right at the object: it lists the mesh as in its
        // view, but draws no level.
        let flat = app.world_mut().spawn((Camera2d, Transform::from_xyz(0.0, 1.0, 2.0))).id();
        let thing = spawn_object(app.world_mut(), &mannequin("Thing", Vec3::ZERO));
        run(&mut app, 0.2);
        let listed = app.world().get::<VisibleEntities>(flat).unwrap().entities.values().flatten().count();
        assert!(listed > 0, "Bevy's check saw it");
        assert!(!ctx(&mut app, thing).rendering().was_drawn(1.0));
    }

    #[test]
    fn line_of_sight_from_the_eyes() {
        let mut app = test_app(60.0);
        spawn_object(app.world_mut(), &floor());
        let mut person = |name: &str, at: Vec3| {
            let e = spawn_object(app.world_mut(), &mannequin(name, at));
            app.world_mut().entity_mut(e).insert(Character::default());
            e
        };
        let watcher = person("Watcher", Vec3::ZERO);
        let ahead = person("Ahead", Vec3::new(0.0, 0.0, -6.0));
        let behind = person("Behind", Vec3::new(0.0, 0.0, 6.0));
        run(&mut app, 0.2);
        assert!(ctx(&mut app, watcher).sight().has_line_to(ahead));
        assert!(ctx(&mut app, watcher).sight().has_line_to(behind), "whichever way it faces");
        assert!(!ctx(&mut app, watcher).sight().has_line_to(Entity::PLACEHOLDER));

        let wall = |size: [f32; 3], at: Vec3| solid(Shape::Cuboid { size }, Transform::from_translation(at));
        // Up to the waist: eyes to eyes over it.
        spawn_object(app.world_mut(), &wall([3.0, 1.0, 0.2], Vec3::new(0.0, 0.5, -3.0)));
        run(&mut app, 0.1);
        assert!(ctx(&mut app, watcher).sight().has_line_to(ahead), "over a low wall");
        // A beam across the eyes' line: its middle is still in sight.
        spawn_object(app.world_mut(), &wall([3.0, 0.2, 0.2], Vec3::new(0.0, 1.6, -1.5)));
        run(&mut app, 0.1);
        assert!(ctx(&mut app, watcher).sight().has_line_to(ahead), "under the beam to its middle");
        // A whole wall: no line, unless from above it.
        spawn_object(app.world_mut(), &wall([3.0, 3.0, 0.2], Vec3::new(0.0, 1.5, 3.0)));
        run(&mut app, 0.1);
        assert!(!ctx(&mut app, watcher).sight().has_line_to(behind));
        assert!(ctx(&mut app, watcher).sight().has_line_from(Vec3::new(0.0, 10.0, 0.0), behind));
        assert!(!ctx(&mut app, watcher).sight().has_line_from(Vec3::NAN, ahead));
    }
}
