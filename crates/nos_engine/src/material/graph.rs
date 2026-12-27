//! Materials built from blocks joined by lines: textures, UVs and moving UVs, time, vertex
//! colour, the camera's distance and angle, numbers and colours, add / multiply / mix,
//! noise, code of one's own and groups of blocks kept in a file of their own, into an
//! Output with a colour, a glow and how solid it is. Unreal: the Material Editor's graph,
//! its material expressions, Material Functions and the main material node.
//!
//! - A [`MaterialGraph`] is part of a material's file ([`super::MaterialAsset::graph`]).
//! - [`MaterialGraph::compile`] turns it into the WGSL function the engine's own shader
//!   calls ([`NosMaterial::graph`](crate::render::NosMaterial::graph)), in either lighting
//!   method, with the PS2's colour levels, dither and fog after it as on any material. What
//!   is wrong (a loop, a colour where a UV goes) is said on the block it's on, and the
//!   material is then drawn without its blocks.
//! - A material is of a [`MaterialKind`]: a surface (on meshes), a screen effect (over a
//!   camera's picture, [`Compiled::screen_effect_source`]), a widget's picture
//!   ([`Compiled::widget_source`]), or a group of blocks for other materials to use. Each
//!   kind has its own Output and the blocks that make sense in it (Unreal: Material Domain).
//! - A **block group** (`<name>.blocks.ron`, Unreal: a Material Function) is blocks with
//!   named Group Inputs and Group Outputs; a material's Group block uses one, its pins being
//!   the group's. [`MaterialGraph::expanded`] puts the group's blocks in its place before
//!   it's compiled, so a group changed changes every material using it.
//! - A **Code** block is WGSL of one's own (Unreal: Custom): the body of a function of its
//!   named inputs, checked alone before it goes into the shader, so it can't reach outside
//!   its function or break the shader around it.
//! - The shader depends only on which blocks there are and how they're joined: the values
//!   of numbers, colours, tiling, speeds and noise sizes are given to it as it's drawn
//!   ([`Compiled::values`]), so changing one changes nothing to compile, and a number,
//!   colour or texture marked as a parameter is changed by instances and game code as a
//!   setting's is (Unreal: scalar, vector and texture parameters). A screen effect's
//!   parameters are its settings (`screen.set_effect_value`); its other values are written
//!   into its shader.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// The most textures one material's blocks can read (the first is the material's own).
pub const MOST_TEXTURES: usize = 3;

/// The most blocks with values (numbers, colours, UVs, moving UVs, noise) one material's
/// blocks can have.
pub const MOST_VALUES: usize = 16;

/// The name of the WGSL function [`MaterialGraph::compile`] writes, which the engine's
/// shader calls with its fragment's input.
pub const SURFACE_FUNCTION: &str = "nos_graph_surface";

/// The deepest groups can be inside groups.
const DEEPEST: usize = 8;

/// The most blocks a material's groups can put into it, all in all (each Group block's
/// counted too): groups of many Group blocks inside each other grow fast.
pub const MOST_GROUP_BLOCKS: usize = 2048;

/// What a material is for, which decides its Output and the blocks it can have. Unreal: a
/// material's Material Domain (Surface, Post Process, User Interface), and a Material
/// Function for a group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialKind {
    /// On the meshes of the level: lit, with a colour, a glow and how solid it is.
    #[default]
    Surface,
    /// Over a camera's whole picture, after it's drawn: a camera's or a Post Process
    /// Volume's effect, as a `.wgsl` file's (`screen.add_effect`). Its Output is the
    /// picture's colour; Screen Colour reads the picture so far.
    ScreenEffect,
    /// A widget's picture (an Image widget showing the material's file): a colour and how
    /// solid it is, unlit. On a mesh it shows as it would on screen, glowing.
    Widget,
    /// Blocks kept in a file of their own (`.blocks.ron`) for materials to use with a Group
    /// block: Group Inputs and Group Outputs in place of an Output.
    BlockGroup,
}

impl MaterialKind {
    /// The kinds a material file can be (a group is a file of its own).
    pub const MATERIALS: [Self; 3] = [Self::Surface, Self::ScreenEffect, Self::Widget];

    /// Its name in the editor (Surface, Screen Effect, Widget, Block Group), as the editor
    /// lists the kind of a material file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Surface => "Surface",
            Self::ScreenEffect => "Screen Effect",
            Self::Widget => "Widget",
            Self::BlockGroup => "Block Group",
        }
    }

    /// What it's for, for a tooltip.
    pub fn about(self) -> &'static str {
        match self {
            Self::Surface => "On meshes of the level, lit by its lights",
            Self::ScreenEffect => "Over a camera's whole picture: a camera's or an Effect Volume's screen effect",
            Self::Widget => "A widget's picture: an Image widget showing this file",
            Self::BlockGroup => "Blocks other materials use with a Group block",
        }
    }

    /// The WGSL type of what its shader's fragment is given.
    fn input_type(self) -> &'static str {
        match self {
            Self::Surface | Self::BlockGroup => "NosVertexOutput",
            Self::ScreenEffect => "FullscreenVertexOutput",
            Self::Widget => "UiVertexOutput",
        }
    }
}

/// How finely materials are drawn, a player's setting (`settings.set_material_quality`): a
/// By Quality block gives what goes into its pin for it. Unreal: the material quality level
/// (`r.MaterialQualityLevel`, Shading quality) and its Quality Switch node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaterialQuality {
    Low,
    Medium,
    #[default]
    High,
}

impl MaterialQuality {
    pub const ALL: [Self; 3] = [Self::Low, Self::Medium, Self::High];

    /// Its name in the editor and a game's menus.
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    /// Its number for C++ (`nos::MaterialQuality`): 0 Low, 1 Medium, 2 High.
    pub fn index(self) -> u32 {
        self as u32
    }

    /// The quality of number `index`; none for another number.
    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// The switch the engine's shader is compiled with for it, if any (High has none).
    pub fn shader_def(self) -> Option<&'static str> {
        match self {
            Self::Low => Some(QUALITY_DEFS[0]),
            Self::Medium => Some(QUALITY_DEFS[1]),
            Self::High => None,
        }
    }
}

/// The shader switches a By Quality block's code is chosen by: Low's and Medium's (with
/// neither, High's).
pub const QUALITY_DEFS: [&str; 2] = ["NOS_MATERIAL_QUALITY_LOW", "NOS_MATERIAL_QUALITY_MEDIUM"];

/// The blocks of a material and the lines that join them. Unreal: a Material's graph.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialGraph {
    pub blocks: Vec<Block>,
    pub lines: Vec<Line>,
    /// [`Self::expanded`]: the Group block each block put in from a group stands for, by
    /// its id, so what's wrong with it is said there. Not in a file.
    #[serde(skip)]
    pub inside: BTreeMap<u32, u32>,
    /// [`Self::expanded`]: each Group block's pins, as its group has them. Not in a file.
    #[serde(skip)]
    pub group_pins: BTreeMap<u32, Pins>,
    /// [`Self::expanded`]: what's wrong with a Group block's group (it can't be read, it
    /// uses itself). Not in a file.
    #[serde(skip)]
    pub group_trouble: BTreeMap<u32, Vec<String>>,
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
    /// or added, and where it's cut out (a screen effect: the picture's colour; a widget:
    /// its colour and how solid it is). One in each graph but a group's. Unreal: the main
    /// material node (Base Color, Emissive Color, Opacity, Opacity Mask).
    Output,
    /// A texture at a UV (the mesh's own if none goes in): its colour and alpha. Unreal:
    /// Texture Sample.
    Texture {
        /// A path in `assets/`; none shows white.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    /// The mesh's UVs (with the material's and object's own tiling and movement), times
    /// `tiling`; in a screen effect, across and down the picture, 0 to 1; in a widget,
    /// across and down it. Unreal: Texture Coordinate, Screen Position.
    Uv { tiling: [f32; 2] },
    /// A UV moving by `speed` (UVs a second): water, smoke, static. Unreal: Panner.
    MovingUv { speed: [f32; 2] },
    /// An animated texture's UV: the texture is a sheet of `columns` × `rows` frames, read
    /// left to right and top to bottom, `speed` frames a second, round and round; the UV
    /// that goes in is within one frame. Unreal: Flipbook (SubUV).
    Frames {
        columns: u32,
        rows: u32,
        speed: f32,
    },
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
    /// Where a shiny surface's reflection is in an environment picture, a sphere map (a
    /// picture of a shiny ball in the room), as the PS2 faked reflections: a UV for a
    /// Texture block. Unreal: Reflection Vector, into a texture's UVs.
    ReflectionUv,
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
    /// What goes into its High, Medium or Low, as the player's Material Quality is
    /// ([`MaterialQuality`]); one with no line takes the next better one's. What only the
    /// others need is left out by the graphics card's compiler. Unreal: Quality Switch.
    ByQuality,
    /// Soft random clouds, 0 to 1, across a UV (or a number, with time), `scale` blobs to a
    /// UV. Unreal: Noise.
    Noise { scale: f32 },
    /// A screen effect's picture as the camera and the effects before it left it, at a UV
    /// (the pixel's own if none goes in): its colour and alpha. Unreal: SceneTexture
    /// (PostProcessInput0).
    ScreenColour,
    /// WGSL of one's own: the body of a function of `inputs` (each as wide as what goes
    /// in; a number with none) that returns `gives`. It sees only its inputs and WGSL's
    /// own functions, and is checked alone first, so it can't break the shader around it.
    /// Unreal: Custom.
    Code {
        #[serde(default)]
        code: String,
        /// Its inputs' names, as its code calls them.
        #[serde(default)]
        inputs: Vec<String>,
        /// What it returns.
        gives: Width,
    },
    /// The blocks of a block group (`file`, a `.blocks.ron` in `assets/`), its pins its
    /// Group Inputs and Group Outputs. Unreal: Material Function Call.
    Group { file: String },
    /// A group's input, a pin of each Group block using it: what goes in there, as wide as
    /// `takes` (with no line: 0, or the mesh's UV). Unreal: Function Input.
    GroupInput { name: String, takes: Width },
    /// A group's output, a pin of each Group block using it: what goes into it. Unreal:
    /// Function Output.
    GroupOutput { name: String },
    /// What goes in, as `takes` if that's given: where a group's inputs and outputs were,
    /// once it's put in a material ([`MaterialGraph::expanded`]), with the pin's `name`.
    /// Never in a file.
    #[serde(skip)]
    Pass { takes: Option<Width>, name: String },
}

/// What goes along a line: one number, two (a UV) or three (a colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Width {
    Number = 1,
    Uv = 2,
    Colour = 3,
}

impl Width {
    /// Every width, as chosen for a Code block's result or a group's input.
    pub const ALL: [Self; 3] = [Self::Number, Self::Uv, Self::Colour];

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

    /// Its name in the editor.
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Uv => "UV",
            Self::Colour => "Colour",
        }
    }

    /// What an input of it takes with no line.
    fn unjoined(self) -> Unjoined {
        match self {
            Self::Uv => Unjoined::MeshUv,
            _ => Unjoined::Value(0.0),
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
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub name: String,
    pub width: Option<Width>,
    pub unjoined: Unjoined,
}

fn input(name: &str, width: Option<Width>, unjoined: Unjoined) -> Input {
    Input { name: name.to_owned(), width, unjoined }
}

/// An output of a block: its name and what comes out (`None`: as wide as what goes in).
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub width: Option<Width>,
}

fn output(name: &str, width: Option<Width>) -> Output {
    Output { name: name.to_owned(), width }
}

/// A block's pins, in order: what lines go into and come out of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pins {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
}

/// Which group a block is listed in, and the colour of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockGroup {
    Output,
    /// What a surface is given: textures, UVs, time, the camera, the picture so far.
    Inputs,
    /// Numbers and colours.
    Values,
    /// Add, multiply, mix, noise, code of one's own.
    Maths,
    /// Groups of blocks, and a group's own inputs and outputs.
    Groups,
}

impl BlockKind {
    /// One of each kind that can be added, in the order they're listed (those a material
    /// of a kind can have: [`Self::is_allowed_in`]).
    pub fn every_new() -> Vec<Self> {
        vec![
            Self::Texture { file: None },
            Self::Uv { tiling: [1.0; 2] },
            Self::MovingUv { speed: [0.1, 0.0] },
            Self::Frames { columns: 4, rows: 4, speed: 12.0 },
            Self::Time,
            Self::VertexColour,
            Self::CameraDistance,
            Self::Facing,
            Self::ReflectionUv,
            Self::ScreenColour,
            Self::Number { value: 1.0 },
            Self::Colour { value: [1.0; 4] },
            Self::Add,
            Self::Multiply,
            Self::Mix,
            Self::ByQuality,
            Self::Noise { scale: 4.0 },
            Self::Code { code: "return a;".into(), inputs: vec!["a".into()], gives: Width::Number },
            Self::Group { file: String::new() },
            Self::GroupInput { name: "In".into(), takes: Width::Number },
            Self::GroupOutput { name: "Out".into() },
        ]
    }

    /// Whether a material of `kind` can have it.
    pub fn is_allowed_in(&self, kind: MaterialKind) -> bool {
        use MaterialKind::{BlockGroup, ScreenEffect, Surface};
        match self {
            Self::Output => kind != BlockGroup,
            Self::GroupInput { .. } | Self::GroupOutput { .. } => kind == BlockGroup,
            Self::ScreenColour => matches!(kind, ScreenEffect | BlockGroup),
            // (A By Quality block's switches are the engine's surfaces' shader's.)
            Self::VertexColour | Self::CameraDistance | Self::Facing | Self::ReflectionUv | Self::ByQuality => matches!(kind, Surface | BlockGroup),
            Self::Texture { .. } => kind != ScreenEffect,
            _ => true,
        }
    }

    /// Its name in the editor.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Output => "Output",
            Self::Texture { .. } => "Texture",
            Self::Uv { .. } => "UV",
            Self::MovingUv { .. } => "Moving UV",
            Self::Frames { .. } => "Frames",
            Self::Time => "Time",
            Self::VertexColour => "Vertex Colour",
            Self::CameraDistance => "Camera Distance",
            Self::Facing => "Facing Camera",
            Self::ReflectionUv => "Reflection UV",
            Self::Number { .. } => "Number",
            Self::Colour { .. } => "Colour",
            Self::Add => "Add",
            Self::Multiply => "Multiply",
            Self::Mix => "Mix",
            Self::ByQuality => "By Quality",
            Self::Noise { .. } => "Noise",
            Self::ScreenColour => "Screen Colour",
            Self::Code { .. } => "Code",
            Self::Group { .. } => "Group",
            Self::GroupInput { .. } => "Group Input",
            Self::GroupOutput { .. } => "Group Output",
            Self::Pass { .. } => "Pass",
        }
    }

    /// What it does, for a tooltip.
    pub fn about(&self) -> &'static str {
        match self {
            Self::Output => "What the material is: its colour (lit), its glow (added, whatever the light), how solid it is where it's \
                see-through or added, and where it's cut out (under a half: nothing). A screen effect's is the picture's colour, \
                a widget's its colour and how solid it is",
            Self::Texture { .. } => "A texture's colour and alpha at a UV (the mesh's own if none goes in)",
            Self::Uv { .. } => "The mesh's UVs, times its tiling (a screen effect's: across and down the picture, 0 to 1)",
            Self::MovingUv { .. } => "A UV moving by its speed, in UVs a second: water, smoke, static",
            Self::Frames { .. } => "An animated texture's UV: a texture of frames in columns and rows, shown one after another, so many a second",
            Self::Time => "Seconds since the game started (back to 0 each hour)",
            Self::VertexColour => "The colour painted on the mesh's corners, and its alpha",
            Self::CameraDistance => "How far the camera is, in metres",
            Self::Facing => "How squarely the surface faces the camera: 1 head on, 0 side on",
            Self::ReflectionUv => "Where a shiny surface reflects an environment picture (a sphere map: a shiny ball in the room), \
                as the PS2 faked reflections: into a Texture block's UV",
            Self::Number { .. } => "A number; as a parameter, its instances and game code can change it",
            Self::Colour { .. } => "A colour and its alpha; as a parameter, its instances and game code can change it",
            Self::Add => "A plus B",
            Self::Multiply => "A times B",
            Self::Mix => "From A to B as Alpha goes from 0 to 1",
            Self::ByQuality => "What goes into its High, Medium or Low, as the player's Material Quality is (one with no line takes the \
                next better one's): what only the others need is left out, so Low can leave out what costs",
            Self::Noise { .. } => "Soft random clouds from 0 to 1 across a UV; a number (Time) makes it flicker",
            Self::ScreenColour => "The picture so far at a UV (the pixel's own if none goes in): its colour and alpha",
            Self::Code { .. } => "WGSL of your own: a function's body that uses its inputs by name and returns what it gives (a loop that never ends hangs the graphics card)",
            Self::Group { .. } => "The blocks of a block group file: its pins are the group's inputs and outputs",
            Self::GroupInput { .. } => "An input of this group: a pin of each Group block using it",
            Self::GroupOutput { .. } => "An output of this group: a pin of each Group block using it",
            Self::Pass { .. } => "What goes in",
        }
    }

    pub fn group(&self) -> BlockGroup {
        match self {
            Self::Output => BlockGroup::Output,
            Self::Number { .. } | Self::Colour { .. } => BlockGroup::Values,
            Self::Add | Self::Multiply | Self::Mix | Self::ByQuality | Self::Noise { .. } | Self::Code { .. } | Self::Pass { .. } => BlockGroup::Maths,
            Self::Group { .. } | Self::GroupInput { .. } | Self::GroupOutput { .. } => BlockGroup::Groups,
            _ => BlockGroup::Inputs,
        }
    }

    /// Its pins in a material of `kind`. A Group block's are its group's
    /// ([`MaterialGraph::group_pins`] once [`MaterialGraph::expanded`]): none here.
    pub fn pins(&self, kind: MaterialKind) -> Pins {
        use Unjoined::{MeshUv, Value};
        let uv = || vec![input("UV", Some(Width::Uv), MeshUv)];
        let colour = || vec![output("Colour", Some(Width::Colour)), output("Alpha", Some(Width::Number))];
        let one = |width| vec![output("", Some(width))];
        let (inputs, outputs) = match self {
            Self::Output => (
                match kind {
                    MaterialKind::ScreenEffect => vec![input("Colour", Some(Width::Colour), Value(0.0))],
                    MaterialKind::Widget => vec![input("Colour", Some(Width::Colour), Value(1.0)), input("Opacity", Some(Width::Number), Value(1.0))],
                    _ => vec![
                        input("Colour", Some(Width::Colour), Value(0.0)),
                        input("Glow", Some(Width::Colour), Value(0.0)),
                        input("See-through", Some(Width::Number), Value(1.0)),
                        input("Cut-out", Some(Width::Number), Value(1.0)),
                    ],
                },
                Vec::new(),
            ),
            Self::Texture { .. } | Self::ScreenColour => (uv(), colour()),
            Self::MovingUv { .. } | Self::Frames { .. } => (uv(), one(Width::Uv)),
            Self::Noise { .. } => (uv(), one(Width::Number)),
            Self::Uv { .. } => (Vec::new(), one(Width::Uv)),
            Self::VertexColour | Self::Colour { .. } => (Vec::new(), colour()),
            Self::Add => (vec![input("A", None, Value(0.0)), input("B", None, Value(0.0))], vec![output("", None)]),
            Self::Multiply => (vec![input("A", None, Value(1.0)), input("B", None, Value(1.0))], vec![output("", None)]),
            Self::Mix => (vec![input("A", None, Value(0.0)), input("B", None, Value(1.0)), input("Alpha", None, Value(0.5))], vec![output("", None)]),
            Self::ByQuality => (vec![input("High", None, Value(0.0)), input("Medium", None, Value(0.0)), input("Low", None, Value(0.0))], vec![output("", None)]),
            Self::Code { inputs, gives, .. } => (inputs.iter().map(|name| input(name.trim(), None, Value(0.0))).collect(), one(*gives)),
            Self::Group { .. } => (Vec::new(), Vec::new()),
            Self::GroupInput { takes, .. } => (Vec::new(), one(*takes)),
            Self::GroupOutput { .. } => (vec![input("", None, Value(0.0))], Vec::new()),
            Self::Pass { takes, name } => (vec![input(name, *takes, takes.map_or(Value(0.0), Width::unjoined))], vec![output("", *takes)]),
            Self::Time | Self::CameraDistance | Self::Facing | Self::Number { .. } => (Vec::new(), one(Width::Number)),
            Self::ReflectionUv => (Vec::new(), one(Width::Uv)),
        };
        Pins { inputs, outputs }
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
            Self::Frames { columns, rows, speed } => Some([*columns as f32, *rows as f32, *speed, 0.0]),
            _ => None,
        }
    }

    /// As a screen effect's setting (a parameter): its WGSL type, how it's written after
    /// `// ` with its default, and how it's read as four numbers from `settings.<field>`.
    fn as_setting(&self) -> Option<(&'static str, String, fn(&str) -> String)> {
        let numbers = |values: &[f32]| values.iter().map(|value| format!("{}", finite(*value))).collect::<Vec<_>>().join(", ");
        match self {
            Self::Number { value } => Some(("f32", format!("= {}", numbers(&[*value])), |at| format!("vec4<f32>({at}, 0.0, 0.0, 0.0)"))),
            Self::Colour { value } => Some(("vec4<f32>", format!("colour = {}", numbers(value)), |at| at.to_owned())),
            Self::Uv { tiling: pair } | Self::MovingUv { speed: pair } => Some(("vec2<f32>", format!("= {}", numbers(pair)), |at| format!("vec4<f32>({at}, 0.0, 0.0)"))),
            _ => None,
        }
    }
}

/// A number as WGSL can be given it: 0 for none.
fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// Four numbers written into a shader.
fn literal(numbers: [f32; 4]) -> String {
    let [a, b, c, d] = numbers.map(finite);
    format!("vec4<f32>({a:?}, {b:?}, {c:?}, {d:?})")
}

/// A screen effect's setting's name for a parameter's: in lower case, words joined by `_`
/// ("Edge Colour" is `edge_colour`), which `screen.set_effect_value` also takes.
pub fn setting_name(parameter: &str) -> String {
    let mut name = String::new();
    for word in parameter.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()) {
        if !name.is_empty() {
            name.push('_');
        }
        name.push_str(&word.to_ascii_lowercase());
    }
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert_str(0, "p_");
    }
    name
}

/// Words a screen effect's setting can't be called: the ones WGSL keeps for itself
/// (`filter`, `type`, `loop`...), and the ones its shader imports, which naga_oil would take
/// for the import wherever they're written.
fn setting_name_taken(field: &str) -> bool {
    const IMPORTED: [&str; 6] = ["screen_colour", "screen_info", "nos", "screen_effect", "bevy_core_pipeline", "fullscreen_vertex_shader"];
    field.starts_with("__") || IMPORTED.contains(&field) || naga::keywords::wgsl::RESERVED.contains(&field)
}

/// A graph as the shader draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compiled {
    /// The WGSL function [`SURFACE_FUNCTION`], which the engine's shader calls, after its
    /// Code blocks' functions.
    pub code: String,
    /// The same for the same code: which shader it is.
    pub key: u64,
    /// What its blocks with values give the shader, in the order it reads them.
    pub values: [[f32; 4]; MOST_VALUES],
    /// The textures it reads, in the order it reads them (none: white).
    pub textures: Vec<Option<String>>,
    /// A screen effect's `struct Settings` (its parameters) and its binding; "" for none.
    pub settings: String,
    /// What's wrong, by block. With any, it isn't drawn from its blocks.
    pub mistakes: BTreeMap<u32, Vec<String>>,
    /// What's wrong with it as a whole (no Output).
    pub trouble: Vec<String>,
    /// Each block's pins, a Group block's as its group has them.
    pub pins: BTreeMap<u32, Pins>,
    /// What it costs to draw.
    pub cost: MaterialCost,
}

/// What a material costs to draw at each pixel it covers, as the Material tab says it.
/// Unreal: the Material Editor's Stats (instructions, texture samplers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaterialCost {
    /// Blocks worked out: those reaching its Output (a group's counted as the blocks in it),
    /// but the Output itself.
    pub blocks: usize,
    /// Textures read: its Texture and Screen Colour blocks (a plain material: its texture).
    pub texture_reads: usize,
    /// Values its blocks give the shader as it's drawn, of [`MOST_VALUES`].
    pub values: usize,
    /// Code blocks, which cost what their code does.
    pub code_blocks: usize,
    /// By Quality blocks: at a lower Material Quality, what only a better one needs is left
    /// out.
    pub by_quality: usize,
}

impl Compiled {
    /// Whether it can be drawn: nothing is wrong.
    pub fn is_usable(&self) -> bool {
        self.mistakes.is_empty() && self.trouble.is_empty()
    }

    /// A screen effect material's shader, as a `.wgsl` screen effect's file is
    /// ([`crate::render::screen_effect`]): its parameters its `Settings`, its fragment the
    /// picture's colour from its blocks.
    pub fn screen_effect_source(&self) -> String {
        format!(
            "#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput\n\
             #import nos::screen_effect::{{screen_colour, screen_info}}\n\n\
             {settings}\n{helpers}\n{code}\n\
             @fragment\nfn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {{\n    \
             return vec4<f32>({SURFACE_FUNCTION}(in).glow, 1.0);\n}}\n",
            settings = self.settings,
            helpers = helpers(),
            code = self.code,
        )
    }

    /// A widget material's shader, drawn by an Image widget showing its file
    /// ([`crate::widget`]): its blocks' colour and how solid it is, times the widget's
    /// colour. Its values at `@group(1) @binding(0)`, its textures at 1, 3 and 4 with the
    /// first's sampler at 2, the widget's colour at 5.
    pub fn widget_source(&self) -> String {
        format!(
            "#import bevy_render::globals::Globals\n\
             #import bevy_ui::ui_vertex_output::UiVertexOutput\n\n\
             @group(0) @binding(1) var<uniform> globals: Globals;\n\
             {helpers}\n\
             @group(1) @binding(0) var<uniform> graph: NosGraphValues;\n\
             @group(1) @binding(1) var base_texture: texture_2d<f32>;\n\
             @group(1) @binding(2) var base_sampler: sampler;\n\
             @group(1) @binding(3) var normal_texture: texture_2d<f32>;\n\
             @group(1) @binding(4) var metallic_roughness_texture: texture_2d<f32>;\n\
             @group(1) @binding(5) var<uniform> tint: vec4<f32>;\n\n\
             {code}\n\
             @fragment\nfn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {{\n    \
             let surface = {SURFACE_FUNCTION}(in);\n    \
             return vec4<f32>(surface.glow, clamp(surface.see_through, 0.0, 1.0)) * tint;\n}}\n",
            helpers = helpers(),
            code = self.code,
        )
    }
}

/// What a material's shader has for its blocks, whatever its kind: what their function
/// gives (`NosGraphSurface`), the values' struct (`NosGraphValues`) and noise. From the
/// engine's own shader, between its GRAPH HELPERS markers.
pub fn helpers() -> &'static str {
    const SHADER: &str = include_str!("../render/nos_vertex_lit.wgsl");
    const MARKS: (&str, &str) = ("// GRAPH HELPERS START", "// GRAPH HELPERS END");
    let start = SHADER.find(MARKS.0).map_or(0, |at| at + SHADER[at..].find('\n').map_or(0, |end| end + 1));
    let end = SHADER.find(MARKS.1).unwrap_or(start);
    &SHADER[start..end.max(start)]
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

/// What a group's file gives [`MaterialGraph::expanded`]: its blocks, or why it can't.
pub type GroupFile = Result<MaterialGraph, String>;

impl MaterialGraph {
    /// A graph drawn as a plain material would be: `texture` (if any) times `colour` into
    /// the Output's colour, or its glow if it `glows`; repeating `tiling` times and moving
    /// by `moves`. What the Material tab's Use Blocks starts with.
    pub fn from_settings(colour: [f32; 4], texture: Option<String>, tiling: [f32; 2], moves: [f32; 2], glows: bool) -> Self {
        let mut graph = Self { blocks: vec![Block { id: 0, kind: BlockKind::Output, at: [520.0, 40.0], parameter: None }], ..default() };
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

    /// What a new material of `kind` starts with: a surface as [`Self::from_settings`]
    /// makes it, a screen effect the picture as it is, a widget white, a group one input
    /// going out as it came.
    pub fn new_of(kind: MaterialKind) -> Self {
        let mut graph = Self::default();
        match kind {
            MaterialKind::Surface => return Self::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false),
            MaterialKind::ScreenEffect => {
                let output = graph.add(BlockKind::Output, [360.0, 40.0]);
                let screen = graph.add(BlockKind::ScreenColour, [40.0, 40.0]);
                graph.join(screen, 0, output, 0);
            }
            MaterialKind::Widget => {
                let output = graph.add(BlockKind::Output, [360.0, 40.0]);
                let colour = graph.add(BlockKind::Colour { value: [1.0; 4] }, [40.0, 40.0]);
                graph.join(colour, 0, output, 0);
                graph.join(colour, 1, output, 1);
            }
            MaterialKind::BlockGroup => {
                let into = graph.add(BlockKind::GroupInput { name: "In".into(), takes: Width::Number }, [40.0, 40.0]);
                let out = graph.add(BlockKind::GroupOutput { name: "Out".into() }, [360.0, 40.0]);
                graph.join(into, 0, out, 0);
            }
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

    /// The files it uses (textures, groups), for moving and renaming them with their files.
    pub fn files_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.blocks.iter_mut().filter_map(|block| match &mut block.kind {
            BlockKind::Texture { file: Some(file) } | BlockKind::Group { file } if !file.is_empty() => Some(file),
            _ => None,
        })
    }

    /// The block groups its Group blocks use.
    pub fn groups(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().filter_map(|block| match &block.kind {
            BlockKind::Group { file } if !file.trim().is_empty() => Some(file.trim()),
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

    /// It with each Group block's group put in its place: the group's blocks (given new
    /// ids, none a parameter), its Group Inputs and Outputs passing on what the Group
    /// block's lines brought and took ([`BlockKind::Pass`]), groups in groups too.
    /// `find` gives a group's file by its path: `None` while it's being read (then this is
    /// `None` too). What's wrong with a group (it can't be read, it uses itself) is said on
    /// its Group block when compiled, and what's wrong inside it too ([`Self::inside`]).
    /// Unreal: a Material Function Call's function, compiled into the material.
    pub fn expanded(&self, find: &mut dyn FnMut(&str) -> Option<GroupFile>) -> Option<Self> {
        self.expanded_in(find, &mut Vec::new(), &mut 0)
    }

    /// `made`: how many blocks groups have put in so far, with their Group blocks.
    fn expanded_in(&self, find: &mut dyn FnMut(&str) -> Option<GroupFile>, within: &mut Vec<String>, made: &mut usize) -> Option<Self> {
        let is_group = |id: u32| self.block(id).is_some_and(|block| matches!(block.kind, BlockKind::Group { .. }));
        let mut out = Self {
            blocks: self.blocks.iter().filter(|block| !matches!(block.kind, BlockKind::Group { .. })).cloned().collect(),
            lines: self.lines.iter().filter(|line| !is_group(line.from) && !is_group(line.to)).copied().collect(),
            ..default()
        };
        let mut next = self.blocks.iter().map(|block| block.id + 1).max().unwrap_or(0);
        // Where each Group block's pins went: the Pass blocks in place of its group's inputs and outputs.
        let (mut ins_at, mut outs_at): (BTreeMap<(u32, usize), u32>, BTreeMap<(u32, usize), u32>) = default();
        for group in self.blocks.iter().filter(|block| matches!(block.kind, BlockKind::Group { .. })) {
            let BlockKind::Group { file } = &group.kind else { continue };
            let file = file.trim().replace('\\', "/");
            let read = if file.is_empty() {
                Err("It has no block group chosen".to_owned())
            } else if within.contains(&file) || within.len() >= DEEPEST {
                Err(format!("Its group {file} uses itself, or groups go too deep"))
            } else if *made >= MOST_GROUP_BLOCKS {
                Err(format!("Its groups put more than {MOST_GROUP_BLOCKS} blocks into the material in all: too many to draw"))
            } else {
                find(&file)?
            };
            out.group_pins.insert(group.id, Pins::default());
            let inner = match read {
                Ok(inner) => inner,
                Err(why) => {
                    out.group_trouble.entry(group.id).or_default().push(why);
                    continue;
                }
            };
            *made += 1;
            within.push(file.clone());
            let inner = inner.expanded_in(find, within, made);
            within.pop();
            let inner = inner?;
            let mut ids: BTreeMap<u32, u32> = BTreeMap::new();
            for block in &inner.blocks {
                ids.insert(block.id, next);
                next += 1;
            }
            let mut ins: Vec<&Block> = inner.blocks.iter().filter(|block| matches!(block.kind, BlockKind::GroupInput { .. })).collect();
            let mut outs: Vec<&Block> = inner.blocks.iter().filter(|block| matches!(block.kind, BlockKind::GroupOutput { .. })).collect();
            ins.sort_by_key(|block| block.id);
            outs.sort_by_key(|block| block.id);
            let pins = Pins {
                inputs: ins
                    .iter()
                    .map(|block| match &block.kind {
                        BlockKind::GroupInput { name, takes } => input(name.trim(), Some(*takes), takes.unjoined()),
                        _ => unreachable!(),
                    })
                    .collect(),
                outputs: outs
                    .iter()
                    .map(|block| match &block.kind {
                        BlockKind::GroupOutput { name } => output(name.trim(), None),
                        _ => unreachable!(),
                    })
                    .collect(),
            };
            out.group_pins.insert(group.id, pins);
            *made += inner.blocks.len();
            if *made > MOST_GROUP_BLOCKS {
                out.group_trouble.entry(group.id).or_default().push(format!("Its groups put more than {MOST_GROUP_BLOCKS} blocks into the material in all: too many to draw"));
                continue;
            }
            ins_at.extend(ins.iter().enumerate().map(|(nth, block)| ((group.id, nth), ids[&block.id])));
            outs_at.extend(outs.iter().enumerate().map(|(nth, block)| ((group.id, nth), ids[&block.id])));
            for block in &inner.blocks {
                let kind = match &block.kind {
                    BlockKind::GroupInput { takes, name } => BlockKind::Pass { takes: Some(*takes), name: name.trim().to_owned() },
                    BlockKind::GroupOutput { name } => BlockKind::Pass { takes: None, name: name.trim().to_owned() },
                    BlockKind::Output => continue,
                    other => other.clone(),
                };
                out.blocks.push(Block { id: ids[&block.id], kind, at: block.at, parameter: None });
                out.inside.insert(ids[&block.id], group.id);
            }
            if inner.blocks.iter().any(|block| block.kind == BlockKind::Output) {
                out.group_trouble.entry(group.id).or_default().push(format!("Its group {file} has an Output, which isn't used: a group gives what goes into its Group Outputs"));
            }
            for (_, troubles) in inner.group_trouble {
                for why in troubles {
                    out.group_trouble.entry(group.id).or_default().push(format!("In its group {file}: {why}"));
                }
            }
            for line in &inner.lines {
                if let (Some(&from), Some(&to)) = (ids.get(&line.from), ids.get(&line.to)) {
                    out.lines.push(Line { from, to, ..*line });
                }
            }
            for line in self.lines.iter().filter(|line| line.to == group.id && !is_group(line.from)) {
                if let Some(into) = ins.get(line.input) {
                    out.lines.push(Line { to: ids[&into.id], input: 0, ..*line });
                }
            }
            for line in self.lines.iter().filter(|line| line.from == group.id && !is_group(line.to)) {
                if let Some(from) = outs.get(line.output) {
                    out.lines.push(Line { from: ids[&from.id], output: 0, ..*line });
                }
            }
        }
        // A line from one Group block straight into another: between the Pass blocks of both.
        for line in self.lines.iter().filter(|line| is_group(line.from) && is_group(line.to)) {
            if let (Some(&from), Some(&to)) = (outs_at.get(&(line.from, line.output)), ins_at.get(&(line.to, line.input))) {
                out.lines.push(Line { from, output: 0, to, input: 0 });
            }
        }
        Some(out)
    }

    /// The shader its blocks make as a surface, what they give it, and what's wrong. Only
    /// what reaches the Output counts; a parameter's name is checked on every block.
    pub fn compile(&self) -> Compiled {
        self.compile_as(MaterialKind::Surface)
    }

    /// The shader its blocks make as a material of `kind` (a group's: its first Group
    /// Output's as a surface's colour, for its preview).
    pub fn compile_as(&self, kind: MaterialKind) -> Compiled {
        self.compile_into(kind, kind.input_type())
    }

    /// As [`Self::compile_as`], its function given `input` (the WGSL type of a shader's
    /// fragment's input): a widget's drawn on a mesh by the engine's own shader.
    pub fn compile_into(&self, kind: MaterialKind, input: &str) -> Compiled {
        let mut compiled = Compiled::default();
        // What's wrong with a block put in from a group is said on its Group block.
        let say = |compiled: &mut Compiled, id: u32, text: String| {
            let (at, text) = match (self.inside.get(&id), self.block(id).map(|block| &block.kind)) {
                // What goes into one of its pins: said as the pin's ("Its Speed takes…").
                (Some(group), Some(BlockKind::Pass { .. })) => (*group, text),
                (Some(group), kind) => (*group, format!("In its group, {}: {text}", kind.map_or("a block", BlockKind::name))),
                (None, _) => (id, text),
            };
            let said = compiled.mistakes.entry(at).or_default();
            if !said.contains(&text) {
                said.push(text);
            }
        };
        for block in &self.blocks {
            compiled.pins.insert(block.id, block.kind.pins(kind));
        }
        for (id, pins) in &self.group_pins {
            compiled.pins.insert(*id, pins.clone());
        }
        for (id, troubles) in &self.group_trouble {
            for why in troubles {
                say(&mut compiled, *id, why.clone());
            }
        }
        let roots: Vec<usize> = match kind {
            MaterialKind::BlockGroup => {
                let mut outs: Vec<usize> = (0..self.blocks.len()).filter(|&at| matches!(self.blocks[at].kind, BlockKind::GroupOutput { .. })).collect();
                outs.sort_by_key(|&at| self.blocks[at].id);
                if outs.is_empty() {
                    compiled.trouble.push("It has no Group Output block".into());
                }
                outs
            }
            _ => {
                let outputs: Vec<usize> = (0..self.blocks.len()).filter(|&at| self.blocks[at].kind == BlockKind::Output).collect();
                for &other in outputs.iter().skip(1) {
                    say(&mut compiled, self.blocks[other].id, "Only one Output is used: this one isn't".into());
                }
                let Some(&output) = outputs.first() else {
                    compiled.trouble.push("It has no Output block".into());
                    return compiled;
                };
                vec![output]
            }
        };
        // What goes into each input of each block: the block and output it comes from.
        let at_id: BTreeMap<u32, usize> = self.blocks.iter().enumerate().map(|(at, block)| (block.id, at)).collect();
        let pins_at: Vec<&Pins> = self.blocks.iter().map(|block| &compiled.pins[&block.id]).collect();
        let mut into: Vec<Vec<Option<(usize, usize)>>> = pins_at.iter().map(|pins| vec![None; pins.inputs.len()]).collect();
        for line in &self.lines {
            let (Some(&from), Some(&to)) = (at_id.get(&line.from), at_id.get(&line.to)) else { continue };
            if line.output < pins_at[from].outputs.len() && line.input < into[to].len() {
                into[to][line.input] = Some((from, line.output));
            }
        }
        let pins_at: Vec<Pins> = pins_at.into_iter().cloned().collect();
        // Those reaching the Output, each after what goes into it.
        let mut order = Vec::new();
        let mut state = vec![0u8; self.blocks.len()];
        let mut looping = Vec::new();
        for &root in &roots {
            if state[root] == 0 {
                visit(root, &into, &mut state, &mut order, &mut looping);
            }
        }
        for at in looping {
            say(&mut compiled, self.blocks[at].id, "Makes a loop: what it gives comes back into it".into());
        }
        // Parameters: a name, one kind to a name.
        let mut kinds: BTreeMap<&str, Vec<&Block>> = BTreeMap::new();
        for block in self.blocks.iter().filter(|block| block.kind.takes_parameter()) {
            match block.parameter.as_deref().map(str::trim) {
                Some("") => say(&mut compiled, block.id, "A parameter needs a name".into()),
                Some(name) => kinds.entry(name).or_default().push(block),
                None => {}
            }
        }
        for (name, blocks) in kinds {
            if blocks.iter().any(|block| std::mem::discriminant(&block.kind) != std::mem::discriminant(&blocks[0].kind)) {
                for block in blocks {
                    say(&mut compiled, block.id, format!("Another block's parameter \"{name}\" is of another kind"));
                }
            }
        }

        // Each block's outputs, as the shader has them.
        let time = if kind == MaterialKind::ScreenEffect { "screen_info.time" } else { "globals.time" };
        let mut lines: Vec<String> = Vec::new();
        let mut functions: Vec<String> = Vec::new();
        // A screen effect's settings: each field once, with its type and how it's written.
        let mut settings: Vec<(String, &'static str, String, String)> = Vec::new();
        let mut made: Vec<Vec<Value>> = vec![Vec::new(); self.blocks.len()];
        let (mut values, mut textures) = (0usize, 0usize);
        for &at in &order {
            let block = &self.blocks[at];
            let pins = &pins_at[at];
            let name = format!("b{}", block.id);
            let given: Vec<Option<Value>> = into[at].iter().map(|from| from.and_then(|(from, output)| made[from].get(output).cloned())).collect();
            let mut wrong = Vec::new();
            if !block.kind.is_allowed_in(kind) {
                let what = match kind {
                    MaterialKind::BlockGroup => "a block group".to_owned(),
                    other => format!("a {} material", other.name().to_lowercase()),
                };
                wrong.push(format!("Can't be used in {what}"));
            }
            // An input as `width`, or what it is with no line.
            let take = |nth: usize, width: Width, wrong: &mut Vec<String>| -> String {
                let Some(spec) = pins.inputs.get(nth) else { return default_of(Unjoined::Value(0.0), width) };
                match given.get(nth).and_then(Option::as_ref) {
                    Some(value) => fit(value, width).unwrap_or_else(|| {
                        let named = if spec.name.is_empty() { "input".to_owned() } else { spec.name.clone() };
                        wrong.push(format!("Its {named} takes {}, not {}", width.said(), value.width.said()));
                        default_of(spec.unjoined, width)
                    }),
                    None => default_of(spec.unjoined, width),
                }
            };
            let values_at = match block.kind.uniform() {
                None => String::new(),
                Some(numbers) if kind == MaterialKind::ScreenEffect => {
                    let named = block.parameter.as_deref().map(str::trim).filter(|name| !name.is_empty() && block.kind.takes_parameter());
                    match (named, block.kind.as_setting()) {
                        (Some(parameter), Some((ty, default, read))) => {
                            let field = setting_name(parameter);
                            if setting_name_taken(&field) {
                                wrong.push(format!("Its parameter's setting would be called {field}, a word the shader can't use: call it something else"));
                            }
                            match settings.iter().find(|(named, ..)| *named == field) {
                                Some((_, other, ..)) if *other != ty => wrong.push(format!("Its setting {field} is another parameter's too, of another kind")),
                                Some(_) => {}
                                None => settings.push((field.clone(), ty, default, parameter.to_owned())),
                            }
                            read(&format!("settings.{field}"))
                        }
                        _ => literal(numbers),
                    }
                }
                Some(numbers) => {
                    let slot = values;
                    values += 1;
                    if slot < MOST_VALUES {
                        compiled.values[slot] = numbers;
                    } else {
                        wrong.push(format!("One material's blocks can have {MOST_VALUES} values (numbers, colours, UVs, noise) at most: this is the {}th", slot + 1));
                    }
                    format!("graph.values[{}]", slot.min(MOST_VALUES - 1))
                }
            };
            let outputs = match &block.kind {
                BlockKind::Output => {
                    match kind {
                        MaterialKind::ScreenEffect => {
                            let colour = take(0, Width::Colour, &mut wrong);
                            lines.push(format!("    out.glow = {colour};"));
                        }
                        MaterialKind::Widget => {
                            let colour = take(0, Width::Colour, &mut wrong);
                            let opacity = take(1, Width::Number, &mut wrong);
                            lines.push(format!("    out.glow = {colour};\n    out.see_through = {opacity};"));
                        }
                        _ => {
                            let colour = take(0, Width::Colour, &mut wrong);
                            let glow = take(1, Width::Colour, &mut wrong);
                            let see_through = take(2, Width::Number, &mut wrong);
                            let cut_out = take(3, Width::Number, &mut wrong);
                            lines.push(format!("    out.colour = {colour};\n    out.glow = {glow};\n    out.see_through = {see_through};\n    out.cut_out = {cut_out};"));
                        }
                    }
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
                BlockKind::ScreenColour => {
                    let uv = take(0, Width::Uv, &mut wrong);
                    match kind {
                        // (A group's preview, as a surface: a grey picture.)
                        MaterialKind::ScreenEffect => lines.push(format!("    let {name} = screen_colour({uv});")),
                        _ => lines.push(format!("    let {name} = vec4<f32>(0.5, 0.5, 0.5, 1.0) + 0.0 * vec4<f32>({uv}, 0.0, 0.0);")),
                    }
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
                    lines.push(format!("    let {name} = {uv} + {values_at}.xy * {time};"));
                    vec![Value { code: name, width: Width::Uv }]
                }
                BlockKind::Frames { .. } => {
                    let uv = take(0, Width::Uv, &mut wrong);
                    // Its columns and rows (at least 1), its frame now (round and round), and that
                    // frame's square of the sheet, the UV in it.
                    lines.push(format!(
                        "    let {name}_grid = max(floor({values_at}.xy), vec2<f32>(1.0));\n    \
                         let {name}_count = {name}_grid.x * {name}_grid.y;\n    \
                         let {name}_frame = floor(fract({time} * {values_at}.z / {name}_count) * {name}_count);\n    \
                         let {name} = (fract({uv}) + vec2<f32>({name}_frame % {name}_grid.x, floor({name}_frame / {name}_grid.x))) / {name}_grid;"
                    ));
                    vec![Value { code: name, width: Width::Uv }]
                }
                BlockKind::ReflectionUv => {
                    // The camera's ray off the surface, as the camera sees it, onto a sphere map (a
                    // ball's picture: head on in its middle, behind the camera at its rim).
                    lines.push(format!(
                        "    let {name}_ray = (view.view_from_world * vec4<f32>(reflect(normalize(in.world_position - view.world_position), normalize(in.normal)), 0.0)).xyz;\n    \
                         let {name}_rim = 2.0 * max(length({name}_ray + vec3<f32>(0.0, 0.0, 1.0)), 0.0001);\n    \
                         let {name} = vec2<f32>({name}_ray.x / {name}_rim + 0.5, 0.5 - {name}_ray.y / {name}_rim);"
                    ));
                    vec![Value { code: name, width: Width::Uv }]
                }
                BlockKind::ByQuality => {
                    let joined: Vec<Width> = given.iter().flatten().map(|value| value.width).collect();
                    let width = joined.iter().copied().max().unwrap_or(Width::Number);
                    if let Some(other) = joined.iter().find(|one| **one != Width::Number && **one != width) {
                        wrong.push(format!("What goes into its pins doesn't go together: {} and {}", other.said(), width.said()));
                    }
                    let is_joined = |nth: usize| given.get(nth).is_some_and(Option::is_some);
                    let high = take(0, width, &mut wrong);
                    let medium = if is_joined(1) { take(1, width, &mut wrong) } else { high.clone() };
                    let low = if is_joined(2) { take(2, width, &mut wrong) } else { medium.clone() };
                    let ty = width.wgsl();
                    let [low_def, medium_def] = QUALITY_DEFS;
                    lines.push(format!(
                        "#ifdef {low_def}\n    let {name}: {ty} = {low};\n#else\n#ifdef {medium_def}\n    let {name}: {ty} = {medium};\n#else\n    \
                         let {name}: {ty} = {high};\n#endif\n#endif"
                    ));
                    compiled.cost.by_quality += 1;
                    vec![Value { code: name, width }]
                }
                BlockKind::Time => vec![Value { code: time.into(), width: Width::Number }],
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
                BlockKind::Code { code, inputs, gives } => {
                    let widths: Vec<Width> = (0..inputs.len()).map(|nth| given.get(nth).and_then(Option::as_ref).map_or(Width::Number, |value| value.width)).collect();
                    let function = format!("nos_code_{name}");
                    let parameters: Vec<String> = inputs.iter().zip(&widths).map(|(input, width)| format!("{}: {}", input.trim(), width.wgsl())).collect();
                    let source = format!("fn {function}({}) -> {} {{\n{code}\n}}\n", parameters.join(", "), gives.wgsl());
                    match check_code(code, inputs, &source) {
                        Ok(()) => functions.push(source),
                        Err(why) => wrong.push(why),
                    }
                    let arguments: Vec<String> = widths.iter().enumerate().map(|(nth, width)| take(nth, *width, &mut wrong)).collect();
                    lines.push(format!("    let {name}: {} = {function}({});", gives.wgsl(), arguments.join(", ")));
                    vec![Value { code: name, width: *gives }]
                }
                BlockKind::Group { .. } => {
                    wrong.push("Its group isn't read yet".into());
                    Vec::new()
                }
                BlockKind::GroupInput { takes, .. } => {
                    // In its own group's preview: what it is with no line.
                    lines.push(format!("    let {name}: {} = {};", takes.wgsl(), default_of(takes.unjoined(), *takes)));
                    vec![Value { code: name, width: *takes }]
                }
                BlockKind::GroupOutput { .. } | BlockKind::Pass { .. } => {
                    let takes = match &block.kind {
                        BlockKind::Pass { takes: Some(width), .. } => *width,
                        _ => given.first().and_then(Option::as_ref).map_or(Width::Number, |value| value.width),
                    };
                    let value = take(0, takes, &mut wrong);
                    lines.push(format!("    let {name}: {} = {value};", takes.wgsl()));
                    vec![Value { code: name, width: takes }]
                }
            };
            made[at] = outputs;
            match &block.kind {
                BlockKind::Output | BlockKind::Pass { .. } | BlockKind::GroupInput { .. } | BlockKind::GroupOutput { .. } => {}
                kind => {
                    compiled.cost.blocks += 1;
                    compiled.cost.texture_reads += usize::from(matches!(kind, BlockKind::Texture { .. } | BlockKind::ScreenColour));
                    compiled.cost.code_blocks += usize::from(matches!(kind, BlockKind::Code { .. }));
                }
            }
            for text in wrong {
                say(&mut compiled, block.id, text);
            }
        }
        // A group's preview: its first output as a colour.
        if kind == MaterialKind::BlockGroup {
            if let Some(first) = roots.first().and_then(|&at| made[at].first()) {
                let colour = match first.width {
                    Width::Uv => format!("vec3<f32>({}, 0.0)", first.code),
                    _ => fit(first, Width::Colour).unwrap_or_default(),
                };
                lines.push(format!("    out.colour = {colour};"));
            }
        }
        compiled.cost.values = values.min(MOST_VALUES);
        if !settings.is_empty() {
            let fields: Vec<String> = settings.iter().map(|(field, ty, default, parameter)| format!("    /// Its parameter \"{parameter}\".\n    {field}: {ty}, // {default}")).collect();
            compiled.settings = format!("struct Settings {{\n{}\n}}\n@group(0) @binding(3) var<uniform> settings: Settings;\n", fields.join("\n"));
        }
        let body = lines.join("\n");
        let functions = functions.concat();
        compiled.code = format!(
            "{functions}fn {SURFACE_FUNCTION}(in: {input}) -> NosGraphSurface {{\n    var out: NosGraphSurface;\n    out.colour = vec3<f32>(0.0);\n    \
             out.glow = vec3<f32>(0.0);\n    out.see_through = 1.0;\n    out.cut_out = 1.0;\n{body}\n    return out;\n}}\n"
        );
        compiled.key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            compiled.code.hash(&mut hasher);
            compiled.settings.hash(&mut hasher);
            // Never 0: that's no graph.
            hasher.finish().max(1)
        };
        compiled
    }
}

/// Whether a Code block's `code` (its function's body, with its `inputs`, all of which is
/// `source`) can go into a shader: its braces close only what they open and its comments
/// end, so it stays inside its function; alone, it compiles to one function that uses
/// nothing but its inputs and WGSL's own (naga checks it, as the graphics card's compiler
/// would). Checked once for each source.
fn check_code(code: &str, inputs: &[String], source: &str) -> Result<(), String> {
    static CHECKED: OnceLock<Mutex<HashMap<String, Result<(), String>>>> = OnceLock::new();
    let checked = CHECKED.get_or_init(default);
    if let Some(known) = checked.lock().ok().and_then(|known| known.get(source).cloned()) {
        return known;
    }
    let result = check_code_now(code, inputs, source);
    if let Ok(mut known) = checked.lock() {
        if known.len() > 512 {
            known.clear();
        }
        known.insert(source.to_owned(), result.clone());
    }
    result
}

fn check_code_now(code: &str, inputs: &[String], source: &str) -> Result<(), String> {
    for (nth, name) in inputs.iter().map(|name| name.trim()).enumerate() {
        let word = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !word || name == "_" || name.starts_with("__") {
            return Err(format!("Its input \"{name}\" needs a name of letters, digits and _, starting with a letter"));
        }
        if inputs[..nth].iter().any(|other| other.trim() == name) {
            return Err(format!("Two of its inputs are called {name}"));
        }
    }
    stays_inside(code)?;
    if !code.contains("return") {
        return Err("Its code gives nothing: end it with return and what it gives".into());
    }
    // Its own line numbers: one line comes before it.
    let at = |line: u32| if line > 1 { format!("line {}: ", line - 1) } else { String::new() };
    let module = naga::front::wgsl::parse_str(source).map_err(|e| {
        let line = e.location(source).map_or(0, |place| place.line_number);
        format!("Its code, {}{}", at(line), e.message())
    })?;
    let lone = module.functions.len() == 1 && module.entry_points.is_empty() && module.global_variables.is_empty() && module.constants.is_empty() && module.overrides.is_empty();
    // (WGSL's own result types, as frexp's, have names starting __.)
    if !lone || module.types.iter().any(|(_, ty)| ty.name.as_deref().is_some_and(|name| !name.starts_with("__"))) {
        return Err("Its code must stay inside its function: no declarations of its own around it".into());
    }
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).map_err(|e| {
        let line = e.location(source).map_or(0, |place| place.line_number);
        let mut why = e.as_inner().to_string();
        let mut inner: Option<&dyn std::error::Error> = std::error::Error::source(e.as_inner());
        while let Some(cause) = inner {
            why = cause.to_string();
            inner = cause.source();
        }
        format!("Its code, {}{why}", at(line))
    })?;
    Ok(())
}

/// Whether `code`'s braces close only what it opens and all it opens, and its comments end:
/// what's put around it stays as it is.
fn stays_inside(code: &str) -> Result<(), String> {
    let bytes = code.as_bytes();
    let (mut at, mut depth) = (0usize, 0i32);
    while at < bytes.len() {
        if bytes[at..].starts_with(b"//") {
            // To the line's end, as WGSL reads it: at any of its line breaks.
            let rest = &code[at..];
            at += rest.find(['\n', '\r', '\u{0B}', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}']).unwrap_or(rest.len());
            continue;
        }
        if bytes[at..].starts_with(b"/*") {
            // WGSL's block comments nest.
            let mut inside = 0;
            loop {
                if at >= bytes.len() {
                    return Err("Its code has a /* it doesn't close with */".into());
                }
                if bytes[at..].starts_with(b"/*") {
                    inside += 1;
                    at += 2;
                } else if bytes[at..].starts_with(b"*/") {
                    inside -= 1;
                    at += 2;
                    if inside == 0 {
                        break;
                    }
                } else {
                    at += 1;
                }
            }
            continue;
        }
        match bytes[at] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return Err("Its code closes a } it didn't open".into());
                }
            }
            _ => {}
        }
        at += 1;
    }
    match depth {
        0 => Ok(()),
        _ => Err("Its code opens a { it doesn't close".into()),
    }
}

fn default<T: Default>() -> T {
    T::default()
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
        MaterialQuality::ALL.into_iter().try_for_each(|quality| validate_at(&at_quality(code, quality)))
    }

    /// `code` as the engine's shader is compiled with it at `quality`: its By Quality blocks'
    /// `#ifdef`s chosen, as Bevy's shader preprocessor would.
    fn at_quality(code: &str, quality: MaterialQuality) -> String {
        let mut taking: Vec<bool> = Vec::new();
        let mut kept = String::new();
        for line in code.lines() {
            match line.trim().split_once(' ').unwrap_or((line.trim(), "")) {
                ("#ifdef", def) => taking.push(quality.shader_def() == Some(def.trim())),
                ("#else", _) => {
                    let last = taking.last_mut().expect("an #else in an #ifdef");
                    *last = !*last;
                }
                ("#endif", _) => drop(taking.pop().expect("an #endif after an #ifdef")),
                _ if taking.iter().all(|&on| on) => {
                    kept.push_str(line);
                    kept.push('\n');
                }
                _ => {}
            }
        }
        assert!(taking.is_empty(), "each #ifdef ended: {code}");
        kept
    }

    fn validate_at(code: &str) -> Result<(), String> {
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
            struct View { world_position: vec3<f32>, view_from_world: mat4x4<f32> };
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
        let mut graph = MaterialGraph { blocks: vec![Block { id: 0, kind: BlockKind::Output, at: [0.0; 2], parameter: None }], ..default() };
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
        for kind in BlockKind::every_new().into_iter().filter(|kind| kind.is_allowed_in(MaterialKind::Surface)) {
            for output in 0..kind.pins(MaterialKind::Surface).outputs.len() {
                for input in 0..4 {
                    let mut one = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
                    one.lines.clear();
                    let id = one.add(kind.clone(), [0.0; 2]);
                    one.join(id, output, 0, input);
                    let compiled = one.compile();
                    let width = kind.pins(MaterialKind::Surface).outputs[output].width.unwrap_or(Width::Number);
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

    /// `source`, a screen effect's or widget's whole shader, with what it imports from Bevy
    /// and the engine given as they have it: checked by naga.
    fn validate_whole(source: &str) -> Result<(), String> {
        let stub = "
            struct FullscreenVertexOutput { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> };
            @group(0) @binding(0) var screen_texture: texture_2d<f32>;
            @group(0) @binding(1) var screen_sampler: sampler;
            struct ScreenInfo { size: vec2<f32>, time: f32, delta: f32 };
            @group(0) @binding(2) var<uniform> screen_info: ScreenInfo;
            fn screen_colour(uv: vec2<f32>) -> vec4<f32> { return textureSample(screen_texture, screen_sampler, uv); }
            struct Globals { time: f32 };
            struct UiVertexOutput { @location(0) uv: vec2<f32>, @builtin(position) position: vec4<f32> };
        ";
        let screen = source.contains("fullscreen_vertex_shader");
        let kept: Vec<&str> = source.lines().filter(|line| !line.starts_with("#import")).collect();
        let stub = if screen { stub.replace("struct Globals { time: f32 };", "") } else { stub.replace("@group(0) @binding(1) var screen_sampler: sampler;", "").replace("textureSample(screen_texture, screen_sampler, uv)", "vec4<f32>(uv, 0.0, 1.0)").replace("@group(0) @binding(0) var screen_texture: texture_2d<f32>;", "") };
        let source = format!("{stub}\n{}", kept.join("\n"));
        let module = naga::front::wgsl::parse_str(&source).map_err(|e| format!("{}\n{source}", e.emit_to_string(&source)))?;
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .map_err(|e| format!("{e:?}\n{source}"))?;
        Ok(())
    }

    /// A graph of an Output and a Code block of `code` taking a number and a colour,
    /// giving a colour, into its Colour.
    fn with_code(code: &str, inputs: &[&str]) -> (MaterialGraph, u32) {
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        graph.lines.clear();
        let colour = colour_of(&graph);
        let time = graph.add(BlockKind::Time, [0.0; 2]);
        let code = graph.add(BlockKind::Code { code: code.into(), inputs: inputs.iter().map(|name| name.to_string()).collect(), gives: Width::Colour }, [0.0; 2]);
        graph.join(time, 0, code, 0);
        graph.join(colour, 0, code, 1);
        graph.join(code, 0, 0, 0);
        (graph, code)
    }

    #[test]
    fn code_of_ones_own_goes_into_the_shader_and_what_could_break_it_is_said_on_its_block() {
        let (graph, _) = with_code("const k = 2.0;\nlet wave = sin(t * k) * 0.5 + 0.5;\nreturn tint * wave;", &["t", "tint"]);
        let compiled = graph.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        assert!(compiled.code.contains("fn nos_code_b") && compiled.code.contains("t: f32, tint: vec3<f32>"), "{}", compiled.code);
        validate(&compiled.code).unwrap();
        let wrong = |code: &str, inputs: &[&str]| {
            let (graph, block) = with_code(code, inputs);
            let compiled = graph.compile();
            assert!(!compiled.is_usable(), "{code}");
            compiled.mistakes[&block].join(" | ")
        };
        // Out of its function, or the shader around it changed.
        assert!(wrong("return tint; }\nfn more() -> f32 { return 1.0;", &["t", "tint"]).contains("closes a } it didn't open"));
        assert!(wrong("return tint; /* the rest", &["t", "tint"]).contains("/* it doesn't close"));
        // A // comment ends where WGSL ends it, at any line break.
        for end in ['\r', '\u{0B}', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}'] {
            let code = format!("return tint; // done{end}}}\nfn more() -> f32 {{ return 1.0;");
            assert!(wrong(&code, &["t", "tint"]).contains("closes a } it didn't open"), "{end:?}");
        }
        assert!(wrong("if t > 0.0 { return tint;", &["t", "tint"]).contains("opens a { it doesn't close"));
        // What isn't its own: the engine's shader's view, a binding of its own.
        assert!(wrong("return tint * view.world_position;", &["t", "tint"]).starts_with("Its code, line 1:"));
        assert!(wrong("#ifdef PER_PIXEL\nreturn tint;\n#endif", &["t", "tint"]).contains("Its code"));
        // Mistakes of WGSL, with their line.
        let said = wrong("let a = 1.0;\nreturn tint * b;", &["t", "tint"]);
        assert!(said.starts_with("Its code, line 2:"), "{said}");
        assert!(wrong("return t;", &["t", "tint"]).contains("Its code"), "a number given where a colour is");
        assert!(wrong("let a = tint;", &["t", "tint"]).contains("gives nothing"));
        assert!(wrong("return tint;", &["t", "my tint"]).contains("\"my tint\" needs a name"));
        assert!(wrong("return tint;", &["tint", "tint"]).contains("Two of its inputs"));
        // A mistake leaves it drawn from its settings: no line of it reaches the shader.
        let (graph, _) = with_code("return tint; }", &["t", "tint"]);
        assert!(graph.compile().code.lines().all(|line| !line.contains("return tint; }")));
    }

    /// A block group: Speed and Low in; Noise of Time times Speed, from Low to 1, out (a
    /// flicker), and the time it read out too.
    fn flicker() -> MaterialGraph {
        let mut group = MaterialGraph::default();
        let speed = group.add(BlockKind::GroupInput { name: "Speed".into(), takes: Width::Number }, [0.0; 2]);
        let low = group.add(BlockKind::GroupInput { name: "Low".into(), takes: Width::Number }, [0.0; 2]);
        let time = group.add(BlockKind::Time, [0.0; 2]);
        let times = group.add(BlockKind::Multiply, [0.0; 2]);
        let noise = group.add(BlockKind::Noise { scale: 1.0 }, [0.0; 2]);
        let mix = group.add(BlockKind::Mix, [0.0; 2]);
        let out = group.add(BlockKind::GroupOutput { name: "Flicker".into() }, [0.0; 2]);
        let again = group.add(BlockKind::GroupOutput { name: "Time".into() }, [0.0; 2]);
        group.join(time, 0, times, 0);
        group.join(speed, 0, times, 1);
        group.join(times, 0, noise, 0);
        group.join(low, 0, mix, 0);
        let one = group.add(BlockKind::Number { value: 1.0 }, [0.0; 2]);
        group.join(one, 0, mix, 1);
        group.join(noise, 0, mix, 2);
        group.join(mix, 0, out, 0);
        group.join(time, 0, again, 0);
        group
    }

    #[test]
    fn a_group_of_blocks_is_put_in_each_material_using_it_with_its_inputs_and_outputs_as_pins() {
        let group = flicker();
        let preview = group.compile_as(MaterialKind::BlockGroup);
        assert!(preview.is_usable(), "{:?}", preview.mistakes);
        validate(&preview.code).unwrap();
        // A material using it twice, and a group in a group.
        let mut outer = MaterialGraph::default();
        let into = outer.add(BlockKind::GroupInput { name: "Speed".into(), takes: Width::Number }, [0.0; 2]);
        let inner = outer.add(BlockKind::Group { file: "Groups/Flicker.blocks.ron".into() }, [0.0; 2]);
        let out = outer.add(BlockKind::GroupOutput { name: "Out".into() }, [0.0; 2]);
        outer.join(into, 0, inner, 0);
        outer.join(inner, 0, out, 0);
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        graph.lines.clear();
        let fast = graph.add(BlockKind::Number { value: 6.0 }, [0.0; 2]);
        graph.block_mut(fast).unwrap().parameter = Some("Speed".into());
        let first = graph.add(BlockKind::Group { file: "Groups/Flicker.blocks.ron".into() }, [0.0; 2]);
        let second = graph.add(BlockKind::Group { file: "Groups/Outer.blocks.ron".into() }, [0.0; 2]);
        let colour = colour_of(&graph);
        let times = graph.add(BlockKind::Multiply, [0.0; 2]);
        graph.join(fast, 0, first, 0);
        graph.join(first, 0, second, 0);
        graph.join(colour, 0, times, 0);
        graph.join(second, 0, times, 1);
        graph.join(times, 0, 0, 1);
        let mut asked = Vec::new();
        let mut find = |path: &str| -> Option<GroupFile> {
            asked.push(path.to_owned());
            match path {
                "Groups/Flicker.blocks.ron" => Some(Ok(group.clone())),
                "Groups/Outer.blocks.ron" => Some(Ok(outer.clone())),
                _ => Some(Err(format!("{path} can't be read"))),
            }
        };
        let expanded = graph.expanded(&mut find).unwrap();
        let compiled = expanded.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate(&compiled.code).unwrap();
        assert_eq!(compiled.code.matches("nos_noise(").count(), 2, "the group's noise, once for each use: {}", compiled.code);
        assert!(asked.contains(&"Groups/Outer.blocks.ron".to_owned()) && asked.iter().filter(|path| path.contains("Flicker")).count() == 2);
        // Its pins are the group's, in their order.
        let pins = &compiled.pins[&first];
        assert_eq!(pins.inputs.iter().map(|pin| pin.name.as_str()).collect::<Vec<_>>(), ["Speed", "Low"]);
        assert_eq!(pins.outputs.iter().map(|pin| pin.name.as_str()).collect::<Vec<_>>(), ["Flicker", "Time"]);
        assert_eq!(compiled.pins[&second].inputs.len(), 1);
        // A group's blocks aren't parameters; the material's own still is.
        assert_eq!(expanded.parameters().map(|(name, _)| name).collect::<Vec<_>>(), ["Speed"]);
        // Its values are given as it's drawn: the group's 1 and its noise's size.
        assert!(compiled.values.contains(&[6.0, 0.0, 0.0, 0.0]) && compiled.values.contains(&[1.0, 0.0, 0.0, 0.0]));

        // What's wrong in a group is said on the Group block.
        let mut broken = group.clone();
        let uv = broken.add(BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]);
        let mix = broken.blocks.iter().find(|b| b.kind == BlockKind::Mix).unwrap().id;
        let colour = broken.add(BlockKind::Colour { value: [1.0; 4] }, [0.0; 2]);
        broken.join(uv, 0, mix, 0);
        broken.join(colour, 0, mix, 1);
        let mut find = |path: &str| -> Option<GroupFile> { Some(Ok(if path == "Groups/Flicker.blocks.ron" { broken.clone() } else { outer.clone() })) };
        let compiled = graph.expanded(&mut find).unwrap().compile();
        assert!(compiled.mistakes[&first][0].starts_with("In its group, Mix: Its A and B don't go together"), "{:?}", compiled.mistakes);
        assert!(compiled.mistakes[&second].iter().any(|said| said.starts_with("In its group, Mix:")), "inside its group's group too: {:?}", compiled.mistakes);
        assert!(compiled.mistakes[&second].contains(&"Its Speed takes a number, not a colour".to_owned()), "said as its pin's: {:?}", compiled.mistakes);
        // One that can't be read, isn't chosen, or uses itself.
        let mut lonely = graph.clone();
        lonely.block_mut(second).unwrap().kind = BlockKind::Group { file: "Groups/Gone.blocks.ron".into() };
        let none = lonely.add(BlockKind::Group { file: String::new() }, [0.0; 2]);
        lonely.join(none, 0, 0, 0);
        let mut find = |path: &str| -> Option<GroupFile> {
            match path {
                "Groups/Flicker.blocks.ron" => Some(Ok(group.clone())),
                _ => Some(Err(format!("{path} can't be read"))),
            }
        };
        let compiled = lonely.expanded(&mut find).unwrap().compile();
        assert_eq!(compiled.mistakes[&second], ["Groups/Gone.blocks.ron can't be read"]);
        assert_eq!(compiled.mistakes[&none], ["It has no block group chosen"]);
        let mut itself = group.clone();
        let again = itself.add(BlockKind::Group { file: "Groups/Flicker.blocks.ron".into() }, [0.0; 2]);
        let out = itself.blocks.iter().find(|b| matches!(&b.kind, BlockKind::GroupOutput { name } if name == "Time")).unwrap().id;
        itself.join(again, 0, out, 0);
        let mut find = |_: &str| -> Option<GroupFile> { Some(Ok(itself.clone())) };
        let compiled = graph.expanded(&mut find).unwrap().compile();
        assert!(compiled.mistakes[&first].iter().any(|why| why.contains("uses itself")), "{:?}", compiled.mistakes);
        // While one's being read, nothing.
        assert!(graph.expanded(&mut |_: &str| None).is_none());
        // Groups of many Group blocks in each other stop at so many blocks, said on the Group block.
        let wide = |deeper: &str| {
            let mut wide = MaterialGraph::new_of(MaterialKind::BlockGroup);
            for _ in 0..8 {
                wide.add(BlockKind::Group { file: deeper.into() }, [0.0; 2]);
            }
            wide.add(BlockKind::Number { value: 1.0 }, [0.0; 2]);
            wide
        };
        let mut top = MaterialGraph::new_of(MaterialKind::Surface);
        let first = top.add(BlockKind::Group { file: "Wide/0.blocks.ron".into() }, [0.0; 2]);
        let mut find = |path: &str| -> Option<GroupFile> {
            let depth: usize = path.trim_start_matches("Wide/").trim_end_matches(".blocks.ron").parse().unwrap();
            Some(Ok(wide(&format!("Wide/{}.blocks.ron", depth + 1))))
        };
        let expanded = top.expanded(&mut find).unwrap();
        assert!(expanded.blocks.len() <= MOST_GROUP_BLOCKS + top.blocks.len(), "{}", expanded.blocks.len());
        assert!(expanded.group_trouble[&first].iter().any(|why| why.contains("too many to draw")), "{:?}", expanded.group_trouble);
        // A group alone isn't a material: it has no Output.
        assert_eq!(group.compile().trouble, ["It has no Output block"]);
    }

    #[test]
    fn a_screen_effect_of_blocks_is_a_screen_effects_shader_with_its_parameters_as_settings() {
        let mut graph = MaterialGraph::new_of(MaterialKind::ScreenEffect);
        let screen = graph.blocks.iter().find(|b| b.kind == BlockKind::ScreenColour).unwrap().id;
        let edge = graph.add(BlockKind::Colour { value: [0.0, 0.0, 1.0, 1.0] }, [0.0; 2]);
        graph.block_mut(edge).unwrap().parameter = Some("Edge Colour".into());
        let amount = graph.add(BlockKind::Number { value: 0.25 }, [0.0; 2]);
        graph.block_mut(amount).unwrap().parameter = Some("Strength".into());
        let mix = graph.add(BlockKind::Mix, [0.0; 2]);
        let uv = graph.add(BlockKind::Uv { tiling: [2.0, 2.0] }, [0.0; 2]);
        graph.join(uv, 0, screen, 0);
        graph.join(screen, 0, mix, 0);
        graph.join(edge, 0, mix, 1);
        graph.join(amount, 0, mix, 2);
        graph.join(mix, 0, 0, 0);
        let compiled = graph.compile_as(MaterialKind::ScreenEffect);
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        let source = compiled.screen_effect_source();
        validate_whole(&source).unwrap();
        assert!(source.contains("screen_colour(") && source.contains("vec4<f32>(2.0, 2.0, 0.0, 0.0)"), "{source}");
        let settings = crate::render::screen_effect::read_settings(&source).unwrap();
        let names: Vec<&str> = settings.settings.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["edge_colour", "strength"]);
        let edge_colour = settings.get("edge_colour").unwrap();
        assert!(edge_colour.colour && edge_colour.default == [0.0, 0.0, 1.0, 1.0] && edge_colour.tooltip.contains("Edge Colour"));
        assert_eq!(settings.get("strength").unwrap().default[0], 0.25);
        assert_eq!(setting_name("Edge Colour"), "edge_colour");
        assert_eq!(setting_name("3 bands!"), "p_3_bands");
        // One called as WGSL or the shader's imports already use a word is a mistake on it.
        for taken in ["Filter", "Type", "Loop", "Override", "Screen Colour"] {
            graph.block_mut(amount).unwrap().parameter = Some(taken.into());
            let compiled = graph.compile_as(MaterialKind::ScreenEffect);
            assert!(compiled.mistakes[&amount][0].contains("a word the shader can't use"), "{taken}: {:?}", compiled.mistakes);
        }
        graph.block_mut(amount).unwrap().parameter = Some("Strength".into());
        // Its Output is only a colour; what a surface has isn't there.
        assert_eq!(compiled.pins[&0].inputs.len(), 1);
        let vertex = graph.add(BlockKind::VertexColour, [0.0; 2]);
        graph.join(vertex, 0, mix, 1);
        let compiled = graph.compile_as(MaterialKind::ScreenEffect);
        assert_eq!(compiled.mistakes[&vertex], ["Can't be used in a screen effect material"]);
        // Nothing to set: no Settings.
        let plain = MaterialGraph::new_of(MaterialKind::ScreenEffect).compile_as(MaterialKind::ScreenEffect);
        assert!(plain.settings.is_empty());
        validate_whole(&plain.screen_effect_source()).unwrap();
    }

    #[test]
    fn a_widget_of_blocks_is_a_widgets_shader_and_shows_on_a_mesh_as_it_glows() {
        let mut graph = MaterialGraph::new_of(MaterialKind::Widget);
        let moving = graph.add(BlockKind::MovingUv { speed: [0.0, 0.5] }, [0.0; 2]);
        let noise = graph.add(BlockKind::Noise { scale: 12.0 }, [0.0; 2]);
        let texture = graph.add(BlockKind::Texture { file: Some("a.png".into()) }, [0.0; 2]);
        graph.join(moving, 0, noise, 0);
        graph.join(noise, 0, 0, 1);
        graph.join(texture, 0, 0, 0);
        let compiled = graph.compile_as(MaterialKind::Widget);
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate_whole(&compiled.widget_source()).unwrap();
        assert_eq!(compiled.textures, [Some("a.png".to_owned())]);
        let on_mesh = graph.compile_into(MaterialKind::Widget, "NosVertexOutput");
        validate(&on_mesh.code).unwrap();
        assert!(on_mesh.code.contains("out.glow = b") && on_mesh.code.contains("out.see_through = b"), "{}", on_mesh.code);
    }

    #[test]
    fn an_animated_texture_is_read_frame_by_frame_from_its_sheet() {
        let mut graph = MaterialGraph::from_settings([1.0; 4], Some("static.png".into()), [1.0; 2], [0.0; 2], true);
        let texture = graph.blocks.iter().find(|b| matches!(b.kind, BlockKind::Texture { .. })).unwrap().id;
        let frames = graph.add(BlockKind::Frames { columns: 4, rows: 2, speed: 8.0 }, [0.0; 2]);
        graph.join(frames, 0, texture, 0);
        let compiled = graph.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate(&compiled.code).unwrap();
        assert!(compiled.values.contains(&[4.0, 2.0, 8.0, 0.0]), "its columns, rows and speed given as it's drawn");
        assert!(compiled.code.contains(&format!("b{frames}_frame")) && compiled.code.contains("globals.time"), "{}", compiled.code);
        // Another speed or sheet is the same shader.
        graph.block_mut(frames).unwrap().kind = BlockKind::Frames { columns: 8, rows: 8, speed: -2.0 };
        assert_eq!(graph.compile().key, compiled.key);
        // Into a colour: a UV isn't one.
        graph.join(frames, 0, 0, 0);
        assert_eq!(graph.compile().mistakes[&0], ["Its Colour takes a colour, not a UV (two numbers)"]);
        // A screen effect's: its values written in.
        let mut effect = MaterialGraph::new_of(MaterialKind::ScreenEffect);
        let screen = effect.blocks.iter().find(|b| b.kind == BlockKind::ScreenColour).unwrap().id;
        let frames = effect.add(BlockKind::Frames { columns: 2, rows: 2, speed: 1.0 }, [0.0; 2]);
        effect.join(frames, 0, screen, 0);
        let compiled = effect.compile_as(MaterialKind::ScreenEffect);
        assert!(compiled.is_usable() && compiled.code.contains("vec4<f32>(2.0, 2.0, 1.0, 0.0).xy"), "{:?} {}", compiled.mistakes, compiled.code);
        validate_whole(&compiled.screen_effect_source()).unwrap();
    }

    #[test]
    fn a_reflection_reads_an_environment_picture_where_the_camera_sees_it_shine() {
        let mut graph = MaterialGraph::from_settings([1.0; 4], Some("room.png".into()), [1.0; 2], [0.0; 2], false);
        let texture = graph.blocks.iter().find(|b| matches!(b.kind, BlockKind::Texture { .. })).unwrap().id;
        let reflection = graph.add(BlockKind::ReflectionUv, [0.0; 2]);
        graph.join(reflection, 0, texture, 0);
        let compiled = graph.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate(&compiled.code).unwrap();
        assert!(compiled.code.contains("view.view_from_world") && compiled.code.contains("reflect("), "{}", compiled.code);
        // Only on surfaces: a widget or screen has no surface to shine.
        for kind in [MaterialKind::Widget, MaterialKind::ScreenEffect] {
            assert!(!BlockKind::ReflectionUv.is_allowed_in(kind));
        }
        assert!(BlockKind::ReflectionUv.is_allowed_in(MaterialKind::BlockGroup));
    }

    #[test]
    fn by_quality_gives_what_goes_in_for_the_players_material_quality() {
        let mut graph = MaterialGraph::from_settings([1.0; 4], None, [1.0; 2], [0.0; 2], false);
        graph.lines.clear();
        let switch = graph.add(BlockKind::ByQuality, [0.0; 2]);
        let (shiny, plain) = (graph.add(BlockKind::Colour { value: [1.0, 0.0, 0.0, 1.0] }, [0.0; 2]), graph.add(BlockKind::Number { value: 0.5 }, [0.0; 2]));
        graph.join(shiny, 0, switch, 0);
        graph.join(plain, 0, switch, 2);
        graph.join(switch, 0, 0, 0);
        let compiled = graph.compile();
        assert!(compiled.is_usable(), "{:?}", compiled.mistakes);
        validate(&compiled.code).unwrap();
        assert_eq!(compiled.cost.by_quality, 1);
        let given = |quality| at_quality(&compiled.code, quality).lines().find(|line| line.contains(&format!("let b{switch}:"))).unwrap().to_owned();
        assert!(given(MaterialQuality::High).contains(&format!("b{shiny}.rgb")), "{}", given(MaterialQuality::High));
        assert!(given(MaterialQuality::Medium).contains(&format!("b{shiny}.rgb")), "Medium unjoined: High's");
        assert!(given(MaterialQuality::Low).contains(&format!("vec3<f32>(b{plain})")), "{}", given(MaterialQuality::Low));
        // A UV and a colour don't go together.
        let uv = graph.add(BlockKind::Uv { tiling: [1.0; 2] }, [0.0; 2]);
        graph.join(uv, 0, switch, 1);
        assert_eq!(graph.compile().mistakes[&switch], ["What goes into its pins doesn't go together: a UV (two numbers) and a colour", "Its Medium takes a colour, not a UV (two numbers)"]);
        assert!(!BlockKind::ByQuality.is_allowed_in(MaterialKind::ScreenEffect), "the engine's surfaces' switches");
        assert_eq!(MaterialQuality::from_index(1), Some(MaterialQuality::Medium));
        assert_eq!((MaterialQuality::from_index(3), MaterialQuality::default()), (None, MaterialQuality::High));
    }

    #[test]
    fn a_materials_cost_is_the_blocks_and_textures_it_reads() {
        let compiled = every_block().compile();
        // Its two textures, and all but the Output and the number left unjoined.
        assert_eq!(compiled.cost.texture_reads, 2);
        assert_eq!(compiled.cost.blocks, every_block().blocks.len() - 2, "{:?}", compiled.cost);
        assert_eq!(compiled.cost.values, 5, "tiling, moves, two noises' sizes and the colour");
        assert_eq!((compiled.cost.code_blocks, compiled.cost.by_quality), (0, 0));
        let (code, _) = with_code("return tint * t;", &["t", "tint"]);
        assert_eq!(code.compile().cost.code_blocks, 1);
    }
}
