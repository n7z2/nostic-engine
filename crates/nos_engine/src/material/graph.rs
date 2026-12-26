//! Materials built from blocks joined by lines: textures, UVs and moving UVs, time, vertex
//! colour, the camera's distance and angle, numbers and colours, add / multiply / mix and
//! noise, into an Output with a colour, a glow and how solid it is. Unreal: the Material
//! Editor's graph, its material expressions and main material node.
//!
//! - A [`MaterialGraph`] is part of a material's file ([`super::MaterialAsset::graph`]).
//! - [`MaterialGraph::compile`] turns it into the WGSL function the engine's own shader
//!   calls ([`NosMaterial::graph`](crate::render::NosMaterial::graph)), in either lighting
//!   method, with the PS2's colour levels, dither and fog after it as on any material. What
//!   is wrong (a loop, a colour where a UV goes) is said on the block it's on, and the
//!   material is then drawn without its blocks.
//! - The shader depends only on which blocks there are and how they're joined: the values
//!   of numbers, colours, tiling, speeds and noise sizes are given to it as it's drawn
//!   ([`Compiled::values`]), so changing one changes nothing to compile, and a number,
//!   colour or texture marked as a parameter is changed by instances and game code as a
//!   setting's is (Unreal: scalar, vector and texture parameters).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The most textures one material's blocks can read (the first is the material's own).
pub const MOST_TEXTURES: usize = 3;

/// The most blocks with values (numbers, colours, UVs, moving UVs, noise) one material's
/// blocks can have.
pub const MOST_VALUES: usize = 16;

/// The name of the WGSL function [`MaterialGraph::compile`] writes, which the engine's
/// shader calls with its fragment's input.
pub const SURFACE_FUNCTION: &str = "nos_graph_surface";

/// The blocks of a material and the lines that join them. Unreal: a Material's graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialGraph {
    pub blocks: Vec<Block>,
    pub lines: Vec<Line>,
}

/// A block of a material's graph. Unreal: a material expression (a node).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    /// Its own number in the graph, which lines name it by.
    pub id: u32,
    pub kind: BlockKind,
    /// Where its top left corner is in the graph, in points.
    #[serde(default)]
    pub at: [f32; 2],
    /// A number, colour or texture's name as a parameter, which instances and game code
    /// change it by (`rendering.set_material_number`, `_colour`, `_texture`); none for a
    /// value of its own. Unreal: a Scalar, Vector or Texture Parameter's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameter: Option<String>,
}

/// A line from one block's output to another's input. Unreal: a connection between pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// The block it comes from, and which of its outputs (0 the first).
    pub from: u32,
    #[serde(default)]
    pub output: usize,
    /// The block it goes into, and which of its inputs (0 the first).
    pub to: u32,
    #[serde(default)]
    pub input: usize,
}

/// What a block does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BlockKind {
    /// What the material is: its colour, its glow, how solid it is where it's see-through
    /// or added, and where it's cut out. One in each graph. Unreal: the main material node
    /// (Base Color, Emissive Color, Opacity, Opacity Mask).
    Output,
    /// A texture at a UV (the mesh's own if none goes in): its colour and alpha. Unreal:
    /// Texture Sample.
    Texture {
        /// A path in `assets/`; none shows white.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    /// The mesh's UVs (with the material's and object's own tiling and movement), times
    /// `tiling`. Unreal: Texture Coordinate.
    Uv { tiling: [f32; 2] },
    /// A UV moving by `speed` (UVs a second): water, smoke, static. Unreal: Panner.
    MovingUv { speed: [f32; 2] },
    /// Seconds since the game started (back to 0 each hour). Unreal: Time.
    Time,
    /// The mesh's painted vertex colour and its alpha. Unreal: Vertex Color.
    VertexColour,
    /// How far the camera is, in metres. Unreal: Pixel Depth, or the distance to Camera
    /// Position.
    CameraDistance,
    /// How squarely the surface faces the camera: 1 head on, 0 side on. Unreal: the dot of
    /// Camera Vector and Pixel Normal (one minus Fresnel).
    Facing,
    /// A number. Unreal: Constant, Scalar Parameter.
    Number { value: f32 },
    /// A colour (sRGB) and its alpha. Unreal: Constant4Vector, Vector Parameter.
    Colour { value: [f32; 4] },
    /// A plus B. Unreal: Add.
    Add,
    /// A times B. Unreal: Multiply.
    Multiply,
    /// From A to B as Alpha goes from 0 to 1. Unreal: Lerp (Linear Interpolate).
    Mix,
    /// Soft random clouds, 0 to 1, across a UV (or a number, with time), `scale` blobs to a
    /// UV. Unreal: Noise.
    Noise { scale: f32 },
}

/// What goes along a line: one number, two (a UV) or three (a colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Width {
    Number = 1,
    Uv = 2,
    Colour = 3,
}

impl Width {
    fn wgsl(self) -> &'static str {
        match self {
            Self::Number => "f32",
            Self::Uv => "vec2<f32>",
            Self::Colour => "vec3<f32>",
        }
    }

    /// Its name in a mistake.
    pub fn said(self) -> &'static str {
        match self {
            Self::Number => "a number",
            Self::Uv => "a UV (two numbers)",
            Self::Colour => "a colour",
        }
    }
}

/// What an input takes when no line goes into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unjoined {
    Value(f32),
    /// The mesh's UVs.
    MeshUv,
}

/// An input of a block: its name, what it takes (`None`: any, as its other inputs) and
/// what it is with no line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input {
    pub name: &'static str,
    pub width: Option<Width>,
    pub unjoined: Unjoined,
}

const fn input(name: &'static str, width: Option<Width>, unjoined: Unjoined) -> Input {
    Input { name, width, unjoined }
}

/// Which group a block is listed in, and the colour of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockGroup {
    Output,
    /// What a surface is given: textures, UVs, time, the camera.
    Inputs,
    /// Numbers and colours.
    Values,
    /// Add, multiply, mix, noise.
    Maths,
}

impl BlockKind {
    /// One of each kind that can be added, in the order they're listed.
    pub fn every_new() -> Vec<Self> {
        vec![
            Self::Texture { file: None },
            Self::Uv { tiling: [1.0; 2] },
            Self::MovingUv { speed: [0.1, 0.0] },
            Self::Time,
            Self::VertexColour,
            Self::CameraDistance,
            Self::Facing,
            Self::Number { value: 1.0 },
            Self::Colour { value: [1.0; 4] },
            Self::Add,
            Self::Multiply,
            Self::Mix,
            Self::Noise { scale: 4.0 },
        ]
    }

    /// Its name in the editor.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Output => "Output",
            Self::Texture { .. } => "Texture",
            Self::Uv { .. } => "UV",
            Self::MovingUv { .. } => "Moving UV",
            Self::Time => "Time",
            Self::VertexColour => "Vertex Colour",
            Self::CameraDistance => "Camera Distance",
            Self::Facing => "Facing Camera",
            Self::Number { .. } => "Number",
            Self::Colour { .. } => "Colour",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Mix => "Mix",
            Self::Noise { .. } => "Noise",
        }
    }

    /// What it does, for a tooltip.
    pub fn about(&self) -> &'static str {
        match self {
            Self::Output => "What the material is: its colour (lit), its glow (added, whatever the light), how solid it is where it's \
                see-through or added, and where it's cut out (under a half: nothing)",
            Self::Texture { .. } => "A texture's colour and alpha at a UV (the mesh's own if none goes in)",
            Self::Uv { .. } => "The mesh's UVs, times its tiling",
            Self::MovingUv { .. } => "A UV moving by its speed, in UVs a second: water, smoke, static",
            Self::Time => "Seconds since the game started (back to 0 each hour)",
            Self::VertexColour => "The colour painted on the mesh's corners, and its alpha",
            Self::CameraDistance => "How far the camera is, in metres",
            Self::Facing => "How squarely the surface faces the camera: 1 head on, 0 side on",
            Self::Number { .. } => "A number; as a parameter, its instances and game code can change it",
            Self::Colour { .. } => "A colour and its alpha; as a parameter, its instances and game code can change it",
            Self::Add => "A plus B",
            Self::Multiply => "A times B",
            Self::Mix => "From A to B as Alpha goes from 0 to 1",
            Self::Noise { .. } => "Soft random clouds from 0 to 1 across a UV; a number (Time) makes it flicker",
        }
    }

    pub fn group(&self) -> BlockGroup {
        match self {
            Self::Output => BlockGroup::Output,
            Self::Number { .. } | Self::Colour { .. } => BlockGroup::Values,
            Self::Add | Self::Multiply | Self::Mix | Self::Noise { .. } => BlockGroup::Maths,
            _ => BlockGroup::Inputs,
        }
    }

    /// What goes into it.
    pub fn inputs(&self) -> &'static [Input] {
        use Unjoined::{MeshUv, Value};
        const OUTPUT: [Input; 4] = [
            input("Colour", Some(Width::Colour), Value(0.0)),
            input("Glow", Some(Width::Colour), Value(0.0)),
            input("See-through", Some(Width::Number), Value(1.0)),
            input("Cut-out", Some(Width::Number), Value(1.0)),
        ];
        const UV: [Input; 1] = [input("UV", Some(Width::Uv), MeshUv)];
        const ADD: [Input; 2] = [input("A", None, Value(0.0)), input("B", None, Value(0.0))];
        const MULTIPLY: [Input; 2] = [input("A", None, Value(1.0)), input("B", None, Value(1.0))];
        const MIX: [Input; 3] = [input("A", None, Value(0.0)), input("B", None, Value(1.0)), input("Alpha", None, Value(0.5))];
        match self {
            Self::Output => &OUTPUT,
            Self::Texture { .. } | Self::MovingUv { .. } | Self::Noise { .. } => &UV,
            Self::Add => &ADD,
            Self::Multiply => &MULTIPLY,
            Self::Mix => &MIX,
            _ => &[],
        }
    }

    /// What comes out of it, with what each is when its inputs are of `width` (for those
    /// whose output is as wide as what goes in).
    pub fn outputs(&self) -> &'static [(&'static str, Width)] {
        const COLOUR: [(&str, Width); 2] = [("Colour", Width::Colour), ("Alpha", Width::Number)];
        const NUMBER: [(&str, Width); 1] = [("", Width::Number)];
        const UV: [(&str, Width); 1] = [("", Width::Uv)];
        match self {
            Self::Output => &[],
            Self::Texture { .. } | Self::VertexColour | Self::Colour { .. } => &COLOUR,
            Self::Uv { .. } | Self::MovingUv { .. } => &UV,
            // (Add, Multiply and Mix: as wide as what goes in; said by `compile`.)
            _ => &NUMBER,
        }
    }

    /// Whether it can be a parameter: a number, colour, texture, or a UV's tiling or a Moving
    /// UV's speed (a pair).
    pub fn takes_parameter(&self) -> bool {
        matches!(self, Self::Number { .. } | Self::Colour { .. } | Self::Texture { .. } | Self::Uv { .. } | Self::MovingUv { .. })
    }

    /// Its value, as a parameter's.
    pub fn value(&self) -> Option<super::MaterialValue> {
        use super::MaterialValue as V;
        match self {
            Self::Number { value } => Some(V::Number(*value)),
            Self::Colour { value } => Some(V::Colour(*value)),
            Self::Texture { file } => Some(V::Texture(file.clone().unwrap_or_default())),
            Self::Uv { tiling: pair } | Self::MovingUv { speed: pair } => Some(V::Pair(*pair)),
            _ => None,
        }
    }

    /// Sets its value as a parameter's: false if it isn't of the kind it takes.
    pub fn set_value(&mut self, value: &super::MaterialValue) -> bool {
        use super::MaterialValue as V;
        match (self, value) {
            (Self::Number { value }, V::Number(number)) => *value = *number,
            (Self::Colour { value }, V::Colour(colour)) => *value = *colour,
            (Self::Texture { file }, V::Texture(path)) => *file = Some(path.trim().replace('\\', "/")).filter(|path| !path.is_empty()),
            // A colour's first two numbers stand for a pair, as for a setting's.
            (Self::Uv { tiling: pair } | Self::MovingUv { speed: pair }, V::Pair(given) | V::Colour([given @ .., _, _])) => *pair = *given,
            _ => return false,
        }
        true
    }

    /// The numbers it gives the shader as it's drawn, if any (a colour's linear).
    fn uniform(&self) -> Option<[f32; 4]> {
        match self {
            Self::Number { value } => Some([*value, 0.0, 0.0, 0.0]),
            Self::Colour { value: [r, g, b, a] } => {
                let linear = bevy::color::Color::srgba(*r, *g, *b, *a).to_linear();
                Some([linear.red, linear.green, linear.blue, linear.alpha])
            }
            Self::Uv { tiling: [x, y] } => Some([*x, *y, 0.0, 0.0]),
            Self::MovingUv { speed: [x, y] } => Some([*x, *y, 0.0, 0.0]),
            Self::Noise { scale } => Some([*scale, 0.0, 0.0, 0.0]),
            _ => None,
        }
    }
}

/// A graph as the shader draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compiled {
    /// The WGSL function [`SURFACE_FUNCTION`], which the engine's shader calls.
    pub code: String,
    /// The same for the same code: which shader it is.
    pub key: u64,
    /// What its blocks with values give the shader, in the order it reads them.
    pub values: [[f32; 4]; MOST_VALUES],
    /// The textures it reads, in the order it reads them (none: white).
    pub textures: Vec<Option<String>>,
    /// What's wrong, by block. With any, it isn't drawn from its blocks.
    pub mistakes: BTreeMap<u32, Vec<String>>,
    /// What's wrong with it as a whole (no Output).
    pub trouble: Vec<String>,
}

impl Compiled {
    /// Whether it can be drawn: nothing is wrong.
    pub fn is_usable(&self) -> bool {
        self.mistakes.is_empty() && self.trouble.is_empty()
    }
}

/// An output of a block, as the shader has it: its WGSL and its width.
#[derive(Clone, Debug)]
struct Value {
    code: String,
    width: Width,
}

/// `code` of `from` as `to`: a number goes into anything, as all of it.
fn fit(value: &Value, to: Width) -> Option<String> {
    match (value.width, to) {
        (from, to) if from == to => Some(value.code.clone()),
        (Width::Number, to) => Some(format!("{}({})", to.wgsl(), value.code)),
        _ => None,
    }
}

impl MaterialGraph {
    /// A graph drawn as a plain material would be: `texture` (if any) times `colour` into
    /// the Output's colour, or its glow if it `glows`; repeating `tiling` times and moving
    /// by `moves`. What the Material tab's Use Blocks starts with.
    pub fn from_settings(colour: [f32; 4], texture: Option<String>, tiling: [f32; 2], moves: [f32; 2], glows: bool) -> Self {
        let mut graph = Self { blocks: vec![Block { id: 0, kind: BlockKind::Output, at: [520.0, 40.0], parameter: None }], lines: Vec::new() };
        let into = if glows { 1 } else { 0 };
        let colour_block = graph.add(BlockKind::Colour { value: colour }, [40.0, 230.0]);
        let Some(texture) = texture else {
            graph.join(colour_block, 0, 0, into);
            return graph;
        };
        let texture_block = graph.add(BlockKind::Texture { file: Some(texture) }, [200.0, 40.0]);
        let times = graph.add(BlockKind::Multiply, [360.0, 120.0]);
        graph.join(texture_block, 0, times, 0);
        graph.join(colour_block, 0, times, 1);
        graph.join(times, 0, 0, into);
        if tiling != [1.0; 2] || moves != [0.0; 2] {
            let uv = graph.add(BlockKind::Uv { tiling }, [-160.0, 40.0]);
            let mut last = uv;
            if moves != [0.0; 2] {
                last = graph.add(BlockKind::MovingUv { speed: moves }, [20.0, 40.0]);
                graph.join(uv, 0, last, 0);
                graph.blocks.iter_mut().find(|block| block.id == texture_block).into_iter().for_each(|block| block.at = [200.0, 60.0]);
            }
            graph.join(last, 0, texture_block, 0);
        }
        graph
    }

    /// Adds a block of `kind` with its top left at `at`: its id.
    pub fn add(&mut self, kind: BlockKind, at: [f32; 2]) -> u32 {
        let id = self.blocks.iter().map(|block| block.id + 1).max().unwrap_or(0);
        self.blocks.push(Block { id, kind, at, parameter: None });
        id
    }

    /// Joins `from`'s output `output` to `to`'s input `input`, in place of what went into it.
    /// Unreal: making a connection.
    pub fn join(&mut self, from: u32, output: usize, to: u32, input: usize) {
        self.lines.retain(|line| !(line.to == to && line.input == input));
        self.lines.push(Line { from, output, to, input });
    }

    /// Takes away a block and its lines; the Output stays.
    pub fn remove(&mut self, id: u32) {
        if self.block(id).is_some_and(|block| block.kind == BlockKind::Output) {
            return;
        }
        self.blocks.retain(|block| block.id != id);
        self.lines.retain(|line| line.from != id && line.to != id);
    }

    pub fn block(&self, id: u32) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    pub fn block_mut(&mut self, id: u32) -> Option<&mut Block> {
        self.blocks.iter_mut().find(|block| block.id == id)
    }

    /// The textures it uses, for moving and renaming them with their files.
    pub fn files_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.blocks.iter_mut().filter_map(|block| match &mut block.kind {
            BlockKind::Texture { file: Some(file) } if !file.is_empty() => Some(file),
            _ => None,
        })
    }

    /// The blocks that are parameters, and their names: those with a name.
    pub fn parameters(&self) -> impl Iterator<Item = (&str, &Block)> {
        self.blocks.iter().filter(|block| block.kind.takes_parameter()).filter_map(|block| Some((block.parameter.as_deref()?.trim(), block)).filter(|(name, _)| !name.is_empty()))
    }

    /// Its parameter `name`'s value: the first block's of that name.
    pub fn value_of(&self, name: &str) -> Option<super::MaterialValue> {
        self.parameters().find(|(named, _)| *named == name).and_then(|(_, block)| block.kind.value())
    }

    /// Sets every block that's the parameter `name` (of the kind `value` is) to it: false
    /// if none is.
    pub fn set_value(&mut self, name: &str, value: &super::MaterialValue) -> bool {
        let mut set = false;
        for block in self.blocks.iter_mut().filter(|block| block.kind.takes_parameter() && block.parameter.as_deref().map(str::trim) == Some(name)) {
            set |= block.kind.set_value(value);
        }
        set
    }

    /// The shader its blocks make, what they give it, and what's wrong. Only what reaches
    /// the Output counts; a parameter's name is checked on every block.
    pub fn compile(&self) -> Compiled {
        let mut compiled = Compiled::default();
        fn mistake(compiled: &mut Compiled, id: u32, text: String) {
            compiled.mistakes.entry(id).or_default().push(text);
        }
        let outputs: Vec<usize> = (0..self.blocks.len()).filter(|&at| self.blocks[at].kind == BlockKind::Output).collect();
        for &other in outputs.iter().skip(1) {
            mistake(&mut compiled, self.blocks[other].id, "Only one Output is used: this one isn't".into());
        }
        let Some(&output) = outputs.first() else {
            compiled.trouble.push("It has no Output block".into());
            return compiled;
        };
        // What goes into each input of each block: the block and output it comes from.
        let at_id: BTreeMap<u32, usize> = self.blocks.iter().enumerate().map(|(at, block)| (block.id, at)).collect();
        let mut into: Vec<Vec<Option<(usize, usize)>>> = self.blocks.iter().map(|block| vec![None; block.kind.inputs().len()]).collect();
        for line in &self.lines {
            let (Some(&from), Some(&to)) = (at_id.get(&line.from), at_id.get(&line.to)) else { continue };
            // (Add, Multiply and Mix have one output whatever its width.)
            let outputs = self.blocks[from].kind.outputs().len();
            if line.output < outputs && line.input < into[to].len() {
                into[to][line.input] = Some((from, line.output));
            }
        }
        // Those reaching the Output, each after what goes into it.
        let mut order = Vec::new();
        let mut state = vec![0u8; self.blocks.len()];
        let mut looping = Vec::new();
        visit(output, &into, &mut state, &mut order, &mut looping);
        for at in looping {
            mistake(&mut compiled, self.blocks[at].id, "Makes a loop: what it gives comes back into it".into());
        }
        // Parameters: a name, one kind to a name.
        let mut kinds: BTreeMap<&str, Vec<&Block>> = BTreeMap::new();
        for block in self.blocks.iter().filter(|block| block.kind.takes_parameter()) {
            match block.parameter.as_deref().map(str::trim) {
                Some("") => mistake(&mut compiled, block.id, "A parameter needs a name".into()),
                Some(name) => kinds.entry(name).or_default().push(block),
                None => {}
            }
        }
        for (name, blocks) in kinds {
            if blocks.iter().any(|block| std::mem::discriminant(&block.kind) != std::mem::discriminant(&blocks[0].kind)) {
                for block in blocks {
                    mistake(&mut compiled, block.id, format!("Another block's parameter \"{name}\" is of another kind"));
                }
            }
        }

        // Each block's outputs, as the shader has them.
        let mut lines: Vec<String> = Vec::new();
        let mut made: Vec<Vec<Value>> = vec![Vec::new(); self.blocks.len()];
        let (mut values, mut textures) = (0usize, 0usize);
        for &at in &order {
            let block = &self.blocks[at];
            let name = format!("b{}", block.id);
            let given: Vec<Option<Value>> = into[at].iter().map(|from| from.and_then(|(from, output)| made[from].get(output).cloned())).collect();
            let mut wrong = Vec::new();
            // An input as `width`, or what it is with no line.
            let take = |nth: usize, width: Width, wrong: &mut Vec<String>| -> String {
                let spec = block.kind.inputs()[nth];
                match &given[nth] {
                    Some(value) => fit(value, width).unwrap_or_else(|| {
                        wrong.push(format!("Its {} takes {}, not {}", spec.name, width.said(), value.width.said()));
                        default_of(spec.unjoined, width)
                    }),
                    None => default_of(spec.unjoined, width),
                }
            };
            let uniform = block.kind.uniform().map(|numbers| {
                let slot = values;
                if slot < MOST_VALUES {
                    compiled.values[slot] = numbers;
                }
                values += 1;
                (slot, format!("graph.values[{slot}]"))
            });
            if let Some((slot, _)) = &uniform {
                if *slot >= MOST_VALUES {
                    wrong.push(format!("One material's blocks can have {MOST_VALUES} values (numbers, colours, UVs, noise) at most: this is the {}th", slot + 1));
                }
            }
            let values_at = uniform.map(|(_, code)| code).unwrap_or_default();
            let outputs = match &block.kind {
                BlockKind::Output => {
                    let colour = take(0, Width::Colour, &mut wrong);
                    let glow = take(1, Width::Colour, &mut wrong);
                    let see_through = take(2, Width::Number, &mut wrong);
                    let cut_out = take(3, Width::Number, &mut wrong);
                    lines.push(format!("    out.colour = {colour};\n    out.glow = {glow};\n    out.see_through = {see_through};\n    out.cut_out = {cut_out};"));
                    Vec::new()
                }
                BlockKind::Texture { file } => {
                    let slot = textures;
                    textures += 1;
                    if slot >= MOST_TEXTURES {
                        wrong.push(format!("One material can read {MOST_TEXTURES} textures at most: this is the {}th", slot + 1));
                    } else {
                        compiled.textures.push(file.clone().filter(|file| !file.trim().is_empty()));
                    }
                    let uv = take(0, Width::Uv, &mut wrong);
                    // Where the engine binds them (`NosMaterial`: a model's maps' places).
                    let texture = ["base_texture", "normal_texture", "metallic_roughness_texture"].get(slot).unwrap_or(&"base_texture");
                    lines.push(format!("    let {name} = textureSample({texture}, base_sampler, {uv});"));
                    four(&name)
                }
                BlockKind::Uv { .. } => {
                    lines.push(format!("    let {name} = in.uv * {values_at}.xy;"));
                    vec![Value { code: name, width: Width::Uv }]
                }
                BlockKind::MovingUv { .. } => {
                    let uv = take(0, Width::Uv, &mut wrong);
                    // Not wrapped to 0–1: what it feeds (noise) needn't repeat each 1 (Bevy's time
                    // itself wraps each hour).
                    lines.push(format!("    let {name} = {uv} + {values_at}.xy * globals.time;"));
                    vec![Value { code: name, width: Width::Uv }]
                }
                BlockKind::Time => vec![Value { code: "globals.time".into(), width: Width::Number }],
                BlockKind::VertexColour => {
                    lines.push(format!("    let {name} = in.graph_colour;"));
                    four(&name)
                }
                BlockKind::CameraDistance => {
                    lines.push(format!("    let {name} = distance(view.world_position, in.world_position);"));
                    vec![Value { code: name, width: Width::Number }]
                }
                BlockKind::Facing => {
                    lines.push(format!("    let {name} = clamp(abs(dot(normalize(in.normal), normalize(view.world_position - in.world_position))), 0.0, 1.0);"));
                    vec![Value { code: name, width: Width::Number }]
                }
                BlockKind::Number { .. } => {
                    lines.push(format!("    let {name} = {values_at}.x;"));
                    vec![Value { code: name, width: Width::Number }]
                }
                BlockKind::Colour { .. } => {
                    lines.push(format!("    let {name} = {values_at};"));
                    four(&name)
                }
                BlockKind::Add | BlockKind::Multiply | BlockKind::Mix => {
                    let widths: Vec<Width> = given.iter().take(2).map(|value| value.as_ref().map_or(Width::Number, |value| value.width)).collect();
                    let width = match (widths[0], widths[1]) {
                        (a, b) if a == b => a,
                        (Width::Number, b) => b,
                        (a, Width::Number) => a,
                        (a, b) => {
                            wrong.push(format!("Its A and B don't go together: {} and {}", a.said(), b.said()));
                            a.max(b)
                        }
                    };
                    let (a, b) = (take(0, width, &mut wrong), take(1, width, &mut wrong));
                    let code = match &block.kind {
                        BlockKind::Add => format!("{a} + {b}"),
                        BlockKind::Multiply => format!("{a} * {b}"),
                        _ => {
                            let alpha = take(2, width, &mut wrong);
                            format!("mix({a}, {b}, {alpha})")
                        }
                    };
                    lines.push(format!("    let {name}: {} = {code};", width.wgsl()));
                    vec![Value { code: name, width }]
                }
                BlockKind::Noise { .. } => {
                    let uv = take(0, Width::Uv, &mut wrong);
                    lines.push(format!("    let {name} = nos_noise({uv} * {values_at}.x);"));
                    vec![Value { code: name, width: Width::Number }]
                }
            };
            made[at] = outputs;
            for text in wrong {
                mistake(&mut compiled, block.id, text);
            }
        }
        let body = lines.join("\n");
        compiled.code = format!("fn {SURFACE_FUNCTION}(in: NosVertexOutput) -> NosGraphSurface {{\n    var out: NosGraphSurface;\n{body}\n    return out;\n}}\n");
        compiled.key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            compiled.code.hash(&mut hasher);
            // Never 0: that's no graph.
            hasher.finish().max(1)
        };
        compiled
    }
}

/// The two outputs of a block whose result is a colour and its alpha (`name`, a `vec4`).
fn four(name: &str) -> Vec<Value> {
    vec![Value { code: format!("{name}.rgb"), width: Width::Colour }, Value { code: format!("{name}.a"), width: Width::Number }]
}

/// What an input with no line is, as `width`.
fn default_of(unjoined: Unjoined, width: Width) -> String {
    match unjoined {
        Unjoined::MeshUv => fit(&Value { code: "in.uv".into(), width: Width::Uv }, width).unwrap_or_else(|| format!("{}(0.0)", width.wgsl())),
        Unjoined::Value(value) => {
            let number = format!("{value:?}");
            match width {
                Width::Number => number,
                other => format!("{}({number})", other.wgsl()),
            }
        }
    }
}

/// Puts `at` in `order` after what goes into it (depth first); a block met again on its
/// own way down is in a loop, said in `looping`. `state`: 0 not yet, 1 on the way, 2 done.
fn visit(at: usize, into: &[Vec<Option<(usize, usize)>>], state: &mut [u8], order: &mut Vec<usize>, looping: &mut Vec<usize>) {
    state[at] = 1;
    for (from, _) in into[at].iter().flatten() {
        match state[*from] {
            0 => visit(*from, into, state, order, looping),
            1 => {
                if !looping.contains(from) {
                    looping.push(*from);
                }
            }
            _ => {}
        }
    }
    state[at] = 2;
    order.push(at);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::MaterialValue;

    /// The engine's shader's own declarations a graph uses (between its markers), with the
    /// rest of what it reads as the engine's shader has it, and `code`: checked by naga as
    /// the graphics card's compiler would.
    fn validate(code: &str) -> Result<(), String> {
        let shader = include_str!("../render/nos_vertex_lit.wgsl");
        let between = |from: &str, to: &str| {
            let start = shader.find(from).unwrap_or_else(|| panic!("{from} in nos_vertex_lit.wgsl")) + from.len();
            shader[start..start + shader[start..].find(to).unwrap()].to_owned()
        };
        let declared = between("// GRAPH INPUTS START", "// GRAPH INPUTS END");
        let stub = "
            struct NosVertexOutput {
                @builtin(position) clip_position: vec4<f32>,
                @location(0) uv: vec2<f32>,
                @location(3) world_position: vec3<f32>,
                @location(4) normal: vec3<f32>,
                @location(13) graph_colour: vec4<f32>,
            };
            struct View { world_position: vec3<f32> };
            struct Globals { time: f32 };
            @group(0) @binding(0) var<uniform> view: View;
            @group(0) @binding(1) var<uniform> globals: Globals;
            @group(2) @binding(101) var base_texture: texture_2d<f32>;
            @group(2) @binding(102) var base_sampler: sampler;
            @group(2) @binding(103) var normal_texture: texture_2d<f32>;
            @group(2) @binding(105) var metallic_roughness_texture: texture_2d<f32>;
        ";
        let entry = "@fragment fn fragment(in: NosVertexOutput) -> @location(0) vec4<f32> {
            let surface = nos_graph_surface(in);
            return vec4<f32>(surface.colour + surface.glow, surface.see_through * surface.cut_out);
        }";
        let source = format!("{stub}\n{declared}\n{code}\n{entry}");
        let module = naga::front::wgsl::parse_str(&source).map_err(|e| format!("{}\n{source}", e.emit_to_string(&source)))?;
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .map_err(|e| format!("{e:?}\n{source}"))?;
        Ok(())
    }

    /// A graph of every kind of block, joined.
    fn every_block() -> MaterialGraph {
        let mut graph = MaterialGraph { blocks: vec![Block { id: 0, kind: BlockKind::Output, at: [0.0; 2], parameter: None }], lines: Vec::new() };
        let uv = graph.add(BlockKind::Uv { tiling: [2.0, 3.0] }, [0.0; 2]);
        let moving = graph.add(BlockKind::MovingUv { speed: [0.5, 0.0] }, [0.0; 2]);
        let texture = graph.add(BlockKind::Texture { file: Some("a.png".into()) }, [0.0; 2]);
        let second = graph.add(BlockKind::Texture { file: None }, [0.0; 2]);
        let noise = graph.add(BlockKind::Noise { scale: 8.0 }, [0.0; 2]);
        let time = graph.add(BlockKind::Time, [0.0; 2]);
        let flicker = graph.add(BlockKind::Noise { scale: 3.0 }, [0.0; 2]);
        let vertex = graph.add(BlockKind::VertexColour, [0.0; 2]);
        let distance = graph.add(BlockKind::CameraDistance, [0.0; 2]);
        let facing = graph.add(BlockKind::Facing, [0.0; 2]);
        let number = graph.add(BlockKind::Number { value: 0.25 }, [0.0; 2]);
        let colour = graph.add(BlockKind::Colour { value: [1.0, 0.5, 0.0, 1.0] }, [0.0; 2]);
        let add = graph.add(BlockKind::Add, [0.0; 2]);
        let times = graph.add(BlockKind::Multiply, [0.0; 2]);
        let mix = graph.add(BlockKind::Mix, [0.0; 2]);
        let glow = graph.add(BlockKind::Multiply, [0.0; 2]);
        graph.join(uv, 0, moving, 0);
        graph.join(moving, 0, texture, 0);
        graph.join(uv, 0, noise, 0);
        graph.join(time, 0, flicker, 0);
        graph.join(texture, 0, times, 0);
        graph.join(vertex, 0, times, 1);
        graph.join(times, 0, mix, 0);
        graph.join(colour, 0, mix, 1);
        graph.join(noise, 0, mix, 2);
        graph.join(mix, 0, add, 0);
        graph.join(second, 0, add, 1);
        graph.join(add, 0, 0, 0);
        graph.join(colour, 0, glow, 0);
        graph.join(flicker, 0, glow, 1);
        graph.join(glow, 0, 0, 1);
        graph.join(texture, 1, 0, 2);
        let cut = graph.add(BlockKind::Multiply, [0.0; 2]);
        graph.join(distance, 0, cut, 0);
        graph.join(facing, 0, cut, 1);
        graph.join(cut, 0, 0, 3);
        graph.join(number, 0, flicker, 0);
        graph.join(time, 0, flicker, 0);
        graph
    }

    #[test]
    fn every_block_joined_makes_a_shader_the_graphics_card_takes() {
        let graph = every_block();
        let compiled = graph.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate(&compiled.code).unwrap();
        assert_eq!(compiled.textures, [Some("a.png".to_owned()), None], "two textures, the second with none: white");
        assert!(compiled.code.contains("textureSample(base_texture") && compiled.code.contains("textureSample(normal_texture"), "{}", compiled.code);
        // Its values: as the blocks reached, a colour linear.
        assert!(compiled.values.contains(&[2.0, 3.0, 0.0, 0.0]) && compiled.values.contains(&[8.0, 0.0, 0.0, 0.0]));
        let orange = compiled.values.iter().find(|v| v[0] == 1.0 && v[3] == 1.0).unwrap();
        assert!((orange[1] - 0.214).abs() < 0.01, "sRGB 0.5 is linear 0.214: {orange:?}");
        // The number left unjoined isn't read.
        assert!(!compiled.values.contains(&[0.25, 0.0, 0.0, 0.0]));
        // Each kind's on its own, joined to the Output, makes a shader too.
        for kind in BlockKind::every_new() {
            for output in 0..kind.outputs().len() {
                for input in 0..4 {
                    let mut one = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
                    one.lines.clear();
                    let id = one.add(kind.clone(), [0.0; 2]);
                    one.join(id, output, 0, input);
                    let compiled = one.compile();
                    let width = kind.outputs()[output].1;
                    let fits = if input < 2 { width != Width::Uv } else { width == Width::Number };
                    assert_eq!(compiled.is_usable(), fits, "{kind:?} {output} into {input}: {:?}", compiled.mistakes);
                    if fits {
                        validate(&compiled.code).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
                    }
                }
            }
        }
    }

    #[test]
    fn values_change_nothing_to_compile_but_joining_does() {
        let graph = every_block();
        let mut other = graph.clone();
        for block in &mut other.blocks {
            match &mut block.kind {
                BlockKind::Number { value } => *value = 9.0,
                BlockKind::Colour { value } => *value = [0.0, 0.0, 1.0, 0.5],
                BlockKind::Noise { scale } => *scale = 1.0,
                BlockKind::MovingUv { speed } => *speed = [-1.0, 1.0],
                _ => {}
            }
            block.at = [100.0, 100.0];
        }
        let (a, b) = (graph.compile(), other.compile());
        assert_eq!((&a.code, a.key), (&b.code, b.key), "the same shader");
        assert_ne!(a.values, b.values, "other values");
        let mut joined = graph.clone();
        let time = joined.blocks.iter().find(|b| b.kind == BlockKind::Time).unwrap().id;
        joined.join(time, 0, 0, 2);
        assert_ne!(joined.compile().key, a.key, "another shader");
        assert_ne!(a.key, 0);
    }

    #[test]
    fn mistakes_are_said_on_their_blocks_and_it_is_then_not_drawn_from_them() {
        // A colour into a UV.
        let mut graph = MaterialGraph::from_settings([1.0; 4], Some("a.png".into()), [1.0; 2], [0.0; 2], false);
        let texture = graph.blocks.iter().find(|b| matches!(b.kind, BlockKind::Texture { .. })).unwrap().id;
        let colour = graph.blocks.iter().find(|b| matches!(b.kind, BlockKind::Colour { .. })).unwrap().id;
        graph.join(colour, 0, texture, 0);
        let compiled = graph.compile();
        assert!(!compiled.is_usable());
        assert_eq!(compiled.mistakes[&texture], ["Its UV takes a UV (two numbers), not a colour"]);
        // A UV and a colour added.
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        let uv = graph.add(BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]);
        let add = graph.add(BlockKind::Add, [0.0; 2]);
        graph.join(uv, 0, add, 0);
        graph.join(colour_of(&graph), 0, add, 1);
        graph.join(add, 0, 0, 0);
        assert_eq!(graph.compile().mistakes[&add][0], "Its A and B don't go together: a UV (two numbers) and a colour");
        // A colour into See-through.
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        graph.join(colour_of(&graph), 0, 0, 2);
        assert_eq!(graph.compile().mistakes[&0], ["Its See-through takes a number, not a colour"]);
        // A loop.
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        let (a, b) = (graph.add(BlockKind::Add, [0.0; 2]), graph.add(BlockKind::Multiply, [0.0; 2]));
        graph.join(a, 0, b, 0);
        graph.join(b, 0, a, 0);
        graph.join(b, 0, 0, 0);
        let compiled = graph.compile();
        assert_eq!(compiled.mistakes.len(), 1, "{:?}", compiled.mistakes);
        assert!(compiled.mistakes.values().next().unwrap()[0].contains("loop"));
        // Too many textures.
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        let mut last = None;
        for _ in 0..=MOST_TEXTURES {
            let texture = graph.add(BlockKind::Texture { file: None }, [0.0; 2]);
            match last {
                None => last = Some(texture),
                Some(before) => {
                    let add = graph.add(BlockKind::Add, [0.0; 2]);
                    graph.join(before, 0, add, 0);
                    graph.join(texture, 0, add, 1);
                    last = Some(add);
                }
            }
        }
        graph.join(last.unwrap(), 0, 0, 0);
        let compiled = graph.compile();
        assert_eq!(compiled.mistakes.len(), 1);
        assert!(compiled.mistakes.values().next().unwrap()[0].contains("3 textures at most: this is the 4th"));
        // Parameters: a name, and one kind to a name.
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        let number = graph.add(BlockKind::Number { value: 1.0 }, [0.0; 2]);
        graph.block_mut(number).unwrap().parameter = Some(" ".into());
        assert_eq!(graph.compile().mistakes[&number], ["A parameter needs a name"]);
        graph.block_mut(number).unwrap().parameter = Some("Tint".into());
        let colour = colour_of(&graph);
        graph.block_mut(colour).unwrap().parameter = Some("Tint".into());
        let compiled = graph.compile();
        assert!(compiled.mistakes[&number][0].contains("\"Tint\" is of another kind") && compiled.mistakes.contains_key(&colour));
        // No Output, or two.
        let mut graph = MaterialGraph::default();
        assert_eq!(graph.compile().trouble, ["It has no Output block"]);
        graph.add(BlockKind::Output, [0.0; 2]);
        let second = graph.add(BlockKind::Output, [0.0; 2]);
        assert_eq!(graph.compile().mistakes[&second], ["Only one Output is used: this one isn't"]);
        // A line to nothing, or to an input there isn't, is left out.
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        graph.lines.push(Line { from: 99, output: 0, to: 0, input: 1 });
        graph.lines.push(Line { from: colour_of(&graph), output: 7, to: 0, input: 9 });
        assert!(graph.compile().is_usable());
    }

    fn colour_of(graph: &MaterialGraph) -> u32 {
        graph.blocks.iter().find(|b| matches!(b.kind, BlockKind::Colour { .. })).unwrap().id
    }

    #[test]
    fn a_plain_materials_settings_make_the_same_from_blocks() {
        let graph = MaterialGraph::from_settings([0.5, 0.5, 0.5, 1.0], Some("Textures/brick.png".into()), [2.0, 2.0], [0.0, 0.5], false);
        let compiled = graph.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate(&compiled.code).unwrap();
        assert_eq!(compiled.textures, [Some("Textures/brick.png".to_owned())]);
        assert!(compiled.code.contains("out.colour = b"), "the texture times the colour into its colour: {}", compiled.code);
        assert!(compiled.code.contains("out.glow = vec3<f32>(0.0)"));
        assert!(compiled.values.contains(&[2.0, 2.0, 0.0, 0.0]) && compiled.values.contains(&[0.0, 0.5, 0.0, 0.0]), "tiling and moves");
        // Glowing: into its glow.
        let glowing = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], true).compile();
        assert!(glowing.code.contains("out.colour = vec3<f32>(0.0)") && glowing.code.contains("out.glow = b"), "{}", glowing.code);
    }

    #[test]
    fn parameters_are_its_named_numbers_colours_and_textures() {
        let mut graph = MaterialGraph::from_settings([1.0; 4], Some("a.png".into()), [1.0; 2], [0.0; 2], false);
        let number = graph.add(BlockKind::Number { value: 2.0 }, [0.0; 2]);
        graph.block_mut(number).unwrap().parameter = Some("Brightness".into());
        let texture = graph.blocks.iter().find(|b| matches!(b.kind, BlockKind::Texture { .. })).unwrap().id;
        graph.block_mut(texture).unwrap().parameter = Some("Picture".into());
        // (A time can't be one.)
        let time = graph.add(BlockKind::Time, [0.0; 2]);
        graph.block_mut(time).unwrap().parameter = Some("Time".into());
        assert_eq!(graph.parameters().map(|(name, _)| name).collect::<Vec<_>>(), ["Picture", "Brightness"]);
        assert_eq!(graph.value_of("Brightness"), Some(MaterialValue::Number(2.0)));
        assert_eq!(graph.value_of("Picture"), Some(MaterialValue::Texture("a.png".into())));
        assert!(graph.set_value("Brightness", &MaterialValue::Number(0.5)));
        assert!(!graph.set_value("Brightness", &MaterialValue::Colour([1.0; 4])), "not of its kind");
        assert!(graph.set_value("Picture", &MaterialValue::Texture("b.png".into())));
        assert!(!graph.set_value("Time", &MaterialValue::Number(1.0)));
        assert_eq!((graph.value_of("Brightness"), graph.value_of("Picture")), (Some(MaterialValue::Number(0.5)), Some(MaterialValue::Texture("b.png".into()))));
        assert_eq!(graph.files_mut().map(|f| f.clone()).collect::<Vec<_>>(), ["b.png"]);
    }
}
