//! Turning a [`Widget`] into Bevy UI nodes over a camera's picture.

use bevy::{prelude::*, render::camera::RenderTarget, text::FontSmoothing};

use super::{
    colour,
    input::{keep_held, ControlKind, ScrollArea, WidgetControl, WidgetValue},
    model::ModelNode,
    Align, Element, ElementKind, Length, TextLook, Widget,
};

/// Draws `widget` over `camera`'s picture, until this entity goes. Built again
/// when the widget or the picture's height changes.
#[derive(Component, Clone, Debug)]
pub struct ShownWidget {
    pub widget: Widget,
    pub camera: Entity,
}

/// The node a widget is drawn in, on the [`ShownWidget`]'s entity.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct WidgetRoot {
    pub camera: Entity,
    /// The picture's height it was built for.
    pub height: u32,
}

/// An element of a shown widget, by its name in the widget.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct WidgetPart {
    pub name: String,
    /// Where it is in the widget (see [`Widget::get`]).
    pub path: Vec<usize>,
    /// The element game code made that this shows ([`super::WidgetElement`]).
    pub element: Option<Entity>,
}

/// A copy of text drawn behind it, making its outline.
#[derive(Component, Clone, Copy, Debug)]
pub struct Outline;

/// The filled part of a progress bar.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct ProgressFill;

pub(super) fn show_widgets(
    mut commands: Commands,
    assets: Res<AssetServer>,
    images: Res<Assets<Image>>,
    shown: Query<(Entity, Ref<ShownWidget>, Option<&WidgetRoot>)>,
    cameras: Query<&Camera>,
    controls: Query<(&WidgetPart, &WidgetControl)>,
) {
    for (entity, shown, root) in &shown {
        let height = cameras.get(shown.camera).ok().and_then(|camera| picture_height(camera, &images));
        let fresh = root.is_some_and(|r| Some(r.height) == height && r.camera == shown.camera);
        if fresh && !shown.is_changed() {
            continue;
        }
        commands.entity(entity).despawn_related::<Children>();
        match height {
            Some(height) => {
                let used = controls.iter().filter(|(_, c)| c.widget == entity && (c.hovered || c.held));
                let used: Vec<_> = used.map(|(part, control)| (part.clone(), control.clone())).collect();
                build_widget(&mut commands, &assets, &shown.widget, entity, shown.camera, height);
                if !used.is_empty() {
                    commands.queue(move |world: &mut World| keep_held(world, entity, &used));
                }
            }
            None => {
                commands.entity(entity).remove::<WidgetRoot>();
            }
        }
    }
}

/// The picture's height, also before the first frame is drawn.
fn picture_height(camera: &Camera, images: &Assets<Image>) -> Option<u32> {
    camera.physical_target_size().map(|s| s.y).or_else(|| match &camera.target {
        RenderTarget::Image(image) => images.get(&image.handle).map(|i| i.height()),
        _ => None,
    })
}

/// Makes `root` the widget's node, over `camera`'s picture, `height` lines high,
/// and spawns its elements inside.
pub fn build_widget(commands: &mut Commands, assets: &AssetServer, widget: &Widget, root: Entity, camera: Entity, height: u32) {
    let all = Node {
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        position_type: PositionType::Absolute,
        ..default()
    };
    commands.entity(root).insert((WidgetRoot { camera, height }, all, UiTargetCamera(camera), Pickable::IGNORE));
    let mut builder = Builder { commands, assets, scale: widget.scale(height), root, camera };
    builder.element(&widget.root, root, Slot::Root, &mut Vec::new());
}

/// The kind of panel an element is in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    /// The widget's root: fills the picture.
    Root,
    Canvas,
    Row,
    Column,
    /// On top of the others in the same place: in an overlay, border, image or bar.
    Stack,
    /// The next cell of a grid.
    Cell,
}

struct Builder<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    assets: &'a AssetServer,
    scale: f32,
    /// The widget's root, which its controls report to.
    root: Entity,
    camera: Entity,
}

impl Builder<'_, '_, '_> {
    fn px(&self, v: f32) -> Val {
        Val::Px(v * self.scale)
    }

    /// Design pixels, or no limit for 0.
    fn limit(&self, v: f32) -> Val {
        if v > 0.0 { self.px(v) } else { Val::Auto }
    }

    fn element(&mut self, element: &Element, parent: Entity, slot: Slot, path: &mut Vec<usize>) -> Entity {
        let layout = &element.layout;
        let parent = if slot == Slot::Canvas { self.canvas_slot(element, parent) } else { parent };
        let (across, down) = match slot {
            Slot::Root => (Align::Fill, Align::Fill),
            Slot::Canvas => layout.anchor.sides(),
            _ => (layout.align_h, layout.align_v),
        };
        let across = if layout.width == Length::Fill { Align::Fill } else { across };
        let down = if layout.height == Length::Fill { Align::Fill } else { down };

        // Sliders, text boxes and models have a size of their own when given none.
        let (default_width, default_height) = match &element.kind {
            ElementKind::Slider(_) => (Some(100.0), Some(12.0)),
            ElementKind::TextBox(_) => (Some(120.0), None),
            ElementKind::CheckBox(look) => (Some(look.size), Some(look.size)),
            ElementKind::Model(_) => (Some(100.0), Some(100.0)),
            _ => (None, None),
        };
        let size = |length: Length, default: Option<f32>| match (length, default) {
            (Length::Px(v), _) | (Length::Content, Some(v)) => self.px(v),
            _ => Val::Auto,
        };
        let mut node = Node {
            width: size(layout.width, default_width),
            height: size(layout.height, default_height),
            min_width: self.limit(layout.min[0]),
            min_height: self.limit(layout.min[1]),
            max_width: self.limit(layout.max[0]),
            max_height: self.limit(layout.max[1]),
            padding: UiRect::new(
                self.px(layout.padding[0]),
                self.px(layout.padding[2]),
                self.px(layout.padding[1]),
                self.px(layout.padding[3]),
            ),
            ..default()
        };
        place(&mut node, slot, across, down);

        let name = if element.name.is_empty() { element.kind.label().to_owned() } else { element.name.clone() };
        let visibility = if element.visible { Visibility::Inherited } else { Visibility::Hidden };
        let common = (WidgetPart { name: element.name.clone(), path: path.clone(), element: element.handle }, Name::new(name), visibility, Pickable::IGNORE, ChildOf(parent));

        let mut holds = Some(Slot::Stack);
        let entity = match &element.kind {
            ElementKind::Canvas => {
                holds = Some(Slot::Canvas);
                self.commands.spawn((node, common)).id()
            }
            ElementKind::HorizontalBox { gap } => {
                holds = Some(Slot::Row);
                node.flex_direction = FlexDirection::Row;
                node.align_items = AlignItems::FlexStart;
                node.column_gap = self.px(*gap);
                self.commands.spawn((node, common)).id()
            }
            ElementKind::VerticalBox { gap } => {
                holds = Some(Slot::Column);
                node.flex_direction = FlexDirection::Column;
                node.align_items = AlignItems::FlexStart;
                node.row_gap = self.px(*gap);
                self.commands.spawn((node, common)).id()
            }
            ElementKind::Overlay | ElementKind::Spacer => {
                self.commands.spawn((stack(node), common)).id()
            }
            ElementKind::Image { path, tint } => {
                let node = stack(node);
                if path.is_empty() {
                    self.commands.spawn((node, BackgroundColor(colour(*tint)), common)).id()
                } else if crate::material::is_material_file(path) {
                    // A widget material: drawn with its blocks ([`super::material`]).
                    self.commands.spawn((node, super::material::MaterialImage::new(path, *tint), common)).id()
                } else {
                    let image = ImageNode { image: self.assets.load(path), color: colour(*tint), ..default() };
                    self.commands.spawn((node, image, common)).id()
                }
            }
            ElementKind::Border { background, edge, edge_width, corners } => {
                let mut node = stack(node);
                node.border = UiRect::all(self.px(*edge_width));
                self.commands
                    .spawn((
                        node,
                        BackgroundColor(colour(*background)),
                        BorderColor(colour(*edge)),
                        BorderRadius::all(self.px(*corners)),
                        common,
                    ))
                    .id()
            }
            ElementKind::ProgressBar { value, fill, background } => {
                let bar = self.commands.spawn((stack(node), BackgroundColor(colour(*background)), common)).id();
                let mut part = Node { width: Val::Percent(value.clamp(0.0, 1.0) * 100.0), ..default() };
                place(&mut part, Slot::Stack, Align::Start, Align::Fill);
                self.commands.spawn((ProgressFill, part, BackgroundColor(colour(*fill)), Pickable::IGNORE, ChildOf(bar)));
                bar
            }
            ElementKind::Text(look) => {
                // Text holds nothing else.
                holds = None;
                self.text(look, node, common)
            }
            ElementKind::Grid { columns, gap } => {
                holds = Some(Slot::Cell);
                node.display = Display::Grid;
                node.grid_template_columns = vec![RepeatedGridTrack::fr((*columns).max(1), 1.0)];
                node.column_gap = self.px(gap[0]);
                node.row_gap = self.px(gap[1]);
                self.commands.spawn((node, common)).id()
            }
            ElementKind::ScrollBox { gap } => {
                holds = Some(Slot::Column);
                node.flex_direction = FlexDirection::Column;
                node.align_items = AlignItems::FlexStart;
                node.row_gap = self.px(*gap);
                node.overflow = Overflow::scroll_y();
                self.commands.spawn((node, ScrollArea { widget: self.root }, ScrollPosition::default(), common)).id()
            }
            ElementKind::Button(look) => {
                let mut node = stack(node);
                node.border = UiRect::all(self.px(look.edge_width));
                let control = self.control(ControlKind::Button(look.clone()));
                self.commands
                    .spawn((
                        node,
                        BackgroundColor(colour(look.normal)),
                        BorderColor(colour(look.edge)),
                        BorderRadius::all(self.px(look.corners)),
                        control,
                        common,
                    ))
                    .id()
            }
            ElementKind::CheckBox(look) => {
                holds = None;
                let mut node = stack(node);
                node.border = UiRect::all(self.px(look.edge_width));
                node.padding = UiRect::all(self.px(look.size * 0.2));
                let colours = (BackgroundColor(colour(look.background)), BorderColor(colour(look.edge)));
                let checkbox = self.commands.spawn((node, colours, common)).id();
                // The mark shows by its colour: UI hidden and shown again isn't
                // always drawn again.
                let alpha = if look.checked { look.mark[3] } else { 0.0 };
                let mut mark = Node::default();
                place(&mut mark, Slot::Stack, Align::Fill, Align::Fill);
                let mark = self.piece(checkbox, mark, colour(look.mark).with_alpha(alpha));
                let control = self.control(ControlKind::CheckBox { mark, colour: look.mark });
                self.commands.entity(checkbox).insert((control, WidgetValue::Checked(look.checked)));
                checkbox
            }
            ElementKind::Slider(look) => {
                holds = None;
                let slider = self.commands.spawn((node, common)).id();
                let value = look.snap(look.value);
                let along = look.fraction(value) * 100.0;
                let bar = |left: Val, width: Val| Node {
                    position_type: PositionType::Absolute,
                    left,
                    width,
                    top: Val::Percent(35.0),
                    height: Val::Percent(30.0),
                    ..default()
                };
                self.piece(slider, bar(Val::ZERO, Val::Percent(100.0)), colour(look.bar));
                let fill = self.piece(slider, bar(Val::ZERO, Val::Percent(along)), colour(look.fill));
                let handle = Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(along),
                    margin: UiRect::left(self.px(-look.handle_width / 2.0)),
                    width: self.px(look.handle_width),
                    height: Val::Percent(100.0),
                    ..default()
                };
                let handle = self.piece(slider, handle, colour(look.handle));
                let control = self.control(ControlKind::Slider { look: look.clone(), fill, handle });
                self.commands.entity(slider).insert((control, WidgetValue::Number(value)));
                slider
            }
            ElementKind::TextBox(look) => {
                holds = None;
                let mut node = stack(node);
                node.border = UiRect::all(self.px(look.edge_width));
                let colours = (BackgroundColor(colour(look.background)), BorderColor(colour(look.edge)));
                let text_box = self.commands.spawn((node, colours, common)).id();
                // Two pieces of writing that never change colour (Bevy may then
                // draw a black box): the hint and what's typed.
                let mut hint_look = look.text.clone();
                hint_look.colour[3] *= 0.45;
                let shown = |empty: bool| if empty { look.hint.as_str() } else { "" };
                let hint = self.writing(&hint_look, shown(look.text.text.is_empty()), text_box);
                let typed = self.writing(&look.text, &look.text.text, text_box);
                let control = self.control(ControlKind::TextBox { look: look.clone(), typed, hint });
                self.commands.entity(text_box).insert((control, WidgetValue::Text(look.text.text.clone())));
                text_box
            }
            ElementKind::Model(look) => {
                let shows = ModelNode { camera: self.camera, opacity: 1.0 };
                let model = self.commands.spawn((stack(node), BackgroundColor(colour(look.background)), shows, common)).id();
                // Left to what's behind it while the mouse does nothing to it.
                if look.turning != 0.0 || look.zooming != 0.0 {
                    let control = self.control(ControlKind::Model { turning: look.turning, zooming: look.zooming, from: None });
                    self.commands.entity(model).insert(control);
                }
                model
            }
        };
        if let Some(holds) = holds {
            for (i, child) in element.children.iter().enumerate() {
                path.push(i);
                self.element(child, entity, holds, path);
                path.pop();
            }
        } else if !element.children.is_empty() {
            warn!("Widget: {} \"{}\" can't hold other elements", element.kind.label(), element.name);
        }
        entity
    }

    /// In a canvas, each child sits in a node the canvas's size, moved by its
    /// offset, which puts it at its anchor.
    fn canvas_slot(&mut self, element: &Element, canvas: Entity) -> Entity {
        let [x, y] = element.layout.offset;
        let (across, down) = element.layout.anchor.sides();
        let node = Node {
            position_type: PositionType::Absolute,
            left: self.px(x),
            right: self.px(-x),
            top: self.px(y),
            bottom: self.px(-y),
            flex_direction: FlexDirection::Row,
            justify_content: match across {
                Align::Start | Align::Fill => JustifyContent::FlexStart,
                Align::Centre => JustifyContent::Center,
                Align::End => JustifyContent::FlexEnd,
            },
            align_items: match down {
                Align::Start => AlignItems::FlexStart,
                Align::Centre => AlignItems::Center,
                Align::End => AlignItems::FlexEnd,
                Align::Fill => AlignItems::Stretch,
            },
            ..default()
        };
        self.commands.spawn((node, Name::new("Canvas Slot"), Pickable::IGNORE, ChildOf(canvas))).id()
    }

    fn control(&self, kind: ControlKind) -> WidgetControl {
        WidgetControl { widget: self.root, hovered: false, held: false, kind }
    }

    /// A plain coloured part of a control.
    fn piece(&mut self, control: Entity, node: Node, colour: Color) -> Entity {
        self.commands.spawn((node, BackgroundColor(colour), Pickable::IGNORE, ChildOf(control))).id()
    }

    /// Writing inside a control, at the start of the line, in the middle.
    fn writing(&mut self, look: &TextLook, text: &str, control: Entity) -> Entity {
        let mut node = Node::default();
        place(&mut node, Slot::Stack, Align::Start, Align::Centre);
        let words = (Text(text.into()), self.font(look), TextColor(colour(look.colour)));
        self.commands.spawn((node, words, Pickable::IGNORE, ChildOf(control))).id()
    }

    fn font(&self, look: &TextLook) -> TextFont {
        TextFont {
            font: if look.font.is_empty() { default() } else { self.assets.load(&look.font) },
            font_size: look.size * self.scale,
            font_smoothing: FontSmoothing::None,
            ..default()
        }
    }

    fn text(&mut self, look: &TextLook, node: Node, common: impl Bundle) -> Entity {
        let font = self.font(look);
        let shadow = look.shadow.as_ref().map(|s| TextShadow {
            offset: Vec2::from(s.offset) * self.scale,
            color: colour(s.colour),
        });
        let lines = TextLayout::new_with_justify(match look.align {
            Align::Start => JustifyText::Left,
            Align::Centre => JustifyText::Center,
            Align::End => JustifyText::Right,
            Align::Fill => JustifyText::Justified,
        });
        // Outlined, each copy is as wide as the box its lines are placed in.
        let across = if look.align == Align::Start { Align::Start } else { Align::Fill };
        let words = (Text(look.text.clone()), font.clone(), TextColor(colour(look.colour)), lines);
        let Some(outline) = look.outline else {
            let text = self.commands.spawn((node, words, common)).id();
            if let Some(shadow) = shadow {
                self.commands.entity(text).insert(shadow);
            }
            return text;
        };
        // An outline: the same text in its colour, a pixel off each way, behind.
        let holder = self.commands.spawn((stack(node), common)).id();
        let step = (look.outline_size * self.scale).round().max(1.0);
        for (x, y) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let mut node = Node { left: Val::Px(x as f32 * step), top: Val::Px(y as f32 * step), ..default() };
            place(&mut node, Slot::Stack, across, Align::Start);
            let copy = (Text(look.text.clone()), font.clone(), TextColor(colour(outline)), lines);
            self.commands.spawn((Outline, node, copy, Pickable::IGNORE, ChildOf(holder)));
        }
        let mut node = Node::default();
        place(&mut node, Slot::Stack, across, Align::Start);
        let text = self.commands.spawn((node, words, Pickable::IGNORE, ChildOf(holder))).id();
        if let Some(shadow) = shadow {
            self.commands.entity(text).insert(shadow);
        }
        holder
    }
}

/// A node whose children all sit in the same place, the last on top: a grid of
/// one cell.
fn stack(node: Node) -> Node {
    Node {
        display: Display::Grid,
        grid_template_columns: vec![RepeatedGridTrack::fr(1, 1.0)],
        grid_template_rows: vec![RepeatedGridTrack::fr(1, 1.0)],
        ..node
    }
}

/// Where a node goes in its panel, across and down.
fn place(node: &mut Node, slot: Slot, across: Align, down: Align) {
    match slot {
        Slot::Root => (node.width, node.height) = (Val::Percent(100.0), Val::Percent(100.0)),
        // The canvas slot places it; filling the slot is all that's left.
        Slot::Canvas => {
            if across == Align::Fill {
                (node.flex_grow, node.flex_basis) = (1.0, Val::Px(0.0));
                // It may shrink below what it holds, unless it has a minimum.
                if node.min_width == Val::Auto {
                    node.min_width = Val::ZERO;
                }
            }
            if down == Align::Fill {
                node.align_self = AlignSelf::Stretch;
            }
        }
        Slot::Row | Slot::Column => {
            let (along, side) = if slot == Slot::Row { (across, down) } else { (down, across) };
            // Along the box: share its room, or be pushed by space that's left.
            let (before, after) = match along {
                Align::Fill => {
                    node.flex_grow = 1.0;
                    node.flex_basis = Val::Px(0.0);
                    (Val::ZERO, Val::ZERO)
                }
                Align::Start => (Val::ZERO, Val::ZERO),
                Align::Centre => (Val::Auto, Val::Auto),
                Align::End => (Val::Auto, Val::ZERO),
            };
            node.align_self = match side {
                Align::Start => AlignSelf::FlexStart,
                Align::Centre => AlignSelf::Center,
                Align::End => AlignSelf::FlexEnd,
                Align::Fill => AlignSelf::Stretch,
            };
            if slot == Slot::Row {
                (node.margin.left, node.margin.right) = (before, after);
            } else {
                (node.margin.top, node.margin.bottom) = (before, after);
            }
        }
        Slot::Stack | Slot::Cell => {
            if slot == Slot::Stack {
                node.grid_row = GridPlacement::start(1);
                node.grid_column = GridPlacement::start(1);
            }
            node.justify_self = match across {
                Align::Start => JustifySelf::Start,
                Align::Centre => JustifySelf::Center,
                Align::End => JustifySelf::End,
                Align::Fill => JustifySelf::Stretch,
            };
            node.align_self = match down {
                Align::Start => AlignSelf::Start,
                Align::Centre => AlignSelf::Center,
                Align::End => AlignSelf::End,
                Align::Fill => AlignSelf::Stretch,
            };
        }
    }
}
