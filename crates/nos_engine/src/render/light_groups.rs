//! Light groups: a light lights only the objects that share one of the three with
//! it. Every light and every object is in group 1 until set, so they change nothing
//! until used. Unreal: Lighting Channels (its channels 0 to 2).
//!
//! A light has its groups in [`NosPointLight::groups`](super::NosPointLight) (or
//! [`NosSpotLight`](super::NosSpotLight)), an object as a [`LightGroups`] of its own.
//! What they say, in both lighting methods:
//!
//! * Shadows: not asked. An object stops the light of a light it shares no group
//!   with, as in Unreal, unless its Blocks light is off.
//! * Light that comes back from what's lit: lit per vertex a surface gives back what
//!   lit it, to everything near it, whatever its groups. Lit per pixel a point
//!   light's stands in for that and goes with its own light, to its groups only.
//! * Volumetric fog isn't an object: every light shows in it.
//! * The level's sun and the light from all around have no groups: they light
//!   everything.
//! * Copies of a mesh in one model are parts of it, so in its groups. Something
//!   attached to an object has its own.
//!
//! How they reach the shader (`nos_vertex_lit.wgsl`): a light's with its other
//! settings (`light_settings.rs`, or the material's lights per vertex); an object's
//! among the flags Bevy sends for each mesh, in bits it leaves free
//! ([`write_object_groups`]), so things in different groups still share a material
//! and are drawn together. Both as what differs from every other's (group 1), so
//! nothing is written for those.
//!
//! This leans on Bevy 0.16's insides: which of a mesh's flags are free, and that
//! they're kept in two places by how meshes are sent. Recheck when Bevy is upgraded
//! (a test draws each method).

use std::collections::HashMap;

use bevy::{
    ecs::system::SystemParam,
    pbr::{collect_meshes_for_gpu_building, MeshInputUniform, MeshUniform, RenderMeshInstances},
    prelude::*,
    render::{
        batching::gpu_preprocessing::BatchedInstanceBuffers, sync_world::MainEntity, Extract, ExtractSchedule, Render, RenderApp, RenderSet,
    },
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::level::LevelObject;

/// Which of the Light groups 1, 2 and 3 something is in; group 1 unless set. In none
/// of them a light lights nothing, and all that reaches an object is the level's own
/// light (its sun, and from all around) and, lit per vertex, what surfaces near it
/// give back, whatever lit them. On an object: its groups, and those of all its
/// parts; not there: group 1. Written in a level as a list, `[1, 3]`.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Reflect)]
pub struct LightGroups(u8);

impl Default for LightGroups {
    fn default() -> Self {
        Self(1)
    }
}

impl LightGroups {
    /// How many there are.
    pub const COUNT: i32 = 3;

    /// In group 1, 2, 3 or not.
    pub fn new(one: bool, two: bool, three: bool) -> Self {
        Self(u8::from(one) | u8::from(two) << 1 | u8::from(three) << 2)
    }

    /// Whether it's in `group`, 1 to 3; false for any other number.
    pub fn has(self, group: i32) -> bool {
        (1..=Self::COUNT).contains(&group) && self.0 & 1 << (group - 1) != 0
    }

    /// The same but in `group` or not; as it is if there's no such group.
    pub fn with(self, group: i32, on: bool) -> Self {
        if !(1..=Self::COUNT).contains(&group) {
            return self;
        }
        let bit = 1 << (group - 1);
        Self(if on { self.0 | bit } else { self.0 & !bit })
    }

    /// Whether a light in these lights an object in `other`.
    pub fn shares(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Group 1 as 1, 2 as 2, 3 as 4.
    pub(super) fn bits(self) -> u32 {
        self.0.into()
    }

    /// What differs from [`LightGroups::default`], 0 if nothing does.
    pub(crate) fn other_than_usual(self) -> u32 {
        (self.0 ^ Self::default().0).into()
    }
}

impl Serialize for LightGroups {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq((1..=Self::COUNT).filter(|group| self.has(*group)))
    }
}

/// Numbers that are no group are left out.
impl<'de> Deserialize<'de> for LightGroups {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let groups = Vec::<i64>::deserialize(deserializer)?;
        let in_group = |group: i32| groups.contains(&group.into());
        Ok(Self::new(in_group(1), in_group(2), in_group(3)))
    }
}

/// Which Light groups objects are in, asked by any part of one.
#[derive(SystemParam)]
pub(crate) struct ObjectGroups<'w, 's> {
    set: Query<'w, 's, &'static LightGroups>,
    objects: Query<'w, 's, (), With<LevelObject>>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl ObjectGroups<'_, '_> {
    /// Whether every object is in group 1 only.
    pub fn all_usual(&self) -> bool {
        self.set.is_empty()
    }

    /// The object `part` is of (itself, or the nearest it hangs from that's one or
    /// has groups of its own), and the groups it's in.
    pub fn whose(&self, part: Entity) -> (Entity, LightGroups) {
        let mut last = part;
        for at in std::iter::once(part).chain(self.parents.iter_ancestors(part)) {
            if let Ok(groups) = self.set.get(at) {
                return (at, *groups);
            }
            if self.objects.contains(at) {
                return (at, default());
            }
            last = at;
        }
        (last, default())
    }

    /// The groups `part` is in.
    pub fn of(&self, part: Entity) -> LightGroups {
        if self.all_usual() {
            return default();
        }
        self.whose(part).1
    }
}

/// Where a mesh's groups are among its flags: above Bevy's number for hiding with
/// distance (the lowest 16), below its own flags (from 28). As in
/// `nos_vertex_lit.wgsl`.
const GROUPS_SHIFT: u32 = 16;
/// Above them, whether its object has a lightmap and its page (8 bits,
/// [`crate::lightmap`]), as `MESH_ON_LIGHTMAP_BIT` in the shader.
const ON_LIGHTMAP_SHIFT: u32 = 3;
/// All of ours among a mesh's flags.
const OURS_MASK: u32 = 0xfff << GROUPS_SHIFT;

pub(super) struct LightGroupsPlugin;

impl Plugin for LightGroupsPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<LightGroups>();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<MeshGroups>()
            .add_systems(ExtractSchedule, extract_object_groups)
            // Once Bevy has the meshes' flags, before it sends them.
            .add_systems(Render, write_object_groups.in_set(RenderSet::PrepareMeshes).after(collect_meshes_for_gpu_building));
    }
}

/// The groups of every mesh of an object that isn't in group 1 only, in the render
/// world, as [`LightGroups::other_than_usual`], and its lightmap's page with the
/// bit saying it has one ([`OnLightmap`]); 0 for one that had either before.
#[derive(Resource, Default)]
struct MeshGroups(HashMap<MainEntity, u32>);

/// A mesh showing its lightmap per pixel, on this page of the level's lightmaps
/// ([`crate::lightmap`]): said to the shader among its flags, as its groups are.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OnLightmap(pub(crate) u8);

impl OnLightmap {
    /// As it's put among the mesh's flags, over its groups.
    fn bits(self) -> u32 {
        (1 | u32::from(self.0) << 1) << ON_LIGHTMAP_SHIFT
    }
}

/// The parts of the objects that have groups set, each up to the next object
/// attached to it. Costs nothing while none has.
#[allow(clippy::type_complexity)]
fn extract_object_groups(
    mut meshes: ResMut<MeshGroups>,
    set: Extract<Query<(Entity, &LightGroups)>>,
    children: Extract<Query<&Children>>,
    others: Extract<Query<(), Or<(With<LevelObject>, With<LightGroups>)>>>,
    drawn: Extract<Query<(), With<Mesh3d>>>,
    lightmapped: Extract<Query<(Entity, &OnLightmap)>>,
) {
    meshes.0.retain(|_, groups| *groups != 0);
    for groups in meshes.0.values_mut() {
        *groups = 0;
    }
    for (object, groups) in &set {
        let mut parts = vec![object];
        while let Some(part) = parts.pop() {
            if drawn.contains(part) {
                meshes.0.insert(part.into(), groups.other_than_usual());
            }
            let of_part = children.get(part).into_iter().flat_map(|children| children.iter());
            parts.extend(of_part.filter(|child| !others.contains(*child)));
        }
    }
    for (mesh, on) in &lightmapped {
        *meshes.0.entry(mesh.into()).or_default() |= on.bits();
    }
}

/// Puts each mesh's groups among the flags Bevy keeps for it, every frame, as Bevy
/// writes them anew whenever the mesh moves or comes back into view.
fn write_object_groups(
    groups: Res<MeshGroups>,
    meshes: Option<ResMut<RenderMeshInstances>>,
    sent: Option<ResMut<BatchedInstanceBuffers<MeshUniform, MeshInputUniform>>>,
) {
    if groups.0.is_empty() {
        return;
    }
    let with = |flags: u32, groups: u32| flags & !OURS_MASK | groups << GROUPS_SHIFT;
    match (meshes.map(ResMut::into_inner), sent) {
        (Some(RenderMeshInstances::GpuBuilding(meshes)), Some(mut sent)) => {
            let sent = &mut sent.current_input_buffer;
            for (mesh, groups) in &groups.0 {
                let Some(at) = meshes.get(mesh).map(|mesh| mesh.current_uniform_index.get()) else { continue };
                let mut now = sent.get_unchecked(at);
                now.flags = with(now.flags, *groups);
                sent.set(at, now);
            }
        }
        // Where the graphics card can't work out what to draw itself.
        (Some(RenderMeshInstances::CpuBuilding(meshes)), _) => {
            for (mesh, groups) in &groups.0 {
                if let Some(mesh) = meshes.get_mut(mesh) {
                    mesh.transforms.flags = with(mesh.transforms.flags, *groups);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use bevy::pbr::MeshFlags;

    use super::*;

    #[test]
    fn a_light_and_an_object_share_a_group_or_not() {
        let [first, second, both, none] = [(true, false), (false, true), (true, true), (false, false)].map(|(one, two)| LightGroups::new(one, two, false));
        assert_eq!(first, default());
        assert!(first.shares(first) && first.shares(both) && both.shares(second));
        assert!(!first.shares(second) && !none.shares(none) && !none.shares(both));
        assert_eq!([0, 1, 2, 3, 4, -1, i32::MIN, 33].map(|group| both.has(group)), [false, true, true, false, false, false, false, false]);
        assert_eq!(first.with(2, true).with(1, false), second);
        assert_eq!(first.with(3, true).with(0, true).with(4, true).with(-1, false), LightGroups::new(true, false, true));
        assert_eq!((first.other_than_usual(), none.other_than_usual(), second.other_than_usual()), (0, 1, 3));
    }

    #[test]
    fn they_are_written_as_a_list_and_what_is_no_group_is_left_out() {
        for (groups, written) in [((true, false, true), "[1,3]"), ((false, false, false), "[]"), ((false, true, false), "[2]")] {
            let groups = LightGroups::new(groups.0, groups.1, groups.2);
            assert_eq!(ron::to_string(&groups).unwrap(), written);
            assert_eq!(ron::from_str::<LightGroups>(written).unwrap(), groups);
        }
        assert_eq!(ron::from_str::<LightGroups>("[0, 3, 3, 4, -1, 99999999999]").unwrap(), LightGroups::new(false, false, true));
    }

    /// The bits the shader reads, and that Bevy leaves them free.
    #[test]
    fn they_lie_among_a_meshs_flags_where_bevy_has_none() {
        // But for the one that's every bit.
        let each = MeshFlags::all().iter_names().filter(|(name, _)| *name != "UNINITIALIZED");
        let used = each.map(|(_, flag)| flag.bits()).fold(0, |used, flag| used | flag);
        assert!(used != 0 && used & OURS_MASK == 0, "Bevy uses them now: {used:032b}");
        // Bevy's number for hiding with distance below them.
        assert_eq!(OURS_MASK & 0xffff, 0);
        let shader = include_str!("nos_vertex_lit.wgsl");
        assert!(shader.contains(&format!("const MESH_GROUPS_SHIFT: u32 = {GROUPS_SHIFT}u;")));
        // A lightmap's page and its bit above the groups, all within ours.
        let shift = GROUPS_SHIFT + ON_LIGHTMAP_SHIFT;
        assert!(shader.contains(&format!("const MESH_ON_LIGHTMAP_BIT: u32 = 1u << {shift}u;")));
        assert!(shader.contains(&format!("const MESH_LIGHTMAP_PAGE_SHIFT: u32 = {}u;", shift + 1)));
        assert_eq!(OnLightmap(255).bits() << GROUPS_SHIFT & !OURS_MASK, 0);
        assert_eq!(OnLightmap(2).bits() << GROUPS_SHIFT, 1 << 19 | 2 << 20);
    }
}
