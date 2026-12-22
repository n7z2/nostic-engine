//! How the picture is drawn, to look at one part of a level at a time: only its
//! light, its wireframe, what's solid (Unreal's view modes, `EViewModeIndex`;
//! Godot's `Viewport.debug_draw`). And what's drawn at all (Unreal's show flags).
//!
//! Both are resources: the editor's viewport toolbar sets them, and game code
//! with [`ScreenGroup::set_draw_mode`](crate::actor::group::ScreenGroup::set_draw_mode)
//! and [`ScreenGroup::set_show_flag`](crate::actor::group::ScreenGroup::set_show_flag).
//! What game code changes is put back when Play stops.

use bevy::{
    pbr::wireframe::{NoWireframe, WireframeConfig},
    prelude::*,
    render::mesh::{skinning::SkinnedMesh, MeshTag},
    transform::TransformSystem,
};
use serde::{Deserialize, Serialize};

use crate::{
    character::Character,
    copies::ModelCopy,
    level::{LevelObject, NoCollision},
    physics::{object_of, NotSolid, PhysicsProp},
    shadows::Effect,
    EngineMode,
};

use super::NosMaterial;

/// How surfaces are drawn (Unreal: view mode).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum DrawMode {
    /// As in the game.
    #[default]
    Lit,
    /// Textures and colours only, no light or fog.
    Unlit,
    /// Only the edges of the triangles, on black.
    Wireframe,
    /// As in the game, with the edges on top.
    LitWireframe,
    /// Light only, on white surfaces: baked, dynamic and the spot light.
    LightingOnly,
    /// How many dynamic lights reach each surface: black none, then blue, green,
    /// yellow, red, white for 5 or more. Each one costs on every vertex.
    LightComplexity,
    /// Only what's solid while playing: blue stays put, orange is a physics prop.
    /// Things the player walks through aren't drawn.
    Collision,
    /// The colours stored in the meshes' vertices, as they are.
    VertexColors,
    /// The baked light alone: no dynamic lights, no spot light, no textures.
    BakedLighting,
    /// Lit per pixel, how many texels a metre each object's lightmap has against
    /// the project's (Project Settings > Rendering > Lightmap Resolution): blue
    /// fewer, green about as many, red more, its texels as a check pattern; grey
    /// what has no lightmap (moving things, or none baked yet). Unreal's Lightmap
    /// Density view mode.
    LightmapTexels,
}

impl DrawMode {
    pub const ALL: [DrawMode; 10] = [
        DrawMode::Lit,
        DrawMode::Unlit,
        DrawMode::Wireframe,
        DrawMode::LitWireframe,
        DrawMode::LightingOnly,
        DrawMode::LightComplexity,
        DrawMode::Collision,
        DrawMode::VertexColors,
        DrawMode::BakedLighting,
        DrawMode::LightmapTexels,
    ];

    /// The name the editor shows (Unreal's view modes, in our own words where
    /// they're Unreal's own: Light Count for its Light Complexity).
    pub fn name(self) -> &'static str {
        match self {
            DrawMode::Lit => "Lit",
            DrawMode::Unlit => "Unlit",
            DrawMode::Wireframe => "Wireframe",
            DrawMode::LitWireframe => "Lit Wireframe",
            DrawMode::LightingOnly => "Lighting Only",
            DrawMode::LightComplexity => "Light Count",
            DrawMode::Collision => "Collision",
            DrawMode::VertexColors => "Vertex Colors",
            DrawMode::BakedLighting => "Baked Lighting",
            DrawMode::LightmapTexels => "Lightmap Texels",
        }
    }

    /// From its name, case and spaces ignored: "lighting only", "LitWireframe"
    /// (and "light complexity", Light Count's name before).
    pub fn from_name(name: &str) -> Option<Self> {
        let plain = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '_').collect::<String>().to_lowercase();
        if plain(name) == "lightcomplexity" {
            return Some(DrawMode::LightComplexity);
        }
        Self::ALL.into_iter().find(|mode| plain(mode.name()) == plain(name))
    }

    /// Its number: its place in [`DrawMode::ALL`], also the shader's and C++'s.
    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as u32
    }

    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// Edges drawn over the picture.
    pub fn wireframe(self) -> bool {
        matches!(self, DrawMode::Wireframe | DrawMode::LitWireframe)
    }

    /// Fog is drawn.
    pub fn shows_fog(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe)
    }

    /// Light brighter than the screen can show goes through bloom and tone
    /// mapping (lit per pixel, [`super::picture`]). The others show colours to
    /// read, as they are.
    pub fn shows_bright_light(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe | DrawMode::LightingOnly)
    }

    /// The sky is drawn, and the fog's colour behind everything.
    pub fn shows_air(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe | DrawMode::Unlit)
    }
}

/// What the engine draws (Unreal: show flags). All on by default.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShowFlags {
    pub fog: bool,
    pub sky: bool,
    pub particles: bool,
    /// Things sway in the wind; off, they're at rest.
    pub wind: bool,
}

impl Default for ShowFlags {
    fn default() -> Self {
        Self { fog: true, sky: true, particles: true, wind: true }
    }
}

/// One of the [`ShowFlags`], for `set_show_flag`. The number is C++'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShowFlag {
    Fog = 0,
    Sky = 1,
    Particles = 2,
    Wind = 3,
}

impl ShowFlag {
    pub fn from_index(index: u32) -> Option<Self> {
        [ShowFlag::Fog, ShowFlag::Sky, ShowFlag::Particles, ShowFlag::Wind].get(index as usize).copied()
    }
}

impl ShowFlags {
    pub fn get(&self, flag: ShowFlag) -> bool {
        match flag {
            ShowFlag::Fog => self.fog,
            ShowFlag::Sky => self.sky,
            ShowFlag::Particles => self.particles,
            ShowFlag::Wind => self.wind,
        }
    }

    pub fn set(&mut self, flag: ShowFlag, on: bool) {
        match flag {
            ShowFlag::Fog => self.fog = on,
            ShowFlag::Sky => self.sky = on,
            ShowFlag::Particles => self.particles = on,
            ShowFlag::Wind => self.wind = on,
        }
    }
}

/// [`DrawMode::Collision`]'s colours, given to each mesh in its `MeshTag`.
pub(crate) const COLLISION_STAYS: u32 = 1;
pub(crate) const COLLISION_MOVES: u32 = 2;

/// The mesh's tag was set for [`DrawMode::Collision`]; taken off after.
#[derive(Component)]
pub(crate) struct CollisionTag;

/// What was drawn before Play, put back on Stop.
#[derive(Resource)]
struct BeforePlay(DrawMode, ShowFlags);

pub struct DrawModePlugin;

impl Plugin for DrawModePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DrawMode>()
            .init_resource::<ShowFlags>()
            .register_type::<DrawMode>()
            .add_systems(OnEnter(EngineMode::Playing), remember_before_play)
            .add_systems(OnExit(EngineMode::Playing), put_back_after_play)
            .add_systems(Update, (show_wireframe, no_wireframe_on_effects))
            .add_systems(PostUpdate, tag_collision.after(TransformSystem::TransformPropagate));
    }
}

/// For `light_moving_objects`: the tags hold colours of collision instead.
pub(crate) fn not_drawing_collision(mode: Option<Res<DrawMode>>) -> bool {
    mode.is_none_or(|mode| *mode != DrawMode::Collision)
}

fn remember_before_play(mut commands: Commands, mode: Res<DrawMode>, show: Res<ShowFlags>) {
    commands.insert_resource(BeforePlay(*mode, *show));
}

fn put_back_after_play(mut commands: Commands, before: Option<Res<BeforePlay>>) {
    if let Some(before) = before {
        commands.insert_resource(before.0);
        commands.insert_resource(before.1);
        commands.remove_resource::<BeforePlay>();
    }
}

fn show_wireframe(mode: Res<DrawMode>, config: Option<ResMut<WireframeConfig>>) {
    if let Some(mut config) = config {
        if config.global != mode.wireframe() {
            config.global = mode.wireframe();
            config.default_color = Color::srgb(0.45, 0.62, 0.85);
        }
    }
}

/// The sky, shadows and particles aren't the level's triangles.
fn no_wireframe_on_effects(mut commands: Commands, effects: Query<Entity, (Added<Effect>, With<Mesh3d>)>) {
    for effect in &effects {
        commands.entity(effect).try_insert(NoWireframe);
    }
}

/// How a mesh collides while playing, as `build_colliders` decides it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tag_collision(
    mut commands: Commands,
    mode: Res<DrawMode>,
    mut meshes: Query<
        (Entity, Option<&mut MeshTag>, &mut GlobalTransform, Has<SkinnedMesh>, Has<Effect>, Has<CollisionTag>, Option<&ModelCopy>),
        (With<Mesh3d>, With<MeshMaterial3d<NosMaterial>>),
    >,
    parents: Query<&ChildOf>,
    objects: Query<(Has<NoCollision>, Has<NotSolid>, (Has<PhysicsProp>, Has<ChildOf>), Has<Character>), With<LevelObject>>,
) {
    let drawing = *mode == DrawMode::Collision;
    for (entity, tag, mut transform, skinned, effect, tagged, copy) in &mut meshes {
        if !drawing {
            if tagged {
                commands.entity(entity).remove::<(MeshTag, CollisionTag)>();
                // Bevy 0.16 doesn't send the change unless something else changed too.
                transform.set_changed();
            }
            continue;
        }
        let object = object_of(entity, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
        let code = match objects.get(object) {
            // A physics object has the shape of all its parts.
            Ok((false, false, (prop, attached), false)) if !skinned && !effect && (prop || copy.is_none_or(|copy| copy.solid)) => {
                if prop && !attached { COLLISION_MOVES } else { COLLISION_STAYS }
            }
            _ => 0,
        };
        match tag {
            Some(tag) if tag.0 == code && tagged => continue,
            Some(mut tag) => tag.0 = code,
            None => {
                commands.entity(entity).try_insert(MeshTag(code));
            }
        }
        commands.entity(entity).try_insert(CollisionTag);
        transform.set_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{floor, run, solid, test_app_with};
    use crate::level::{spawn_object, Shape};

    #[test]
    fn names_and_numbers_go_both_ways() {
        for mode in DrawMode::ALL {
            assert_eq!(DrawMode::from_name(mode.name()), Some(mode));
            assert_eq!(DrawMode::from_index(mode.index()), Some(mode));
        }
        assert_eq!(DrawMode::from_name("lighting_only"), Some(DrawMode::LightingOnly));
        assert_eq!(DrawMode::from_name("litwireframe"), Some(DrawMode::LitWireframe));
        assert_eq!(DrawMode::from_name("light complexity"), Some(DrawMode::LightComplexity));
        assert_eq!(DrawMode::from_name("Lightmap Texels"), Some(DrawMode::LightmapTexels));
        assert_eq!(DrawMode::LightmapTexels.index(), 9, "as C++'s nos::DrawMode::LightmapTexels");
        assert_eq!(DrawMode::from_name("shiny"), None);
    }

    #[test]
    fn collision_colours_solid_and_moving_things_and_goes_away() {
        let mut app = test_app_with(60.0, DrawModePlugin);
        let ground = spawn_object(app.world_mut(), &floor());
        let mut prop = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 2.0, 0.0));
        prop.physics = Some(PhysicsProp::default());
        let prop = spawn_object(app.world_mut(), &prop);
        let mut ghost = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(3.0, 2.0, 0.0));
        ghost.no_collision = true;
        let ghost = spawn_object(app.world_mut(), &ghost);
        run(&mut app, 0.1);
        let tag = |app: &App, e: Entity| app.world().get::<MeshTag>(e).map(|t| t.0);
        assert_eq!([ground, prop, ghost].map(|e| tag(&app, e)), [None, None, None]);

        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Collision;
        run(&mut app, 0.1);
        let codes = [ground, prop, ghost].map(|e| tag(&app, e));
        assert_eq!(codes, [Some(COLLISION_STAYS), Some(COLLISION_MOVES), Some(0)]);

        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Lit;
        run(&mut app, 0.1);
        assert_eq!([ground, prop, ghost].map(|e| tag(&app, e)), [None, None, None]);
    }

    #[test]
    fn what_play_changes_is_put_back() {
        // Starts playing.
        let mut app = test_app_with(60.0, DrawModePlugin);
        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Unlit;
        run(&mut app, 0.05);
        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Wireframe;
        app.world_mut().resource_mut::<ShowFlags>().fog = false;
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        run(&mut app, 0.05);
        assert_eq!(*app.world().resource::<DrawMode>(), DrawMode::Unlit);
        assert!(app.world().resource::<ShowFlags>().fog);
    }
}
