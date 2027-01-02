//! Physics materials: what a surface is to physics, kept as files of `assets/`
//! (`Name.physmat.ron`): how much it grips and bounces, and its surface type, a name the
//! game gives it (Wood, Metal, Carpet) so sounds and effects can follow the surface. As
//! Unreal's Physical Materials (`UPhysicalMaterial`'s Friction, Restitution and their
//! combine modes, its Surface Type), Unity's and Godot's `PhysicsMaterial`.
//!
//! - Chosen on a material file ([`MaterialAsset::physics_material`]: every part showing
//!   it) and per object in its collision settings
//!   ([`crate::collision::ObjectCollision::physics_material`]), which counts over its
//!   parts'. A part of neither collides as before: a level mesh with avian's friction and
//!   no bounce, a physics object with its own Friction and Bounciness. A physics object
//!   with none combines as before too: friction by the geometric mean (the two times each
//!   other, square-rooted), which counts over the other's Average (not its Min, Multiply
//!   or Max), and bounce by the larger, which counts over every other way: against such
//!   an object a physics material's bounciness combine is left aside.
//! - A part whose material file is still being read when its collider is made (a level
//!   opened while playing) is made of its physics material once the file is read: before
//!   its level's classes begin, which waits for those files.
//! - Every one of the data assets' folder is read as play starts, as curves are, and let
//!   go at Stop; one no file has is said in the log once a play and counts as none.
//! - Rays report what they hit ([`crate::actor::Hit::physics_material`] and
//!   [`crate::actor::Hit::surface`]): Unreal's `FHitResult::PhysMaterial` and
//!   `UGameplayStatics::GetSurfaceType`; so do hits (`on_hit`, of the other) and a
//!   character's floor (`movement.floor`, Unreal's `CurrentFloor`).
//! - A physics material has no sounds: which sound a surface makes is the game's.

use std::path::Path;

use avian3d::prelude::{CoefficientCombine, Friction, Restitution};
use bevy::{
    ecs::system::SystemParam,
    gltf::GltfMaterialName,
    platform::collections::HashSet,
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{
    actor::{data::{ends_in, files_under}, DataAssets},
    collision::ObjectCollision,
    material::{is_material_file, slot_name, MaterialAsset, MaterialFiles, MaterialSlots},
};

/// Files end in `.physmat.ron`.
pub const PHYSICS_MATERIAL_EXTENSION: &str = "physmat.ron";

/// The surface type of what has no physics material, or one that names none. Unreal:
/// `SurfaceType_Default`.
pub const DEFAULT_SURFACE: &str = "Default";

/// A physics material's file. Unreal: a `UPhysicalMaterial`; Unity and Godot: a
/// `PhysicsMaterial`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhysicsMaterial {
    /// How much it grips what slides on it: 0 slides like ice, 1 grips like rubber.
    /// Unreal: Friction.
    pub friction: f32,
    /// How the friction of two touching things is found from both. Unreal: Friction
    /// Combine Mode.
    pub friction_combine: Combine,
    /// How much of the speed it meets something at comes back: 0 stays down, 1 bounces
    /// back as high as it fell. Unreal: Restitution; Unity: Bounciness.
    pub bounciness: f32,
    /// How the bounciness of two touching things is found from both. Unreal:
    /// Restitution Combine Mode.
    pub bounciness_combine: Combine,
    /// What kind of surface it is, a name of the game's (Wood, Metal, Carpet); empty for
    /// [`DEFAULT_SURFACE`]. Unreal: Surface Type.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub surface: String,
}

impl Default for PhysicsMaterial {
    fn default() -> Self {
        // As a physics object's own, and avian's for what has none.
        Self { friction: 0.5, friction_combine: Combine::Average, bounciness: 0.0, bounciness_combine: Combine::Average, surface: String::new() }
    }
}

/// How one value of two touching things is found from theirs. Of two that differ, the
/// later in this list counts (Max over Multiply over Min over Average), as in Unreal and
/// Unity. A physics object with no physics material combines as before: friction by the
/// geometric mean (which counts over Average only) and bounce by the larger (as Max).
/// Unreal: `EFrictionCombineMode`; Unity: `PhysicsMaterialCombine`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Combine {
    /// Half of the two together.
    #[default]
    Average,
    /// The smaller.
    Min,
    /// The two times each other.
    Multiply,
    /// The larger.
    Max,
}

impl Combine {
    fn rule(self) -> CoefficientCombine {
        match self {
            Combine::Average => CoefficientCombine::Average,
            Combine::Min => CoefficientCombine::Min,
            Combine::Multiply => CoefficientCombine::Multiply,
            Combine::Max => CoefficientCombine::Max,
        }
    }
}

impl PhysicsMaterial {
    /// From a file's text. One with anything else in it is refused, so that isn't lost on
    /// saving.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// As it's saved, its lines ending in `\n` on every system.
    pub fn to_text(&self) -> Result<String, String> {
        let config = ron::ser::PrettyConfig::default().struct_names(false).new_line("\n".into());
        ron::ser::to_string_pretty(self, config).map(|text| text + "\n").map_err(|e| e.to_string())
    }

    /// The physics material in the file at `path`; why not, with the path, if it can't be
    /// read or isn't one.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it to the file at `path`, never leaving it half written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::level::write_safely(path, &self.to_text()?)
    }

    /// Its surface type: [`DEFAULT_SURFACE`] if it names none.
    pub fn surface_type(&self) -> &str {
        match self.surface.trim() {
            "" => DEFAULT_SURFACE,
            surface => surface,
        }
    }

    /// What a collider made of it gets.
    fn coefficients(&self) -> (Friction, Restitution) {
        (
            Friction::new(self.friction.max(0.0)).with_combine_rule(self.friction_combine.rule()),
            Restitution::new(self.bounciness.clamp(0.0, 1.0)).with_combine_rule(self.bounciness_combine.rule()),
        )
    }
}

/// The physics materials read for this play, each with a number of its own from 1 (what
/// colliders and the C API name them by); none while editing.
#[derive(Resource, Default)]
pub struct PhysicsMaterials {
    /// By path in `assets/` (with `/`s), in order: the number of each is its place + 1.
    loaded: Vec<(String, PhysicsMaterial)>,
    /// The paths named this play that no file has, said once.
    missing: HashSet<String>,
}

impl PhysicsMaterials {
    /// The number of the one at `path` (its path in `assets/`, in any case, `\` or `/`).
    pub fn number_of(&self, path: &str) -> Option<u32> {
        let path = path.trim().replace('\\', "/");
        let at = self.loaded.iter().position(|(p, _)| *p == path).or_else(|| self.loaded.iter().position(|(p, _)| p.eq_ignore_ascii_case(&path)))?;
        Some(at as u32 + 1)
    }

    /// The path and values of the one numbered `number`.
    pub fn get(&self, number: u32) -> Option<(&str, &PhysicsMaterial)> {
        let (path, material) = self.loaded.get(usize::try_from(number).ok()?.checked_sub(1)?)?;
        Some((path.as_str(), material))
    }

    /// The paths read, in order.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.loaded.iter().map(|(path, _)| path.as_str())
    }
}

/// On a collider made of a physics material: the number it has in [`PhysicsMaterials`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MadeOf(pub(crate) u32);

/// Reads every physics material as play starts: from its file, or from the text a tool
/// gave instead ([`DataAssets::read_instead`]).
pub(crate) fn read_all(world: &mut World) {
    let Some(assets) = world.get_resource::<DataAssets>() else { return };
    let folder = assets.folder();
    let instead = assets.read_instead_of_files();
    let given = instead.keys().filter(|path| ends_in(path, PHYSICS_MATERIAL_EXTENSION)).cloned();
    let paths: std::collections::BTreeSet<String> = files_under(&folder, PHYSICS_MATERIAL_EXTENSION).into_iter().chain(given).collect();
    let mut loaded = Vec::new();
    for path in paths {
        let read = match instead.get(&path) {
            Some(text) => PhysicsMaterial::from_text(text).map_err(|why| format!("{path}: {why}")),
            None => PhysicsMaterial::load(&folder.join(&path)),
        };
        match read {
            Ok(material) => loaded.push((path, material)),
            Err(why) => error!("Physics material left out, it can't be read: {why}"),
        }
    }
    world.insert_resource(PhysicsMaterials { loaded, missing: HashSet::default() });
}

/// After play.
pub(crate) fn let_go(mut materials: ResMut<PhysicsMaterials>) {
    *materials = PhysicsMaterials::default();
}

/// On a collider whose physics material isn't known yet: a material file its parts show
/// is still being read. It's made of it once the file is there ([`made_of_when_read`]).
#[derive(Component, Clone, Debug)]
pub(crate) struct MadeOfWhenRead {
    parts: Vec<Entity>,
    object: Entity,
}

/// A material file a part shows is still being read: what it's made of isn't known yet.
pub(crate) struct StillReading;

/// Which physics material the colliders of an object's parts are made of.
#[derive(SystemParam)]
pub(crate) struct PartMaterials<'w, 's> {
    loaded: ResMut<'w, PhysicsMaterials>,
    chosen: Query<'w, 's, &'static ObjectCollision>,
    slots: Query<'w, 's, &'static MaterialSlots>,
    names: Query<'w, 's, &'static GltfMaterialName>,
    parents: Query<'w, 's, &'static ChildOf>,
    files: Option<Res<'w, MaterialFiles>>,
    files_read: Option<Res<'w, Assets<MaterialAsset>>>,
    server: Option<Res<'w, AssetServer>>,
}

impl PartMaterials<'_, '_> {
    /// The number of the physics material `part` (a mesh of `object`, or `object` itself)
    /// is made of: its object's own, else (also when there's no file of that) that of the
    /// material file its slot shows (on its model component, or its object); none for
    /// neither; not known while that file is being read.
    fn of_part(&mut self, part: Entity, object: Entity) -> Result<Option<u32>, StillReading> {
        if let Some(chosen) = self.chosen.get(object).ok().map(|c| c.physics_material.trim().to_owned()).filter(|p| !p.is_empty()) {
            if let Some(number) = self.number(&chosen) {
                return Ok(Some(number));
            }
        }
        let slot = slot_name(self.names.get(part).ok()).to_owned();
        let up = std::iter::once(part).chain(self.parents.iter_ancestors(part));
        let mut shown = None;
        for at in up {
            if let Some(file) = self.slots.get(at).ok().and_then(|slots| slots.0.get(&slot)) {
                shown = Some(file.clone());
                break;
            }
            if at == object {
                break;
            }
        }
        let Some(shown) = shown.filter(|file| is_material_file(file)) else { return Ok(None) };
        let (Some(files), Some(files_read), Some(server)) = (self.files.as_deref(), self.files_read.as_deref(), self.server.as_deref()) else {
            return Ok(None);
        };
        let material = files.resolved_or_reading(&shown, files_read, server).map_err(|()| StillReading)?;
        match material.and_then(|material| material.physics_material).as_deref().map(str::trim) {
            None | Some("") => Ok(None),
            Some(path) => {
                let path = path.to_owned();
                Ok(self.number(&path))
            }
        }
    }

    /// What a body of `parts` of `object` is made of: the first of them made of one, as
    /// [`Self::of_part`] (`object` itself if it has no parts); not known while a file of
    /// one before it is being read.
    fn of_parts(&mut self, parts: &[Entity], object: Entity) -> Result<Option<u32>, StillReading> {
        let parts = if parts.is_empty() { &[object][..] } else { parts };
        for part in parts {
            if let Some(number) = self.of_part(*part, object)? {
                return Ok(Some(number));
            }
        }
        Ok(None)
    }

    /// Makes the collider `collider`, of `parts` of `object`, of their physics material:
    /// its friction and bounciness and [`MadeOf`] (nothing for none), or once the material
    /// file they show has been read ([`MadeOfWhenRead`]).
    pub(crate) fn make(&mut self, collider: &mut EntityCommands, parts: Vec<Entity>, object: Entity) {
        match self.of_parts(&parts, object) {
            Ok(number) => self.insert(collider, number),
            Err(StillReading) => drop(collider.insert(MadeOfWhenRead { parts, object })),
        }
    }

    fn insert(&self, collider: &mut EntityCommands, number: Option<u32>) {
        if let Some(made) = number.and_then(|number| self.components(number)) {
            collider.insert(made);
        }
    }

    fn number(&mut self, path: &str) -> Option<u32> {
        let number = self.loaded.number_of(path);
        if number.is_none() && self.loaded.missing.insert(path.to_owned()) {
            warn!("There's no physics material {path}: what names it collides as if it named none");
        }
        number
    }

    /// What a collider made of the one numbered `number` gets.
    fn components(&self, number: u32) -> Option<(Friction, Restitution, MadeOf)> {
        let (friction, bounciness) = self.loaded.get(number)?.1.coefficients();
        Some((friction, bounciness, MadeOf(number)))
    }
}

/// Colliders waiting for a material file to be read are made of their physics material
/// once it is: a level opened while playing (`world.load_level`), or the game's first,
/// whose files are read as its colliders are made. Also run before classes begin, so
/// those of a level whose files were just read begin with them made of it.
pub(crate) fn made_of_when_read(mut commands: Commands, waiting: Query<(Entity, &MadeOfWhenRead)>, mut made_of: PartMaterials) {
    for (collider, waits) in &waiting {
        let Ok(number) = made_of.of_parts(&waits.parts, waits.object) else { continue };
        let mut collider = commands.entity(collider);
        collider.remove::<MadeOfWhenRead>();
        made_of.insert(&mut collider, number);
    }
}

/// The number, path and surface type of what a collider is made of, for a hit: (0, "",
/// "Default") for none.
pub(crate) fn hit_surface(world: &World, collider: Entity) -> (u32, String, String) {
    let number = world.get::<MadeOf>(collider).map_or(0, |made| made.0);
    match world.get_resource::<PhysicsMaterials>().and_then(|materials| materials.get(number)) {
        Some((path, material)) => (number, path.to_owned(), material.surface_type().to_owned()),
        None => (0, String::new(), DEFAULT_SURFACE.to_owned()),
    }
}

/// The paths of the texts given instead of files, for tests.
#[cfg(test)]
pub(crate) fn given(materials: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    materials.iter().map(|(path, text)| ((*path).to_owned(), (*text).to_owned())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData, Shape},
        physics::PhysicsProp,
        testing::{floor, run, solid, test_app},
    };

    #[test]
    fn a_physics_material_file_reads_as_it_was_written() {
        let wood = PhysicsMaterial { friction: 0.7, bounciness: 0.2, bounciness_combine: Combine::Max, surface: "Wood".into(), ..default() };
        let text = wood.to_text().unwrap();
        assert_eq!(PhysicsMaterial::from_text(&text).unwrap(), wood);
        assert!(!text.contains('\r'));
        assert_eq!(PhysicsMaterial::from_text("(surface: \"Metal\")").unwrap(), PhysicsMaterial { surface: "Metal".into(), ..default() });
        assert!(PhysicsMaterial::from_text("(sound: \"Sounds/a.ogg\")").is_err(), "what it doesn't know is refused, not lost");
        assert_eq!(PhysicsMaterial::default().surface_type(), DEFAULT_SURFACE);
        assert!(!PhysicsMaterial::default().to_text().unwrap().contains("surface"), "none isn't written");
        // Avian's order of priority is Unreal's and Unity's.
        assert!(Combine::Max.rule() > Combine::Multiply.rule() && Combine::Multiply.rule() > Combine::Min.rule() && Combine::Min.rule() > Combine::Average.rule());
    }

    /// A box sliding at 4 m/s along a floor, its friction as the floor's physics material.
    fn slides(floor_material: Option<&str>, box_material: Option<&str>) -> f32 {
        let mut app = test_app(60.0);
        let ice = "(friction: 0.0, friction_combine: Min, surface: \"Ice\")";
        let rubber = "(friction: 1.0, surface: \"Rubber\")";
        app.world_mut().resource_mut::<DataAssets>().read_instead(given(&[("Physics/Ice.physmat.ron", ice), ("Physics/Rubber.physmat.ron", rubber)]));
        let mut ground = floor();
        ground.collision.physics_material = floor_material.unwrap_or_default().into();
        spawn_object(app.world_mut(), &ground);
        let prop = PhysicsProp { start_speed: [4.0, 0.0, 0.0], friction: 0.5, ..default() };
        let mut crate_ = LevelObjectData { physics: Some(prop), ..solid(Shape::Cuboid { size: [0.5; 3] }, Transform::from_xyz(0.0, 0.26, 0.0)) };
        crate_.collision.physics_material = box_material.unwrap_or_default().into();
        let crate_ = spawn_object(app.world_mut(), &crate_);
        run(&mut app, 1.5);
        app.world().get::<Transform>(crate_).unwrap().translation.x
    }

    /// Ice lets it slide on (its Min counts over the box's own), rubber stops it sooner than
    /// a floor of none; a box of ice slides on a floor of none too.
    #[test]
    fn what_slides_on_a_floor_goes_by_their_physics_materials() {
        let (none, ice, rubber) = (slides(None, None), slides(Some("Physics/Ice.physmat.ron"), None), slides(Some("physics/RUBBER.physmat.ron"), None));
        assert!(ice > 5.5, "on ice it hardly slows: {ice}");
        assert!(rubber < none - 0.2 && none < ice - 1.0, "rubber {rubber}, none {none}, ice {ice}");
        let icy_box = slides(None, Some("Physics/Ice.physmat.ron"));
        assert!(icy_box > 5.5, "an icy box: {icy_box}");
        let missing = slides(Some("Physics/Glue.physmat.ron"), None);
        assert!((missing - none).abs() < 0.05, "one there's no file of is none: {missing} {none}");
    }

    /// How high a ball of `ball` dropped from 2 m onto a floor of `floor` comes back in a
    /// second; `Bouncy` bounces at 0.9 by the larger, `Dead Min` is bounciness 0.9 combined
    /// by the smaller, `Still` none by the smaller.
    fn bounces(floor_material: &str, ball_material: &str) -> (f32, App, Entity) {
        let mut app = test_app(60.0);
        let given_ = given(&[("Bouncy.physmat.ron", "(bounciness: 0.9, bounciness_combine: Max)"), ("Dead Min.physmat.ron", "(bounciness: 0.9, bounciness_combine: Min)"), ("Still.physmat.ron", "(bounciness_combine: Min)")]);
        app.world_mut().resource_mut::<DataAssets>().read_instead(given_);
        let mut ground = floor();
        ground.collision.physics_material = floor_material.into();
        spawn_object(app.world_mut(), &ground);
        let mut ball = LevelObjectData { physics: Some(PhysicsProp { bounciness: 0.0, ..default() }), ..solid(Shape::Sphere { radius: 0.25 }, Transform::from_xyz(0.0, 2.25, 0.0)) };
        ball.collision.physics_material = ball_material.into();
        let ball = spawn_object(app.world_mut(), &ball);
        run(&mut app, 0.75);
        let mut highest: f32 = 0.0;
        for _ in 0..60 {
            app.update();
            highest = highest.max(app.world().get::<Transform>(ball).unwrap().translation.y);
        }
        (highest, app, ball)
    }

    /// A ball bounces as its physics material says, over its own Bounciness.
    #[test]
    fn a_ball_bounces_as_its_physics_material_says() {
        assert!(bounces("", "Bouncy.physmat.ron").0 > 1.2, "{}", bounces("", "Bouncy.physmat.ron").0);
        assert!(bounces("", "").0 < 0.5, "its own bounciness, none: {}", bounces("", "").0);
    }

    /// A physics object of no physics material combines as before: bounce by the larger,
    /// over a floor's Min (a ball of no bounce bounces off it), friction by the geometric
    /// mean.
    #[test]
    fn a_physics_object_of_none_combines_as_before() {
        let (high, app, ball) = bounces("Dead Min.physmat.ron", "");
        assert!(high > 1.2, "the larger counts over the floor's Min: {high}");
        let body = app.world().iter_entities().find(|e| e.get::<crate::physics::ColliderOwner>().is_some_and(|o| o.0 == ball) && e.contains::<avian3d::prelude::RigidBody>());
        let body = body.expect("its body");
        assert_eq!(body.get::<Friction>().unwrap().combine_rule, CoefficientCombine::GeometricMean);
        assert_eq!(body.get::<Restitution>().unwrap().combine_rule, CoefficientCombine::Max);
        assert!(body.get::<MadeOf>().is_none());
        // Of a physics material of no bounce by the smaller, it hardly bounces off that floor.
        assert!(bounces("Dead Min.physmat.ron", "Still.physmat.ron").0 < 0.5);
    }
}
