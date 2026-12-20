//! Copies written as one list of places: glTF's `EXT_mesh_gpu_instancing`
//! (Blender's exporter: GPU Instances). Bevy's loader leaves it out, so only one
//! of them would be there, at the first place. They're written out as a node
//! each before Bevy reads the file, as Blender does without that setting, and
//! are copies like those ([`crate::copies`]).

use bevy::{asset::LoadContext, prelude::*};
use serde_json::{json, Value};

const EXTENSION: &str = "EXT_mesh_gpu_instancing";
const JSON: &[u8; 4] = b"JSON";
const DATA: &[u8; 4] = b"BIN\0";

/// A model's file with its listed copies written out; as it is if it has none.
pub(super) async fn written_out(file: Vec<u8>, context: &mut LoadContext<'_>) -> Vec<u8> {
    let glb = parts_of_glb(&file);
    let (text, data) = glb.unwrap_or((&file, &[]));
    if !text.windows(EXTENSION.len()).any(|w| w == EXTENSION.as_bytes()) {
        return file;
    }
    let Ok(mut gltf) = serde_json::from_slice::<Value>(text) else { return file };
    let mut buffers = Vec::new();
    for buffer in gltf["buffers"].as_array().unwrap_or(&Vec::new()) {
        buffers.push(match buffer["uri"].as_str() {
            None => data.to_vec(),
            Some(uri) if uri.starts_with("data:") => Vec::new(),
            Some(uri) => {
                let path = context.path().with_file_name(file_name(uri));
                context.read_asset_bytes(path).await.unwrap_or_default()
            }
        });
    }
    for problem in write_out(&mut gltf, &buffers) {
        warn!("{}: {problem}", context.path().display());
    }
    let text = gltf.to_string().into_bytes();
    if glb.is_some() { glb_of(text, data) } else { text }
}

/// A name as it's written in a web address (`my%20meadow.bin`) as the file's.
fn file_name(uri: &str) -> String {
    let mut name = Vec::with_capacity(uri.len());
    let mut rest = uri.as_bytes();
    while let [first, after @ ..] = rest {
        let code = after.get(..2).filter(|_| *first == b'%').and_then(|code| std::str::from_utf8(code).ok());
        let byte = code.filter(|code| code.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|code| u8::from_str_radix(code, 16).ok());
        name.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(name).unwrap_or_else(|_| uri.to_owned())
}

/// The text of the model file `file` on disk, without reading a `.glb`'s data.
pub(crate) fn text_of_model(file: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut opened = std::fs::File::open(file).ok()?;
    let mut text = Vec::new();
    // A .glb: 12 bytes of header, then its text's length, 4 bytes, the text.
    let mut head = [0; 20];
    if opened.read_exact(&mut head).is_ok() && head.starts_with(b"glTF") {
        let length = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
        opened.take(length.into()).read_to_end(&mut text).ok()?;
        return Some(text);
    }
    std::fs::read(file).ok()
}

/// A `.glb`'s text and its data.
pub(super) fn parts_of_glb(file: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = file.strip_prefix(b"glTF")?.get(8..)?;
    let chunk = |rest: &'_ [u8]| {
        let length = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        Some((8, 8usize.checked_add(length)?)).filter(|(_, end)| *end <= rest.len())
    };
    let (start, end) = chunk(rest)?;
    let (text, rest) = (&rest[start..end], &rest[end..]);
    Some((text, chunk(rest).map_or(&[], |(start, end)| &rest[start..end])))
}

pub(super) fn glb_of(mut text: Vec<u8>, data: &[u8]) -> Vec<u8> {
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut chunks = Vec::with_capacity(text.len() + data.len() + 16);
    for (kind, chunk) in [(JSON, text.as_slice()), (DATA, data)] {
        if !chunk.is_empty() {
            chunks.extend((chunk.len() as u32).to_le_bytes());
            chunks.extend(kind);
            chunks.extend(chunk);
        }
    }
    let length = (chunks.len() + 12) as u32;
    [b"glTF".as_slice(), &2u32.to_le_bytes(), &length.to_le_bytes(), &chunks].concat()
}

/// Gives each listed copy a node of its own, under the one that had the list.
/// What couldn't be read comes back, in words.
fn write_out(gltf: &mut Value, buffers: &[Vec<u8>]) -> Vec<String> {
    let mut problems = Vec::new();
    let count = gltf["nodes"].as_array().map_or(0, Vec::len);
    for index in 0..count {
        let node = &gltf["nodes"][index];
        let list = &node["extensions"][EXTENSION]["attributes"];
        if !list.is_object() || node["mesh"].is_null() {
            continue;
        }
        let (mesh, name) = (node["mesh"].clone(), node["name"].as_str().unwrap_or("Copy").to_owned());
        let read = |what: &str, default: &[f32]| match list[what].as_u64() {
            None => Ok((Vec::new(), default.to_vec())),
            Some(accessor) => numbers(gltf, buffers, accessor as usize, default.len())
                .map(|read| (read, default.to_vec()))
                .ok_or_else(|| what.to_lowercase()),
        };
        let lists = read("TRANSLATION", &[0.0; 3])
            .and_then(|places| Ok([places, read("ROTATION", &[0.0, 0.0, 0.0, 1.0])?, read("SCALE", &[1.0; 3])?]));
        let lists = match lists {
            Ok(lists) => lists,
            Err(what) => {
                problems.push(format!(
                    "only one of the copies of {name:?} is shown, as their {what}s can't be read. In Blender, export \
                     as .glb with GPU Instances (Data > Scene Graph) turned off"
                ));
                continue;
            }
        };
        let copies = lists.iter().map(|(read, _)| read.len()).max().unwrap_or(0);
        let nodes: Vec<Value> = (0..copies)
            .filter_map(|i| {
                let [place, turn, size] = lists.each_ref().map(|(read, default)| read.get(i).unwrap_or(default));
                // The file couldn't be read at all with one that isn't a number.
                [place, turn, size].iter().all(|list| list.iter().all(|v| v.is_finite())).then(
                    || json!({ "name": name, "mesh": mesh, "translation": place, "rotation": turn, "scale": size }),
                )
            })
            .collect();
        if nodes.len() < copies {
            problems.push(format!(
                "{} of the {copies} copies of {name:?} are left out, as their place, rotation or scale isn't a number. \
                 Check what scatters them in Blender",
                copies - nodes.len()
            ));
        }
        let Some(all) = gltf["nodes"].as_array_mut() else { break };
        let first = all.len();
        all.extend(nodes);
        let last = all.len();
        let Some(node) = all[index].as_object_mut() else { continue };
        node.remove("mesh");
        node.remove("extensions");
        let mut children = node.get("children").and_then(Value::as_array).cloned().unwrap_or_default();
        children.extend((first..last).map(Value::from));
        node.insert("children".into(), children.into());
    }
    // A file may say it can't be read without it.
    for list in ["extensionsUsed", "extensionsRequired"] {
        if let Some(names) = gltf.get_mut(list).and_then(Value::as_array_mut) {
            names.retain(|name| name != EXTENSION);
            if names.is_empty() {
                gltf.as_object_mut().map(|gltf| gltf.remove(list));
            }
        }
    }
    problems
}

/// `parts` numbers for each copy, from the file's data; `None` if they're kept in
/// a way that isn't read.
fn numbers(gltf: &Value, buffers: &[Vec<u8>], accessor: usize, parts: usize) -> Option<Vec<Vec<f32>>> {
    let accessor = &gltf["accessors"][accessor];
    let view = &gltf["bufferViews"][accessor["bufferView"].as_u64()? as usize];
    if !accessor["sparse"].is_null() || accessor["type"] != format!("VEC{parts}") {
        return None;
    }
    let number = |of: &Value, what: &str| of[what].as_u64().unwrap_or(0) as usize;
    // Bytes of one number, and how it's read: 5126 is a float, the others are
    // whole numbers standing for -1 to 1.
    let kind = accessor["componentType"].as_u64()?;
    let bytes = match kind {
        5120 => 1,
        5122 => 2,
        5126 => 4,
        _ => return None,
    };
    let read = |b: &[u8]| match *b {
        [a] => f32::from(a as i8) / 127.0,
        [a, b] => f32::from(i16::from_le_bytes([a, b])) / 32767.0,
        [a, b, c, d] => f32::from_le_bytes([a, b, c, d]),
        _ => 0.0,
    };
    let stride = view["byteStride"].as_u64().map_or(bytes * parts, |s| s as usize);
    // One over another: not a list, and a small file could ask for billions.
    if stride < bytes * parts {
        return None;
    }
    let start = number(view, "byteOffset").checked_add(number(accessor, "byteOffset"))?;
    let data = buffers.get(number(view, "buffer"))?.get(start..)?;
    (0..number(accessor, "count"))
        .map(|i| {
            let at = i.checked_mul(stride)?;
            Some(data.get(at..at.checked_add(bytes * parts)?)?.chunks_exact(bytes).map(read).collect())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(kind: u32, rotations: &[u8]) -> (Value, Vec<u8>) {
        let places = [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0].iter().flat_map(|v| v.to_le_bytes());
        let data: Vec<u8> = places.chain(rotations.iter().copied()).collect();
        let gltf = json!({
            "asset": { "version": "2.0" },
            "extensionsUsed": [EXTENSION, "KHR_other"],
            "extensionsRequired": [EXTENSION],
            "nodes": [
                { "name": "Ground", "mesh": 0, "children": [1] },
                { "name": "Grass", "mesh": 1, "children": [0], "extensions": { EXTENSION: { "attributes": { "TRANSLATION": 0, "ROTATION": 1 } } } }
            ],
            "buffers": [{ "byteLength": data.len() }],
            "bufferViews": [{ "buffer": 0, "byteLength": 24 }, { "buffer": 0, "byteOffset": 24, "byteLength": rotations.len() }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 2, "type": "VEC3" },
                { "bufferView": 1, "componentType": kind, "normalized": true, "count": 2, "type": "VEC4" }
            ]
        });
        (gltf, data)
    }

    #[test]
    fn listed_copies_get_a_node_each() {
        let (mut gltf, data) = file(5120, &[0, 127, 0, 0, 0, 0, 0, 127]);
        let before = gltf.clone();
        assert!(write_out(&mut gltf, &[data.clone()]).is_empty());
        assert_eq!(gltf["nodes"][0], before["nodes"][0], "others stay");
        assert_eq!(gltf["nodes"][1], json!({ "name": "Grass", "children": [0, 2, 3] }));
        let copy = json!({ "name": "Grass", "mesh": 1, "translation": [1.0, 2.0, 3.0], "rotation": [0.0, 1.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] });
        assert_eq!(gltf["nodes"][2], copy);
        assert_eq!(gltf["nodes"][3]["translation"], json!([4.0, 5.0, 6.0]));
        assert_eq!(gltf["extensionsUsed"], json!(["KHR_other"]));
        assert!(gltf.get("extensionsRequired").is_none());

        // In a .glb and out again.
        let glb = glb_of(before.to_string().into_bytes(), &data);
        let (text, again) = parts_of_glb(&glb).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(text).unwrap(), before);
        assert_eq!((again, glb.len() % 4), (data.as_slice(), 0));
        assert!(parts_of_glb(&glb[..30]).is_none() && parts_of_glb(b"glTF").is_none());
    }

    #[test]
    fn copies_over_one_another_are_refused() {
        for (stride, read) in [(0, false), (11, false), (12, true)] {
            let (mut gltf, data) = file(5120, &[0, 127, 0, 0, 0, 0, 0, 127]);
            gltf["bufferViews"][0]["byteStride"] = stride.into();
            if stride == 0 {
                gltf["accessors"][0]["count"] = u64::MAX.into();
            }
            let problems = write_out(&mut gltf, &[data]);
            assert_eq!((problems.is_empty(), gltf["nodes"].as_array().unwrap().len()), (read, if read { 4 } else { 2 }), "{stride}: {problems:?}");
        }
    }

    #[test]
    fn a_copy_that_is_nowhere_is_left_out_and_told() {
        let (mut gltf, mut data) = file(5120, &[0, 127, 0, 0, 0, 0, 0, 127]);
        data[4..8].copy_from_slice(&f32::NAN.to_le_bytes());
        let problems = write_out(&mut gltf, &[data]);
        assert!(problems.len() == 1 && problems[0].contains("1 of the 2 copies of \"Grass\""), "{problems:?}");
        let nodes = gltf["nodes"].as_array().unwrap();
        assert_eq!((nodes.len(), &nodes[2]["translation"]), (3, &json!([4.0, 5.0, 6.0])));
        assert!(!gltf.to_string().contains("null"));
    }

    #[test]
    fn file_names_are_read_as_written_in_addresses() {
        for (uri, name) in [("a.bin", "a.bin"), ("my%20meadow%2b.bin", "my meadow+.bin"), ("%C3%A9t%C3%A9.bin", "\u{e9}t\u{e9}.bin"), ("50%.bin%2", "50%.bin%2"), ("%+1%ff", "%+1%ff")] {
            assert_eq!(file_name(uri), name);
        }
    }

    #[test]
    fn a_list_that_cant_be_read_is_told_and_one_copy_stays() {
        for (kind, rotations) in [(5125, [0u8; 32].as_slice()), (5126, [0u8; 8].as_slice())] {
            let (mut gltf, data) = file(kind, rotations);
            let problems = write_out(&mut gltf, &[data]);
            assert!(problems.len() == 1 && problems[0].contains("Grass") && problems[0].contains("rotation"), "{problems:?}");
            assert_eq!((gltf["nodes"].as_array().unwrap().len(), &gltf["nodes"][1]["mesh"]), (2, &json!(1)));
        }
    }
}
