//! Widgets: a game's own interface, made by game code element by element, like
//! UMG widgets built in C++ in Unreal. Each element is an entity
//! ([`WidgetElement`]) under a root over the screen, on a Panel in the level or
//! over a placed camera's picture (`widgets.create_on_screen`, `create_on_panel`,
//! `create_on_camera`, then `widgets.add`; see `element.rs`). Panels hold other
//! elements (canvas, boxes, overlay); elements show something (text, image,
//! border, progress bar, a 3D model in a small scene of its own: `model.rs`).
//!
//! Buttons, check boxes, sliders and text boxes answer the mouse (see
//! [`WidgetPointer`]) and keys, and send [`WidgetEvent`]s.
//!
//! A root's elements are gathered into a [`Widget`] and drawn by a
//! [`ShownWidget`] over a camera's picture. Sizes are in pixels of a picture
//! [`Widget::design_height`] lines high, and grow or shrink with the real picture.

mod anim;
mod build;
mod edit;
pub(crate) mod element;
pub(crate) mod input;
pub(crate) mod material;
pub(crate) mod model;
pub(crate) mod world;
#[cfg(test)]
mod tests;

use bevy::prelude::*;

pub use anim::{Change, Ease, ElementAnimations, Track, WidgetAnimation};
pub use element::{CameraRoot, CheckFunction, ClickFunction, CommitFunction, TextFunction, ValueFunction, ElementChildren, ElementOf, PanelRoot, ScreenRoot, WidgetElement, WidgetType};
pub use model::{look, ModelView};
pub use build::{build_widget, Outline, ShownWidget, WidgetPart, WidgetRoot};
pub use world::{PlacedWidget, WidgetFace, WidgetPanel, WorldPointer};
pub use input::{
    covers, text_box_has_keys, KeysTaken, PictureCursor, TextBoxKeys, TextCommit, WidgetControl, WidgetEvent, WidgetFocus, WidgetPointer,
    WidgetSays, WidgetValue,
};

/// Order of the widget systems.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetSet {
    /// Controls answer the [`WidgetPointer`] and send [`WidgetEvent`]s.
    Controls,
    /// In `PreUpdate`, after Bevy's input: the [`WidgetPointer`] is put where the
    /// mouse is. What takes or frees the mouse for this frame goes before it.
    Pointer,
    /// In `PreUpdate`, after Bevy's input: the text box focus is kept right for
    /// the frame (following a box drawn again, gone with a hidden one) and the
    /// last frame's taken keys forgotten. Systems there reading keys go after it.
    Focus,
}

pub struct WidgetPlugin;

impl Plugin for WidgetPlugin {
    fn build(&self, app: &mut App) {
        input::build(app);
        anim::build(app);
        world::build(app);
        element::build(app);
        model::build(app);
        app.add_systems(PostUpdate, build::show_widgets.before(bevy::ui::UiSystem::Prepare));
    }
}

/// A whole widget, as a root made from code is drawn: one element, usually a
/// canvas, and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// Sizes are in pixels of a picture this many lines high.
    pub design_height: f32,
    /// Always fills the picture.
    pub root: Element,
}

impl Default for Widget {
    fn default() -> Self {
        Self { design_height: 480.0, root: Element::new("Root", ElementKind::Canvas) }
    }
}

impl Widget {
    /// Picture pixels per design pixel, for a picture `height` lines high.
    pub fn scale(&self, height: u32) -> f32 {
        height as f32 / self.design_height.max(1.0)
    }
}

/// One building block, with where it goes and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// To find it from code: "Clock", "RecDot".
    pub name: String,
    pub kind: ElementKind,
    pub layout: Layout,
    pub visible: bool,
    /// How solid it is, with everything in it: 1 solid, 0 gone (but still
    /// there to click). Changed where it's drawn, not built again.
    pub opacity: f32,
    /// Moved from where its panel put it, in design pixels, x to the right and
    /// y down, without moving anything else. Changed where it's drawn.
    pub translation: [f32; 2],
    pub children: Vec<Element>,
    /// The element game code made that this one shows (see [`WidgetElement`]).
    pub handle: Option<Entity>,
}

impl Default for Element {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: ElementKind::Canvas,
            layout: Layout::default(),
            visible: true,
            opacity: 1.0,
            translation: [0.0; 2],
            children: vec![],
            handle: None,
        }
    }
}

impl Element {
    pub fn new(name: &str, kind: ElementKind) -> Self {
        Self { name: name.into(), kind, ..default() }
    }

    pub fn with_layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }

    pub fn with_children(mut self, children: impl IntoIterator<Item = Element>) -> Self {
        self.children.extend(children);
        self
    }

    /// This element and everything inside it.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Element::count).sum::<usize>()
    }
}

/// A colour as red, green, blue, alpha in sRGB, 0 to 1.
pub type Rgba = [f32; 4];

pub(crate) fn colour(c: Rgba) -> Color {
    Color::srgba(c[0], c[1], c[2], c[3])
}

/// What an element is. Panels lay out their children; the others show something
/// (a border or progress bar may still hold children).
#[derive(Clone, Debug, PartialEq)]
pub enum ElementKind {
    /// Children placed freely, each by its anchor and offset (`UCanvasPanel`).
    Canvas,
    /// Children side by side, `gap` pixels apart (`UHorizontalBox`).
    HorizontalBox { gap: f32 },
    /// Children one under the other (`UVerticalBox`).
    VerticalBox { gap: f32 },
    /// Children on top of each other, the last on top (`UOverlay`).
    Overlay,
    /// Writing (`UTextBlock`).
    Text(TextLook),
    /// A picture from `assets/`, tinted; without a path, a plain block of the tint
    /// (`UImage`).
    Image {
        path: String,
        tint: Rgba,
    },
    /// A box with a background, an edge and round corners; its children sit on
    /// top of each other inside it (`UBorder`).
    Border {
        background: Rgba,
        edge: Rgba,
        edge_width: f32,
        corners: f32,
    },
    /// Empty space of its size (`USpacer`).
    Spacer,
    /// A bar filled from the left, `value` from 0 to 1 (`UProgressBar`).
    ProgressBar {
        value: f32,
        fill: Rgba,
        background: Rgba,
    },
    /// Children in rows of `columns` cells of the same width, `gap` pixels
    /// apart across and down (`UUniformGridPanel`).
    Grid {
        columns: u16,
        gap: [f32; 2],
    },
    /// Children one under the other; the mouse wheel scrolls them when they
    /// don't fit (`UScrollBox`).
    ScrollBox {
        gap: f32,
    },
    /// Clicked with the mouse; holds what it shows, such as text (`UButton`).
    Button(ButtonLook),
    /// A box ticked and unticked by clicking it (`UCheckBox`).
    CheckBox(CheckBoxLook),
    /// A value chosen by dragging a handle along a bar (`USlider`).
    Slider(SliderLook),
    /// One line of writing typed in after clicking it; Enter sends it
    /// (`UEditableTextBox`).
    TextBox(TextBoxLook),
    /// A 3D model in a small scene of its own, which the element's [`ModelView`]
    /// says (an image of a scene capture's render target).
    Model(ModelLook),
}

/// What's behind a model, and what the mouse does to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelLook {
    /// See-through until set: what's behind the element shows.
    pub background: Rgba,
    /// How far dragging turns it: 1 is half a turn across the element's shorter
    /// side, 0 not at all.
    pub turning: f32,
    /// How fast the wheel zooms it: 1 is a tenth for each notch, 0 not at all.
    pub zooming: f32,
}

/// How a button looks, and its colour when the mouse is over it or held on it.
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonLook {
    pub normal: Rgba,
    pub hovered: Rgba,
    pub pressed: Rgba,
    pub edge: Rgba,
    pub edge_width: f32,
    pub corners: f32,
}

impl Default for ButtonLook {
    fn default() -> Self {
        Self {
            normal: [0.25, 0.25, 0.25, 1.0],
            hovered: [0.4, 0.4, 0.4, 1.0],
            pressed: [0.15, 0.15, 0.15, 1.0],
            edge: [0.8, 0.8, 0.8, 1.0],
            edge_width: 1.0,
            corners: 0.0,
        }
    }
}

/// A check box: a square with a mark in it when ticked.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckBoxLook {
    pub checked: bool,
    /// Its side, in design pixels.
    pub size: f32,
    pub background: Rgba,
    pub mark: Rgba,
    pub edge: Rgba,
    pub edge_width: f32,
}

impl Default for CheckBoxLook {
    fn default() -> Self {
        Self {
            checked: false,
            size: 16.0,
            background: [0.1, 0.1, 0.1, 1.0],
            mark: white(),
            edge: [0.8, 0.8, 0.8, 1.0],
            edge_width: 1.0,
        }
    }
}

/// A slider, across. Without a size of its own it's 100 by 12 pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct SliderLook {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    /// Values go up in steps of this much; 0 for any value.
    pub step: f32,
    pub bar: Rgba,
    /// The bar up to the handle.
    pub fill: Rgba,
    pub handle: Rgba,
    /// The handle's width in design pixels.
    pub handle_width: f32,
}

impl Default for SliderLook {
    fn default() -> Self {
        Self {
            value: 0.0,
            min: 0.0,
            max: 1.0,
            step: 0.0,
            bar: [0.2, 0.2, 0.2, 1.0],
            fill: [0.6, 0.6, 0.6, 1.0],
            handle: white(),
            handle_width: 6.0,
        }
    }
}

impl SliderLook {
    /// `value` kept between `min` and `max`, on a step.
    pub fn snap(&self, value: f32) -> f32 {
        let (low, high) = (self.min.min(self.max), self.min.max(self.max));
        let value = if self.step > 0.0 { self.min + ((value - self.min) / self.step).round() * self.step } else { value };
        value.clamp(low, high)
    }

    /// How far along the bar `value` is, 0 to 1.
    pub fn fraction(&self, value: f32) -> f32 {
        let range = self.max - self.min;
        if range == 0.0 { 0.0 } else { ((value - self.min) / range).clamp(0.0, 1.0) }
    }
}

/// A box to type in. Without a width of its own it's 120 pixels wide.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBoxLook {
    /// What's written in it at first, and how it looks.
    pub text: TextLook,
    /// Shown, dimmed, while it's empty: "Enter the code".
    pub hint: String,
    /// The most letters it takes; 0 for no limit.
    pub max_length: u32,
    pub background: Rgba,
    pub edge: Rgba,
    pub edge_width: f32,
}

impl Default for TextBoxLook {
    fn default() -> Self {
        Self {
            text: TextLook::default(),
            hint: String::new(),
            max_length: 0,
            background: [0.05, 0.05, 0.05, 1.0],
            edge: [0.8, 0.8, 0.8, 1.0],
            edge_width: 1.0,
        }
    }
}

fn white() -> Rgba {
    [1.0; 4]
}

/// How writing looks.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLook {
    pub text: String,
    /// Height in design pixels.
    pub size: f32,
    pub colour: Rgba,
    /// A font in `assets/` (`.ttf` or `.otf`), such as a pixel font. Empty for the
    /// engine's own.
    pub font: String,
    /// An edge around the letters, of this colour.
    pub outline: Option<Rgba>,
    /// How thick the outline is, in design pixels (at least one picture pixel).
    pub outline_size: f32,
    pub shadow: Option<Shadow>,
    /// Where each line of it starts, in a box wider than it.
    pub align: Align,
}

impl Default for TextLook {
    fn default() -> Self {
        Self {
            text: String::new(),
            size: 16.0,
            colour: white(),
            font: String::new(),
            outline: None,
            outline_size: 1.0,
            shadow: None,
            align: Align::Start,
        }
    }
}

impl TextLook {
    pub fn new(text: &str) -> Self {
        Self { text: text.into(), ..default() }
    }
}

/// A copy of the writing behind it, moved by `offset` design pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub offset: [f32; 2],
    pub colour: Rgba,
}

impl Default for Shadow {
    fn default() -> Self {
        Self { offset: [1.0, 1.0], colour: [0.0, 0.0, 0.0, 0.8] }
    }
}

/// Where an element goes in its panel, and its size. In design pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// In a canvas: which point of the canvas it's placed from.
    pub anchor: Anchor,
    /// In a canvas: moved from its anchor, x to the right and y down.
    pub offset: [f32; 2],
    pub width: Length,
    pub height: Length,
    /// Smallest and largest size, 0 for no limit.
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// Space inside its edges, around what it holds: left, top, right, bottom.
    pub padding: [f32; 4],
    /// In a box, overlay or border: where it sits in its slot.
    pub align_h: Align,
    pub align_v: Align,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            anchor: Anchor::TopLeft,
            offset: [0.0; 2],
            width: Length::Content,
            height: Length::Content,
            min: [0.0; 2],
            max: [0.0; 2],
            padding: [0.0; 4],
            align_h: Align::Start,
            align_v: Align::Start,
        }
    }
}

impl Layout {
    pub fn at(anchor: Anchor, offset: [f32; 2]) -> Self {
        Self { anchor, offset, ..default() }
    }

    pub fn sized(width: f32, height: f32) -> Self {
        Self { width: Length::Px(width), height: Length::Px(height), ..default() }
    }
}

/// The point of a canvas a child is placed from, as Unreal's anchor presets.
/// The child's own matching point goes there: a child anchored bottom right has
/// its bottom right corner in the canvas's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Centre,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
    /// Covers the whole canvas.
    Stretch,
}

impl Anchor {
    /// Across and down: where along each side.
    pub fn sides(self) -> (Align, Align) {
        use Align::*;
        match self {
            Anchor::TopLeft => (Start, Start),
            Anchor::Top => (Centre, Start),
            Anchor::TopRight => (End, Start),
            Anchor::Left => (Start, Centre),
            Anchor::Centre => (Centre, Centre),
            Anchor::Right => (End, Centre),
            Anchor::BottomLeft => (Start, End),
            Anchor::Bottom => (Centre, End),
            Anchor::BottomRight => (End, End),
            Anchor::Stretch => (Fill, Fill),
        }
    }
}

/// A width or height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// As big as what it holds.
    #[default]
    Content,
    /// This many design pixels.
    Px(f32),
    /// All the room the panel gives it (shared with other `Fill`s in a box).
    Fill,
}

/// Where along a side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Centre,
    End,
    /// The whole side.
    Fill,
}
