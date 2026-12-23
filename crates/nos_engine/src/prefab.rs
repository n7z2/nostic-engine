//! Prefabs: objects with their settings, kept in a file to be placed again. A
//! lamp with its light and hum, a door with its sounds.
//!
//! Placing one copies it: changing the file later doesn't change the copies.

use std::path::Path;

use bevy::prelude::{Transform, Vec3};
use serde::{Deserialize, Serialize};

use crate::level::{LevelObjectData, TransformData};

/// Files end in `.prefab.ron`.
pub const PREFAB_EXTENSION: &str = "prefab.ron";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefab {
    /// Around x = z = 0. Heights are above the floor it was made on.
    pub objects: Vec<LevelObjectData>,
}

impl Prefab {
    /// From objects in a level, which stay as they are. The first one's place is
    /// the middle. One attached to another of them keeps its place from that one.
    pub fn new(mut objects: Vec<LevelObjectData>) -> Self {
        let middle = crate::level::places_together(&objects).first().map_or(Vec3::ZERO, |place| place.translation);
        let among: Vec<bool> = objects.iter().map(|o| crate::level::attached_among(o, &objects)).collect();
        for (object, among) in objects.iter_mut().zip(among) {
            object.folder.clear();
            (object.hidden_in_editor, object.locked) = (false, false);
            if !among {
                object.transform.translation[0] -= middle.x;
                object.transform.translation[2] -= middle.z;
            }
        }
        Self { objects }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        ron::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Its objects as they are with its middle (0, 0, 0 on the floor it was
    /// made on) at `at`: each moved, turned and scaled with it, as children of
    /// `at`. What `world.spawn_prefab` makes.
    pub fn objects_at(&self, at: Transform) -> Vec<LevelObjectData> {
        let mut objects = self.objects.clone();
        for object in &mut objects {
            // One attached to another of them goes with that one.
            if !crate::level::attached_among(object, &self.objects) {
                object.transform = TransformData::from(&(at * Transform::from(&object.transform)));
            }
        }
        objects
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let config = ron::ser::PrettyConfig::default().struct_names(false);
        let text = ron::ser::to_string_pretty(self, config).map_err(|e| e.to_string())?;
        crate::level::write_safely(path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::ObjectKind;
    use bevy::prelude::*;

    #[test]
    fn objects_go_where_the_prefab_is_put() {
        let lamp = LevelObjectData::new("Lamp", Transform::from_xyz(2.0, 1.0, 0.0), ObjectKind::Empty);
        let shade = LevelObjectData::new("Shade", Transform::from_xyz(3.0, 2.0, 0.0), ObjectKind::Empty);
        let prefab = Prefab::new(vec![lamp, shade]);
        let at = Transform::from_xyz(10.0, 0.5, -4.0).with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
        let placed = prefab.objects_at(at);
        let place = |i: usize| Transform::from(&placed[i].transform);
        assert!(place(0).translation.abs_diff_eq(Vec3::new(10.0, 1.5, -4.0), 1e-5), "{}", place(0).translation);
        // One metre to +X from the middle, turned a quarter to the left: -Z.
        assert!(place(1).translation.abs_diff_eq(Vec3::new(10.0, 2.5, -5.0), 1e-5), "{}", place(1).translation);
        assert!(place(1).rotation.abs_diff_eq(at.rotation, 1e-5));
        assert_eq!(placed[1].name, "Shade");
        assert_eq!(prefab.objects_at(Transform::IDENTITY), prefab.objects, "the file's own places");
    }

    /// One attached to another of them keeps its place from that one, and goes with it.
    #[test]
    fn what_is_attached_inside_it_goes_with_what_its_on() {
        let table = LevelObjectData::new("Table", Transform::from_xyz(2.0, 0.0, 0.0), ObjectKind::Empty);
        let lamp = LevelObjectData {
            attach: Some(crate::level::LevelAttach::to("Table")),
            ..LevelObjectData::new("Lamp", Transform::from_xyz(0.0, 1.0, 0.0), ObjectKind::Empty)
        };
        let prefab = Prefab::new(vec![lamp, table]);
        assert_eq!(prefab.objects[0].transform.translation, [0.0, 1.0, 0.0], "from the table");
        assert_eq!(prefab.objects[1].transform.translation, [0.0, 0.0, 0.0], "the lamp's place in the level is the middle");
        let placed = prefab.objects_at(Transform::from_xyz(5.0, 0.0, 5.0));
        assert_eq!(placed[0].transform, prefab.objects[0].transform);
        let places = crate::level::places_together(&placed);
        assert!(places[0].translation.abs_diff_eq(Vec3::new(5.0, 1.0, 5.0), 1e-5), "{}", places[0].translation);
    }
}
