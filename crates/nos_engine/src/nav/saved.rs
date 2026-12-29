//! A level's navigation mesh kept beside it (`Hall.level.ron`'s in `Hall.navmesh`),
//! as Unreal keeps a level's built navigation data with it (a Static navigation
//! mesh, its Runtime Generation Static): the editor writes it with the level, as
//! Unreal saves it with the map: the mesh it keeps up to date while editing, once
//! it's of the level's objects as they're saved (when the level is saved, or as
//! the build lands after), and again when a build of those same objects differs
//! (a model read again, the collision filters, a class built again); never for
//! edits not saved. A game only reads it, as the level opens. Play starts with it when it was built
//! from the level's objects as they are as play starts (their fingerprint) for the
//! project's walker, unless Project Settings > Navigation > Rebuild At Play is on
//! (roughly Unreal's Dynamic): else play builds its own once all is solid, as
//! before.
//!
//! The file also keeps the fingerprint of what the mesh was built from (the bounds,
//! what's solid, the walker), so a mesh can be known to be up to date without being
//! built again (before an export: [`super::build_levels`]).
//!
//! What a class's Begin Play does to the level isn't in a mesh kept beside it, as
//! in Unreal's: a game whose classes move solid things as play starts turns on
//! Rebuild At Play.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use bevy::prelude::*;

use super::{
    build::{NavState, Navigation, ProjectNavigation},
    mesh::{NavMesh, PolygonParts},
};
use crate::{
    level::{level_objects, write_safely, CurrentLevel, LEVEL_EXTENSION},
    EngineMode,
};

/// The ending of the file a level's navigation mesh is kept in.
pub const NAVMESH_EXTENSION: &str = "navmesh";

/// The file a level's navigation mesh is kept in: beside its own,
/// `Hall.level.ron`'s in `Hall.navmesh`. Unreal: the level's built data.
pub fn navigation_file(level: &Path) -> PathBuf {
    let name = level.file_name().and_then(|n| n.to_str()).unwrap_or("Level");
    let stem = name.strip_suffix(&format!(".{LEVEL_EXTENSION}")).unwrap_or(name);
    level.with_file_name(format!("{stem}.{NAVMESH_EXTENSION}"))
}

/// The name of the level a navigation mesh file named `name` is beside
/// ([`navigation_file`]): `Hall.navmesh`'s is `Hall.level.ron`. `None` for a file
/// that isn't one.
pub fn level_of_navigation_file(name: &str) -> Option<String> {
    let stem = name.strip_suffix(&format!(".{NAVMESH_EXTENSION}")).filter(|stem| !stem.is_empty())?;
    Some(format!("{stem}.{LEVEL_EXTENSION}"))
}

/// A mesh as it's kept beside its level: what it was built from and for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SavedMesh {
    /// The fingerprint of the level's objects it was built from ([`objects_fingerprint`]).
    pub objects: u64,
    /// The walker it was built for.
    pub walker: ProjectNavigation,
    /// [`super::build::BuildInput::fingerprint`] of what it was built from: the
    /// bounds, what's solid and the walker (none in a file of format 1).
    pub inputs: Option<u64>,
    pub mesh: Arc<NavMesh>,
}

/// The same number for the same objects of the level, on every run: FNV-1a of
/// them as a level file has them.
pub(crate) fn objects_fingerprint(world: &mut World) -> u64 {
    let text = ron::to_string(&level_objects(world)).unwrap_or_default();
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// What the file starts with, then its format's number.
const MAGIC: &[u8; 8] = b"NOSNAVMS";
/// Format 2 has its inputs' fingerprint after the objects'; 1 (still read) hasn't.
const FORMAT: u32 = 2;

/// The file's bytes: little-endian numbers, each polygon's corners, what's across
/// each side (`u32::MAX` nothing) and its triangles.
pub(crate) fn to_bytes(saved: &SavedMesh) -> Vec<u8> {
    let mut out = Vec::new();
    let number = |out: &mut Vec<u8>, n: u32| out.extend(n.to_le_bytes());
    let place = |out: &mut Vec<u8>, at: Vec3| at.to_array().iter().for_each(|v| out.extend(v.to_le_bytes()));
    out.extend(MAGIC);
    number(&mut out, FORMAT);
    out.extend(saved.objects.to_le_bytes());
    out.push(u8::from(saved.inputs.is_some()));
    out.extend(saved.inputs.unwrap_or_default().to_le_bytes());
    let walker = &saved.walker;
    for v in [walker.walker_radius, walker.walker_height, walker.step_height, walker.max_slope_degrees] {
        out.extend(v.to_le_bytes());
    }
    let parts = saved.mesh.parts();
    number(&mut out, parts.len() as u32);
    for part in parts {
        number(&mut out, part.corners.len() as u32);
        for (corner, next) in part.corners.iter().zip(&part.next_to) {
            place(&mut out, *corner);
            number(&mut out, next.unwrap_or(u32::MAX));
        }
        number(&mut out, part.triangles.len() as u32);
        for corner in part.triangles.iter().flatten() {
            place(&mut out, *corner);
        }
    }
    out
}

/// Reads [`to_bytes`]' bytes. A file cut short, of another format or saying it has
/// more than it has is refused; what's across a side that isn't there is nothing
/// ([`NavMesh::new`]).
pub(crate) fn from_bytes(bytes: &[u8]) -> Result<SavedMesh, String> {
    struct Reader<'a>(&'a [u8]);
    impl Reader<'_> {
        fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
            let (first, rest) = self.0.split_at_checked(N).ok_or("cut short")?;
            self.0 = rest;
            Ok(first.try_into().expect("N bytes"))
        }
        fn number(&mut self) -> Result<u32, String> {
            self.take().map(u32::from_le_bytes)
        }
        fn decimal(&mut self) -> Result<f32, String> {
            self.take().map(f32::from_le_bytes)
        }
        fn place(&mut self) -> Result<Vec3, String> {
            Ok(Vec3::new(self.decimal()?, self.decimal()?, self.decimal()?))
        }
        /// A count of things at least `size` bytes each that are all there.
        fn count(&mut self, size: usize) -> Result<usize, String> {
            let count = self.number()? as usize;
            if count.saturating_mul(size) > self.0.len() {
                return Err("says it has more than it has".into());
            }
            Ok(count)
        }
    }
    let mut read = Reader(bytes);
    if &read.take::<8>()? != MAGIC {
        return Err("not a navigation mesh file".into());
    }
    let format = read.number()?;
    if !(1..=FORMAT).contains(&format) {
        return Err(format!("written in format {format}, this engine reads 1 to {FORMAT}"));
    }
    let objects = u64::from_le_bytes(read.take()?);
    let inputs = match format {
        1 => None,
        _ => {
            let [known] = read.take()?;
            let inputs = u64::from_le_bytes(read.take()?);
            (known != 0).then_some(inputs)
        }
    };
    let walker = ProjectNavigation {
        walker_radius: read.decimal()?,
        walker_height: read.decimal()?,
        step_height: read.decimal()?,
        max_slope_degrees: read.decimal()?,
        ..default()
    };
    let polygons = read.count(8)?;
    let mut parts = Vec::with_capacity(polygons);
    for _ in 0..polygons {
        let corners = read.count(16)?;
        let mut part = PolygonParts { corners: Vec::with_capacity(corners), next_to: Vec::with_capacity(corners), triangles: Vec::new() };
        for _ in 0..corners {
            part.corners.push(read.place()?);
            part.next_to.push(Some(read.number()?).filter(|next| *next != u32::MAX));
        }
        let triangles = read.count(36)?;
        for _ in 0..triangles {
            part.triangles.push([read.place()?, read.place()?, read.place()?]);
        }
        parts.push(part);
    }
    if !read.0.is_empty() {
        return Err("more after its end".into());
    }
    Ok(SavedMesh { objects, walker, inputs, mesh: Arc::new(NavMesh::new(parts)) })
}

/// Each frame, as a level opens (also while editing, for Play): reads the mesh kept
/// beside it, if there is one, and notes its objects' fingerprint as they are as it
/// opens (before anything of play has moved them); again as it's saved.
pub(crate) fn read_as_level_opens(world: &mut World) {
    let Some(current) = world.get_resource::<CurrentLevel>() else { return };
    let (generation, path, saves) = (current.generation, current.path.clone(), current.saves);
    let navigation = world.resource::<Navigation>();
    let opened = navigation.read_for != Some(generation);
    if !opened && navigation.saves_seen == saves {
        return;
    }
    let playing = world.get_resource::<State<EngineMode>>().is_some_and(|mode| *mode.get() == EngineMode::Playing);
    let fingerprint = (path.is_some() || playing).then(|| objects_fingerprint(world));
    let mut navigation = world.resource_mut::<Navigation>();
    navigation.saves_seen = saves;
    navigation.level_file = path.clone().zip(fingerprint);
    if !opened {
        return;
    }
    let saved = path.map(|level| navigation_file(&level)).filter(|file| file.is_file()).and_then(|file| {
        match std::fs::read(&file).map_err(|e| e.to_string()).and_then(|bytes| from_bytes(&bytes)) {
            Ok(saved) => Some((file, saved)),
            Err(why) => {
                warn!("{}: the navigation mesh wasn't read ({why}): it's built again", file.display());
                None
            }
        }
    });
    let mut navigation = world.resource_mut::<Navigation>();
    navigation.read_for = Some(generation);
    navigation.saved = saved;
    if playing {
        navigation.at_start = fingerprint;
    }
}

/// The mesh kept beside the level, if play can start with it: it was built from
/// the level's objects as they were as play started (`at_start`), for `walker`,
/// and Rebuild At Play is off.
pub(super) fn usable(navigation: &Navigation, level: Option<&Path>, walker: &ProjectNavigation, rebuild_at_play: bool) -> Option<Arc<NavMesh>> {
    let (file, saved) = navigation.saved.as_ref()?;
    let here = level.is_some_and(|level| navigation_file(level) == *file);
    let fits = here && Some(saved.objects) == navigation.at_start && saved.walker.same_walker(walker);
    (fits && !rebuild_at_play).then(|| saved.mesh.clone())
}

/// While editing: writes the mesh built beside the level when it's of the level's
/// objects as they're saved in its file, unless what's there is the same. A mesh of
/// edits not saved is never written.
pub(super) fn write_beside_level(world: &mut World) {
    let navigation = world.resource::<Navigation>();
    let Some((level, as_saved)) = navigation.level_file.clone() else { return };
    let (NavState::Built(mesh), Some(objects)) = (&navigation.state, navigation.built_from) else { return };
    if objects != as_saved {
        return;
    }
    let file = navigation_file(&level);
    let built = SavedMesh { objects, walker: navigation.walker.clone(), inputs: navigation.built_inputs, mesh: mesh.clone() };
    // (One kept without what it was built from gets it.)
    let same = |(at, saved): &(PathBuf, SavedMesh)| {
        *at == file
            && saved.objects == objects
            && saved.walker.same_walker(&built.walker)
            && saved.inputs == built.inputs
            && (Arc::ptr_eq(&saved.mesh, mesh) || saved.mesh == *mesh)
    };
    match navigation.saved.as_ref() {
        // Shared from now on: not compared again.
        Some(saved) if same(saved) && !Arc::ptr_eq(&saved.1.mesh, mesh) => {
            world.resource_mut::<Navigation>().saved = Some((file, built));
            return;
        }
        Some(saved) if same(saved) => return,
        _ => {}
    }
    let result = write_safely(&file, to_bytes(&built));
    // Kept as written even if it failed: not tried again each frame.
    world.resource_mut::<Navigation>().saved = Some((file.clone(), built));
    match result {
        Ok(()) => info!("Wrote the navigation mesh to {}", file.display()),
        Err(why) => error!("The navigation mesh wasn't written: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_beside_the_level() {
        assert_eq!(navigation_file(Path::new("assets/levels/Hall.level.ron")), PathBuf::from("assets/levels/Hall.navmesh"));
        assert_eq!(navigation_file(Path::new("x/Odd.ron")), PathBuf::from("x/Odd.ron.navmesh"));
        assert_eq!(level_of_navigation_file("Hall.navmesh").as_deref(), Some("Hall.level.ron"));
        assert_eq!(level_of_navigation_file("Hall.level.ron"), None);
        assert_eq!(level_of_navigation_file(".navmesh"), None);
    }

    /// A level file written by hand (rotations to a few digits, fields left out, the
    /// old `bus:`), opened and saved as the editor does, then opened again: the same
    /// objects, the same fingerprint, and saved again the same file.
    #[test]
    fn a_saved_level_reads_back_as_the_same_objects() {
        use crate::level::{LevelCommand, LevelPlugin};
        let dir = std::env::temp_dir().join(format!("nos_round_trip_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (written, saved, again) = (dir.join("Hand.level.ron"), dir.join("saved/Hand.level.ron"), dir.join("again/Hand.level.ron"));
        std::fs::write(&written, r#"(
            name: "Hand",
            objects: [
                (name: "Turned", transform: (translation: (0.74, 1.48, 1.6), rotation: (0.0, -0.70711, 0.0, 0.70711), scale: (1.0, 1.0, 1.0)),
                 kind: Primitive(shape: Cuboid(size: (1.0, 2.0, 0.5)), color: (1.0, 1.0, 1.0, 1.0)), static_geometry: true),
                (name: "Tilted", transform: (translation: (-2.5, 4.0, 9.0), rotation: (-0.30703, -0.11619, -0.037797, 0.943824), scale: (1.0, 1.0, 1.0)),
                 kind: Sound((sound: "rain.wav", bus: Ambience))),
            ],
        )"#).unwrap();
        let open = |file: &Path, save_to: Option<&Path>| {
            let mut app = crate::testing::test_app_with(60.0, LevelPlugin);
            app.init_resource::<crate::bake::BakeCountdown>();
            crate::testing::stop(&mut app);
            app.world_mut().send_event(LevelCommand::Load(file.to_path_buf()));
            app.update();
            if let Some(path) = save_to {
                app.world_mut().send_event(LevelCommand::Save(path.to_path_buf()));
                app.update();
            }
            (level_objects(app.world_mut()), objects_fingerprint(app.world_mut()))
        };
        let first = open(&written, Some(&saved));
        let second = open(&saved, Some(&again));
        let files = (std::fs::read_to_string(&saved).unwrap_or_default(), std::fs::read_to_string(&again).unwrap_or_default());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(first.0.len(), 2);
        assert_eq!(first, second, "the same objects and fingerprint");
        assert!(files.0.contains("rotation: (0.0, -0.70711, 0.0, 0.70711)") && files.0.contains("group: \"Ambience\""), "{}", files.0);
        assert_eq!(files.0, files.1, "saved again, the same file");
    }

    #[test]
    fn a_mesh_is_read_as_it_was_written_and_a_broken_file_is_refused() {
        let corners = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 2.0)];
        let second = corners.iter().map(|c| *c + Vec3::X * 2.0).collect();
        let parts = vec![
            PolygonParts { corners: corners.clone(), next_to: vec![None, Some(1), None, None], triangles: Vec::new() },
            PolygonParts { corners: second, next_to: vec![None, None, None, Some(0)], triangles: Vec::new() },
        ];
        let walker = ProjectNavigation { walker_radius: 0.3, ..default() };
        let saved = SavedMesh { objects: 0x1234_5678_9abc_def0, walker: walker.clone(), inputs: Some(0x0fed_cba9_8765_4321), mesh: Arc::new(NavMesh::new(parts)) };
        let bytes = to_bytes(&saved);
        let read = from_bytes(&bytes).unwrap();
        assert_eq!(read, saved);
        assert_eq!(read.mesh.polygon_count(), 2);
        assert!(read.walker.same_walker(&walker));
        let unknown = SavedMesh { inputs: None, ..saved.clone() };
        assert_eq!(from_bytes(&to_bytes(&unknown)).unwrap(), unknown);

        // A file of format 1 (before the inputs' fingerprint) is read, without it.
        let mut first = bytes[..8].to_vec();
        first.extend(1_u32.to_le_bytes());
        first.extend(&bytes[12..20]);
        first.extend(&bytes[29..]);
        assert_eq!(from_bytes(&first).unwrap(), unknown);

        assert!(from_bytes(&bytes[..bytes.len() - 3]).is_err(), "cut short");
        assert!(from_bytes(b"NOSNAVMS\x09\0\0\0").unwrap_err().contains("format 9"));
        assert!(from_bytes(b"something else entirely").is_err());
        let mut more = bytes.clone();
        more.push(0);
        assert!(from_bytes(&more).is_err(), "more after its end");
        // A polygon count far beyond the file: refused, not a huge allocation.
        let mut lying = bytes;
        let at = 8 + 4 + 8 + 9 + 16;
        lying[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(from_bytes(&lying).unwrap_err().contains("more than it has"));
    }
}
