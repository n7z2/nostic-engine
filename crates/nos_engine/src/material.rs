//! Materials kept as files of `assets/` (`Wall.material.ron`), each shown by as many objects
//! as use it. Unreal: a Material asset, a mesh's material slots and a component's Override
//! Materials.
//!
//! - **A file** ([`MaterialAsset`]) says how a surface looks: its colour and texture, how
//!   that repeats and moves, whether it glows, is see-through or cut out, blocky or smooth
//!   up close, drawn from both sides, and what its vertex colours are. Read by the asset
//!   server, so the editor sees a change to it at once.
//! - **Slots**: each part of a model has the material Blender gave it, by that material's
//!   name; a shape has one, [`SHAPE_SLOT`]. An object's [`MaterialSlots`] says which file
//!   shows in which slot instead of its own; the others keep theirs. Its own settings
//!   (Properties > Material, [`crate::look::Look`]) are then changed on top of the file's,
//!   as they were on its own.
//! - Every object showing one file shares one material on the graphics card: changing the
//!   file changes them all.
//! - **Instances**: a file with a parent (another material file) is drawn as its parent
//!   is, with only the values it changes of those its parent names ([`MaterialAsset::
//!   parameters`]); chains are allowed, loops aren't. Unreal: a Material Instance
//!   Constant and a material's parameters.
//! - **From game code** ([`MaterialValues`]): an object's own values for a slot's
//!   parameters make that object's own copy of the material, the others untouched,
//!   until play stops. Unreal: `UMaterialInstanceDynamic`.
//! - **From blocks** ([`graph`]): a material can be built from blocks joined by lines in
//!   place of its colour, texture and glow settings, turned into its own shader. Its
//!   numbers, colours and textures marked as parameters are changed as a setting's are.
//!   Unreal: the Material Editor's graph.
//! - **Kinds** ([`MaterialKind`]): a material is for surfaces, a screen effect (its file
//!   put on a camera as a `.wgsl` effect is, [`crate::render::screen_effect`]) or a
//!   widget's picture (an Image widget showing its file). Blocks kept in a `.blocks.ron`
//!   file of their own (a block group) are used by many materials' Group blocks, put in
//!   their place as the material is read ([`MaterialAsset::resolve`]). Unreal: Material
//!   Domain, Material Functions.

pub mod graph;

pub use graph::{MaterialCost, MaterialKind, MaterialQuality};

use std::collections::BTreeMap;

use bevy::{
    asset::{io::Reader, AssetLoadFailedEvent, AssetLoader, LoadContext, LoadState},
    gltf::GltfMaterialName,
    image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    platform::collections::{HashMap, HashSet},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use crate::{
    bake::{BakeCountdown, LightBaked, StaticGeometry},
    level::{is_one, LevelObject, ObjectKind},
    look::{Look, OwnMaterial},
    physics::{object_of, parts_of},
    render::{leaves::SurfaceLeaves, NosMaterial},
};

/// The ending of a material's file: `Wall.material.ron`. Unreal: a Material asset.
pub const MATERIAL_EXTENSION: &str = "material.ron";

/// The name of a shape's one slot, and of a model's part whose material has no name.
/// Unreal: a basic shape's one material slot.
pub const SHAPE_SLOT: &str = "Material";

/// Whether `path` is a material's file, by its ending.
pub fn is_material_file(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(&format!(".{MATERIAL_EXTENSION}"))
}

/// The ending of a block group's file: `Flicker.blocks.ron`, blocks that materials' Group
/// blocks use. Unreal: a Material Function asset.
pub const BLOCK_GROUP_EXTENSION: &str = "blocks.ron";

/// Whether `path` is a block group's file, by its ending.
pub fn is_block_group_file(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(&format!(".{BLOCK_GROUP_EXTENSION}"))
}

/// A material's file: how a surface looks. Unreal: a Material asset's settings (Base Color,
/// Emissive, Blend Mode, Two Sided, a texture's Filter).
#[derive(Asset, TypePath, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialAsset {
    /// What it's for: surfaces, a screen effect or a widget (a block group's file is one
    /// too). Not written for a surface. Unreal: Material Domain.
    #[serde(skip_serializing_if = "is_surface")]
    pub kind: MaterialKind,
    /// sRGB, times its texture. The last of the four is how solid it is, where it's
    /// see-through.
    pub colour: [f32; 4],
    /// A path in `assets/`; `None` for its colour alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// How often the texture repeats, times the mesh's own coordinates.
    pub tiling: [f32; 2],
    /// The texture moves by itself, in textures per second: water, static, a conveyor.
    pub scroll: [f32; 2],
    /// Full brightness whatever the light: neon, screens. Unreal: an Unlit or Emissive
    /// material.
    pub glow: bool,
    /// Times the brightness of what glows, lit per pixel ([`NosMaterial::glow_brightness`]);
    /// not written at 1.
    #[serde(skip_serializing_if = "is_one")]
    pub glow_brightness: f32,
    /// Solid, see-through, cut out or added. Unreal: Blend Mode.
    pub blend: Blend,
    /// How its texture looks up close: as the texture's import settings say, or blocky or
    /// smooth for this material alone.
    pub filter: MaterialFilter,
    /// The backs of its faces are drawn too. Unreal: Two Sided.
    pub both_sides: bool,
    /// What a mesh's vertex colours are to it: the light baked into them (the PS2 way, and
    /// what baking writes), or colours it's tinted with.
    pub vertex_colours: VertexColours,
    /// Lit per pixel: 0 a mirror's sharp highlights, 1 none. Unreal: Roughness.
    pub roughness: f32,
    /// Lit per pixel: how much like metal it is, 0 to 1. Unreal: Metallic.
    pub metallic: f32,
    /// The settings its instances and game code may change, each under a name of its own
    /// (one name per setting). An instance has its parent's. Unreal: a material's
    /// parameters.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<MaterialSetting, String>,
    /// An instance's parent: a material file in `assets/` it's drawn as, with
    /// [`MaterialAsset::values`] changed; its other settings are then its parent's.
    /// Unreal: a Material Instance's Parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// An instance's values for its parent's parameters, by their names: only those it
    /// changes. Unreal: a Material Instance's overridden parameters.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, MaterialValue>,
    /// Built from blocks: what they make is its colour, glow and how solid it is, in place
    /// of its colour, texture, tiling, moves and glow, while nothing in them is wrong (then
    /// it's drawn from those). Its other settings (blend, up close, vertex colours, both
    /// sides, roughness, metal) stay. Unreal: a Material's graph.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<graph::MaterialGraph>,
    /// The physics material (a `.physmat.ron` of `assets/`) the parts showing it collide
    /// as: their friction, bounciness and surface type, unless their object chooses its
    /// own ([`crate::physics::material`]). An instance has its parent's, unless it has one
    /// of its own (`Some("")` its own none). Unreal: a Material's Phys Material, which a
    /// Material Instance can override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physics_material: Option<String>,
}

/// A parameter a material names, from a setting or a block, with its value now.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedParameter {
    pub name: String,
    pub value: MaterialValue,
    /// The setting it changes; none for a block's.
    pub setting: Option<MaterialSetting>,
}

/// A setting of a material that can be a parameter ([`MaterialAsset::parameters`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MaterialSetting {
    /// Its colour, with how solid it is (a colour).
    Colour,
    /// Its texture (a texture; "" for none).
    Texture,
    /// How often its texture repeats (two numbers).
    Tiling,
    /// How fast its texture moves (two numbers).
    Moves,
    /// How brightly it glows: 0 not at all, lit as anything else (a number). Unreal: an
    /// emissive strength.
    Glow,
    /// Its roughness, lit per pixel (a number).
    Roughness,
    /// How much like metal it is, lit per pixel (a number).
    Metal,
}

impl MaterialSetting {
    /// Every one, in the order the Material tab lists them.
    pub const ALL: [Self; 7] = [Self::Colour, Self::Texture, Self::Tiling, Self::Moves, Self::Glow, Self::Roughness, Self::Metal];

    /// Its name in the editor, and a parameter's name at first.
    pub fn label(self) -> &'static str {
        match self {
            Self::Colour => "Colour",
            Self::Texture => "Texture",
            Self::Tiling => "Tiling",
            Self::Moves => "Moves",
            Self::Glow => "Glow",
            Self::Roughness => "Roughness",
            Self::Metal => "Metal",
        }
    }
}

/// A parameter's value. Unreal: a scalar, vector or texture parameter's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MaterialValue {
    /// Glow, Roughness, Metal.
    Number(f32),
    /// Colour: sRGB and how solid it is.
    Colour([f32; 4]),
    /// Tiling, Moves.
    Pair([f32; 2]),
    /// Texture: a path in `assets/`, "" for none.
    Texture(String),
}

/// A material file asked for by its path, as [`MaterialAsset::resolve`] finds its parents.
pub enum Found {
    Read(MaterialAsset),
    /// Still being read: the instance waits.
    Reading,
    /// Not there, not a material's file, or it can't be read.
    Missing,
}

/// What's wrong with a material's parents. Check Level says it.
#[derive(Clone, Debug, PartialEq)]
pub enum ParentTrouble {
    /// This parent isn't there or can't be read.
    Missing(String),
    /// Its parents come round again: the files in that order, the first last again.
    Loop(Vec<String>),
}

/// An instance as it's drawn ([`MaterialAsset::resolve`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// Its parents' settings with its values over them, and the parameters they name.
    pub material: MaterialAsset,
    /// Its parents' paths, nearest first.
    pub parents: Vec<String>,
    /// A parent missing or a loop: it's then drawn as a new material is, with no
    /// parameters (Unreal: the default material).
    pub trouble: Option<ParentTrouble>,
}

/// How a material is laid over what's behind it. Unreal: Blend Mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Blend {
    /// Unreal: Opaque.
    #[default]
    Solid,
    /// As solid as its colour's alpha times its texture's: glass, smoke. Needs no baked
    /// light. Unreal: Translucent.
    SeeThrough,
    /// Where its texture's alpha is under a half there's nothing: leaves, a fence. Unreal:
    /// Masked.
    CutOut,
    /// Its colour added to what's behind: light, sparks. Unreal: Additive.
    Added,
}

/// How a material's texture looks up close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialFilter {
    /// As its texture's import settings say.
    #[default]
    Texture,
    /// Its pixels are seen, as the PS2's.
    Blocky,
    /// Blurred between its pixels. A copy of the texture is kept for it.
    Smooth,
}

/// What a mesh's vertex colours are to a material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VertexColours {
    /// The light baked into them, in place of the level's: the PS2 way, what baking writes.
    #[default]
    Light,
    /// Colours it's tinted with, lit by the level's light.
    Tint,
}

fn is_surface(kind: &MaterialKind) -> bool {
    *kind == MaterialKind::Surface
}

impl Default for MaterialAsset {
    fn default() -> Self {
        Self {
            kind: MaterialKind::Surface,
            colour: [1.0; 4],
            texture: None,
            tiling: [1.0; 2],
            scroll: [0.0; 2],
            glow: false,
            glow_brightness: 1.0,
            blend: Blend::Solid,
            filter: MaterialFilter::Texture,
            both_sides: false,
            vertex_colours: VertexColours::Light,
            // Matte, as a shape's (`NosMaterial`'s default).
            roughness: 1.0,
            metallic: 0.0,
            parameters: BTreeMap::new(),
            parent: None,
            values: BTreeMap::new(),
            graph: None,
            physics_material: None,
        }
    }
}

impl MaterialAsset {
    /// Reads a material's file's text. An instance's settings other than its parent, values
    /// and physics material are its parent's: any written in it are left out.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let read: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        Ok(match read.parent {
            Some(_) => Self { physics_material: read.physics_material, ..Self::instance_of_with(read.parent, read.values) },
            None => read,
        })
    }

    /// As its file has it: an instance only its parent, the values it changes and a
    /// physics material of its own.
    pub fn to_text(&self) -> String {
        /// What an instance's file has.
        #[derive(Serialize)]
        struct Instance<'a> {
            parent: Option<&'a str>,
            #[serde(skip_serializing_if = "BTreeMap::is_empty")]
            values: &'a BTreeMap<String, MaterialValue>,
            #[serde(skip_serializing_if = "Option::is_none")]
            physics_material: &'a Option<String>,
        }
        let pretty = ron::ser::PrettyConfig::new().struct_names(false).indentor("    ".to_owned()).new_line("\n".to_owned());
        /// What a block group's, a screen effect's or a widget's file has: its blocks make
        /// all of it.
        #[derive(Serialize)]
        struct Group<'a> {
            kind: MaterialKind,
            graph: &'a Option<graph::MaterialGraph>,
        }
        let text = match &self.parent {
            Some(parent) => ron::ser::to_string_pretty(&Instance { parent: Some(parent), values: &self.values, physics_material: &self.physics_material }, pretty),
            None if self.kind != MaterialKind::Surface => ron::ser::to_string_pretty(&Group { kind: self.kind, graph: &self.graph }, pretty),
            None => ron::ser::to_string_pretty(self, pretty),
        };
        text.unwrap_or_default() + "\n"
    }

    /// A new instance of the material file `parent`, changing nothing of it yet. Unreal:
    /// Create Material Instance.
    pub fn instance_of(parent: &str) -> Self {
        Self::instance_of_with(Some(parent.to_owned()), BTreeMap::new())
    }

    fn instance_of_with(parent: Option<String>, values: BTreeMap<String, MaterialValue>) -> Self {
        Self { parent, values, ..default() }
    }

    /// Whether it's an instance of another material file.
    pub fn is_instance(&self) -> bool {
        self.parent.is_some()
    }

    /// It as it's drawn: with no parent, itself; an instance, its parent as that's drawn
    /// (and so on up), with its values for the parameters there and the physics material of
    /// the nearest that has one of its own; its blocks with each
    /// Group block's group put in its place ([`graph::MaterialGraph::expanded`]). `own` is
    /// its own path ("" if it has none), `find` gives each parent's and group's file by its
    /// path. None while a parent or group is still being read. A parent that's missing, or
    /// one that comes round again, is said in [`Resolved::trouble`], and what's above it
    /// left out; a group that's missing, on its Group block when compiled.
    pub fn resolve(&self, own: &str, mut find: impl FnMut(&str) -> Found) -> Option<Resolved> {
        let mut chain: Vec<Self> = vec![self.clone()];
        let mut paths: Vec<String> = vec![own.to_owned()];
        let mut trouble = None;
        while let Some(parent) = chain.last().and_then(|last| last.parent.clone()) {
            if paths.iter().any(|path| *path == parent) {
                let mut round: Vec<String> = paths.iter().filter(|path| !path.is_empty()).cloned().collect();
                round.push(parent);
                trouble = Some(ParentTrouble::Loop(round));
                break;
            }
            match is_material_file(&parent).then(|| find(&parent)).unwrap_or(Found::Missing) {
                Found::Read(file) => {
                    chain.push(file);
                    paths.push(parent);
                }
                Found::Reading => return None,
                Found::Missing => {
                    trouble = Some(ParentTrouble::Missing(parent));
                    break;
                }
            }
        }
        // The top of the chain, or a new material where it's broken off.
        let mut material = match chain.last().is_some_and(|top| top.parent.is_none()) {
            true => chain.pop().unwrap_or_default(),
            false => Self::default(),
        };
        for instance in chain.iter().rev() {
            for (name, value) in &instance.values {
                material.set_value(name, value);
            }
        }
        // The nearest instance's own physics material counts over its parents'.
        if let Some(own) = chain.iter().find_map(|instance| instance.physics_material.clone()) {
            material.physics_material = Some(own);
        }
        (material.parent, material.values) = (None, BTreeMap::new());
        if let Some(blocks) = material.graph.as_ref().filter(|blocks| blocks.groups().next().is_some()) {
            let mut group = |path: &str| -> Option<graph::GroupFile> {
                if !is_block_group_file(path) {
                    return Some(Err(format!("{path} isn't a block group's file (.{BLOCK_GROUP_EXTENSION})")));
                }
                match find(path) {
                    Found::Read(Self { kind: MaterialKind::BlockGroup, graph: Some(blocks), .. }) => Some(Ok(blocks)),
                    Found::Read(_) => Some(Err(format!("{path} isn't a block group"))),
                    Found::Reading => None,
                    Found::Missing => Some(Err(format!("{path} isn't in the game's assets or can't be read"))),
                }
            };
            material.graph = Some(blocks.expanded(&mut group)?);
        }
        Some(Resolved { material, parents: paths.into_iter().skip(1).collect(), trouble })
    }

    /// The setting its parameter `name` changes, if it has one of that name.
    pub fn setting_named(&self, name: &str) -> Option<MaterialSetting> {
        self.parameters.iter().find(|(_, named)| *named == name).map(|(setting, _)| *setting)
    }

    /// What a setting is now, as a parameter's value.
    pub fn value_of_setting(&self, setting: MaterialSetting) -> MaterialValue {
        match setting {
            MaterialSetting::Colour => MaterialValue::Colour(self.colour),
            MaterialSetting::Texture => MaterialValue::Texture(self.texture.clone().unwrap_or_default()),
            MaterialSetting::Tiling => MaterialValue::Pair(self.tiling),
            MaterialSetting::Moves => MaterialValue::Pair(self.scroll),
            MaterialSetting::Glow => MaterialValue::Number(if self.glow { self.glow_brightness } else { 0.0 }),
            MaterialSetting::Roughness => MaterialValue::Number(self.roughness),
            MaterialSetting::Metal => MaterialValue::Number(self.metallic),
        }
    }

    /// What its parameter `name` is now (a setting's, else a block's); none if it has no
    /// parameter of that name.
    pub fn value_of(&self, name: &str) -> Option<MaterialValue> {
        match self.setting_named(name) {
            Some(setting) => Some(self.value_of_setting(setting)),
            None => self.graph.as_ref()?.value_of(name),
        }
    }

    /// Sets its parameter `name` to `value`: false if it has none of that name, or the
    /// value isn't of the kind its setting takes. A colour's first two numbers stand
    /// for a pair (as Unreal's vector parameters do); a Glow of 0 or less is no glow.
    /// Blocks that are parameters of that name are set too (no setting has it).
    pub fn set_value(&mut self, name: &str, value: &MaterialValue) -> bool {
        match self.setting_named(name) {
            Some(setting) => self.set_setting(setting, value),
            None => self.graph.as_mut().is_some_and(|graph| graph.set_value(name, value)),
        }
    }

    /// Every parameter it names, its settings' then its blocks' (each name once), with
    /// their values now: what its instances and game code may change.
    pub fn named_parameters(&self) -> Vec<NamedParameter> {
        let mut named: Vec<NamedParameter> =
            self.parameters.iter().map(|(setting, name)| NamedParameter { name: name.clone(), value: self.value_of_setting(*setting), setting: Some(*setting) }).collect();
        for (name, block) in self.graph.iter().flat_map(|graph| graph.parameters()) {
            if !named.iter().any(|one| one.name == name) {
                named.extend(block.kind.value().map(|value| NamedParameter { name: name.to_owned(), value, setting: None }));
            }
        }
        named
    }

    /// Built from blocks with nothing wrong in them: what they make on a mesh (a widget's
    /// as it shows on screen, glowing; a group's first output as its colour; a screen
    /// effect's nothing: it's drawn from its settings there). Unreal: a compiled material.
    pub fn drawn_graph(&self) -> Option<graph::Compiled> {
        let compiled = match self.kind {
            MaterialKind::Surface => self.compiled_graph()?,
            MaterialKind::Widget => self.graph.as_ref()?.compile_into(MaterialKind::Widget, "NosVertexOutput"),
            MaterialKind::BlockGroup => self.graph.as_ref()?.compile_as(MaterialKind::BlockGroup),
            MaterialKind::ScreenEffect => return None,
        };
        Some(compiled).filter(graph::Compiled::is_usable)
    }

    /// Built from blocks: what they make as its kind and what's wrong, with a block's
    /// parameter named as one of its settings' (which would never be reached: the
    /// setting's is). Its groups must have been put in ([`Self::resolve`]). Unreal:
    /// compiling a material.
    pub fn compiled_graph(&self) -> Option<graph::Compiled> {
        let mut compiled = self.graph.as_ref()?.compile_as(self.kind);
        for (name, block) in self.graph.iter().flat_map(graph::MaterialGraph::parameters) {
            if self.setting_named(name).is_some() {
                compiled.mistakes.entry(block.id).or_default().push(format!("Its setting's parameter is named \"{name}\" too: give this one another name"));
            }
        }
        Some(compiled)
    }

    /// What it costs to draw at each pixel (Unreal: the Material Editor's Stats): its blocks';
    /// a plain material's, its one texture or none. Its groups must have been put in
    /// ([`Self::resolve`]).
    pub fn cost(&self) -> MaterialCost {
        match self.compiled_graph() {
            Some(compiled) => compiled.cost,
            None => MaterialCost { texture_reads: usize::from(self.texture.is_some()), ..default() },
        }
    }

    /// It built from blocks that draw it as it is now: its texture times its colour into
    /// their Output (into its Glow too, times its brightness, if it glows or has a Glow
    /// parameter), repeating and moving as it does, its alpha where it's see-through or
    /// cut out. Its parameters go with it: Colour, Texture, Tiling and Moves on their blocks,
    /// Glow on the number its glow is multiplied by; Roughness and Metal stay settings.
    /// Unreal: a new material's graph.
    pub fn with_blocks(&self) -> Self {
        use graph::BlockKind;
        // Another kind has no settings blocks stand for: what a new one of it starts with.
        if self.kind != MaterialKind::Surface {
            return Self { graph: Some(graph::MaterialGraph::new_of(self.kind)), ..self.clone() };
        }
        let named = |setting| self.parameters.get(&setting).cloned();
        // A Texture parameter with no texture: its block all the same, reading white.
        let file = self.texture.clone().or_else(|| named(MaterialSetting::Texture).map(|_| String::new()));
        let mut graph = graph::MaterialGraph::from_settings(self.colour, file, self.tiling, self.scroll, false);
        for block in &mut graph.blocks {
            if let BlockKind::Texture { file } = &mut block.kind {
                file.take_if(|file| file.is_empty());
            }
        }
        let find = |graph: &graph::MaterialGraph, wanted: fn(&BlockKind) -> bool| graph.blocks.iter().find(|block| wanted(&block.kind)).map(|block| block.id);
        let colour = find(&graph, |kind| matches!(kind, BlockKind::Colour { .. }));
        let texture = find(&graph, |kind| matches!(kind, BlockKind::Texture { .. }));
        let mut uv = find(&graph, |kind| matches!(kind, BlockKind::Uv { .. }));
        let mut moving = find(&graph, |kind| matches!(kind, BlockKind::MovingUv { .. }));
        // Tiling and Moves named, but as they are left out: their blocks all the same (to
        // the texture's UV if it has one), so instances and game code still reach them.
        if named(MaterialSetting::Moves).is_some() && moving.is_none() {
            let block = graph.add(BlockKind::MovingUv { speed: self.scroll }, [20.0, 40.0]);
            if let Some(uv) = uv {
                graph.join(uv, 0, block, 0);
            }
            if let Some(texture) = texture {
                graph.join(block, 0, texture, 0);
            }
            moving = Some(block);
        }
        if named(MaterialSetting::Tiling).is_some() && uv.is_none() {
            let block = graph.add(BlockKind::Uv { tiling: self.tiling }, [-160.0, 40.0]);
            match (moving, texture) {
                (Some(moving), _) => graph.join(block, 0, moving, 0),
                (None, Some(texture)) => graph.join(block, 0, texture, 0),
                (None, None) => {}
            }
            uv = Some(block);
        }
        // What its surface is: the texture times the colour (their Multiply), or the colour.
        let surface = graph.lines.iter().find(|line| line.to == 0 && line.input == 0).map(|line| line.from).unwrap_or_default();
        let glow_named = named(MaterialSetting::Glow);
        let mut brightness = None;
        if self.glow || glow_named.is_some() {
            let glow = if self.glow { self.glow_brightness } else { 0.0 };
            // Glowing: its glow alone (lit, a glowing one is as its colour at most).
            if self.glow {
                graph.lines.retain(|line| !(line.to == 0 && line.input == 0));
            }
            match glow == 1.0 && glow_named.is_none() {
                true => graph.join(surface, 0, 0, 1),
                false => {
                    let number = graph.add(BlockKind::Number { value: glow }, [200.0, 300.0]);
                    let times = graph.add(BlockKind::Multiply, [360.0, 260.0]);
                    (graph.join(surface, 0, times, 0), graph.join(number, 0, times, 1), graph.join(times, 0, 0, 1));
                    brightness = Some(number);
                }
            }
            // Its Glow a parameter: lit as its colour while that's 0 or less (no glow), as a
            // plain one is, and only glowing once it's more.
            if let Some(number) = brightness.filter(|_| glow_named.is_some()) {
                graph.lines.retain(|line| !(line.to == 0 && line.input == 0));
                let code = "return select(colour, vec3<f32>(0.0), glow > 0.0);".to_owned();
                let lit = graph.add(BlockKind::Code { code, inputs: vec!["colour".into(), "glow".into()], gives: graph::Width::Colour }, [360.0, -60.0]);
                (graph.join(surface, 0, lit, 0), graph.join(number, 0, lit, 1), graph.join(lit, 0, 0, 0));
            }
        }
        match (self.blend, texture, colour) {
            (Blend::SeeThrough | Blend::Added, Some(texture), Some(colour)) => {
                let times = graph.add(BlockKind::Multiply, [360.0, 380.0]);
                graph.join(texture, 1, times, 0);
                graph.join(colour, 1, times, 1);
                graph.join(times, 0, 0, 2);
            }
            (Blend::SeeThrough | Blend::Added, None, Some(colour)) => graph.join(colour, 1, 0, 2),
            (Blend::CutOut, Some(texture), _) => graph.join(texture, 1, 0, 3),
            // (Its colour's alpha cuts it, as a plain one's.)
            (Blend::CutOut, None, Some(colour)) => graph.join(colour, 1, 0, 3),
            _ => {}
        }
        let mut made = Self { graph: Some(graph), texture: None, tiling: [1.0; 2], scroll: [0.0; 2], glow: false, glow_brightness: 1.0, ..self.clone() };
        made.colour = [1.0; 4];
        // Its parameters of settings the blocks now have are theirs.
        for (setting, name) in std::mem::take(&mut made.parameters) {
            let block = match setting {
                MaterialSetting::Colour => colour,
                MaterialSetting::Texture => texture,
                MaterialSetting::Tiling => uv,
                MaterialSetting::Moves => moving,
                MaterialSetting::Glow => brightness,
                MaterialSetting::Roughness | MaterialSetting::Metal => {
                    made.parameters.insert(setting, name);
                    continue;
                }
            };
            match block.and_then(|id| made.graph.as_mut()?.block_mut(id)) {
                Some(block) => block.parameter = Some(name),
                // (Never: each has its block above.)
                None => {
                    made.parameters.insert(setting, name);
                }
            }
        }
        made
    }

    /// Sets a setting to a parameter's value: false if it isn't of the kind it takes.
    pub fn set_setting(&mut self, setting: MaterialSetting, value: &MaterialValue) -> bool {
        use MaterialValue as V;
        let pair = match value {
            V::Pair(pair) => Some(*pair),
            V::Colour([x, y, ..]) => Some([*x, *y]),
            _ => None,
        };
        match (setting, value) {
            (MaterialSetting::Colour, V::Colour(colour)) => self.colour = *colour,
            (MaterialSetting::Texture, V::Texture(texture)) => self.texture = Some(texture.trim().replace('\\', "/")).filter(|t| !t.is_empty()),
            (MaterialSetting::Tiling, _) if pair.is_some() => self.tiling = pair.unwrap_or_default(),
            (MaterialSetting::Moves, _) if pair.is_some() => self.scroll = pair.unwrap_or_default(),
            (MaterialSetting::Glow, V::Number(glow)) => {
                self.glow = *glow > 0.0;
                if self.glow {
                    self.glow_brightness = *glow;
                }
            }
            (MaterialSetting::Roughness, V::Number(number)) => self.roughness = *number,
            (MaterialSetting::Metal, V::Number(number)) => self.metallic = *number,
            _ => return false,
        }
        true
    }

    /// Reads a material's file.
    pub fn load(path: &std::path::Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it to a material's file.
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        std::fs::write(path, self.to_text()).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The files it uses: its texture, its parent, the textures of its values and blocks,
    /// its physics material.
    pub fn files_mut(&mut self) -> impl Iterator<Item = &mut String> {
        let textures = self.values.values_mut().filter_map(|value| match value {
            MaterialValue::Texture(texture) if !texture.is_empty() => Some(texture),
            _ => None,
        });
        let blocks = self.graph.iter_mut().flat_map(graph::MaterialGraph::files_mut);
        self.texture.as_mut().into_iter().chain(self.parent.as_mut()).chain(textures).chain(blocks).chain(self.physics_material.as_mut())
    }

    /// The textures it's drawn with: its blocks', or its own (none: its colour alone).
    pub fn textures(&self) -> Vec<Option<String>> {
        match self.drawn_graph() {
            Some(compiled) => compiled.textures,
            None => vec![self.texture.clone()],
        }
    }

    /// The material the engine draws it with, showing `texture`.
    pub fn surface(&self, texture: Option<Handle<Image>>) -> NosMaterial {
        self.surface_with(&[texture])
    }

    /// The material the engine draws it with, showing `textures` (those of
    /// [`MaterialAsset::textures`], in that order; the first is its own).
    pub fn surface_with(&self, textures: &[Option<Handle<Image>>]) -> NosMaterial {
        let texture = textures.first().cloned().flatten();
        let mut surface = self.plain_surface(texture);
        let Some(compiled) = self.drawn_graph() else { return surface };
        if self.kind == MaterialKind::Widget {
            // As on screen: how solid it is, whatever its blend.
            surface.alpha_mode = AlphaMode::Blend;
        }
        let more = |nth: usize| textures.get(nth).cloned().flatten();
        // Its other textures where a model's maps go (a material file has none).
        (surface.normal_map, surface.metallic_roughness_map) = (more(1), more(2));
        surface.graph_values.values = compiled.values.map(Vec4::from_array);
        surface.graph = Some(crate::render::GraphShader { key: compiled.key, code: compiled.code.into(), by_quality: compiled.cost.by_quality > 0 });
        // What the blocks make is its colour, glow and alpha.
        (surface.base_color, surface.unlit, surface.tiling, surface.scroll) = (Color::WHITE, false, Vec2::ONE, Vec2::ZERO);
        surface
    }

    fn plain_surface(&self, texture: Option<Handle<Image>>) -> NosMaterial {
        let [r, g, b, a] = self.colour;
        let (alpha, alpha_mode) = match self.blend {
            Blend::Solid => (1.0, AlphaMode::Opaque),
            Blend::SeeThrough => (a.clamp(0.0, 1.0), AlphaMode::Blend),
            Blend::CutOut => (1.0, AlphaMode::Mask(0.5)),
            Blend::Added => (1.0, AlphaMode::Add),
        };
        NosMaterial {
            texture,
            base_color: Color::srgba(r, g, b, alpha),
            unlit: self.glow,
            glow_brightness: self.glow_brightness,
            vertex_color_is_lighting: self.vertex_colours == VertexColours::Light,
            alpha_mode,
            tiling: self.tiling.into(),
            scroll: self.scroll.into(),
            roughness: self.roughness.clamp(0.0, 1.0),
            metallic: self.metallic.clamp(0.0, 1.0),
            leaves: SurfaceLeaves { both_sides: self.both_sides, ..default() },
            ..default()
        }
    }

    /// The material a shape (`kind`, a [`ObjectKind::Primitive`]) shows with its own
    /// settings and those of `look` that a material has; `None` for another kind. What
    /// "Make a material from this" writes: shown in its slot, with `look` left with only
    /// what a material doesn't have ([`MaterialAsset::left_of`]), it looks as it did.
    pub fn of_shape(kind: &ObjectKind, look: &Look) -> Option<Self> {
        let ObjectKind::Primitive { color, texture, vertex_color_is_lighting, glow, glow_brightness, .. } = kind else { return None };
        let colour: [f32; 4] = std::array::from_fn(|nth| color[nth] * look.tint[nth]);
        Some(Self {
            colour,
            texture: look.texture.clone().or_else(|| texture.clone()),
            tiling: look.tiling,
            scroll: look.scroll,
            glow: *glow || look.glow,
            glow_brightness: glow_brightness * look.glow_brightness,
            blend: if colour[3] < 1.0 { Blend::SeeThrough } else { Blend::Solid },
            vertex_colours: if *vertex_color_is_lighting { VertexColours::Light } else { VertexColours::Tint },
            ..default()
        })
    }

    /// A part's own material (Blender's, as the engine draws it) as a file has it, its
    /// texture at `texture` (its path in `assets/`): what "Make a material from this" writes
    /// for a slot of a model, shown there with the object's look on top as before. A file
    /// has no normal or roughness map: those are left out.
    pub fn of_surface(surface: &NosMaterial, texture: Option<String>) -> Self {
        let blend = match surface.alpha_mode {
            AlphaMode::Opaque => Blend::Solid,
            AlphaMode::Mask(_) => Blend::CutOut,
            AlphaMode::Add | AlphaMode::Multiply => Blend::Added,
            _ => Blend::SeeThrough,
        };
        Self {
            // (As a person would write it: what the engine works out of Blender's isn't.)
            colour: surface.base_color.to_srgba().to_f32_array().map(|v| (v * 10_000.0).round() / 10_000.0),
            texture,
            tiling: surface.tiling.into(),
            scroll: surface.scroll.into(),
            glow: surface.unlit,
            glow_brightness: surface.glow_brightness,
            blend,
            filter: MaterialFilter::Texture,
            both_sides: surface.leaves.both_sides,
            vertex_colours: if surface.vertex_color_is_lighting { VertexColours::Light } else { VertexColours::Tint },
            roughness: surface.roughness,
            metallic: surface.metallic,
            ..default()
        }
    }

    /// `look` without what [`MaterialAsset::of_shape`] took into a material: its
    /// texture layers, wind and leaves.
    pub fn left_of(look: &Look) -> Look {
        Look { layers: look.layers.clone(), sway: look.sway, leaves: look.leaves, ..default() }
    }
}

/// Reads `.material.ron` files, and block groups' `.blocks.ron`.
#[derive(Default)]
struct MaterialLoader;

impl AssetLoader for MaterialLoader {
    type Asset = MaterialAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(&self, reader: &mut dyn Reader, _: &(), _: &mut LoadContext<'_>) -> Result<MaterialAsset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        MaterialAsset::from_text(&String::from_utf8_lossy(&bytes)).map_err(std::io::Error::other)
    }

    fn extensions(&self) -> &[&str] {
        &[MATERIAL_EXTENSION, BLOCK_GROUP_EXTENSION]
    }
}

/// On an object: the material files its slots show in place of their own, by slot (the
/// name of a part's material from Blender, or [`SHAPE_SLOT`]). Unreal: a mesh component's
/// Override Materials.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct MaterialSlots(pub BTreeMap<String, String>);

/// On an object: a material file asked for in every slot before its model was there
/// ([`crate::actor::RenderingGroup::set_material`] with no slot), put in each as it comes.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct EverySlot(pub(crate) String);

/// On a part showing a material file: the material it has of its own, and the one it shows.
#[derive(Component, Clone, Debug)]
pub(crate) struct SlotFilled {
    own: Handle<NosMaterial>,
    shown: Handle<NosMaterial>,
}

/// The material files objects use, each read once and drawn with one material.
#[derive(Resource, Default)]
pub struct MaterialFiles {
    /// By the path they were asked for by: those objects show and their parents.
    held: HashMap<String, Handle<MaterialAsset>>,
    /// What each is drawn with once read (an instance once its parents are).
    made: HashMap<AssetId<MaterialAsset>, Made>,
    /// Copies of textures filtered otherwise than their own ([`MaterialFilter`]).
    filtered: HashMap<(AssetId<Image>, MaterialFilter), Handle<Image>>,
    /// How often every object with slots was looked through (tests: not each frame).
    #[cfg(test)]
    scans: usize,
}

/// What a material file is drawn with.
struct Made {
    material: Handle<NosMaterial>,
    /// The textures it's made again as one is read, fails or changes ([`textures_of`]).
    follows: Vec<Handle<Image>>,
    /// Its parents' files: it's made again as one changes.
    parents: Vec<AssetId<MaterialAsset>>,
}

impl MaterialFiles {
    /// Whether a material file asked for is still being read: baking waits for it.
    pub fn is_loading(&self, server: &AssetServer) -> bool {
        self.held.values().any(|file| matches!(server.get_load_state(file), Some(LoadState::Loading)))
    }

    /// Whether the material file at `path` has been read with the parents and block groups
    /// it needs, or can't be (missing, broken): what shows it is drawn as it will be and
    /// its values can be read. It and they are asked for if they weren't, whether or not
    /// anything shows it yet. A level's play waits for it (`level::opening`).
    pub fn is_read(&mut self, path: &str, files_read: &Assets<MaterialAsset>, server: &AssetServer) -> bool {
        let handle = self.handle(path, server);
        match files_read.get(&handle) {
            Some(file) => {
                let file = file.clone();
                self.resolve(&file, path, files_read, server).is_some()
            }
            None => matches!(server.get_load_state(&handle), Some(LoadState::Failed(_))),
        }
    }

    fn handle(&mut self, path: &str, server: &AssetServer) -> Handle<MaterialAsset> {
        self.held.entry(path.to_owned()).or_insert_with(|| server.load(path.to_owned())).clone()
    }

    /// `file` (at `path`, "" if none) as it's drawn ([`MaterialAsset::resolve`]), its
    /// parents read as they're asked for, with their files; none while one is read.
    pub fn resolve(&mut self, file: &MaterialAsset, path: &str, files_read: &Assets<MaterialAsset>, server: &AssetServer) -> Option<(Resolved, Vec<AssetId<MaterialAsset>>)> {
        let mut ids = Vec::new();
        let resolved = file.resolve(path, |parent| {
            let handle = self.handle(parent, server);
            ids.push(handle.id());
            match files_read.get(&handle) {
                Some(read) => Found::Read(read.clone()),
                None if matches!(server.get_load_state(&handle), Some(LoadState::Failed(_))) => Found::Missing,
                None => Found::Reading,
            }
        })?;
        Some((resolved, ids))
    }

    /// The material file at `path` as it's drawn now, if it and its parents have been
    /// read; nothing is asked for.
    pub fn resolved_now(&self, path: &str, files_read: &Assets<MaterialAsset>) -> Option<MaterialAsset> {
        let file = files_read.get(self.held.get(path)?)?;
        let resolved = file.resolve(path, |parent| match self.held.get(parent).and_then(|held| files_read.get(held)) {
            Some(read) => Found::Read(read.clone()),
            None => Found::Reading,
        })?;
        Some(resolved.material)
    }

    /// The material file at `path` as it's drawn, once it and its parents have been read
    /// or can't be (`None` for one that can't); `Err` while one is still being read or
    /// the file hasn't been asked for yet. Nothing is asked for ([`Self::resolved_asking`]
    /// asks).
    pub(crate) fn resolved_or_reading(&self, path: &str, files_read: &Assets<MaterialAsset>, server: &AssetServer) -> Result<Option<MaterialAsset>, ()> {
        let failed = |held: &Handle<MaterialAsset>| matches!(server.get_load_state(held), Some(LoadState::Failed(_)));
        let held = self.held.get(path).ok_or(())?;
        let Some(file) = files_read.get(held) else {
            return if failed(held) { Ok(None) } else { Err(()) };
        };
        let resolved = file.resolve(path, |parent| match self.held.get(parent) {
            Some(held) => match files_read.get(held) {
                Some(read) => Found::Read(read.clone()),
                None if failed(held) => Found::Missing,
                None => Found::Reading,
            },
            None => Found::Reading,
        });
        resolved.map(|resolved| Some(resolved.material)).ok_or(())
    }

    /// As [`Self::resolved_or_reading`], asking for the file and its parents' as it goes:
    /// for what needs a file no part is drawn with yet (physics, for a model whose parts
    /// aren't drawn with ours yet, or never with `convert_gltf_materials` off).
    pub(crate) fn resolved_asking(&mut self, path: &str, files_read: &Assets<MaterialAsset>, server: &AssetServer) -> Result<Option<MaterialAsset>, ()> {
        let mut at = self.handle(path, server);
        // Up its parents, each asked for once the one before is read (a loop ends as the
        // walk finds one held before).
        let mut seen = vec![path.to_owned()];
        while let Some(parent) = files_read.get(&at).and_then(|file| file.parent.clone()) {
            if seen.contains(&parent) {
                break;
            }
            at = self.handle(&parent, server);
            seen.push(parent);
        }
        self.resolved_or_reading(path, files_read, server)
    }

    /// The material a tool draws `file` with apart from the level's (a preview): an
    /// instance as its parents and values make it, its texture filtered as it says once
    /// the texture is there, its colour alone while the texture can't be read. With the
    /// textures to make it again as one is read, fails or changes (kept, so a texture is
    /// read again when its file comes), and its parents' files, to make it again as one
    /// changes. None while a parent is being read.
    pub fn surface_of(&mut self, file: &MaterialAsset, path: &str, files_read: &Assets<MaterialAsset>, server: &AssetServer, images: &mut Assets<Image>) -> Option<(NosMaterial, Vec<Handle<Image>>, Vec<AssetId<MaterialAsset>>)> {
        let (resolved, parents) = self.resolve(file, path, files_read, server)?;
        let (textures, follows) = textures_of(&resolved.material, server, images, &mut self.filtered);
        Some((resolved.material.surface_with(&textures), follows, parents))
    }

    /// The material `file` is drawn with, once it's read.
    fn made(&self, file: AssetId<MaterialAsset>) -> Option<&Handle<NosMaterial>> {
        self.made.get(&file).map(|made| &made.material)
    }

    /// The path a file held was asked for by.
    fn path_of(&self, file: AssetId<MaterialAsset>) -> &str {
        self.held.iter().find(|(_, held)| held.id() == file).map_or("", |(path, _)| path.as_str())
    }
}

#[cfg(test)]
impl MaterialFiles {
    /// A file as if read from `path`, for a test with no files.
    pub(crate) fn insert_read(world: &mut World, path: &str, material: MaterialAsset) {
        if !world.contains_resource::<Assets<MaterialAsset>>() {
            world.insert_resource(Assets::<MaterialAsset>::default());
        }
        let handle = world.resource_mut::<Assets<MaterialAsset>>().add(material);
        world.get_resource_or_init::<MaterialFiles>().held.insert(path.to_owned(), handle);
    }
}

/// On an object, while playing: its own values for the parameters of the materials its
/// slots show, by slot, then by parameter, set by game code
/// ([`crate::actor::RenderingGroup::set_material_number`]). Each slot with some shows its
/// own copy of its material, the other objects showing the file untouched. Gone at Stop.
/// Unreal: a `UMaterialInstanceDynamic` made for a component's slot.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct MaterialValues(pub BTreeMap<String, BTreeMap<String, MaterialValue>>);

/// On an object with [`MaterialValues`]: its own copy of each slot's material, the
/// textures it's made again as one changes, and the file it's a copy of.
#[derive(Component, Default)]
pub(crate) struct ValueCopies(BTreeMap<String, ValueCopy>);

/// One slot's own copy ([`ValueCopies`]): the material, the textures it follows, and the
/// path of the file it was made from.
type ValueCopy = (Handle<NosMaterial>, Vec<Handle<Image>>, String);

/// A material's textures as they're to be shown ([`MaterialAsset::textures`], each as
/// [`texture_of`]; the first filtered as it says), with those it's to be made again as one
/// is read, fails or changes.
fn textures_of(material: &MaterialAsset, server: &AssetServer, images: &mut Assets<Image>, filtered: &mut HashMap<(AssetId<Image>, MaterialFilter), Handle<Image>>) -> (Vec<Option<Handle<Image>>>, Vec<Handle<Image>>) {
    let (mut shown, mut follows) = (Vec::new(), Vec::new());
    for (nth, path) in material.textures().iter().enumerate() {
        let filter = if nth == 0 { material.filter } else { MaterialFilter::Texture };
        let (texture, follow) = texture_of(path.as_deref(), filter, server, images, filtered);
        shown.push(texture);
        follows.extend(follow);
    }
    (shown, follows)
}

/// A material's texture as it's to be shown: itself, or a copy filtered as it says once the
/// texture is there (itself meanwhile); none while it can't be read (not in `assets/`, or
/// broken), so the material shows its colour alone rather than nothing. With the texture
/// the material is to be made again as that's read, fails or changes: one still being read
/// or that can't be, and the one a filtered copy is of.
fn texture_of(path: Option<&str>, filter: MaterialFilter, server: &AssetServer, images: &mut Assets<Image>, filtered: &mut HashMap<(AssetId<Image>, MaterialFilter), Handle<Image>>) -> (Option<Handle<Image>>, Option<Handle<Image>>) {
    let Some(path) = path else { return (None, None) };
    // The one held, if any: asked for again, one that failed is read again (and fails
    // again) each time. It's read again when its file comes.
    let texture: Handle<Image> = server.get_handle(path).unwrap_or_else(|| server.load(path.to_owned()));
    // (The level's checks say which.)
    if !images.contains(&texture) && matches!(server.get_load_state(&texture), Some(LoadState::Failed(_))) {
        return (None, Some(texture));
    }
    if filter == MaterialFilter::Texture {
        let follows = (!images.contains(&texture)).then(|| texture.clone());
        return (Some(texture), follows);
    }
    if let Some(copy) = filtered.get(&(texture.id(), filter)) {
        return (Some(copy.clone()), Some(texture));
    }
    match images.get(&texture).filter(|image| !crate::render::mipmap::is_waiting(texture.id(), image, server)) {
        Some(image) => {
            let copy = images.add(filtered_copy(image, filter));
            filtered.insert((texture.id(), filter), copy.clone());
            (Some(copy), Some(texture))
        }
        None => (Some(texture.clone()), Some(texture)),
    }
}

/// Whether `material` shows the texture `follows`, which can't be read: it's to be made
/// again with its colour alone (the asset server says a failure only to those that ask).
pub(crate) fn shows_unreadable(material: Option<&NosMaterial>, follows: &Handle<Image>, images: &Assets<Image>, server: &AssetServer) -> bool {
    let shown = |material: &NosMaterial| [&material.texture, &material.normal_map, &material.metallic_roughness_map].into_iter().flatten().any(|texture| texture.id() == follows.id());
    material.is_some_and(shown)
        && !images.contains(follows)
        && matches!(server.get_load_state(follows), Some(LoadState::Failed(_)))
}

/// The images read, changed or failed since it last looked: those materials follow.
pub(crate) fn images_changed(events: &mut EventReader<AssetEvent<Image>>, failures: &mut EventReader<AssetLoadFailedEvent<Image>>) -> HashSet<AssetId<Image>> {
    let mut changed: HashSet<AssetId<Image>> = events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => Some(*id),
            _ => None,
        })
        .collect();
    changed.extend(failures.read().map(|failure| failure.id));
    changed
}

/// `image` blocky or smooth up close; far away as it was.
fn filtered_copy(image: &Image, filter: MaterialFilter) -> Image {
    let mut copy = image.clone();
    let mut sampler = match &image.sampler {
        ImageSampler::Descriptor(sampler) => sampler.clone(),
        ImageSampler::Default => ImageSamplerDescriptor {
            address_mode_u: bevy::image::ImageAddressMode::Repeat,
            address_mode_v: bevy::image::ImageAddressMode::Repeat,
            ..ImageSamplerDescriptor::nearest()
        },
    };
    sampler.mag_filter = if filter == MaterialFilter::Smooth { ImageFilterMode::Linear } else { ImageFilterMode::Nearest };
    if image.texture_descriptor.mip_level_count <= 1 {
        sampler.min_filter = sampler.mag_filter;
    }
    copy.sampler = ImageSampler::Descriptor(sampler);
    copy
}

/// What a part's slot is called: its material's name from Blender, else [`SHAPE_SLOT`].
pub fn slot_name(name: Option<&GltfMaterialName>) -> &str {
    name.map(|name| name.0.as_str()).filter(|name| !name.is_empty()).unwrap_or(SHAPE_SLOT)
}

/// The slots of an object's parts that have a mesh, each once, in the order of its parts:
/// none until its model is there. Unreal: `UPrimitiveComponent::GetMaterialSlotNames`.
pub fn slots_of(world: &World, object: Entity) -> Vec<String> {
    let mut slots: Vec<String> = Vec::new();
    for part in crate::physics::own_parts(world, object) {
        if world.get::<MeshMaterial3d<NosMaterial>>(part).is_none() {
            continue;
        }
        let slot = slot_name(world.get::<GltfMaterialName>(part)).to_owned();
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    slots
}

/// Each slot of an object's parts, each once in the order of its parts ([`slots_of`]), with
/// the material it has of its own as a file would have it ([`MaterialAsset::of_surface`]),
/// whatever file it shows now. None until its model is there.
pub fn own_slots(world: &World, object: Entity) -> Vec<(String, MaterialAsset)> {
    let Some(materials) = world.get_resource::<Assets<NosMaterial>>() else { return Vec::new() };
    let server = world.get_resource::<AssetServer>();
    let mut slots: Vec<(String, MaterialAsset)> = Vec::new();
    for part in crate::physics::own_parts(world, object) {
        let Some(shown) = world.get::<MeshMaterial3d<NosMaterial>>(part) else { continue };
        let slot = slot_name(world.get::<GltfMaterialName>(part));
        if slots.iter().any(|(name, _)| name == slot) {
            continue;
        }
        let base = world.get::<OwnMaterial>(part).map_or(&shown.0, |own| &own.0);
        let own = world.get::<SlotFilled>(part).filter(|filled| filled.shown == *base).map_or(base, |filled| &filled.own);
        let Some(own) = materials.get(own) else { continue };
        let texture = own.texture.as_ref().and_then(|texture| server?.get_path(texture)).map(|path| path.to_string().replace('\\', "/"));
        slots.push((slot.to_owned(), MaterialAsset::of_surface(own, texture)));
    }
    slots
}

/// Material files read by the asset server, and what draws them: part of the look plugin
/// ([`crate::look::LookPlugin`]), so its systems are where its own are.
pub(crate) fn build(app: &mut App) {
    app.init_asset::<MaterialAsset>().register_asset_loader(MaterialLoader).init_resource::<MaterialFiles>();
}

/// A part of an object, as slots see it.
type SlotPart<'a> = (
    &'a MeshMaterial3d<NosMaterial>,
    Option<&'a OwnMaterial>,
    Option<&'a SlotFilled>,
    Option<&'a GltfMaterialName>,
    Has<LightBaked>,
);

/// Shows in each slot of each object the material file its [`MaterialSlots`] says, or its
/// own again: as an object's slots change, as its parts come, as their own materials are
/// made anew (a shape's settings edited), and as a file (or an instance's parent) is read
/// or changed. A file being read leaves the slot as it was until it's there; one that
/// can't be read, its own. A slot with values of its object's own ([`MaterialValues`])
/// shows its own copy of the file's material with them. A part with a look ([`Look`])
/// has it made again from the file's material.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn fill_slots(
    mut commands: Commands,
    (changed, mut removed, all_slots): (Query<Entity, Changed<MaterialSlots>>, RemovedComponents<MaterialSlots>, Query<(Entity, &MaterialSlots)>),
    new_parts: Query<Entity, Or<(Added<MeshMaterial3d<NosMaterial>>, Changed<MeshMaterial3d<NosMaterial>>)>>,
    (children, parents, objects): (Query<&Children>, Query<&ChildOf>, Query<(), With<LevelObject>>),
    (parts, statics): (Query<SlotPart>, Query<(), With<StaticGeometry>>),
    mut looks: Query<&mut Look>,
    (mut events, mut failures, mut image_events, mut image_failures): (
        EventReader<AssetEvent<MaterialAsset>>,
        EventReader<AssetLoadFailedEvent<MaterialAsset>>,
        EventReader<AssetEvent<Image>>,
        EventReader<AssetLoadFailedEvent<Image>>,
    ),
    files_read: Res<Assets<MaterialAsset>>,
    (mut materials, mut images): (ResMut<Assets<NosMaterial>>, ResMut<Assets<Image>>),
    server: Res<AssetServer>,
    mut files: ResMut<MaterialFiles>,
    mut bake: ResMut<BakeCountdown>,
    (values_changed, mut values_removed, mut own_values): (Query<Entity, Changed<MaterialValues>>, RemovedComponents<MaterialValues>, Query<(Entity, Option<&MaterialValues>, Option<&mut ValueCopies>), Or<(With<MaterialValues>, With<ValueCopies>)>>),
) {
    let files = &mut *files;
    // Files read or changed: their materials made, or made again in their place, so all
    // that show one follow.
    let mut read: HashSet<AssetId<MaterialAsset>> = HashSet::default();
    for event in events.read() {
        match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => drop(read.insert(*id)),
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => drop(files.made.remove(id)),
        }
    }
    // (A parent that can't be read: its instances are made without it.)
    read.extend(failures.read().map(|failure| failure.id));
    // Their textures read, failed or changed (only their own: a video's frames, or a
    // filtered copy just made, are no one's here).
    let textures = images_changed(&mut image_events, &mut image_failures);
    if !textures.is_empty() {
        files.filtered.retain(|(of, _), _| !textures.contains(of));
    }
    let following = files.made.iter().filter(|(_, made)| {
        made.follows.iter().any(|t| textures.contains(&t.id()) || shows_unreadable(materials.get(&made.material), t, &images, &server))
    });
    let following: Vec<AssetId<MaterialAsset>> = following.map(|(id, _)| *id).collect();
    if !read.is_empty() {
        // The instances of those, and those still waiting for a parent.
        let instances = files.made.iter().filter(|(_, made)| made.parents.iter().any(|parent| read.contains(parent))).map(|(id, _)| *id);
        let waiting = files.held.values().map(Handle::id).filter(|id| !files.made.contains_key(id) && files_read.contains(*id));
        let more: Vec<_> = instances.chain(waiting).collect();
        read.extend(more);
    }
    read.extend(following);
    let fresh = read;
    for id in &fresh {
        let id = *id;
        let Some(file) = files_read.get(id) else { continue };
        let path = files.path_of(id).to_owned();
        // A parent still being read: as it is until then.
        let Some((resolved, parents)) = files.resolve(file, &path, &files_read, &server) else { continue };
        let (textures, follows) = textures_of(&resolved.material, &server, &mut images, &mut files.filtered);
        let mut surface = resolved.material.surface_with(&textures);
        match files.made.get_mut(&id) {
            Some(made) => {
                // What the engine keeps in it stays.
                if let Some(old) = materials.get(&made.material) {
                    (surface.lightmaps, surface.wind) = (old.lightmaps.clone(), old.wind.clone());
                }
                if materials.get(&made.material).is_none_or(|old| !same_surface(old, &surface)) {
                    materials.insert(made.material.id(), surface);
                }
                (made.follows, made.parents) = (follows, parents);
            }
            None => drop(files.made.insert(id, Made { material: materials.add(surface), follows, parents })),
        }
    }

    let of = |part: Entity| object_of(part, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
    let mut roots: HashSet<Entity> = changed.iter().chain(removed.read()).chain(values_changed.iter()).chain(values_removed.read()).collect();
    roots.extend(new_parts.iter().map(of).filter(|root| all_slots.contains(*root)));
    // Those that show a file read just now: until then they showed what they had.
    let mut fresh: HashSet<AssetId<NosMaterial>> = fresh.iter().filter_map(|id| files.made(*id)).map(Handle::id).collect();
    // Objects' own copies: made again as any file changes (it may be a parent of theirs),
    // or their own textures do (only theirs: not another image, a video's each frame).
    for (root, values, copies) in own_values.iter().filter(|_| !fresh.is_empty() || !textures.is_empty()) {
        let follows_texture = || copies.is_some_and(|copies| copies.0.values().any(|(_, follows, _)| follows.iter().any(|t| textures.contains(&t.id()))));
        if values.is_some() && (!fresh.is_empty() || follows_texture()) {
            roots.insert(root);
        }
    }
    // Those that show a file made again.
    if !fresh.is_empty() {
        #[cfg(test)]
        {
            files.scans += 1;
        }
        for (root, slots) in &all_slots {
            let made = |path: &String| files.held.get(path).and_then(|file| files.made(file.id()));
            if slots.0.values().any(|path| made(path).is_some_and(|made| fresh.contains(&made.id()))) {
                roots.insert(root);
            }
        }
    }

    for root in roots {
        let slots = all_slots.get(root).ok().map(|(_, slots)| slots);
        // The copies it showed with values of its own until now.
        let had: HashMap<AssetId<NosMaterial>, String> = match own_values.get(root) {
            Ok((_, _, Some(copies))) => copies.0.values().map(|(copy, _, file)| (copy.id(), file.clone())).collect(),
            _ => HashMap::default(),
        };
        // Its own copies, for the slots it has values for.
        let copies = match own_values.get_mut(root) {
            Ok((_, Some(values), copies)) => {
                let kept = copies.map(|mut copies| std::mem::take(&mut copies.0)).unwrap_or_default();
                let made = copy_with_values(&values.0, kept, slots, files, (&files_read, &server), (&mut materials, &mut images), &mut fresh);
                if let Ok(mut root) = commands.get_entity(root) {
                    root.insert(ValueCopies(made.clone()));
                }
                made
            }
            Ok((_, None, Some(_))) => {
                if let Ok(mut root) = commands.get_entity(root) {
                    root.remove::<ValueCopies>();
                }
                BTreeMap::new()
            }
            _ => BTreeMap::new(),
        };
        let own = parts_of(root, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        let mut looked_again = false;
        for part in own {
            let Ok((shown, own_material, filled, name, baked)) = parts.get(part) else { continue };
            let base = own_material.map_or(&shown.0, |own| &own.0);
            // What it has of its own: what it had, unless something else gave it another.
            let own_now = match filled {
                Some(filled) if filled.shown == *base => filled.own.clone(),
                _ => base.clone(),
            };
            // (One that isn't a material's file is said by the level's checks.)
            let path = slots.and_then(|slots| slots.0.get(slot_name(name))).filter(|path| is_material_file(path));
            let copy = path.and(copies.get(slot_name(name))).map(|(copy, ..)| copy.clone());
            let wanted = path.map(|path| files.handle(path, &server)).map(|file| match files.made(file.id()) {
                Some(made) => copy.clone().unwrap_or_else(|| made.clone()),
                // Not read yet: as it is until then. Can't be read: its own.
                None if matches!(server.get_load_state(&file), Some(LoadState::Failed(_))) => own_now.clone(),
                None => base.clone(),
            });
            let wanted = wanted.unwrap_or_else(|| own_now.clone());
            if wanted != *base {
                match own_material {
                    Some(_) => {
                        commands.entity(part).insert(OwnMaterial(wanted.clone()));
                        looked_again = true;
                    }
                    None => drop(commands.entity(part).insert(MeshMaterial3d(wanted.clone()))),
                }
                // Its light baked again for another file, not for values of its own
                // given or taken back (as Unreal's dynamic instances, which never
                // change what was baked).
                let file_shown = path.map(|path| files.handle(path, &server)).and_then(|file| files.made(file.id()).map(Handle::id));
                // What it showed was the file it shows now, or a copy made over that file.
                let as_the_file = |material: &Handle<NosMaterial>| file_shown == Some(material.id()) || path.is_some_and(|path| had.get(&material.id()) == Some(path));
                let values_only = copy.as_ref().is_some_and(|copy| *copy == wanted) || (file_shown == Some(wanted.id()));
                if baked && statics.contains(root) && !(values_only && as_the_file(base)) {
                    bake.0 = Some(20);
                }
            } else if fresh.contains(&wanted.id()) && own_material.is_some() {
                looked_again = true;
            }
            match wanted != own_now {
                true => drop(commands.entity(part).insert(SlotFilled { own: own_now, shown: wanted })),
                false if filled.is_some() => drop(commands.entity(part).remove::<SlotFilled>()),
                false => {}
            }
        }
        if looked_again {
            if let Ok(mut look) = looks.get_mut(root) {
                look.set_changed();
            }
        }
    }
}

/// An object's own copy of each slot's material that it has values for: the file the slot
/// shows as it's drawn, with them over it. A copy it had is made again in its place (and
/// said in `remade` if it changed); one whose file or parents are still being read is kept
/// as it was. With the texture each is made again as that's read or changes.
#[allow(clippy::type_complexity)]
fn copy_with_values(
    values: &BTreeMap<String, BTreeMap<String, MaterialValue>>,
    mut kept: BTreeMap<String, ValueCopy>,
    slots: Option<&MaterialSlots>,
    files: &mut MaterialFiles,
    (files_read, server): (&Assets<MaterialAsset>, &AssetServer),
    (materials, images): (&mut Assets<NosMaterial>, &mut Assets<Image>),
    remade: &mut HashSet<AssetId<NosMaterial>>,
) -> BTreeMap<String, ValueCopy> {
    let mut made = BTreeMap::new();
    for (slot, values) in values.iter().filter(|(_, values)| !values.is_empty()) {
        let Some(path) = slots.and_then(|slots| slots.0.get(slot)).filter(|path| is_material_file(path)) else { continue };
        let file = files.handle(path, server);
        let resolved = files_read.get(&file).cloned().and_then(|read| files.resolve(&read, path, files_read, server));
        let Some((resolved, _)) = resolved else {
            if let Some(old) = kept.remove(slot) {
                made.insert(slot.clone(), old);
            }
            continue;
        };
        let mut material = resolved.material;
        for (name, value) in values {
            material.set_value(name, value);
        }
        let (textures, follows) = textures_of(&material, server, images, &mut files.filtered);
        let mut surface = material.surface_with(&textures);
        // What the engine keeps in the file's own.
        if let Some(shared) = files.made(file.id()).and_then(|shared| materials.get(shared)) {
            (surface.lightmaps, surface.wind) = (shared.lightmaps.clone(), shared.wind.clone());
        }
        // (One made from another file is made anew: it isn't the same material.)
        let copy = match kept.remove(slot).filter(|(_, _, file)| file == path) {
            Some((copy, ..)) => {
                if materials.get(&copy).is_none_or(|old| !same_surface(old, &surface)) {
                    materials.insert(copy.id(), surface);
                    remade.insert(copy.id());
                }
                copy
            }
            None => materials.add(surface),
        };
        made.insert(slot.clone(), (copy, follows, path.clone()));
    }
    made
}

/// Puts the material file asked for in every slot of an object before its model was there
/// ([`EverySlot`]) in each slot, once it has some.
pub(crate) fn fill_every_slot(
    mut commands: Commands,
    waiting: Query<(Entity, &EverySlot, Option<&MaterialSlots>)>,
    (children, objects): (Query<&Children>, Query<(), With<LevelObject>>),
    parts: Query<Option<&GltfMaterialName>, With<MeshMaterial3d<NosMaterial>>>,
) {
    for (object, every, slots) in &waiting {
        let own = parts_of(object, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        let names: Vec<&str> = own.into_iter().filter_map(|part| parts.get(part).ok()).map(slot_name).collect();
        if names.is_empty() {
            continue;
        }
        // Those set since it was asked for keep theirs.
        let mut now = slots.map(|slots| slots.0.clone()).unwrap_or_default();
        for name in names {
            now.entry(name.to_owned()).or_insert_with(|| every.0.clone());
        }
        commands.entity(object).insert(MaterialSlots(now)).remove::<EverySlot>();
    }
}

/// Whether two materials made of files draw the same.
fn same_surface(a: &NosMaterial, b: &NosMaterial) -> bool {
    let graph = |m: &NosMaterial| {
        let textures = [&m.normal_map, &m.metallic_roughness_map].map(|t| t.as_ref().map(Handle::id));
        (m.graph.as_ref().map(|graph| graph.key), m.graph_values, textures)
    };
    (a.texture.as_ref().map(Handle::id), a.base_color, a.unlit, a.glow_brightness, a.vertex_color_is_lighting, a.alpha_mode, a.tiling, a.scroll, a.roughness, a.metallic, a.leaves)
        == (b.texture.as_ref().map(Handle::id), b.base_color, b.unlit, b.glow_brightness, b.vertex_color_is_lighting, b.alpha_mode, b.tiling, b.scroll, b.roughness, b.metallic, b.leaves)
        && graph(a) == graph(b)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::{
        actor::ActorContext,
        level::{apply_object, object_data, primitive_material, spawn_object, LevelObjectData, Shape},
        look::LookPlugin,
        testing::{solid, test_app_of},
    };

    /// An empty folder of its own for a test's files.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nos_materials_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn app_in(folder: &Path) -> App {
        let assets = AssetPlugin { file_path: folder.to_string_lossy().into_owned(), watch_for_changes_override: Some(false), ..default() };
        let mut app = test_app_of(App::new(), assets, 60.0, LookPlugin);
        app.init_resource::<BakeCountdown>();
        app.register_asset_loader(bevy::image::ImageLoader::new(bevy::image::CompressedImageFormats::NONE));
        app
    }

    /// A picture of one colour, as a file of the folder.
    fn picture(folder: &Path, name: &str, red: u8) {
        use bevy::{asset::RenderAssetUsages, render::render_resource::{Extent3d, TextureDimension, TextureFormat}};
        let size = Extent3d { width: 4, height: 4, depth_or_array_layers: 1 };
        let picture = Image::new_fill(size, TextureDimension::D2, &[red, 0, 0, 255], TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default());
        picture.try_into_dynamic().unwrap().into_rgb8().save(folder.join(name)).unwrap();
    }

    /// The texture of what `part` is drawn with.
    fn texture(app: &App, part: Entity) -> Option<AssetId<Image>> {
        let handle = &app.world().get::<MeshMaterial3d<NosMaterial>>(part).unwrap().0;
        app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().texture.as_ref().map(Handle::id)
    }

    /// An object whose model has parts with these materials from Blender (`None`: one with
    /// no name), each its own colour: the object, and its parts in that order.
    fn model_with(app: &mut App, names: &[Option<&str>]) -> (Entity, Vec<Entity>) {
        let object = spawn_object(app.world_mut(), &LevelObjectData::new("Shelf", Transform::IDENTITY, ObjectKind::Empty));
        let parts = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let grey = i as f32 / 10.0;
                let own = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial { base_color: Color::srgb(grey, grey, grey), ..default() });
                let mut part = app.world_mut().spawn((MeshMaterial3d(own), ChildOf(object)));
                if let Some(name) = name {
                    part.insert(GltfMaterialName((*name).to_owned()));
                }
                part.id()
            })
            .collect();
        (object, parts)
    }

    /// Frames until `done`, files read meanwhile.
    fn until(app: &mut App, done: impl Fn(&App) -> bool) -> bool {
        for _ in 0..400 {
            app.update();
            if done(app) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    /// The material `part` is drawn with, and its colour.
    fn shown(app: &App, part: Entity) -> (AssetId<NosMaterial>, Srgba) {
        let handle = &app.world().get::<MeshMaterial3d<NosMaterial>>(part).unwrap().0;
        (handle.id(), app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().base_color.to_srgba())
    }

    fn near(a: Srgba, b: [f32; 3]) -> bool {
        (a.red - b[0]).abs() < 0.01 && (a.green - b[1]).abs() < 0.01 && (a.blue - b[2]).abs() < 0.01
    }

    #[test]
    fn a_material_file_reads_as_it_was_written() {
        let material = MaterialAsset {
            colour: [0.5, 0.25, 1.0, 0.5],
            texture: Some("Textures/brick.png".into()),
            tiling: [2.0, 3.0],
            blend: Blend::SeeThrough,
            filter: MaterialFilter::Blocky,
            ..default()
        };
        assert_eq!(MaterialAsset::from_text(&material.to_text()).unwrap(), material);
        assert!(!material.to_text().contains("glow_brightness"), "not written at 1");
        assert!(!material.to_text().contains('\r'), "the same file written on any system");
        assert!(!MaterialAsset::default().to_text().contains("texture"), "none");
        // What isn't written is as a new one's.
        assert_eq!(MaterialAsset::from_text("(texture: Some(\"a.png\"))").unwrap(), MaterialAsset { texture: Some("a.png".into()), ..default() });
        assert!(MaterialAsset::from_text("(colour: 3)").is_err());
        assert!(is_material_file("Materials/Wall.MATERIAL.ron") && !is_material_file("Wall.ron") && !is_material_file("wall.png"));
        let mut named = material.clone();
        named.files_mut().for_each(|file| *file = file.replace("Textures", "Moved"));
        assert_eq!(named.texture.as_deref(), Some("Moved/brick.png"));
    }

    #[test]
    fn a_material_is_drawn_as_its_file_says() {
        let blends = [(Blend::Solid, AlphaMode::Opaque), (Blend::SeeThrough, AlphaMode::Blend), (Blend::CutOut, AlphaMode::Mask(0.5)), (Blend::Added, AlphaMode::Add)];
        for (blend, mode) in blends {
            assert_eq!(MaterialAsset { blend, ..default() }.surface(None).alpha_mode, mode);
        }
        assert_eq!(MaterialAsset { colour: [1.0, 1.0, 1.0, 0.3], ..default() }.surface(None).base_color.alpha(), 1.0, "solid whatever its alpha");
        let glass = MaterialAsset { colour: [1.0, 1.0, 1.0, 0.3], blend: Blend::SeeThrough, ..default() }.surface(None);
        assert!((glass.base_color.alpha() - 0.3).abs() < 1e-6);
        let tinted = MaterialAsset { vertex_colours: VertexColours::Tint, glow: true, both_sides: true, tiling: [2.0, 4.0], scroll: [0.5, 0.0], ..default() }.surface(None);
        assert!(!tinted.vertex_color_is_lighting && tinted.unlit && tinted.leaves.both_sides);
        assert_eq!((tinted.tiling, tinted.scroll), (Vec2::new(2.0, 4.0), Vec2::new(0.5, 0.0)));
    }

    /// Make a Material from This: a shape's settings and its look's, in a file that shows
    /// it as it was.
    #[test]
    fn a_material_made_from_a_shape_shows_it_as_it_was() {
        let mut kind = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY).kind;
        if let ObjectKind::Primitive { color, glow, texture, .. } = &mut kind {
            (*color, *glow, *texture) = ([0.5, 0.6, 0.7, 1.0], true, Some("Textures/a.png".into()));
        }
        let mut images = Assets::<Image>::default();
        let own = primitive_material(&kind, None, &mut images).unwrap();
        let file = MaterialAsset::of_shape(&kind, &Look::default()).unwrap();
        assert!(same_surface(&own, &file.surface(None)), "as the shape was");
        assert_eq!((file.texture.as_deref(), file.blend), (Some("Textures/a.png"), Blend::Solid));
        let look = Look { tint: [0.5, 1.0, 1.0, 0.5], tiling: [2.0, 2.0], texture: Some("Textures/b.png".into()), ..default() };
        let file = MaterialAsset::of_shape(&kind, &look).unwrap();
        assert_eq!((file.colour, file.tiling, file.blend), ([0.25, 0.6, 0.7, 0.5], [2.0, 2.0], Blend::SeeThrough));
        assert_eq!(file.texture.as_deref(), Some("Textures/b.png"), "the look's texture, shown in place of its own");
        assert_eq!(MaterialAsset::left_of(&look), Look::default(), "all of that is in the file now");
        assert!(MaterialAsset::of_shape(&ObjectKind::Mannequin, &look).is_none());
        // A model's part's own, the same way.
        let file = MaterialAsset { colour: [0.2, 0.4, 0.6, 0.5], tiling: [2.0, 1.0], blend: Blend::CutOut, both_sides: true, roughness: 0.5, ..default() };
        assert_eq!(MaterialAsset::of_surface(&file.surface(None), Some("a.png".into())), MaterialAsset { colour: [0.2, 0.4, 0.6, 1.0], texture: Some("a.png".into()), ..file });
    }

    /// Objects naming one file show one material, which follows the file as it's edited;
    /// a look is on top of it; with no file named, or one that isn't there, their own.
    #[test]
    fn slots_show_their_file_and_follow_it() {
        let dir = folder("slots");
        std::fs::write(dir.join("Red.material.ron"), MaterialAsset { colour: [1.0, 0.0, 0.0, 1.0], ..default() }.to_text()).unwrap();
        let mut app = app_in(&dir);
        let plain = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        let mut red = plain.clone();
        red.materials.insert(SHAPE_SLOT.into(), "Red.material.ron".into());
        let a = spawn_object(app.world_mut(), &red);
        let b = spawn_object(app.world_mut(), &LevelObjectData { transform: (&Transform::from_xyz(2.0, 0.0, 0.0)).into(), ..red.clone() });
        let c = spawn_object(app.world_mut(), &plain);
        assert!(until(&mut app, |app| near(shown(app, a).1, [1.0, 0.0, 0.0])), "the file's colour");
        assert_eq!(shown(&app, a).0, shown(&app, b).0, "one material for all that show the file");
        assert!(near(shown(&app, c).1, [1.0, 1.0, 1.0]), "its own");
        assert_eq!(object_data(app.world().entity(a)).unwrap(), red);
        assert_eq!(slots_of(app.world(), a), [SHAPE_SLOT]);
        let written = ron::to_string(&red).unwrap();
        assert!(written.contains("Red.material.ron") && !ron::to_string(&plain).unwrap().contains("materials"));
        assert_eq!(ron::from_str::<LevelObjectData>(&written).unwrap(), red);

        // Edited, as the Material tab does: all that show it follow, in the same material.
        let file = app.world().resource::<MaterialFiles>().held["Red.material.ron"].clone();
        let made = shown(&app, a).0;
        app.world_mut().resource_mut::<Assets<MaterialAsset>>().insert(file.id(), MaterialAsset { colour: [0.0, 0.0, 1.0, 1.0], ..default() });
        assert!(until(&mut app, |app| near(shown(app, b).1, [0.0, 0.0, 1.0])));
        assert_eq!((shown(&app, a).0, shown(&app, b).0), (made, made));

        // A look on top of the file's, and off again.
        let mut looked = red.clone();
        looked.look.tint = [1.0, 1.0, 0.5, 1.0];
        assert!(apply_object(app.world_mut(), a, &looked));
        assert!(until(&mut app, |app| near(shown(app, a).1, [0.0, 0.0, 0.5])), "{:?}", shown(&app, a));
        assert!(near(shown(&app, b).1, [0.0, 0.0, 1.0]), "the file's own material isn't changed by it");
        assert!(apply_object(app.world_mut(), a, &red));
        assert!(until(&mut app, |app| shown(app, a).0 == made));

        // Its own again, whatever it showed.
        assert!(apply_object(app.world_mut(), a, &plain));
        assert!(until(&mut app, |app| near(shown(app, a).1, [1.0, 1.0, 1.0])));
        assert!(app.world().get::<SlotFilled>(a).is_none());
        let mut gone = plain.clone();
        gone.materials.insert(SHAPE_SLOT.into(), "Gone.material.ron".into());
        assert!(apply_object(app.world_mut(), c, &gone));
        let failed = |app: &App| {
            let held = &app.world().resource::<MaterialFiles>().held;
            held.get("Gone.material.ron").is_some_and(|file| matches!(app.world().resource::<AssetServer>().get_load_state(file), Some(LoadState::Failed(_))))
        };
        assert!(until(&mut app, failed));
        app.update();
        assert!(near(shown(&app, c).1, [1.0, 1.0, 1.0]), "one that can't be read: its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A part showing a material file read from disk collides as its physics material, also
    /// when its collider is made before the file is read (a level opened while playing), and
    /// rays say so; an instance of it as its parent's; a box showing none as none.
    #[test]
    fn a_part_is_made_of_its_material_files_physics_material_once_the_file_is_read() {
        use crate::physics::{material::MadeOf, ColliderOwner};
        let dir = folder("physics");
        let oak = MaterialAsset { colour: [0.6, 0.4, 0.2, 1.0], physics_material: Some("Physics/Wood.physmat.ron".into()), ..default() };
        std::fs::write(dir.join("Oak.material.ron"), oak.to_text()).unwrap();
        std::fs::write(dir.join("Dark Oak.material.ron"), MaterialAsset::instance_of("Oak.material.ron").to_text()).unwrap();
        std::fs::create_dir_all(dir.join("Physics")).unwrap();
        std::fs::write(dir.join("Physics/Wood.physmat.ron"), "(friction: 0.8, surface: \"Wood\")").unwrap();
        let mut app = app_in(&dir);
        app.world_mut().resource_mut::<crate::actor::DataAssets>().read_from(&dir);
        let showing = |z: f32, file: &str| {
            let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 1.0, z));
            if !file.is_empty() {
                data.materials.insert(SHAPE_SLOT.into(), file.into());
            }
            data
        };
        let oak = spawn_object(app.world_mut(), &showing(-3.0, "Oak.material.ron"));
        let dark = spawn_object(app.world_mut(), &showing(-6.0, "Dark Oak.material.ron"));
        let plain = spawn_object(app.world_mut(), &showing(-9.0, ""));
        let me = spawn_object(app.world_mut(), &showing(0.0, ""));
        let made_of = |app: &App, object: Entity| {
            let world = app.world();
            let collider = world.iter_entities().find(|e| e.get::<ColliderOwner>().is_some_and(|owner| owner.0 == object));
            collider.map(|collider| collider.get::<MadeOf>().is_some())
        };
        assert!(until(&mut app, |app| made_of(app, oak) == Some(true) && made_of(app, dark) == Some(true)), "made of it once read");
        assert_eq!(made_of(&app, plain), Some(false));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: me };
        let from = Vec3::new(0.0, 1.0, 0.0);
        let hit = ctx.physics().cast_ray(from, from + Vec3::NEG_Z * 20.0, &[]).unwrap();
        assert_eq!((hit.object, hit.physics_material.as_str(), hit.surface.as_str()), (oak, "Physics/Wood.physmat.ron", "Wood"));
        let hit = ctx.physics().cast_ray(from, from + Vec3::NEG_Z * 20.0, &[oak, dark]).unwrap();
        assert_eq!((hit.object, hit.surface.as_str()), (plain, "Default"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model's part made to be collision (`UCX_`) is made of the physics material of its
    /// slot's material file, and where its slot shows none, of the model's first material's,
    /// as Unreal's simple collision is.
    #[test]
    fn a_collision_part_whose_slot_shows_no_file_is_made_of_the_models_first_material() {
        collision_parts_made_of(Drawn::Ours);
    }

    /// So too for a model whose parts still have glTF's own material as its colliders are
    /// built, in the frame it appears (as a model spawned while playing, before they're made
    /// ours a frame later), and with that switched off (they never are).
    #[test]
    fn a_collision_part_falls_back_to_the_first_material_before_and_without_ours() {
        collision_parts_made_of(Drawn::GltfMadeOursLater);
        collision_parts_made_of(Drawn::GltfKept);
    }

    /// What a model's parts are drawn with as their colliders are built.
    #[derive(Clone, Copy, PartialEq)]
    enum Drawn {
        Ours,
        GltfMadeOursLater,
        GltfKept,
    }

    fn collision_parts_made_of(drawn_with: Drawn) {
        use crate::physics::{material::hit_surface, take_collision_parts, ColliderOwner};
        use crate::render::{convert_gltf_materials, NosRenderSettings};
        let dir = folder(match drawn_with {
            Drawn::Ours => "collision_parts",
            Drawn::GltfMadeOursLater => "collision_parts_gltf",
            Drawn::GltfKept => "collision_parts_kept",
        });
        std::fs::create_dir_all(dir.join("Physics")).unwrap();
        for surface in ["Wood", "Metal"] {
            std::fs::write(dir.join(format!("Physics/{surface}.physmat.ron")), format!("(surface: \"{surface}\")")).unwrap();
            let material = MaterialAsset { physics_material: Some(format!("Physics/{surface}.physmat.ron")), ..default() };
            std::fs::write(dir.join(format!("{surface}.material.ron")), material.to_text()).unwrap();
        }
        let mut app = app_in(&dir);
        if drawn_with != Drawn::Ours {
            if !app.world().contains_resource::<Assets<StandardMaterial>>() {
                app.init_asset::<StandardMaterial>();
            }
            let convert_gltf_materials_on = drawn_with == Drawn::GltfMadeOursLater;
            app.insert_resource(NosRenderSettings { convert_gltf_materials: convert_gltf_materials_on, ..default() });
            app.add_systems(Update, convert_gltf_materials);
        }
        app.world_mut().resource_mut::<crate::actor::DataAssets>().read_from(&dir);
        let mut data = LevelObjectData::new("Shelf", Transform::from_xyz(0.0, 0.0, -4.0), ObjectKind::Model { path: "Shelf.glb".into(), animated: false, autoplay: None });
        data.materials = BTreeMap::from([("Oak".to_owned(), "Wood.material.ron".to_owned()), ("Steel".to_owned(), "Metal.material.ron".to_owned())]);
        let shelf = spawn_object(app.world_mut(), &data);
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Cuboid::new(1.0, 1.0, 1.0));
        let mut part = |name: &str, slot: Option<&str>| {
            let world = app.world_mut();
            let mut part = world.spawn((Name::new(name.to_owned()), Mesh3d(mesh.clone()), Transform::default(), ChildOf(shelf)));
            match drawn_with {
                Drawn::Ours => {
                    let own = part.world_scope(|world| world.resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default()));
                    part.insert(MeshMaterial3d(own));
                }
                _ => {
                    let gltf = part.world_scope(|world| world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial::default()));
                    part.insert(MeshMaterial3d(gltf));
                }
            }
            if let Some(slot) = slot {
                part.insert(GltfMaterialName(slot.to_owned()));
            }
            part.id()
        };
        // Its first material is the top's, oak; the legs are of the steel slot, the box
        // round it of none.
        let top = part("Top", Some("Oak"));
        part("Frame", Some("Steel"));
        let around = part("UCX_Shelf", None);
        let legs = part("UCX_Legs", Some("Steel"));
        take_collision_parts(app.world_mut(), shelf);
        let surface_of = |app: &App, part: Entity| {
            let world = app.world();
            let collider = world.iter_entities().find(|e| e.get::<ColliderOwner>().is_some_and(|owner| owner.0 == part))?;
            Some(hit_surface(world, collider.id()).2)
        };
        let made = |app: &App| surface_of(app, around).is_some_and(|s| s != "Default") && surface_of(app, legs).is_some_and(|s| s != "Default");
        let debug = |app: &App| {
            let w = app.world();
            let held: Vec<String> = w.get_resource::<MaterialFiles>().map(|f| f.held.keys().cloned().collect()).unwrap_or_default();
            let waits = w.iter_entities().filter(|e| e.get::<crate::physics::material::MadeOfWhenRead>().is_some()).count();
            format!("ours {} std {} held {held:?} waiting {waits}", w.get::<MeshMaterial3d<NosMaterial>>(top).is_some(), w.get::<MeshMaterial3d<StandardMaterial>>(top).is_some())
        };
        assert!(until(&mut app, made), "{:?} {:?} {}", surface_of(&app, around), surface_of(&app, legs), debug(&app));
        assert_eq!(surface_of(&app, around).as_deref(), Some("Wood"), "the model's first material's");
        assert_eq!(surface_of(&app, legs).as_deref(), Some("Metal"), "its own slot's");
        let ours = app.world().get::<MeshMaterial3d<NosMaterial>>(top).is_some();
        assert_eq!(ours, drawn_with != Drawn::GltfKept, "made ours later, or never: {}", debug(&app));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A model's slots are its parts' materials from Blender, each once: a file in one shows
    /// on every part of that name and no other.
    #[test]
    fn a_models_slots_are_its_materials_from_blender() {
        let dir = folder("model_slots");
        std::fs::write(dir.join("Glass.material.ron"), MaterialAsset { colour: [0.0, 0.0, 1.0, 1.0], ..default() }.to_text()).unwrap();
        std::fs::write(dir.join("Oak.material.ron"), MaterialAsset { colour: [0.0, 1.0, 0.0, 1.0], ..default() }.to_text()).unwrap();
        let mut app = app_in(&dir);
        let (shelf, parts) = model_with(&mut app, &[Some("Wood"), Some("Glass"), Some("Wood"), None]);
        app.update();
        assert_eq!(slots_of(app.world(), shelf), ["Wood", "Glass", SHAPE_SLOT], "each once, in the order of its parts");
        let own: Vec<_> = parts.iter().map(|part| shown(&app, *part).0).collect();
        let owns = |app: &App| own_slots(app.world(), shelf).into_iter().map(|(slot, file)| (slot, file.colour[0])).collect::<Vec<_>>();
        assert_eq!(owns(&app), [("Wood".to_owned(), 0.0), ("Glass".to_owned(), 0.1), (SHAPE_SLOT.to_owned(), 0.3)]);

        let glass = BTreeMap::from([("Glass".to_owned(), "Glass.material.ron".to_owned())]);
        app.world_mut().entity_mut(shelf).insert(MaterialSlots(glass.clone()));
        assert!(until(&mut app, |app| near(shown(app, parts[1]).1, [0.0, 0.0, 1.0])));
        let now: Vec<_> = parts.iter().map(|part| shown(&app, *part).0).collect();
        assert_eq!((now[0], now[2], now[3]), (own[0], own[2], own[3]), "only the glass");
        assert_eq!(owns(&app)[1], ("Glass".to_owned(), 0.1), "what it has of its own, whatever it shows");

        let mut both = glass;
        both.insert("Wood".into(), "Oak.material.ron".into());
        app.world_mut().entity_mut(shelf).insert(MaterialSlots(both));
        assert!(until(&mut app, |app| near(shown(app, parts[0]).1, [0.0, 1.0, 0.0])));
        app.update();
        assert_eq!(shown(&app, parts[0]).0, shown(&app, parts[2]).0, "both wood parts show one material");
        assert!(near(shown(&app, parts[2]).1, [0.0, 1.0, 0.0]));
        assert_eq!(shown(&app, parts[3]).0, own[3], "the one with no name keeps its own");

        // Asked for in every slot before the model came: put in each as it comes, but for
        // a slot set meanwhile.
        let (later, _) = model_with(&mut app, &[]);
        app.world_mut().entity_mut(later).insert((EverySlot("Oak.material.ron".into()), MaterialSlots(BTreeMap::from([("Glass".to_owned(), "Glass.material.ron".to_owned())]))));
        app.update();
        assert!(app.world().get::<EverySlot>(later).is_some(), "no parts yet: still waiting");
        let names = [Some("Wood"), Some("Glass"), None];
        let parts: Vec<Entity> = names
            .iter()
            .map(|name| {
                let own = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
                let mut part = app.world_mut().spawn((MeshMaterial3d(own), ChildOf(later)));
                name.map(|name| part.insert(GltfMaterialName(name.to_owned())));
                part.id()
            })
            .collect();
        assert!(until(&mut app, |app| app.world().get::<EverySlot>(later).is_none()));
        let slots = &app.world().get::<MaterialSlots>(later).unwrap().0;
        let wanted = [("Glass", "Glass.material.ron"), (SHAPE_SLOT, "Oak.material.ron"), ("Wood", "Oak.material.ron")];
        assert_eq!(slots.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect::<Vec<_>>(), wanted);
        assert!(until(&mut app, |app| near(shown(app, parts[0]).1, [0.0, 1.0, 0.0]) && near(shown(app, parts[1]).1, [0.0, 0.0, 1.0])));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A blocky material is made again as its own texture changes, never as another image
    /// does (a video's, every frame).
    #[test]
    fn a_material_follows_only_its_own_texture() {
        let dir = folder("own_texture");
        picture(&dir, "brick.png", 200);
        let blocky = MaterialAsset { texture: Some("brick.png".into()), filter: MaterialFilter::Blocky, ..default() };
        std::fs::write(dir.join("Blocky.material.ron"), blocky.to_text()).unwrap();
        let mut app = app_in(&dir);
        let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        data.materials.insert(SHAPE_SLOT.into(), "Blocky.material.ron".into());
        data.look.tint = [1.0, 0.5, 0.5, 1.0];
        let wall = spawn_object(app.world_mut(), &data);
        let brick: Handle<Image> = app.world().resource::<AssetServer>().load("brick.png");
        assert!(until(&mut app, |app| app.world().resource::<Assets<Image>>().contains(&brick) && texture(app, wall).is_some()));
        for _ in 0..20 {
            app.update();
        }
        let made = app.world().resource::<MaterialFiles>().made.values().next().unwrap().material.id();
        let video = app.world_mut().resource_mut::<Assets<Image>>().add(Image::default());
        let looked = app.world().entity(wall).get_ref::<Look>().unwrap().last_changed();
        let scans = app.world().resource::<MaterialFiles>().scans;
        let mut cursor = app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor();
        let mut remade = 0;
        for _ in 0..30 {
            app.world_mut().resource_mut::<Assets<Image>>().get_mut(&video).unwrap().data = Some(vec![0; 4]);
            app.update();
            let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
            remade += cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { id } if *id == made)).count();
        }
        assert_eq!(remade, 0, "not made again for another image");
        assert_eq!(app.world().resource::<MaterialFiles>().scans, scans, "nor the objects with slots looked through");
        assert_eq!(app.world().entity(wall).get_ref::<Look>().unwrap().last_changed(), looked, "nor its users' looks");

        // Its own texture changed: made again, its users' looks with it.
        app.world_mut().resource_mut::<Assets<Image>>().get_mut(&brick).unwrap().data = Some(vec![9; 64]);
        app.update();
        app.update();
        assert_ne!(app.world().entity(wall).get_ref::<Look>().unwrap().last_changed(), looked, "made again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A material whose texture isn't there shows its colour alone (not nothing), and its
    /// texture once the file comes.
    #[test]
    fn a_missing_texture_leaves_the_colour_until_it_comes() {
        let dir = folder("missing_texture");
        let green = MaterialAsset { colour: [0.0, 1.0, 0.0, 1.0], texture: Some("late.png".into()), ..default() };
        std::fs::write(dir.join("Late.material.ron"), green.to_text()).unwrap();
        let mut app = app_in(&dir);
        let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::IDENTITY);
        data.materials.insert(SHAPE_SLOT.into(), "Late.material.ron".into());
        let wall = spawn_object(app.world_mut(), &data);
        let failed = |app: &App| {
            let server = app.world().resource::<AssetServer>();
            server.get_handle::<Image>("late.png").is_some_and(|late| matches!(server.get_load_state(&late), Some(LoadState::Failed(_))))
        };
        assert!(until(&mut app, |app| failed(app) && near(shown(app, wall).1, [0.0, 1.0, 0.0]) && texture(app, wall).is_none()), "its colour alone");
        // And left so: not read again and again.
        let made = shown(&app, wall).0;
        let mut cursor = app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor();
        for _ in 0..20 {
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(failed(&app), "not read again");
        }
        let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
        assert_eq!(cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { id } if *id == made)).count(), 0);
        // The file comes (as the editor's watcher reads it again).
        picture(&dir, "late.png", 50);
        app.world().resource::<AssetServer>().reload("late.png");
        assert!(until(&mut app, |app| texture(app, wall).is_some()), "its texture once it's there");
        let late = app.world().resource::<AssetServer>().get_handle::<Image>("late.png").unwrap();
        assert_eq!(texture(&app, wall), Some(late.id()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A neon parent naming its glow, colour, tiling and texture as parameters.
    fn neon() -> MaterialAsset {
        let names = [(MaterialSetting::Glow, "Glow"), (MaterialSetting::Colour, "Tint"), (MaterialSetting::Tiling, "Repeat"), (MaterialSetting::Texture, "Picture")];
        MaterialAsset {
            colour: [1.0, 0.0, 0.0, 1.0],
            glow: true,
            glow_brightness: 2.0,
            parameters: names.into_iter().map(|(setting, name)| (setting, name.to_owned())).collect(),
            ..default()
        }
    }

    fn instance(parent: &str, values: &[(&str, MaterialValue)]) -> MaterialAsset {
        let mut instance = MaterialAsset::instance_of(parent);
        instance.values = values.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
        instance
    }

    /// An instance is drawn as its parent with its values for the parameters there, in a
    /// chain; its file has only its parent and values; a missing parent or a loop is said.
    #[test]
    fn an_instance_is_its_parent_with_its_values() {
        let green = instance("Neon.material.ron", &[("Tint", MaterialValue::Colour([0.0, 1.0, 0.0, 1.0])), ("Shine", MaterialValue::Number(0.2))]);
        let text = green.to_text();
        assert!(text.contains("parent: Some(\"Neon.material.ron\")") && text.contains("Tint") && !text.contains("colour:") && !text.contains("glow"), "{text}");
        assert_eq!(MaterialAsset::from_text(&text).unwrap(), green);
        // Settings written beside a parent are its parent's.
        let beside = MaterialAsset::from_text("(colour: (0.0, 0.0, 1.0, 1.0), parent: Some(\"Neon.material.ron\"))").unwrap();
        assert_eq!(beside, MaterialAsset::instance_of("Neon.material.ron"));
        assert!(beside.is_instance() && !neon().is_instance());
        assert_eq!(MaterialAsset::from_text(&neon().to_text()).unwrap(), neon(), "a parent's parameters written and read");

        let dark = instance("Green.material.ron", &[("Glow", MaterialValue::Number(0.0))]);
        let files = BTreeMap::from([("Neon.material.ron", neon()), ("Green.material.ron", green.clone())]);
        let find = |path: &str| files.get(path).cloned().map_or(Found::Missing, Found::Read);
        let resolved = dark.resolve("Dark.material.ron", find).unwrap();
        assert_eq!((resolved.material.colour, resolved.material.glow, resolved.material.glow_brightness), ([0.0, 1.0, 0.0, 1.0], false, 2.0));
        assert_eq!(resolved.material.parameters, neon().parameters, "its parent's parameters");
        assert_eq!(resolved.material.roughness, 1.0, "not a parameter: left as the parent's");
        assert_eq!(resolved.parents, ["Green.material.ron", "Neon.material.ron"]);
        assert!(resolved.trouble.is_none() && !resolved.material.is_instance() && resolved.material.values.is_empty());
        assert_eq!(neon().resolve("Neon.material.ron", find).unwrap().material, neon(), "a plain one is itself");
        assert!(dark.resolve("", |_| Found::Reading).is_none(), "waits for a parent being read");

        let gone = instance("Gone.material.ron", &[("Tint", MaterialValue::Colour([0.0; 4]))]).resolve("A.material.ron", find).unwrap();
        assert_eq!((gone.material, gone.trouble), (MaterialAsset::default(), Some(ParentTrouble::Missing("Gone.material.ron".into()))));
        let not_one = MaterialAsset::instance_of("brick.png").resolve("", find).unwrap();
        assert_eq!(not_one.trouble, Some(ParentTrouble::Missing("brick.png".into())), "not a material's file");
        let round = BTreeMap::from([("A.material.ron", MaterialAsset::instance_of("B.material.ron")), ("B.material.ron", MaterialAsset::instance_of("A.material.ron"))]);
        let looped = round["A.material.ron"].resolve("A.material.ron", |path| round.get(path).cloned().map_or(Found::Missing, Found::Read)).unwrap();
        assert_eq!(looped.trouble, Some(ParentTrouble::Loop(vec!["A.material.ron".into(), "B.material.ron".into(), "A.material.ron".into()])));
        assert_eq!(looped.material, MaterialAsset::default());

        // Values of the kind each setting takes.
        let mut lamp = neon();
        assert_eq!(lamp.value_of("Glow"), Some(MaterialValue::Number(2.0)));
        assert!(!lamp.set_value("Tint", &MaterialValue::Number(1.0)) && !lamp.set_value("Nope", &MaterialValue::Number(1.0)));
        assert!(lamp.set_value("Repeat", &MaterialValue::Colour([3.0, 4.0, 0.0, 0.0])) && lamp.tiling == [3.0, 4.0], "a colour's first two");
        assert!(lamp.set_value("Picture", &MaterialValue::Texture("Textures\\a.png".into())) && lamp.texture.as_deref() == Some("Textures/a.png"));
        assert!(lamp.set_value("Picture", &MaterialValue::Texture(String::new())) && lamp.texture.is_none(), "\"\" for none");
        assert!(lamp.set_value("Glow", &MaterialValue::Number(0.0)) && !lamp.glow && lamp.value_of("Glow") == Some(MaterialValue::Number(0.0)));
        // Its files: a parent and a texture value too, renamed with them.
        let mut moved = instance("Neon.material.ron", &[("Picture", MaterialValue::Texture("Textures/b.png".into()))]);
        moved.files_mut().for_each(|file| *file = format!("Moved/{file}"));
        assert_eq!(moved.parent.as_deref(), Some("Moved/Neon.material.ron"));
        assert_eq!(moved.values["Picture"], MaterialValue::Texture("Moved/Textures/b.png".into()));
        let mut oak = MaterialAsset { physics_material: Some("Physics/Wood.physmat.ron".into()), ..default() };
        oak.files_mut().for_each(|file| *file = format!("Moved/{file}"));
        assert_eq!(oak.physics_material.as_deref(), Some("Moved/Physics/Wood.physmat.ron"), "its physics material too");
    }

    /// An instance's own physics material counts over its parent's, as a Material Instance's
    /// Phys Material override in Unreal: written and read in its file, the nearest one's in a
    /// chain, `Some("")` its own none; one with none of its own has its parent's.
    #[test]
    fn an_instances_own_physics_material_counts_over_its_parents() {
        let oak = MaterialAsset { physics_material: Some("Physics/Wood.physmat.ron".into()), ..neon() };
        let mut tiled = MaterialAsset::instance_of("Oak.material.ron");
        tiled.physics_material = Some("Physics/Tile.physmat.ron".into());
        let text = tiled.to_text();
        assert!(text.contains("physics_material: Some(\"Physics/Tile.physmat.ron\")"), "{text}");
        assert_eq!(MaterialAsset::from_text(&text).unwrap(), tiled);
        assert!(!MaterialAsset::instance_of("Oak.material.ron").to_text().contains("physics_material"), "none of its own isn't written");
        let mut bare = MaterialAsset::instance_of("Tiled.material.ron");
        bare.physics_material = Some(String::new());
        let plain = MaterialAsset::instance_of("Tiled.material.ron");
        let files = BTreeMap::from([("Oak.material.ron", oak.clone()), ("Tiled.material.ron", tiled.clone())]);
        let find = |path: &str| files.get(path).cloned().map_or(Found::Missing, Found::Read);
        let of = |material: &MaterialAsset| material.resolve("", find).unwrap().material.physics_material;
        assert_eq!(of(&MaterialAsset::instance_of("Oak.material.ron")).as_deref(), Some("Physics/Wood.physmat.ron"), "its parent's");
        assert_eq!(of(&tiled).as_deref(), Some("Physics/Tile.physmat.ron"), "its own");
        assert_eq!(of(&plain).as_deref(), Some("Physics/Tile.physmat.ron"), "its parent's own, over the top's");
        assert_eq!(of(&bare).as_deref(), Some(""), "its own none");
        assert_eq!(of(&oak).as_deref(), Some("Physics/Wood.physmat.ron"));
    }

    /// A neon built from blocks: a red Colour times a Number named Brightness into its glow.
    fn buzz() -> MaterialAsset {
        use graph::{BlockKind, MaterialGraph};
        let mut blocks = MaterialGraph::from_settings([0.0; 4], None, [1.0; 2], [0.0; 2], false);
        blocks.lines.clear();
        let red = blocks.add(BlockKind::Colour { value: [1.0, 0.0, 0.0, 1.0] }, [0.0; 2]);
        let brightness = blocks.add(BlockKind::Number { value: 2.0 }, [0.0; 2]);
        blocks.block_mut(brightness).unwrap().parameter = Some("Brightness".into());
        let times = blocks.add(BlockKind::Multiply, [0.0; 2]);
        blocks.join(red, 0, times, 0);
        blocks.join(brightness, 0, times, 1);
        blocks.join(times, 0, 0, 1);
        MaterialAsset { graph: Some(blocks), parameters: BTreeMap::from([(MaterialSetting::Roughness, "Shine".to_owned())]), ..default() }
    }

    /// A material of blocks is written and read with them, drawn from them while nothing in
    /// them is wrong, its block parameters changed by instances and game code as a
    /// setting's are, without another shader.
    #[test]
    fn a_material_of_blocks_is_drawn_from_them_and_its_parameters_change() {
        let file = buzz();
        assert_eq!(MaterialAsset::from_text(&file.to_text()).unwrap(), file, "written and read");
        let drawn = file.surface_with(&[None]);
        let shader = drawn.graph.clone().expect("drawn from its blocks");
        assert!(shader.code.contains("graph.values[") && !drawn.unlit && drawn.base_color == Color::WHITE);
        assert!(drawn.graph_values.values.contains(&Vec4::new(2.0, 0.0, 0.0, 0.0)), "its number given as it's drawn");
        // Its parameters: its settings' then its blocks'.
        let named: Vec<(String, Option<MaterialSetting>)> = file.named_parameters().into_iter().map(|p| (p.name, p.setting)).collect();
        assert_eq!(named, [("Shine".to_owned(), Some(MaterialSetting::Roughness)), ("Brightness".to_owned(), None)]);
        assert_eq!(file.value_of("Brightness"), Some(MaterialValue::Number(2.0)));
        // An instance's value: the same shader, another value.
        let dim = instance("Buzz.material.ron", &[("Brightness", MaterialValue::Number(0.5))]);
        let resolved = dim.resolve("Dim.material.ron", |_| Found::Read(buzz())).unwrap().material;
        let dimmed = resolved.surface_with(&[None]);
        assert_eq!(dimmed.graph.as_ref().map(|g| g.key), Some(shader.key));
        assert!(dimmed.graph_values.values.contains(&Vec4::new(0.5, 0.0, 0.0, 0.0)));
        // Something wrong in its blocks: drawn from its settings, with no shader of blocks.
        let mut wrong = buzz();
        let uv = wrong.graph.as_mut().unwrap().add(graph::BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]);
        wrong.graph.as_mut().unwrap().join(uv, 0, 0, 2);
        assert!(wrong.drawn_graph().is_none() && wrong.surface_with(&[None]).graph.is_none());
        // Its textures: its blocks', the first as its own; a plain one's own.
        let mut pictured = buzz();
        let blocks = pictured.graph.as_mut().unwrap();
        let (a, b) = (blocks.add(graph::BlockKind::Texture { file: Some("a.png".into()) }, [0.0; 2]), blocks.add(graph::BlockKind::Texture { file: None }, [0.0; 2]));
        let add = blocks.add(graph::BlockKind::Add, [0.0; 2]);
        blocks.join(a, 0, add, 0);
        blocks.join(b, 0, add, 1);
        blocks.join(add, 0, 0, 0);
        assert_eq!(pictured.textures(), [Some("a.png".to_owned()), None]);
        assert_eq!(MaterialAsset { texture: Some("c.png".into()), ..default() }.textures(), [Some("c.png".to_owned())]);
        pictured.files_mut().for_each(|file| *file = format!("Moved/{file}"));
        assert_eq!(pictured.textures(), [Some("Moved/a.png".to_owned()), None], "its blocks' textures move with their files");

        // In a slot, and from game code on one object.
        let dir = folder("blocks");
        std::fs::write(dir.join("Buzz.material.ron"), buzz().to_text()).unwrap();
        let mut app = app_in(&dir);
        let shape = |x: f32| {
            let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(x, 0.0, 0.0));
            data.materials.insert(SHAPE_SLOT.into(), "Buzz.material.ron".into());
            data
        };
        let (a, b) = (spawn_object(app.world_mut(), &shape(0.0)), spawn_object(app.world_mut(), &shape(2.0)));
        assert!(until(&mut app, |app| surface_of(app, a).graph.is_some() && surface_of(app, b).graph.is_some()));
        assert_eq!(shown(&app, a).0, shown(&app, b).0, "one material for both");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: a };
        assert!(ctx.rendering().set_material_number(a, "", "Brightness", 0.25));
        assert!(!ctx.rendering().set_material_colour(a, "", "Brightness", Color::WHITE), "a number's");
        assert_eq!((ctx.rendering().material_number(a, "", "Brightness"), ctx.rendering().material_number(b, "", "Brightness")), (0.25, 2.0));
        let value = |app: &App, object: Entity, v: f32| surface_of(app, object).graph_values.values.contains(&Vec4::new(v, 0.0, 0.0, 0.0));
        assert!(until(&mut app, |app| value(app, a, 0.25)));
        assert!(value(&app, b, 2.0) && !value(&app, b, 0.25), "the other untouched");
        assert_eq!(surface_of(&app, a).graph.map(|g| g.key), Some(shader.key), "the same shader");
        assert_ne!(shown(&app, a).0, shown(&app, b).0, "its own copy");
        crate::testing::stop(&mut app);
        assert!(until(&mut app, |app| shown(app, a).0 == shown(app, b).0), "shared again at Stop");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plain material turned into blocks is drawn as it was.
    #[test]
    fn a_plain_material_with_blocks_is_drawn_as_it_was() {
        let brick = MaterialAsset {
            colour: [0.5, 0.25, 1.0, 0.5],
            texture: Some("brick.png".into()),
            tiling: [2.0, 2.0],
            scroll: [0.5, 0.0],
            blend: Blend::SeeThrough,
            roughness: 0.3,
            parameters: BTreeMap::from([(MaterialSetting::Colour, "Tint".to_owned()), (MaterialSetting::Tiling, "Repeat".to_owned()), (MaterialSetting::Metal, "Metal".to_owned())]),
            ..default()
        };
        let blocks = brick.with_blocks();
        assert!(blocks.drawn_graph().is_some(), "{:?}", blocks.graph.as_ref().map(|g| g.compile().mistakes));
        assert_eq!((blocks.texture.as_ref(), blocks.tiling, blocks.scroll, blocks.colour), (None, [1.0; 2], [0.0; 2], [1.0; 4]), "now in its blocks");
        assert_eq!((blocks.blend, blocks.roughness), (Blend::SeeThrough, 0.3), "what blocks don't make stays");
        assert_eq!(blocks.textures(), [Some("brick.png".to_owned())]);
        let code = blocks.drawn_graph().unwrap().code;
        assert!(code.contains("out.see_through = b"), "its alpha: {code}");
        // Its colour and tiling blocks' parameters now; metal still its own.
        assert_eq!(blocks.value_of("Tint"), Some(MaterialValue::Colour([0.5, 0.25, 1.0, 0.5])));
        assert_eq!((blocks.value_of("Repeat"), blocks.parameters.get(&MaterialSetting::Metal).map(String::as_str)), (Some(MaterialValue::Pair([2.0; 2])), Some("Metal")));
        // A block's parameter of a setting's parameter's name: a mistake, never reached.
        let mut clash = blocks.clone();
        let graph = clash.graph.as_mut().unwrap();
        let number = graph.add(graph::BlockKind::Number { value: 1.0 }, [0.0; 2]);
        graph.block_mut(number).unwrap().parameter = Some("Metal".into());
        assert!(clash.drawn_graph().is_none() && clash.compiled_graph().unwrap().mistakes[&number][0].contains("\"Metal\" too"));
        let glowing = MaterialAsset { glow: true, ..default() }.with_blocks();
        assert!(!glowing.glow && glowing.drawn_graph().unwrap().code.contains("out.glow = b"), "its glow from its blocks");
        // A glowing one with every parameter (an instance's and game code's to change): none lost.
        let neon = MaterialAsset { parameters: neon().parameters.into_iter().chain([(MaterialSetting::Moves, "Crawl".to_owned())]).collect(), ..neon() };
        let mut blocks = neon.with_blocks();
        assert!(blocks.drawn_graph().is_some(), "{:?}", blocks.graph.as_ref().map(|g| g.compile().mistakes));
        let named: std::collections::BTreeSet<String> = blocks.named_parameters().into_iter().map(|parameter| parameter.name).collect();
        assert_eq!(named, ["Crawl", "Glow", "Picture", "Repeat", "Tint"].map(str::to_owned).into(), "every parameter kept");
        assert_eq!(blocks.value_of("Glow"), Some(MaterialValue::Number(2.0)), "its glow's brightness");
        assert_eq!(blocks.value_of("Picture"), Some(MaterialValue::Texture(String::new())));
        let values = |blocks: &MaterialAsset| blocks.drawn_graph().unwrap().values;
        assert!(values(&blocks).contains(&[2.0, 0.0, 0.0, 0.0]), "drawn twice as bright");
        // Glow 0 (GlowSwitch's turn_off): no glow; a texture, a tiling and a speed set.
        let changes = [
            ("Glow", MaterialValue::Number(0.0)),
            ("Picture", MaterialValue::Texture("tube.png".into())),
            ("Repeat", MaterialValue::Pair([3.0, 1.0])),
            ("Crawl", MaterialValue::Pair([0.5, 0.0])),
        ];
        for (name, value) in changes {
            assert!(blocks.set_value(name, &value), "{name}");
            assert_eq!(blocks.value_of(name), Some(value), "{name}");
        }
        assert!(!values(&blocks).contains(&[2.0, 0.0, 0.0, 0.0]), "its glow's number 0");
        assert_eq!(blocks.textures(), [Some("tube.png".to_owned())]);
        assert!(values(&blocks).contains(&[3.0, 1.0, 0.0, 0.0]) && values(&blocks).contains(&[0.5, 0.0, 0.0, 0.0]));
        // Its Glow a parameter: lit as its colour while that's 0 (as a plain one is, not
        // black), only glowing once it's more; also for one that starts unlit.
        let lit = |blocks: &MaterialAsset| blocks.drawn_graph().unwrap().code.contains("select(colour, vec3<f32>(0.0), glow > 0.0)");
        assert!(lit(&blocks), "{}", blocks.drawn_graph().unwrap().code);
        let unlit = MaterialAsset { parameters: BTreeMap::from([(MaterialSetting::Glow, "Glow".to_owned())]), ..default() }.with_blocks();
        assert!(lit(&unlit) && unlit.value_of("Glow") == Some(MaterialValue::Number(0.0)), "{:?}", unlit.graph);
        // A cut-out with no texture: its colour's alpha cuts it, as a plain one's.
        let cut = MaterialAsset { blend: Blend::CutOut, colour: [1.0, 1.0, 1.0, 0.25], ..default() }.with_blocks();
        assert!(cut.drawn_graph().unwrap().code.contains("out.cut_out = b"), "{}", cut.drawn_graph().unwrap().code);
    }

    /// The material `object`'s shape is drawn with.
    fn surface_of(app: &App, object: Entity) -> NosMaterial {
        let handle = &app.world().get::<MeshMaterial3d<NosMaterial>>(object).unwrap().0;
        app.world().resource::<Assets<NosMaterial>>().get(handle).unwrap().clone()
    }

    /// Game code giving a static object whose light is baked values of its own, and taking
    /// them back, doesn't bake the level's light again (Unreal's dynamic instances never
    /// change what was baked; here each was a bake, in a game a wait): another file in the
    /// slot does (roadmap item 47).
    #[test]
    fn values_of_its_own_on_a_baked_static_object_dont_bake_its_light_again() {
        let dir = folder("baked_values");
        std::fs::write(dir.join("Neon.material.ron"), neon().to_text()).unwrap();
        std::fs::write(dir.join("Blue.material.ron"), MaterialAsset { colour: [0.0, 0.0, 1.0, 1.0], ..default() }.to_text()).unwrap();
        let mut app = app_in(&dir);
        let shape = |file: &str, x: f32| {
            let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(x, 0.0, 0.0)).with_static();
            data.materials.insert(SHAPE_SLOT.into(), file.into());
            data
        };
        let walls = [spawn_object(app.world_mut(), &shape("Neon.material.ron", 0.0)), spawn_object(app.world_mut(), &shape("Neon.material.ron", 2.0))];
        // Blue already made: another object shows it.
        let other = spawn_object(app.world_mut(), &shape("Blue.material.ron", 4.0));
        assert!(until(&mut app, |app| walls.iter().all(|wall| near(shown(app, *wall).1, [1.0, 0.0, 0.0])) && near(shown(app, other).1, [0.0, 0.0, 1.0])));
        assert!(app.world().get::<StaticGeometry>(walls[0]).is_some(), "static");
        let baking = |app: &App| app.world().resource::<BakeCountdown>().0.is_some();
        // Their light baked.
        for wall in walls {
            app.world_mut().entity_mut(wall).insert(LightBaked);
        }
        app.world_mut().resource_mut::<BakeCountdown>().0 = None;

        // Every slot ("") for one, the slot by its name for the other.
        for (wall, slot) in [(walls[0], ""), (walls[1], SHAPE_SLOT)] {
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
            assert!(ctx.rendering().set_material_colour(wall, slot, "Tint", Color::srgb(0.0, 1.0, 0.0)));
            assert!(until(&mut app, |app| near(shown(app, wall).1, [0.0, 1.0, 0.0])));
            assert!(!baking(&app), "values of its own: not baked again ({slot:?})");
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
            assert!(ctx.rendering().set_material_number(wall, slot, "Glow", 0.0));
            assert!(until(&mut app, |app| !surface_of(app, wall).unlit));
            assert!(!baking(&app), "its copy made again with more of them: not either ({slot:?})");
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
            assert!(ctx.rendering().set_material(wall, slot, "Neon.material.ron"));
            assert!(until(&mut app, |app| near(shown(app, wall).1, [1.0, 0.0, 0.0]) && surface_of(app, wall).unlit));
            assert!(!baking(&app), "taken back: the file as it was baked with ({slot:?})");

            // Values again, then straight to another file that's already made: from a copy of
            // Neon to Blue is another look, baked again.
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
            assert!(ctx.rendering().set_material_colour(wall, slot, "Tint", Color::srgb(0.0, 1.0, 0.0)));
            assert!(until(&mut app, |app| near(shown(app, wall).1, [0.0, 1.0, 0.0])));
            assert!(!baking(&app));
            let mut ctx = ActorContext { ecs: app.world_mut(), entity: wall };
            assert!(ctx.rendering().set_material(wall, slot, "Blue.material.ron"));
            assert!(until(&mut app, |app| near(shown(app, wall).1, [0.0, 0.0, 1.0])));
            assert_eq!(shown(&app, wall).0, shown(&app, other).0, "Blue's own material, shared");
            assert!(baking(&app), "from its own values to another file: its light baked again ({slot:?})");
            app.world_mut().resource_mut::<BakeCountdown>().0 = None;
        }

        // From the file to another (no values): baked again too.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: walls[0] };
        assert!(ctx.rendering().set_material(walls[0], "", "Neon.material.ron"));
        assert!(until(&mut app, |app| near(shown(app, walls[0]).1, [1.0, 0.0, 0.0])));
        assert!(baking(&app), "another file: its light baked again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Objects showing an instance follow its parent as that's edited; one given values of
    /// its own by game code shows its own copy, the others untouched, until Stop.
    #[test]
    fn instances_follow_their_parents_and_game_code_changes_one_object() {
        let dir = folder("instances");
        std::fs::write(dir.join("Neon.material.ron"), neon().to_text()).unwrap();
        std::fs::write(dir.join("Green.material.ron"), instance("Neon.material.ron", &[("Tint", MaterialValue::Colour([0.0, 1.0, 0.0, 1.0]))]).to_text()).unwrap();
        std::fs::write(dir.join("A.material.ron"), MaterialAsset::instance_of("B.material.ron").to_text()).unwrap();
        std::fs::write(dir.join("B.material.ron"), MaterialAsset::instance_of("A.material.ron").to_text()).unwrap();
        let mut app = app_in(&dir);
        let shape = |file: &str, x: f32| {
            let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(x, 0.0, 0.0));
            data.materials.insert(SHAPE_SLOT.into(), file.into());
            data
        };
        let a = spawn_object(app.world_mut(), &shape("Green.material.ron", 0.0));
        let b = spawn_object(app.world_mut(), &shape("Green.material.ron", 2.0));
        let red = spawn_object(app.world_mut(), &shape("Neon.material.ron", 4.0));
        spawn_object(app.world_mut(), &shape("A.material.ron", 6.0));
        let plain = spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(8.0, 0.0, 0.0)));
        assert!(until(&mut app, |app| near(shown(app, a).1, [0.0, 1.0, 0.0]) && near(shown(app, red).1, [1.0, 0.0, 0.0])));
        assert!(surface_of(&app, a).unlit, "the parent's glow");
        assert_eq!(shown(&app, a).0, shown(&app, b).0, "one material for all that show the instance");
        assert!(until(&mut app, |app| app.world().resource::<MaterialFiles>().held.get("A.material.ron").is_some_and(|file| app.world().resource::<MaterialFiles>().made.contains_key(&file.id()))), "a loop is made, and ends");

        // The parent edited, as the Material tab does: its instances follow.
        let parent = app.world().resource::<MaterialFiles>().held["Neon.material.ron"].clone();
        app.world_mut().resource_mut::<Assets<MaterialAsset>>().insert(parent.id(), MaterialAsset { tiling: [3.0, 3.0], ..neon() });
        assert!(until(&mut app, |app| surface_of(app, a).tiling == Vec2::splat(3.0)));
        assert!(near(shown(&app, a).1, [0.0, 1.0, 0.0]), "its own value stays");

        // Game code: one object's glow off and its colour changed; the other as it was.
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: a };
        assert!(ctx.rendering().set_material_number(a, "", "Glow", 0.0));
        assert!(ctx.rendering().set_material_colour(a, SHAPE_SLOT, "Tint", Color::srgb(0.0, 0.0, 1.0)));
        assert!(!ctx.rendering().set_material_number(a, "", "Nope", 1.0), "no such parameter");
        assert!(!ctx.rendering().set_material_texture(a, "", "Glow", "a.png"), "not a texture's");
        assert!(!ctx.rendering().set_material_number(plain, "", "Glow", 0.0), "its own material has no parameters");
        assert!(!ctx.rendering().set_material_number(a, "Seat", "Glow", 0.0), "no such slot");
        assert_eq!((ctx.rendering().material_number(a, "", "Glow"), ctx.rendering().material_number(b, "", "Glow")), (0.0, 2.0));
        assert_eq!(ctx.rendering().material_colour(a, "", "Tint"), Color::srgba(0.0, 0.0, 1.0, 1.0));
        assert_eq!(ctx.rendering().material_colour(a, "", "Repeat"), Color::srgba(3.0, 3.0, 0.0, 0.0), "a pair in its first two");
        assert_eq!((ctx.rendering().material_number(a, "", "Nope"), ctx.rendering().material_texture(a, "", "Picture")), (0.0, String::new()));
        assert!(until(&mut app, |app| !surface_of(app, a).unlit && near(shown(app, a).1, [0.0, 0.0, 1.0])));
        assert!(surface_of(&app, b).unlit && near(shown(&app, b).1, [0.0, 1.0, 0.0]), "the other untouched");
        assert_ne!(shown(&app, a).0, shown(&app, b).0, "its own copy");
        let shared = shown(&app, b).0;
        // Its copy follows the file too.
        app.world_mut().resource_mut::<Assets<MaterialAsset>>().insert(parent.id(), MaterialAsset { tiling: [5.0, 5.0], ..neon() });
        assert!(until(&mut app, |app| surface_of(app, a).tiling == Vec2::splat(5.0) && surface_of(app, b).tiling == Vec2::splat(5.0)));
        assert!(!surface_of(&app, a).unlit, "with its own values still");
        // Nothing done each frame while nothing changes.
        let copy = shown(&app, a).0;
        let mut cursor = app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor();
        for _ in 0..10 {
            app.update();
        }
        let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
        assert_eq!(cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { id } if *id == copy || *id == shared)).count(), 0);
        // Nor as another image changes each frame (a video's).
        let video = app.world_mut().resource_mut::<Assets<Image>>().add(Image::default());
        app.update();
        let (scans, mut cursor) = (app.world().resource::<MaterialFiles>().scans, app.world().resource::<Events<AssetEvent<NosMaterial>>>().get_cursor());
        let copied = app.world().entity(a).get_ref::<ValueCopies>().unwrap().last_changed();
        for _ in 0..30 {
            app.world_mut().resource_mut::<Assets<Image>>().get_mut(&video).unwrap().data = Some(vec![0; 4]);
            app.update();
        }
        let events = app.world().resource::<Events<AssetEvent<NosMaterial>>>();
        assert_eq!(cursor.read(events).filter(|event| matches!(event, AssetEvent::Modified { id } if *id == copy || *id == shared)).count(), 0);
        assert_eq!(app.world().resource::<MaterialFiles>().scans, scans, "the objects with slots not looked through");
        assert_eq!(app.world().entity(a).get_ref::<ValueCopies>().unwrap().last_changed(), copied, "its copies not made again");

        // A value set before its file is read: taken as it comes, then drawn with it. The
        // slot given its file again: shared again (Unreal: SetMaterial over a dynamic instance).
        std::fs::write(dir.join("Late.material.ron"), neon().to_text()).unwrap();
        let late = spawn_object(app.world_mut(), &shape("Late.material.ron", 10.0));
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: late };
        assert!(ctx.rendering().set_material_number(late, "", "Glow", 0.0), "not read yet: as it comes");
        assert!(until(&mut app, |app| app.world().get::<MeshMaterial3d<NosMaterial>>(late).is_some_and(|m| app.world().resource::<Assets<NosMaterial>>().get(&m.0).is_some_and(|m| m.base_color.to_srgba().green < 0.1))));
        assert!(!surface_of(&app, late).unlit, "its glow off once read");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: late };
        assert!(ctx.rendering().set_material(late, "", "Late.material.ron"));
        assert!(until(&mut app, |app| surface_of(app, late).unlit), "the file's glow again");
        assert!(app.world().get::<MaterialValues>(late).is_none_or(|values| values.0.is_empty()));

        // Stop: shared again.
        crate::testing::stop(&mut app);
        assert!(until(&mut app, |app| shown(app, a).0 == shared));
        assert!(app.world().get::<MaterialValues>(a).is_none() && app.world().get::<ValueCopies>(a).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

