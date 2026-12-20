//! A model's size and which way is up ([`ModelImport::scale`], `up_axis`): a node put
//! over all others of the file before Bevy reads it, so its meshes, bones, clips and
//! points are all in it, and nothing after has to know of it. Not a `Transform` on
//! the object: that's the person's own.

use serde_json::{json, Value};

use super::listed_copies::{glb_of, parts_of_glb};
use crate::{anim::{clips_in, ClipFacts}, import::{ModelImport, UpAxis}};

/// The name of the node put over a file's own: none, not even Bevy's for one without.
/// What names a part by those it's under is the same with and without it then: Bevy's
/// ids of the parts a clip moves, which sequences are saved with. Nothing is attached to
/// a part without a name.
const NAME: &str = "";

/// A model's file with its size and up axis in it; as it is if they're the usual.
pub(super) fn placed(file: Vec<u8>, model: &ModelImport) -> Vec<u8> {
    if model.scale == 1.0 && model.up_axis == UpAxis::Y {
        return file;
    }
    let glb = parts_of_glb(&file);
    let (text, data) = glb.unwrap_or((&file, &[]));
    // (What can't be read, Bevy's loader says.)
    let Ok(mut gltf) = serde_json::from_slice::<Value>(text) else { return file };
    put_over(&mut gltf, model);
    let text = gltf.to_string().into_bytes();
    if glb.is_some() { glb_of(text, data) } else { text }
}

/// The names of a model's file's parts: its bones, empties and objects.
pub(super) fn names_of_parts(file: &[u8]) -> Vec<String> {
    let text = parts_of_glb(file).map_or(file, |(text, _)| text);
    let gltf = serde_json::from_slice::<Value>(text).unwrap_or_default();
    let names = gltf["nodes"].as_array().into_iter().flatten().filter_map(|node| node["name"].as_str());
    names.filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

/// The clips of a model's file.
pub(super) fn clips_of(file: &[u8]) -> Vec<ClipFacts> {
    let text = parts_of_glb(file).map_or(file, |(text, _)| text);
    clips_in(&serde_json::from_slice::<Value>(text).unwrap_or_default())
}

fn put_over(gltf: &mut Value, model: &ModelImport) {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let rotation = match model.up_axis {
        UpAxis::Y => json!([0.0, 0.0, 0.0, 1.0]),
        // A quarter turn back about X: the file's Z to up, its -Y to the front.
        UpAxis::Z => json!([-half, 0.0, 0.0, half]),
    };
    let scale = [model.scale; 3];
    let first = gltf["nodes"].as_array().map_or(0, Vec::len);
    let mut added: Vec<Value> = Vec::new();
    for scene in gltf["scenes"].as_array_mut().into_iter().flatten() {
        let Some(nodes) = scene["nodes"].as_array().filter(|nodes| !nodes.is_empty()).cloned() else { continue };
        // A thing can be under one node only. (Blender writes one scene.)
        let taken = |node: &Value| added.iter().any(|over| over["children"].as_array().is_some_and(|c| c.contains(node)));
        if nodes.iter().any(taken) {
            continue;
        }
        scene["nodes"] = json!([first + added.len()]);
        added.push(json!({ "name": NAME, "children": nodes, "rotation": rotation, "scale": scale }));
    }
    if let Some(nodes) = gltf["nodes"].as_array_mut() {
        nodes.extend(added);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = r#"{"nodes":[{"name":"a"},{"name":"b"},{"name":"c"}],"scenes":[{"nodes":[0,1]},{"nodes":[2]},{"nodes":[0]}]}"#;

    #[test]
    fn one_node_is_put_over_what_a_scene_has() {
        let model = ModelImport { scale: 0.5, up_axis: UpAxis::Z, ..Default::default() };
        let gltf: Value = serde_json::from_slice(&placed(TWO.as_bytes().to_vec(), &model)).unwrap();
        assert_eq!(gltf["scenes"], json!([{ "nodes": [3] }, { "nodes": [4] }, { "nodes": [0] }]));
        assert_eq!((&gltf["nodes"][3]["children"], &gltf["nodes"][4]["children"]), (&json!([0, 1]), &json!([2])));
        assert_eq!(gltf["nodes"][3]["scale"], json!([0.5, 0.5, 0.5]));
        assert_eq!(gltf["nodes"][0], json!({ "name": "a" }), "its own are as they were");
        assert_eq!(gltf["nodes"][3]["name"], json!(""));
    }

    #[test]
    fn a_glb_keeps_its_data_and_the_usual_changes_nothing() {
        let data = [1u8, 2, 3, 4];
        let glb = glb_of(TWO.as_bytes().to_vec(), &data);
        assert_eq!(placed(glb.clone(), &ModelImport::default()), glb);
        let bigger = placed(glb, &ModelImport { scale: 2.0, ..Default::default() });
        let (text, after) = parts_of_glb(&bigger).unwrap();
        assert_eq!(after, data);
        let gltf: Value = serde_json::from_slice(text).unwrap();
        assert_eq!(gltf["nodes"][3]["rotation"], json!([0.0, 0.0, 0.0, 1.0]));
        for broken in [b"glTF".to_vec(), b"{".to_vec(), vec![]] {
            assert_eq!(placed(broken.clone(), &ModelImport { scale: 2.0, ..Default::default() }), broken);
        }
    }
}
