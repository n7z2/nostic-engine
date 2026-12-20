//! Widgets made from game code, element by element, like building UMG widgets
//! in Unreal C++: a root over the player's view (`widgets.create_on_screen`,
//! Unreal `CreateWidget` + `AddToViewport`), on a panel in the level
//! (`widgets.create_on_panel`, a Widget Component in World space) or over a
//! placed camera's picture (`widgets.create_on_camera`, a widget drawn into a
//! render target); elements added to it and to each other (`widgets.add`,
//! Unreal `ConstructWidget` + `AddChild`), then changed while playing
//! (`widgets.set_text`, `set_anchor`...). Guide: `docs/manual/ActorContext.md`,
//! "widgets".
//!
//! Each element is an entity with a [`WidgetElement`], which is its handle; its
//! children point at it with [`ElementOf`]. Once a frame the tree of each root
//! that changed is gathered into a [`Widget`] and drawn with [`ShownWidget`]
//! once. Text, visibility, a bar's or control's value, opacity and
//! translation (and the blinks, fades and moves played on them, see `anim.rs`)
//! are changed in the nodes already drawn; anything else draws the root again.
//!
//! Buttons call a function of the actor that asked (`widgets.on_clicked`,
//! Unreal `UButton::OnClicked`), and check boxes, sliders and text boxes when
//! the player changes them (`on_check_changed`, `on_value_changed`,
//! `on_text_changed`, `on_text_committed`). Everything made goes when play stops.

use std::{any::Any, collections::HashSet, sync::Arc};

use bevy::{ecs::event::EventCursor, log::warn_once, prelude::*};

use super::{
    anim::ElementAnimations,
    build::{show_widgets, ProgressFill, ShownWidget, WidgetPart},
    Align, Anchor, ButtonLook, Change, CheckBoxLook, Ease, Element, ElementKind, Length, ModelLook, ModelView, Rgba, Shadow, SliderLook,
    TextBoxLook, TextCommit, TextLook, Widget, WidgetEvent, WidgetSays, WidgetValue,
};
use crate::{
    actor::{call_actor, ActorContext, Call, PlaySet, StopSet},
    cctv::Lens,
    level::{LevelObject, ObjectKind},
    render::NosScreenCamera,
    widget::world::WidgetPanel,
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<WidgetClicks>()
        .add_systems(
            Update,
            tell_controls.in_set(PlaySet::Input).after(super::WidgetSet::Controls).run_if(in_state(EngineMode::Playing)),
        )
        .add_systems(PostUpdate, show_roots.before(show_widgets))
        .add_systems(OnExit(EngineMode::Playing), remove_all.after(StopSet::EndPlay).before(StopSet::Restore));
}

/// One element made by game code; its entity is its handle. Its `children` stay
/// empty: those are the entities [`ElementOf`] it.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct WidgetElement(pub Element);

/// The element this one is in.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = ElementChildren)]
pub struct ElementOf(pub Entity);

/// The elements in this one, in the order they were added (the first at the
/// back, or first in a row).
#[derive(Component, Debug, Default)]
#[relationship_target(relationship = ElementOf, linked_spawn)]
pub struct ElementChildren(Vec<Entity>);

impl ElementChildren {
    pub fn list(&self) -> &[Entity] {
        &self.0
    }
}

/// A root made by `widgets.create_on_screen`: drawn over the player's view, in
/// front of those with a lower `z_order`.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRoot {
    pub z_order: i32,
}

/// A root made by `widgets.create_on_panel`: drawn on the panel of this level
/// object ([`ObjectKind::Panel`]), in the panel's own pixels.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelRoot(pub Entity);

/// A root made by `widgets.create_on_camera`: drawn over the picture of this
/// placed camera ([`ObjectKind::Camera`]), so it shows on the TVs tuned to it.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraRoot(pub Entity);

/// What `widgets.add` makes. In C: `NOS_WIDGET_*`, the same order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum WidgetType {
    /// Children placed freely, each by its anchor and position (Unreal `UCanvasPanel`).
    Canvas,
    /// Children side by side (`UHorizontalBox`).
    Row,
    /// Children one under the other (`UVerticalBox`).
    Column,
    /// Children on top of each other, the last on top (`UOverlay`).
    Overlay,
    /// Children in rows of `set_columns` cells (`UUniformGridPanel`).
    Grid,
    /// A column the mouse wheel scrolls when it doesn't fit (`UScrollBox`).
    ScrollBox,
    /// Writing (`UTextBlock`).
    Text,
    /// A picture from `assets/`, or a plain block of its colour (`UImage`).
    Image,
    /// A background behind what it holds (`UBorder`).
    Box,
    /// Clicked with the mouse; holds what it shows (`UButton`).
    Button,
    /// A bar filled from the left (`UProgressBar`).
    ProgressBar,
    /// Empty room of its size (`USpacer`).
    Spacer,
    /// A box ticked and unticked by clicking it (`UCheckBox`).
    CheckBox,
    /// A value chosen by dragging a handle along a bar (`USlider`).
    Slider,
    /// One line of writing typed in after clicking it (`UEditableTextBox`).
    TextBox,
    /// A 3D model in a small scene of its own (a `UImage` of a scene capture).
    Model,
}

impl WidgetType {
    pub const ALL: [WidgetType; 16] = [
        WidgetType::Canvas,
        WidgetType::Row,
        WidgetType::Column,
        WidgetType::Overlay,
        WidgetType::Grid,
        WidgetType::ScrollBox,
        WidgetType::Text,
        WidgetType::Image,
        WidgetType::Box,
        WidgetType::Button,
        WidgetType::ProgressBar,
        WidgetType::Spacer,
        WidgetType::CheckBox,
        WidgetType::Slider,
        WidgetType::TextBox,
        WidgetType::Model,
    ];

    /// From its number in C; none for one it doesn't know.
    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// A new element of this type, as `widgets.add` makes it.
    pub fn kind(self) -> ElementKind {
        match self {
            WidgetType::Canvas => ElementKind::Canvas,
            WidgetType::Row => ElementKind::HorizontalBox { gap: 0.0 },
            WidgetType::Column => ElementKind::VerticalBox { gap: 0.0 },
            WidgetType::Overlay => ElementKind::Overlay,
            WidgetType::Grid => ElementKind::Grid { columns: 2, gap: [0.0; 2] },
            WidgetType::ScrollBox => ElementKind::ScrollBox { gap: 0.0 },
            WidgetType::Text => ElementKind::Text(TextLook::default()),
            WidgetType::Image => ElementKind::Image { path: String::new(), tint: [1.0; 4] },
            WidgetType::Box => ElementKind::Border { background: [0.0, 0.0, 0.0, 0.6], edge: [1.0; 4], edge_width: 0.0, corners: 0.0 },
            WidgetType::Button => ElementKind::Button(ButtonLook::default()),
            WidgetType::ProgressBar => {
                ElementKind::ProgressBar { value: 0.0, fill: [1.0; 4], background: [0.2, 0.2, 0.2, 1.0] }
            }
            WidgetType::Spacer => ElementKind::Spacer,
            WidgetType::CheckBox => ElementKind::CheckBox(CheckBoxLook::default()),
            WidgetType::Slider => ElementKind::Slider(SliderLook::default()),
            WidgetType::TextBox => ElementKind::TextBox(TextBoxLook::default()),
            WidgetType::Model => ElementKind::Model(ModelLook::default()),
        }
    }
}

impl Anchor {
    pub const ALL: [Anchor; 10] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Centre,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
        Anchor::Stretch,
    ];

    /// From its number in C (`NOS_ANCHOR_*`, this order); none for one it doesn't know.
    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }
}

impl Align {
    /// From its number in C (`NOS_ALIGN_*`: start, centre, end, fill).
    pub fn from_index(index: u32) -> Option<Self> {
        [Align::Start, Align::Centre, Align::End, Align::Fill].get(index as usize).copied()
    }
}

/// A colour as the widgets keep it.
pub(crate) fn rgba(colour: Color) -> Rgba {
    colour.to_srgba().to_f32_array()
}

/// A function of class `T` that a button calls: `Self::pressed` for
/// `fn pressed(&mut self, ctx: &mut ActorContext, button: Entity)`.
pub type ClickFunction<T> = for<'a, 'b, 'w> fn(&'a mut T, &'b mut ActorContext<'w>, Entity);

/// A function of class `T` that a check box calls when the player ticks or
/// unticks it, with the check box and whether it's ticked now.
pub type CheckFunction<T> = for<'a, 'b, 'w> fn(&'a mut T, &'b mut ActorContext<'w>, Entity, bool);

/// A function of class `T` that a slider calls when the player moves it, with
/// the slider and its value now.
pub type ValueFunction<T> = for<'a, 'b, 'w> fn(&'a mut T, &'b mut ActorContext<'w>, Entity, f32);

/// A function of class `T` that a text box calls with its writing, each time
/// the player changes it.
pub type TextFunction<T> = for<'a, 'b, 'w, 't> fn(&'a mut T, &'b mut ActorContext<'w>, Entity, &'t str);

/// A function of class `T` that a text box calls with its writing when the
/// player is done with it, and how: Enter, clicked off or Escape.
pub type CommitFunction<T> = for<'a, 'b, 'w, 't> fn(&'a mut T, &'b mut ActorContext<'w>, Entity, &'t str, TextCommit);

/// What a control calls: a Rust class's function ([`ClickFunction`],
/// [`CheckFunction`]...), or nothing for a C++ class, whose header keeps the
/// function and is told the control and what happened.
pub(crate) type Callback = Arc<dyn Any + Send + Sync>;

/// What a binding is called for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Listen {
    Clicked,
    CheckChanged,
    ValueChanged,
    TextChanged,
    TextCommitted,
}

impl Listen {
    /// From its number in C (`NOS_CHANGED_*` / `NOS_COMMITTED_TEXT`).
    pub(crate) fn from_index(index: u32) -> Option<Self> {
        [Listen::CheckChanged, Listen::ValueChanged, Listen::TextChanged, Listen::TextCommitted].get(index as usize).copied()
    }
}

impl Listen {
    fn hears(self, says: &WidgetSays) -> bool {
        match (self, says) {
            (Listen::Clicked, WidgetSays::Clicked) => true,
            (Listen::CheckChanged, WidgetSays::Changed(WidgetValue::Checked(_))) => true,
            (Listen::ValueChanged, WidgetSays::Changed(WidgetValue::Number(_))) => true,
            (Listen::TextChanged, WidgetSays::Changed(WidgetValue::Text(_))) => true,
            (Listen::TextCommitted, WidgetSays::Committed(..)) => true,
            _ => false,
        }
    }
}

struct Binding {
    control: Entity,
    owner: Entity,
    listen: Listen,
    callback: Option<Callback>,
}

/// Which actors' functions each button and control calls.
#[derive(Resource, Default)]
pub(crate) struct WidgetClicks(Vec<Binding>);

impl WidgetClicks {
    /// An actor ended: its buttons call it no more.
    pub(crate) fn clear_for(&mut self, owner: Entity) {
        self.0.retain(|b| b.owner != owner);
    }
}

/// A new root over the player's view; its handle.
pub(crate) fn create_on_screen(world: &mut World, z_order: i32) -> Entity {
    let root = WidgetElement(Element::new("Root", ElementKind::Canvas));
    world.spawn((Name::new("Widget: Root"), root, ScreenRoot { z_order }, GlobalZIndex(z_order))).id()
}

fn new_root() -> (Name, WidgetElement) {
    (Name::new("Widget: Root"), WidgetElement(Element::new("Root", ElementKind::Canvas)))
}

/// A new root on the panel of `object`; none if it isn't a panel.
pub(crate) fn create_on_panel(world: &mut World, object: Entity) -> Option<Entity> {
    if !world.get::<LevelObject>(object).is_some_and(|o| matches!(o.0, ObjectKind::Panel(_))) {
        warn!("widgets.create_on_panel: that isn't a Panel placed in the level");
        return None;
    }
    Some(world.spawn((new_root(), PanelRoot(object))).id())
}

/// A new root over the picture of the placed camera `object`; none if it isn't one.
pub(crate) fn create_on_camera(world: &mut World, object: Entity) -> Option<Entity> {
    if !world.get::<LevelObject>(object).is_some_and(|o| matches!(o.0, ObjectKind::Camera(_))) {
        warn!("widgets.create_on_camera: that isn't a Security Camera placed in the level");
        return None;
    }
    Some(world.spawn((new_root(), CameraRoot(object))).id())
}

/// A new element of type `kind` in `parent`, last; none if `parent` isn't an
/// element made from code, or holds nothing (text).
pub(crate) fn add(world: &mut World, parent: Entity, kind: WidgetType, name: &str) -> Option<Entity> {
    let holder = &world.get::<WidgetElement>(parent)?.0;
    if !holder.kind.holds_children() {
        warn!("widgets.add: {} \"{}\" can't hold other elements", holder.kind.label(), holder.name);
        return None;
    }
    let element = WidgetElement(Element::new(name, kind.kind()));
    let added = world.spawn((Name::new(format!("Widget: {name}")), element, ElementOf(parent))).id();
    if kind == WidgetType::Model {
        world.entity_mut(added).insert(ModelView::default());
    }
    Some(added)
}

/// Takes an element away with everything in it; a root leaves the screen.
pub(crate) fn remove(world: &mut World, element: Entity) {
    if world.get::<WidgetElement>(element).is_none() {
        return;
    }
    if let Some(parent) = world.get::<ElementOf>(element).map(|p| p.0) {
        // Drawn again without it.
        if let Some(mut parent) = world.get_mut::<WidgetElement>(parent) {
            parent.set_changed();
        }
    }
    let mut gone = vec![element];
    let mut at = 0;
    while let Some(&e) = gone.get(at) {
        gone.extend(world.get::<ElementChildren>(e).map(|c| c.0.clone()).unwrap_or_default());
        at += 1;
    }
    if let Some(mut clicks) = world.get_resource_mut::<WidgetClicks>() {
        clicks.0.retain(|b| !gone.contains(&b.control));
    }
    // A text box typed in goes: the keys are the game's again.
    let focused = world.get_resource::<super::WidgetFocus>().and_then(|f| f.0);
    if focused.and_then(|f| world.get::<WidgetPart>(f)).and_then(|p| p.element).is_some_and(|e| gone.contains(&e)) {
        world.resource_mut::<super::WidgetFocus>().0 = None;
    }
    world.despawn(element);
}

/// The first element called `name`: `under` itself, or in it, parents before
/// their children.
pub(crate) fn find(world: &World, under: Entity, name: &str) -> Option<Entity> {
    if world.get::<WidgetElement>(under)?.0.name == name {
        return Some(under);
    }
    let children = world.get::<ElementChildren>(under).map(|c| c.0.clone()).unwrap_or_default();
    children.into_iter().find_map(|child| find(world, child, name))
}

/// Changes an element with `change`, which says false if the element has no
/// such thing. Drawn again if that changed it.
pub(crate) fn edit(world: &mut World, element: Entity, what: &str, change: impl FnOnce(&mut Element) -> bool) {
    let Some(mut held) = world.get_mut::<WidgetElement>(element) else { return };
    let mut new = held.0.clone();
    if !change(&mut new) {
        warn_once!("widgets.{what}: a {} has nothing to change for it", held.0.kind.label());
        return;
    }
    if new != held.0 {
        held.0 = new;
    }
}

/// Like [`edit`], but changes the nodes that already show it with `nodes`
/// instead of drawing its root again.
fn edit_in_place(
    world: &mut World,
    element: Entity,
    what: &str,
    change: impl Fn(&mut Element) -> bool,
    nodes: impl Fn(&mut World, Entity),
) {
    let Some(held) = world.get::<WidgetElement>(element) else { return };
    let mut new = held.0.clone();
    if !change(&mut new) {
        warn_once!("widgets.{what}: a {} has nothing to change for it", held.0.kind.label());
        return;
    }
    if new == held.0 {
        return;
    }
    let mut parts = world.query::<(Entity, &WidgetPart)>();
    let shown: Vec<(Entity, Vec<usize>)> =
        parts.iter(world).filter(|(_, p)| p.element == Some(element)).map(|(e, p)| (e, p.path.clone())).collect();
    let Some(mut held) = world.get_mut::<WidgetElement>(element) else { return };
    if shown.is_empty() {
        // Not drawn yet: it will be, as it is now.
        held.0 = new;
        return;
    }
    held.bypass_change_detection().0 = new;
    let root = root_of(world, element);
    for (node, path) in shown {
        // The root's copy too, for when it's drawn again at another size.
        if let Some(mut root) = world.get_mut::<ShownWidget>(root) {
            if let Some(copy) = root.bypass_change_detection().widget.get_mut(&path) {
                change(copy);
            }
        }
        nodes(world, node);
    }
}

fn root_of(world: &World, mut element: Entity) -> Entity {
    while let Some(parent) = world.get::<ElementOf>(element) {
        element = parent.0;
    }
    element
}

/// The node and the pieces it's drawn with (a text's outline copies, a bar's fill).
fn node_and_pieces(world: &World, node: Entity) -> Vec<Entity> {
    let mut all = vec![node];
    all.extend(world.get::<Children>(node).into_iter().flatten().copied());
    all
}

pub(crate) fn set_text(world: &mut World, element: Entity, text: &str) {
    // No longer than a text box takes.
    let text = match world.get::<WidgetElement>(element).map(|e| &e.0.kind) {
        Some(ElementKind::TextBox(look)) => cut(text, look.max_length),
        _ => text,
    };
    let change = |e: &mut Element| match &mut e.kind {
        ElementKind::Text(look) | ElementKind::TextBox(TextBoxLook { text: look, .. }) => {
            look.text = text.to_owned();
            true
        }
        _ => false,
    };
    let text_box = world.get::<WidgetElement>(element).is_some_and(|e| matches!(e.0.kind, ElementKind::TextBox(_)));
    if text_box {
        // Its control shows it, with the caret and hint.
        let value = WidgetValue::Text(text.to_owned());
        edit_in_place(world, element, "set_text", change, |world, node| set_value_of(world, node, value.clone()));
        return;
    }
    edit_in_place(world, element, "set_text", change, |world, node| {
        for piece in node_and_pieces(world, node) {
            if let Some(mut words) = world.get_mut::<Text>(piece) {
                words.0 = text.to_owned();
            }
        }
    });
}

/// `text`'s first `letters` letters; all of it for 0.
fn cut(text: &str, letters: u32) -> &str {
    match text.char_indices().nth(letters as usize) {
        Some((at, _)) if letters > 0 => &text[..at],
        _ => text,
    }
}

/// Whether all of `values` are numbers (not NaN or infinite); warns once if not.
pub(super) fn finite(what: &str, values: &[f32]) -> bool {
    let ok = values.iter().all(|v| v.is_finite());
    if !ok {
        warn_once!("widgets.{what}: needs numbers, not NaN or infinity; left as it was");
    }
    ok
}

/// What a text or text box says; empty for anything else.
pub(crate) fn text(world: &World, element: Entity) -> String {
    match world.get::<WidgetElement>(element).map(|e| &e.0.kind) {
        Some(ElementKind::Text(look) | ElementKind::TextBox(TextBoxLook { text: look, .. })) => look.text.clone(),
        _ => String::new(),
    }
}

/// A drawn control's value, which it then shows.
fn set_value_of(world: &mut World, node: Entity, value: WidgetValue) {
    if let Some(mut now) = world.get_mut::<WidgetValue>(node) {
        now.set_if_neq(value);
    }
}

pub(crate) fn set_checked(world: &mut World, element: Entity, checked: bool) {
    let change = |e: &mut Element| match &mut e.kind {
        ElementKind::CheckBox(look) => {
            look.checked = checked;
            true
        }
        _ => false,
    };
    edit_in_place(world, element, "set_checked", change, |world, node| {
        set_value_of(world, node, WidgetValue::Checked(checked));
    });
}

/// Whether a check box is ticked; false for anything else.
pub(crate) fn is_checked(world: &World, element: Entity) -> bool {
    world.get::<WidgetElement>(element).is_some_and(|e| matches!(e.0.kind, ElementKind::CheckBox(CheckBoxLook { checked: true, .. })))
}

/// Whether the mouse is over the element: over the box it's drawn in, shown,
/// on the picture its widget is on (any element, a box or a text too; also where
/// another element covers it). False while it isn't drawn, and while the game
/// has the mouse (the screen's pointer is then held at the middle, over
/// nothing); the world pointer aimed at a panel still hovers that panel's.
pub(crate) fn is_hovered(world: &mut World, element: Entity) -> bool {
    let Some(pointer) = world.get_resource::<super::WidgetPointer>() else { return false };
    let (Some(camera), Some(at)) = (pointer.camera, pointer.position) else { return false };
    let from_world_pointer = world.get_resource::<super::WorldPointer>().is_some_and(|w| w.on == Some(camera));
    if crate::player::is_mouse_captured(world) && !from_world_pointer {
        return false;
    }
    let mut parts = world.query::<(Entity, &WidgetPart, &ComputedNode, &GlobalTransform, Option<&InheritedVisibility>)>();
    let under: Vec<Entity> = parts
        .iter(world)
        .filter(|(_, part, node, place, shown)| {
            part.element == Some(element) && shown.is_none_or(|v| v.get()) && super::input::covers(node, place, at)
        })
        .map(|(node, ..)| node)
        .collect();
    under.into_iter().any(|node| {
        // The camera of the widget it's in.
        let mut now = Some(node);
        while let Some(e) = now {
            if let Some(shown) = world.get::<ShownWidget>(e) {
                return shown.camera == camera;
            }
            now = world.get::<ChildOf>(e).map(|c| c.parent());
        }
        false
    })
}

pub(crate) fn set_value(world: &mut World, element: Entity, value: f32) {
    let Some(ElementKind::Slider(look)) = world.get::<WidgetElement>(element).map(|e| &e.0.kind) else {
        if world.get::<WidgetElement>(element).is_some() {
            warn_once!("widgets.set_value: only a slider has a value to set (a bar's is set_progress)");
        }
        return;
    };
    let value = if value.is_nan() { look.min } else { look.snap(value) };
    let change = |e: &mut Element| match &mut e.kind {
        ElementKind::Slider(look) => {
            look.value = value;
            true
        }
        _ => false,
    };
    edit_in_place(world, element, "set_value", change, |world, node| set_value_of(world, node, WidgetValue::Number(value)));
}

/// A slider's value, or how full a progress bar is; 0 for anything else.
pub(crate) fn value(world: &World, element: Entity) -> f32 {
    match world.get::<WidgetElement>(element).map(|e| &e.0.kind) {
        Some(ElementKind::Slider(look)) => look.snap(look.value),
        Some(ElementKind::ProgressBar { value, .. }) => *value,
        _ => 0.0,
    }
}

pub(crate) fn set_range(world: &mut World, element: Entity, min: f32, max: f32, step: f32) {
    if !finite("set_range", &[min, max, step]) {
        return;
    }
    edit(world, element, "set_range", |e| match &mut e.kind {
        ElementKind::Slider(look) => {
            (look.min, look.max, look.step) = (min, max, step.max(0.0));
            look.value = look.snap(look.value);
            true
        }
        _ => false,
    });
}

pub(crate) fn set_hint(world: &mut World, element: Entity, hint: &str) {
    edit(world, element, "set_hint", |e| match &mut e.kind {
        ElementKind::TextBox(look) => {
            look.hint = hint.to_owned();
            true
        }
        _ => false,
    });
}

pub(crate) fn set_max_length(world: &mut World, element: Entity, letters: u32) {
    edit(world, element, "set_max_length", |e| match &mut e.kind {
        ElementKind::TextBox(look) => {
            look.max_length = letters;
            look.text.text = cut(&look.text.text, letters).to_owned();
            true
        }
        _ => false,
    });
}

/// Keeps what the player did to a control in its element, so it's there when
/// asked for and when the root is drawn again; the control shows it already.
fn keep_value(world: &mut World, element: Entity, says: &WidgetSays) {
    let change = |e: &mut Element| match (&mut e.kind, says) {
        (ElementKind::CheckBox(look), WidgetSays::Changed(WidgetValue::Checked(checked))) => {
            look.checked = *checked;
            true
        }
        (ElementKind::Slider(look), WidgetSays::Changed(WidgetValue::Number(value))) => {
            look.value = *value;
            true
        }
        (ElementKind::TextBox(look), WidgetSays::Changed(WidgetValue::Text(text)) | WidgetSays::Committed(text, _)) => {
            look.text.text = text.clone();
            true
        }
        _ => true,
    };
    edit_in_place(world, element, "keep_value", change, |_, _| {});
}

pub(crate) fn set_opacity(world: &mut World, element: Entity, opacity: f32) {
    let opacity = if opacity.is_nan() { 1.0 } else { opacity.clamp(0.0, 1.0) };
    edit_in_place(
        world,
        element,
        "set_opacity",
        |e| {
            e.opacity = opacity;
            true
        },
        |_, _| {},
    );
}

pub(crate) fn set_translation(world: &mut World, element: Entity, x: f32, y: f32) {
    if !finite("set_translation", &[x, y]) {
        return;
    }
    edit_in_place(
        world,
        element,
        "set_translation",
        |e| {
            e.translation = [x, y];
            true
        },
        |_, _| {},
    );
}

/// Plays a blink, fade or move on an element for `seconds`; nothing if it
/// isn't one, or is given NaN or infinity.
pub(crate) fn play(world: &mut World, element: Entity, change: Change, seconds: f32, ease: Ease) {
    if world.get::<WidgetElement>(element).is_none() {
        return;
    }
    let (what, mut values) = match change {
        Change::Blink { every, shown } => ("play_blink", vec![every, shown]),
        Change::Fade { from, to } => ("play_fade", vec![from, to]),
        Change::Move { from, to } => ("play_move", vec![from[0], from[1], to[0], to[1]]),
    };
    values.push(seconds);
    if !finite(what, &values) {
        return;
    }
    if matches!(change, Change::Blink { every, .. } if every <= 0.0) {
        warn_once!("widgets.play_blink: `every` must be more than 0 seconds");
        return;
    }
    let change = match change {
        Change::Blink { every, shown } => Change::Blink { every, shown: shown.clamp(0.0, 1.0) },
        Change::Fade { from, to } => Change::Fade { from: from.clamp(0.0, 1.0), to: to.clamp(0.0, 1.0) },
        other => other,
    };
    let seconds = seconds.max(0.0);
    let mut playing = world.get::<ElementAnimations>(element).cloned().unwrap_or_default();
    playing.play(change, seconds, ease);
    world.entity_mut(element).insert(playing);
}

/// Stops what plays on an element: it's as its own opacity and translation say.
pub(crate) fn stop_animations(world: &mut World, element: Entity) {
    if let Ok(mut entity) = world.get_entity_mut(element) {
        entity.remove::<ElementAnimations>();
    }
}

/// Whether a blink, fade or move is playing on it.
pub(crate) fn is_animating(world: &World, element: Entity) -> bool {
    world.get::<ElementAnimations>(element).is_some()
}

pub(crate) fn set_outline(world: &mut World, element: Entity, size: f32, colour: Color) {
    if !finite("set_outline", &[size]) {
        return;
    }
    let c = rgba(colour);
    edit(world, element, "set_outline", |e| match &mut e.kind {
        ElementKind::Text(look) => {
            look.outline = (size > 0.0 && c[3] > 0.0).then_some(c);
            if size > 0.0 {
                look.outline_size = size;
            }
            true
        }
        _ => false,
    });
}

pub(crate) fn set_edge(world: &mut World, element: Entity, width: f32, colour: Color) {
    if !finite("set_edge", &[width]) {
        return;
    }
    let (c, w) = (rgba(colour), width.max(0.0));
    edit(world, element, "set_edge", |e| {
        match &mut e.kind {
            ElementKind::Border { edge, edge_width, .. } => (*edge, *edge_width) = (c, w),
            ElementKind::Button(look) => (look.edge, look.edge_width) = (c, w),
            ElementKind::CheckBox(look) => (look.edge, look.edge_width) = (c, w),
            ElementKind::TextBox(look) => (look.edge, look.edge_width) = (c, w),
            _ => return false,
        }
        true
    });
}

pub(crate) fn set_corners(world: &mut World, element: Entity, radius: f32) {
    if !finite("set_corners", &[radius]) {
        return;
    }
    let r = radius.max(0.0);
    edit(world, element, "set_corners", |e| {
        match &mut e.kind {
            ElementKind::Border { corners, .. } => *corners = r,
            ElementKind::Button(look) => look.corners = r,
            _ => return false,
        }
        true
    });
}

pub(crate) fn set_button_colours(world: &mut World, element: Entity, normal: Color, hovered: Color, pressed: Color) {
    edit(world, element, "set_button_colours", |e| match &mut e.kind {
        ElementKind::Button(look) => {
            (look.normal, look.hovered, look.pressed) = (rgba(normal), rgba(hovered), rgba(pressed));
            true
        }
        _ => false,
    });
}

pub(crate) fn set_visible(world: &mut World, element: Entity, visible: bool) {
    let change = |e: &mut Element| {
        e.visible = visible;
        true
    };
    edit_in_place(world, element, "set_visible", change, |world, node| {
        if let Some(mut shown) = world.get_mut::<Visibility>(node) {
            *shown = if visible { Visibility::Inherited } else { Visibility::Hidden };
        }
    });
}

pub(crate) fn set_progress(world: &mut World, element: Entity, value: f32) {
    let value = if value.is_nan() { 0.0 } else { value.clamp(0.0, 1.0) };
    let change = |e: &mut Element| match &mut e.kind {
        ElementKind::ProgressBar { value: old, .. } => {
            *old = value;
            true
        }
        _ => false,
    };
    edit_in_place(world, element, "set_progress", change, |world, node| {
        for piece in node_and_pieces(world, node) {
            if world.get::<ProgressFill>(piece).is_some() {
                if let Some(mut fill) = world.get_mut::<Node>(piece) {
                    fill.width = Val::Percent(value * 100.0);
                }
            }
        }
    });
}

pub(crate) fn set_colour(world: &mut World, element: Entity, colour: Color) {
    let c = rgba(colour);
    edit(world, element, "set_colour", |e| {
        match &mut e.kind {
            ElementKind::Text(look) => look.colour = c,
            ElementKind::Image { tint, .. } => *tint = c,
            ElementKind::Border { background, .. } => *background = c,
            ElementKind::ProgressBar { fill, .. } => *fill = c,
            ElementKind::Button(look) => look.normal = c,
            ElementKind::CheckBox(look) => look.mark = c,
            ElementKind::Slider(look) => look.fill = c,
            ElementKind::TextBox(look) => look.text.colour = c,
            ElementKind::Model(look) => look.background = c,
            _ => return false,
        }
        true
    });
}

pub(crate) fn set_model_mouse(world: &mut World, element: Entity, turning: f32, zooming: f32) {
    if !finite("set_model_mouse", &[turning, zooming]) {
        return;
    }
    edit(world, element, "set_model_mouse", |e| match &mut e.kind {
        ElementKind::Model(look) => {
            (look.turning, look.zooming) = (turning, zooming);
            true
        }
        _ => false,
    });
}

pub(crate) fn set_image(world: &mut World, element: Entity, image: &str) {
    edit(world, element, "set_image", |e| match &mut e.kind {
        ElementKind::Image { path, .. } => {
            *path = image.to_owned();
            true
        }
        _ => false,
    });
}

pub(crate) fn set_layout(world: &mut World, element: Entity, what: &str, change: impl FnOnce(&mut super::Layout)) {
    edit(world, element, what, |e| {
        change(&mut e.layout);
        true
    });
}

/// A size in design pixels, or as big as what it holds for 0 or less.
pub(crate) fn length(size: f32) -> Length {
    if size > 0.0 { Length::Px(size) } else { Length::Content }
}

pub(crate) fn set_gap(world: &mut World, element: Entity, across: f32, down: f32) {
    edit(world, element, "set_gap", |e| {
        match &mut e.kind {
            ElementKind::HorizontalBox { gap } => *gap = across,
            ElementKind::VerticalBox { gap } | ElementKind::ScrollBox { gap } => *gap = down,
            ElementKind::Grid { gap, .. } => *gap = [across, down],
            _ => return false,
        }
        true
    });
}

pub(crate) fn set_columns(world: &mut World, element: Entity, count: u32) {
    edit(world, element, "set_columns", |e| match &mut e.kind {
        ElementKind::Grid { columns, .. } => {
            *columns = count.clamp(1, u16::MAX as u32) as u16;
            true
        }
        _ => false,
    });
}

pub(crate) fn set_font(world: &mut World, element: Entity, font: &str, size: f32) {
    edit(world, element, "set_font", |e| match &mut e.kind {
        ElementKind::Text(look) | ElementKind::TextBox(TextBoxLook { text: look, .. }) => {
            look.font = font.to_owned();
            if size > 0.0 {
                look.size = size;
            }
            true
        }
        _ => false,
    });
}

pub(crate) fn set_shadow(world: &mut World, element: Entity, x: f32, y: f32, colour: Color) {
    let c = rgba(colour);
    edit(world, element, "set_shadow", |e| match &mut e.kind {
        ElementKind::Text(look) => {
            look.shadow = (c[3] > 0.0).then_some(Shadow { offset: [x, y], colour: c });
            true
        }
        _ => false,
    });
}

pub(crate) fn set_text_alignment(world: &mut World, element: Entity, align: Align) {
    edit(world, element, "set_text_alignment", |e| match &mut e.kind {
        ElementKind::Text(look) => {
            look.align = align;
            true
        }
        _ => false,
    });
}

/// `owner`'s `callback` (none for C++) is called when `button` is clicked,
/// instead of any it had for it. False if `button` isn't a button made from code.
pub(crate) fn bind_click(world: &mut World, button: Entity, owner: Entity, callback: Option<Callback>) -> bool {
    bind(world, button, owner, Listen::Clicked, callback)
}

/// `owner`'s `callback` (none for C++) is called when the player changes
/// `control` in the way `listen` says, instead of any it had for that. False
/// if `control` isn't that kind of element made from code.
pub(crate) fn bind(world: &mut World, control: Entity, owner: Entity, listen: Listen, callback: Option<Callback>) -> bool {
    let kind = world.get::<WidgetElement>(control).map(|e| &e.0.kind);
    let (fits, what) = match listen {
        Listen::Clicked => (matches!(kind, Some(ElementKind::Button(_))), "on_clicked: that isn't a button"),
        Listen::CheckChanged => (matches!(kind, Some(ElementKind::CheckBox(_))), "on_check_changed: that isn't a check box"),
        Listen::ValueChanged => (matches!(kind, Some(ElementKind::Slider(_))), "on_value_changed: that isn't a slider"),
        Listen::TextChanged => (matches!(kind, Some(ElementKind::TextBox(_))), "on_text_changed: that isn't a text box"),
        Listen::TextCommitted => (matches!(kind, Some(ElementKind::TextBox(_))), "on_text_committed: that isn't a text box"),
    };
    if !fits {
        warn!("widgets.{what} made with widgets.add");
        return false;
    }
    let mut clicks = world.get_resource_or_init::<WidgetClicks>();
    clicks.0.retain(|b| !(b.control == control && b.owner == owner && b.listen == listen));
    clicks.0.push(Binding { control, owner, listen, callback });
    true
}

/// Keeps what the player did to each control made from code, then calls what
/// it was given for that, in the actors that gave it.
fn tell_controls(world: &mut World, mut cursor: Local<EventCursor<WidgetEvent>>) {
    let Some(events) = world.get_resource::<Events<WidgetEvent>>() else { return };
    let used: Vec<(Entity, WidgetSays)> = cursor.read(events).filter_map(|e| Some((e.element?, e.says.clone()))).collect();
    for (control, says) in used {
        if says != WidgetSays::Clicked {
            keep_value(world, control, &says);
        }
        let calls: Vec<(Entity, Option<Callback>)> = world
            .resource::<WidgetClicks>()
            .0
            .iter()
            .filter(|b| b.control == control && b.listen.hears(&says))
            .map(|b| (b.owner, b.callback.clone()))
            .collect();
        for (owner, callback) in calls {
            let call = match &says {
                WidgetSays::Clicked => Call::Clicked(control, callback.as_deref()),
                says => Call::Changed(control, says, callback.as_deref()),
            };
            call_actor(world, owner, call);
        }
    }
}

/// Draws each root where it belongs, once that's there, again when the camera
/// drawing that place changes, and when anything in the root changed: a screen
/// root on the screen (at the screen's own size whatever the render scale, in
/// pixels of a 480-line picture), a panel's on its panel (in the panel's own
/// pixels, as Unreal lays a widget component out at its draw size), a camera's
/// over its picture (in pixels of a 480-line picture). A root whose object went
/// goes with it.
#[allow(clippy::type_complexity)]
fn show_roots(
    mut commands: Commands,
    screens: Query<Entity, With<NosScreenCamera>>,
    roots: Query<(Entity, Option<&ShownWidget>, Option<&PanelRoot>, Option<&CameraRoot>), (With<WidgetElement>, Without<ElementOf>)>,
    objects: Query<Option<&Children>, With<LevelObject>>,
    panels: Query<&WidgetPanel>,
    lenses: Query<(), With<Lens>>,
    changed: Query<Entity, Changed<WidgetElement>>,
    parents: Query<&ElementOf>,
    elements: Query<(&WidgetElement, Option<&ElementChildren>)>,
) {
    let mut dirty = HashSet::new();
    for mut element in &changed {
        while let Ok(parent) = parents.get(element) {
            element = parent.0;
        }
        dirty.insert(element);
    }
    let screen = screens.iter().next();
    // The camera drawing an object's panel or picture, and its design height.
    let part_of = |object: Entity, design: &dyn Fn(Entity) -> Option<f32>| -> Result<Option<(Entity, f32)>, ()> {
        let children = objects.get(object).map_err(|_| ())?;
        Ok(children.into_iter().flatten().find_map(|c| design(*c).map(|height| (*c, height))))
    };
    for (root, shown, panel, camera) in &roots {
        let place = match (panel, camera) {
            (Some(panel), _) => part_of(panel.0, &|c| panels.get(c).ok().map(|p| p.settings.picture().y as f32)),
            (_, Some(camera)) => part_of(camera.0, &|c| lenses.contains(c).then_some(480.0)),
            _ => Ok(screen.map(|s| (s, 480.0))),
        };
        let Ok(place) = place else {
            commands.entity(root).despawn();
            continue;
        };
        let Some((camera, design_height)) = place else { continue };
        if !dirty.contains(&root) && shown.is_some_and(|s| s.camera == camera) {
            continue;
        }
        let widget = Widget { design_height, root: gather(root, &elements) };
        commands.entity(root).insert(ShownWidget { widget, camera });
    }
}

/// The element and everything in it, as one tree to draw.
fn gather(element: Entity, elements: &Query<(&WidgetElement, Option<&ElementChildren>)>) -> Element {
    let Ok((held, children)) = elements.get(element) else { return Element::default() };
    let mut gathered = held.0.clone();
    gathered.handle = Some(element);
    gathered.children = children.map(|c| c.0.iter().map(|child| gather(*child, elements)).collect()).unwrap_or_default();
    gathered
}

/// Play stopped: everything made from code goes.
fn remove_all(
    mut commands: Commands,
    roots: Query<Entity, (With<WidgetElement>, Without<ElementOf>)>,
    mut clicks: ResMut<WidgetClicks>,
) {
    for root in &roots {
        commands.entity(root).despawn();
    }
    clicks.0.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorData, ClassFields},
        level::{spawn_object, LevelObjectData, ObjectKind},
        testing::{run, stop, test_app_with},
        widget::WidgetPlugin,
    };
    use bevy::{
        asset::RenderAssetUsages,
        render::{
            camera::RenderTarget,
            render_resource::{Extent3d, TextureDimension, TextureFormat},
        },
    };
    use serde::{Deserialize, Serialize};

    fn picture(app: &mut App, width: u32, height: u32) -> RenderTarget {
        let size = Extent3d { width, height, depth_or_array_layers: 1 };
        let picture = Image::new_fill(size, TextureDimension::D2, &[0; 4], TextureFormat::Bgra8UnormSrgb, RenderAssetUsages::default());
        RenderTarget::Image(app.world_mut().resource_mut::<Assets<Image>>().add(picture).into())
    }

    /// The player's 3D picture at a render scale of 0.4, and the screen at 1920 x 1080.
    fn screen(app: &mut App) -> Entity {
        let target = picture(app, 768, 432);
        app.world_mut().spawn((crate::player::PlayerCamera, crate::render::NosCamera, Camera { target, ..default() }));
        let target = picture(app, 1920, 1080);
        app.world_mut().spawn((NosScreenCamera, Camera { target, order: 5, ..default() })).id()
    }

    /// The node drawing `element`, if it's drawn.
    fn node(app: &mut App, element: Entity) -> Option<Entity> {
        let mut parts = app.world_mut().query::<(Entity, &WidgetPart)>();
        parts.iter(app.world()).find(|(_, p)| p.element == Some(element)).map(|(e, _)| e)
    }

    fn words(app: &App, node: Entity) -> String {
        app.world().get::<Text>(node).map(|t| t.0.clone()).unwrap_or_default()
    }

    #[test]
    fn the_mouse_over_an_element_hovers_it() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let camera = screen(&mut app);
        let world = app.world_mut();
        let root = create_on_screen(world, 0);
        let menu = add(world, root, WidgetType::Box, "Menu").unwrap();
        let ok = add(world, menu, WidgetType::Button, "Ok").unwrap();
        let hint = add(world, root, WidgetType::Text, "Hint").unwrap();
        app.update();
        assert!(!is_hovered(app.world_mut(), ok), "the mouse on no picture");
        // Where layout would have put them (it isn't run here), shown.
        for (element, centre, size) in [(menu, Vec2::new(200.0, 200.0), Vec2::splat(200.0)), (ok, Vec2::new(200.0, 250.0), Vec2::new(80.0, 20.0))] {
            let node = node(&mut app, element).expect("drawn");
            let at = GlobalTransform::from_translation(centre.extend(0.0));
            app.world_mut().entity_mut(node).insert((ComputedNode { size, ..ComputedNode::DEFAULT }, at, InheritedVisibility::VISIBLE));
        }
        let point = |app: &mut App, camera: Entity, at: Vec2| {
            let mut pointer = app.world_mut().resource_mut::<crate::widget::WidgetPointer>();
            (pointer.camera, pointer.position) = (Some(camera), Some(at));
        };
        // The mouse free (taken as play starts), as for a menu.
        app.world_mut().insert_resource(crate::player::MouseCaptured(false));
        point(&mut app, camera, Vec2::new(200.0, 250.0));
        assert!(is_hovered(app.world_mut(), ok) && is_hovered(app.world_mut(), menu), "the button, and the box it's in");
        point(&mut app, camera, Vec2::new(150.0, 150.0));
        assert!(!is_hovered(app.world_mut(), ok) && is_hovered(app.world_mut(), menu), "the box only");
        point(&mut app, camera, Vec2::new(400.0, 400.0));
        assert!(!is_hovered(app.world_mut(), menu), "outside");
        assert!(!is_hovered(app.world_mut(), hint), "not laid out");
        // On another picture, or hidden: no.
        point(&mut app, Entity::PLACEHOLDER, Vec2::new(200.0, 250.0));
        assert!(!is_hovered(app.world_mut(), ok));
        point(&mut app, camera, Vec2::new(200.0, 250.0));
        // The game has the mouse: the screen's pointer is held at the middle,
        // over nothing (as Unreal hovers nothing while the viewport captures it).
        app.world_mut().insert_resource(crate::player::MouseCaptured(true));
        assert!(crate::player::is_mouse_captured(app.world()));
        assert!(!is_hovered(app.world_mut(), ok) && !is_hovered(app.world_mut(), menu));
        // The world pointer aimed at its picture (a panel's, aim_pointer) still hovers it.
        app.world_mut().resource_mut::<crate::widget::WorldPointer>().on = Some(camera);
        assert!(is_hovered(app.world_mut(), ok));
        app.world_mut().resource_mut::<crate::widget::WorldPointer>().on = None;
        app.world_mut().insert_resource(crate::player::MouseCaptured(false));
        assert!(is_hovered(app.world_mut(), ok), "freed: the mouse's again");
        let ok_node = node(&mut app, ok).unwrap();
        app.world_mut().entity_mut(ok_node).insert(InheritedVisibility::HIDDEN);
        assert!(!is_hovered(app.world_mut(), ok));
        assert!(!is_hovered(app.world_mut(), Entity::PLACEHOLDER));
    }

    #[test]
    fn elements_made_from_code_are_drawn_and_changed() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let world = app.world_mut();
        let root = create_on_screen(world, 3);
        let prompt = add(world, root, WidgetType::Text, "Prompt").unwrap();
        set_text(world, prompt, "[E] Open");
        let column = add(world, root, WidgetType::Column, "Menu").unwrap();
        let bar = add(world, column, WidgetType::ProgressBar, "Battery").unwrap();
        assert_eq!(add(world, prompt, WidgetType::Text, "Inside"), None, "text holds nothing");
        assert_eq!(add(world, Entity::PLACEHOLDER, WidgetType::Text, "Lost"), None);
        assert_eq!(find(world, root, "Battery"), Some(bar));
        assert_eq!(find(world, column, "Prompt"), None, "only under it");
        app.update();
        assert!(node(&mut app, prompt).is_none(), "no screen yet");

        let camera = screen(&mut app);
        app.update();
        assert_eq!(app.world().get::<ShownWidget>(root).map(|s| s.camera), Some(camera));
        let drawn = app.world().get::<super::super::WidgetRoot>(root).map(|r| r.height);
        assert_eq!(drawn, Some(1080), "at the screen's own size, not the 3D picture's 432 lines");
        assert_eq!(app.world().get::<GlobalZIndex>(root), Some(&GlobalZIndex(3)));
        let text = node(&mut app, prompt).expect("drawn");
        assert_eq!(words(&app, text), "[E] Open");

        // Text, visibility and a bar's value change in place.
        set_text(app.world_mut(), prompt, "[E] Close");
        set_visible(app.world_mut(), column, false);
        set_progress(app.world_mut(), bar, 0.25);
        app.update();
        assert_eq!(node(&mut app, prompt), Some(text), "not drawn again");
        assert_eq!(words(&app, text), "[E] Close");
        let menu = node(&mut app, column).unwrap();
        assert_eq!(app.world().get::<Visibility>(menu), Some(&Visibility::Hidden));
        let mut fills = app.world_mut().query_filtered::<&Node, With<ProgressFill>>();
        assert_eq!(fills.single(app.world()).unwrap().width, Val::Percent(25.0));
        let copy = &app.world().get::<ShownWidget>(root).unwrap().widget;
        let path = &app.world().get::<WidgetPart>(text).unwrap().path;
        assert_eq!(copy.get(path).map(|e| &e.kind), Some(&ElementKind::Text(TextLook::new("[E] Close"))));

        // Where it goes: drawn again, still with its text.
        set_layout(app.world_mut(), prompt, "set_anchor", |l| l.anchor = Anchor::Centre);
        set_layout(app.world_mut(), prompt, "set_position", |l| l.offset = [0.0, 56.0]);
        set_shadow(app.world_mut(), prompt, 2.0, 2.0, Color::BLACK);
        app.update();
        let moved = node(&mut app, prompt).unwrap();
        assert_ne!(moved, text, "drawn again");
        assert_eq!(words(&app, moved), "[E] Close");
        assert!(app.world().get::<TextShadow>(moved).is_some());

        // Nothing changed, nothing drawn again.
        set_text(app.world_mut(), prompt, "[E] Close");
        set_layout(app.world_mut(), prompt, "set_anchor", |l| l.anchor = Anchor::Centre);
        app.update();
        assert_eq!(node(&mut app, prompt), Some(moved));

        // Removed with what's in it; Stop takes the rest.
        remove(app.world_mut(), column);
        app.update();
        assert!(app.world().get_entity(bar).is_err());
        assert!(node(&mut app, prompt).is_some() && node(&mut app, column).is_none());
        stop(&mut app);
        assert!(app.world().get_entity(root).is_err() && app.world().get_entity(prompt).is_err());
    }

    #[test]
    fn roots_on_panels_and_cameras_are_drawn_on_their_pictures() {
        use crate::{cctv::CctvPlugin, widget::{PlacedWidget, WidgetRoot}};
        let mut app = test_app_with(60.0, (WidgetPlugin, CctvPlugin));
        let settings = PlacedWidget { size: [1.0, 0.5], lines: 120, ..default() };
        let panel = spawn_object(app.world_mut(), &LevelObjectData::new("Sign", Transform::IDENTITY, ObjectKind::Panel(settings)));
        let kind = ObjectKind::Camera(crate::cctv::SecurityCamera::default());
        let camera = spawn_object(app.world_mut(), &LevelObjectData::new("Cam", Transform::IDENTITY, kind));
        let world = app.world_mut();
        assert_eq!(create_on_panel(world, camera), None, "not a panel");
        assert_eq!(create_on_camera(world, panel), None, "not a camera");
        let on_panel = create_on_panel(world, panel).unwrap();
        let label = add(world, on_panel, WidgetType::Text, "Label").unwrap();
        set_text(world, label, "OPEN");
        let on_camera = create_on_camera(world, camera).unwrap();
        add(world, on_camera, WidgetType::Text, "Rec").unwrap();
        app.update();
        app.update();

        let child = |app: &App, of: Entity, wanted: fn(&App, Entity) -> bool| {
            app.world().get::<Children>(of).unwrap().iter().find(|c| wanted(app, *c)).unwrap()
        };
        let panel_camera = child(&app, panel, |app, c| app.world().get::<super::super::WidgetPanel>(c).is_some());
        let lens = child(&app, camera, |app, c| app.world().get::<Lens>(c).is_some());
        let shown = |app: &App, root: Entity| app.world().get::<ShownWidget>(root).map(|s| (s.camera, s.widget.design_height));
        assert_eq!(shown(&app, on_panel), Some((panel_camera, 120.0)), "in the panel's own pixels");
        assert_eq!(shown(&app, on_camera), Some((lens, 480.0)));
        assert_eq!(app.world().get::<WidgetRoot>(on_panel).map(|r| r.height), Some(120));
        assert_eq!(app.world().get::<WidgetRoot>(on_camera).map(|r| r.height), Some(144), "the camera's picture");
        let text = node(&mut app, label).expect("drawn");
        assert_eq!(words(&app, text), "OPEN");

        // The panel built again (another sharpness): drawn on the new one.
        let sharper = PlacedWidget { size: [1.0, 0.5], lines: 200, ..default() };
        app.world_mut().entity_mut(panel).insert(LevelObject(ObjectKind::Panel(sharper)));
        app.update();
        app.update();
        let new_camera = child(&app, panel, |app, c| app.world().get::<super::super::WidgetPanel>(c).is_some());
        assert_ne!(new_camera, panel_camera);
        assert_eq!(shown(&app, on_panel), Some((new_camera, 200.0)));

        // It goes with its panel; Stop takes the rest.
        app.world_mut().entity_mut(panel).despawn();
        app.update();
        assert!(app.world().get_entity(on_panel).is_err() && app.world().get_entity(label).is_err());
        stop(&mut app);
        assert!(app.world().get_entity(on_camera).is_err());
    }

    /// Makes a button when it begins, and counts its clicks.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Menu {
        #[serde(skip)]
        button: Option<Entity>,
        #[serde(skip)]
        clicks: Vec<Entity>,
    }

    impl Actor for Menu {
        const TICKS: bool = false;
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let root = ctx.widgets().create_on_screen(0);
            let button = ctx.widgets().add(root, WidgetType::Button, "Ok").unwrap();
            ctx.widgets().on_clicked(button, Self::clicked);
            self.button = Some(button);
        }
    }

    impl Menu {
        fn clicked(&mut self, _ctx: &mut ActorContext, button: Entity) {
            self.clicks.push(button);
        }
    }

    #[test]
    fn buttons_call_the_actor_that_made_them() {
        let mut app = test_app_with(60.0, (WidgetPlugin, |app: &mut App| {
            app.add_actor::<Menu>();
        }));
        let data = LevelObjectData::new("Menu", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Menu"));
        let menu = spawn_object(app.world_mut(), &data);
        run(&mut app, 0.1);
        let button = app.world().get::<Menu>(menu).unwrap().button.unwrap();
        let click = |app: &mut App, element: Option<Entity>| {
            let says = WidgetSays::Clicked;
            app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: "Ok".into(), says, element });
            app.update();
        };
        click(&mut app, Some(button));
        click(&mut app, None); // a button no element made: not this one's
        assert_eq!(app.world().get::<Menu>(menu).unwrap().clicks, [button]);

        // Only buttons can be clicked.
        let text = add(app.world_mut(), button, WidgetType::Text, "Label").unwrap();
        assert!(!bind_click(app.world_mut(), text, menu, None));

        // Removed: no more calls.
        remove(app.world_mut(), button);
        app.update();
        assert!(app.world().resource::<WidgetClicks>().0.is_empty());
        stop(&mut app);
    }

    #[test]
    fn looks_are_set_from_code() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let world = app.world_mut();
        let root = create_on_screen(world, 0);
        let text = add(world, root, WidgetType::Text, "Title").unwrap();
        set_text(world, text, "REC");
        set_outline(world, text, 2.0, Color::BLACK);
        let frame = add(world, root, WidgetType::Box, "Frame").unwrap();
        set_edge(world, frame, 2.0, Color::srgb(1.0, 1.0, 1.0));
        set_corners(world, frame, 4.0);
        let ok = add(world, root, WidgetType::Button, "Ok").unwrap();
        let (normal, hovered, pressed) = (Color::srgb(0.1, 0.1, 0.1), Color::srgb(0.5, 0.5, 0.5), Color::BLACK);
        set_button_colours(world, ok, normal, hovered, pressed);
        set_edge(world, ok, 0.0, Color::NONE);
        set_corners(world, ok, 3.0);
        set_corners(world, text, 3.0); // nothing: a text has no corners
        let kind = |app: &App, e: Entity| app.world().get::<WidgetElement>(e).unwrap().0.kind.clone();
        let ElementKind::Text(look) = kind(&app, text) else { panic!() };
        assert_eq!((look.outline, look.outline_size), (Some([0.0, 0.0, 0.0, 1.0]), 2.0));
        assert!(matches!(kind(&app, frame), ElementKind::Border { edge: [1.0, 1.0, 1.0, 1.0], edge_width: 2.0, corners: 4.0, .. }), "{:?}", kind(&app, frame));
        let ElementKind::Button(look) = kind(&app, ok) else { panic!() };
        assert_eq!((look.normal, look.hovered, look.pressed), (rgba(normal), rgba(hovered), rgba(pressed)));
        assert_eq!((look.edge_width, look.corners), (0.0, 3.0));

        // Its lines centred, the outline's copies with them; nothing on a button.
        set_text_alignment(app.world_mut(), text, Align::Centre);
        let before = kind(&app, ok);
        set_text_alignment(app.world_mut(), ok, Align::End);
        assert_eq!(kind(&app, ok), before);
        assert!(matches!(kind(&app, text), ElementKind::Text(look) if look.align == Align::Centre));

        // The outline is drawn as copies behind, two design pixels off at 1080 lines.
        screen(&mut app);
        app.update();
        let mut copies = app.world_mut().query_filtered::<&Node, With<super::super::Outline>>();
        let lefts: Vec<Val> = copies.iter(app.world()).map(|n| n.left).collect();
        assert_eq!(lefts.len(), 8);
        assert!(lefts.contains(&Val::Px(5.0)), "2 x 2.25 rounded: {lefts:?}");
        set_outline(app.world_mut(), text, 0.0, Color::BLACK);
        app.update();
        assert_eq!(copies.iter(app.world()).count(), 0, "taken away");
    }

    /// Makes a check box, a slider and a text box, and keeps what they say.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Options {
        #[serde(skip)]
        controls: Vec<Entity>,
        #[serde(skip)]
        heard: Vec<String>,
    }

    impl Actor for Options {
        const TICKS: bool = false;
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let root = ctx.widgets().create_on_screen(0);
            let subtitles = ctx.widgets().add(root, WidgetType::CheckBox, "Subtitles").unwrap();
            ctx.widgets().on_check_changed(subtitles, Self::ticked);
            let volume = ctx.widgets().add(root, WidgetType::Slider, "Volume").unwrap();
            ctx.widgets().set_range(volume, 0.0, 10.0, 1.0);
            ctx.widgets().on_value_changed(volume, Self::moved);
            let name = ctx.widgets().add(root, WidgetType::TextBox, "Name").unwrap();
            ctx.widgets().set_hint(name, "YOUR NAME");
            ctx.widgets().set_max_length(name, 4);
            ctx.widgets().on_text_changed(name, Self::typed);
            ctx.widgets().on_text_committed(name, Self::sent);
            self.controls = vec![subtitles, volume, name];
        }
    }

    impl Options {
        fn ticked(&mut self, ctx: &mut ActorContext, check_box: Entity, checked: bool) {
            let now = ctx.widgets().is_checked(check_box);
            self.heard.push(format!("ticked {checked} {now}"));
        }
        fn moved(&mut self, ctx: &mut ActorContext, slider: Entity, value: f32) {
            let now = ctx.widgets().value(slider);
            self.heard.push(format!("moved {value} {now}"));
        }
        fn typed(&mut self, ctx: &mut ActorContext, text_box: Entity, text: &str) {
            let now = ctx.widgets().text(text_box);
            self.heard.push(format!("typed {text} {now}"));
        }
        fn sent(&mut self, _ctx: &mut ActorContext, _text_box: Entity, text: &str, how: TextCommit) {
            self.heard.push(format!("sent {text} {how:?}"));
        }
    }

    #[test]
    fn controls_keep_their_values_and_call_back() {
        let mut app = test_app_with(60.0, (WidgetPlugin, |app: &mut App| {
            app.add_actor::<Options>();
        }));
        screen(&mut app);
        let data = LevelObjectData::new("Options", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Options"));
        let options = spawn_object(app.world_mut(), &data);
        run(&mut app, 0.1);
        let [subtitles, volume, name] = app.world().get::<Options>(options).unwrap().controls[..] else { panic!() };
        let ElementKind::TextBox(look) = &app.world().get::<WidgetElement>(name).unwrap().0.kind else { panic!() };
        assert_eq!((look.hint.as_str(), look.max_length), ("YOUR NAME", 4));
        let drawn = [subtitles, volume, name].map(|e| node(&mut app, e).expect("drawn"));
        let value = |app: &App, node: Entity| app.world().get::<WidgetValue>(node).cloned();

        // Set from code: changed where they're drawn, nothing called back.
        let world = app.world_mut();
        set_checked(world, subtitles, true);
        set_value(world, volume, 6.6);
        set_text(world, name, "ANN");
        assert!(is_checked(world, subtitles) && value_of(world, volume) == 7.0 && text(world, name) == "ANN");
        app.update();
        assert_eq!([subtitles, volume, name].map(|e| node(&mut app, e).unwrap()), drawn, "not drawn again");
        assert_eq!(value(&app, drawn[0]), Some(WidgetValue::Checked(true)));
        assert_eq!(value(&app, drawn[1]), Some(WidgetValue::Number(7.0)), "on a step");
        assert_eq!(value(&app, drawn[2]), Some(WidgetValue::Text("ANN".into())));
        assert!(app.world().get::<Options>(options).unwrap().heard.is_empty());

        // The player changes them: kept, and the functions called with it.
        let used = |app: &mut App, element: Entity, says: WidgetSays| {
            app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(element) });
            app.update();
        };
        used(&mut app, subtitles, WidgetSays::Changed(WidgetValue::Checked(false)));
        used(&mut app, volume, WidgetSays::Changed(WidgetValue::Number(3.0)));
        used(&mut app, name, WidgetSays::Changed(WidgetValue::Text("ANNA".into())));
        used(&mut app, name, WidgetSays::Committed("ANNA".into(), TextCommit::FocusLost));
        assert_eq!(
            app.world().get::<Options>(options).unwrap().heard,
            ["ticked false false", "moved 3 3", "typed ANNA ANNA", "sent ANNA FocusLost"]
        );

        // Drawn again (moved): as the player left them.
        set_layout(app.world_mut(), volume, "set_position", |l| l.offset = [10.0, 0.0]);
        app.update();
        let again = node(&mut app, volume).unwrap();
        assert_ne!(again, drawn[1]);
        assert_eq!(value(&app, again), Some(WidgetValue::Number(3.0)));

        // Each function only for its own kind of control.
        let me = options;
        assert!(!bind(app.world_mut(), volume, me, Listen::CheckChanged, None));
        assert!(!bind(app.world_mut(), subtitles, me, Listen::Clicked, None));
        assert!(!bind(app.world_mut(), name, me, Listen::ValueChanged, None));
        assert!(bind(app.world_mut(), name, me, Listen::TextCommitted, None));
        stop(&mut app);
    }

    /// Notes, each frame, whether it saw W held or E pressed.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct KeyWatcher {
        #[serde(skip)]
        saw: Vec<bool>,
    }

    impl Actor for KeyWatcher {
        fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
            let saw = ctx.input().is_down(KeyCode::KeyW) || ctx.input().just_pressed(KeyCode::KeyE);
            self.saw.push(saw);
        }
    }

    #[test]
    fn a_text_box_typed_in_takes_the_keys_from_the_game() {
        use bevy::input::ButtonState;
        use crate::testing::{floor, key};
        let mut app = test_app_with(60.0, (WidgetPlugin, |app: &mut App| {
            app.add_actor::<KeyWatcher>();
        }));
        screen(&mut app);
        spawn_object(app.world_mut(), &floor());
        spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.1, 0.0), ObjectKind::Player));
        let data = LevelObjectData::new("Watcher", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("KeyWatcher"));
        let watcher = spawn_object(app.world_mut(), &data);
        let root = create_on_screen(app.world_mut(), 0);
        let name = add(app.world_mut(), root, WidgetType::TextBox, "Name").unwrap();
        run(&mut app, 0.2);
        let saw = |app: &App| *app.world().get::<KeyWatcher>(watcher).unwrap().saw.last().unwrap();

        // Typing: W held and E pressed don't reach the game's classes.
        app.world_mut().resource_mut::<super::super::WidgetFocus>().0 = node(&mut app, name);
        key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
        key(&mut app, KeyCode::KeyE, ButtonState::Pressed);
        app.update();
        assert!(!saw(&app), "input.is_down / just_pressed see nothing while typing");
        run(&mut app, 0.3);
        assert!(!saw(&app));

        // The text box goes: the keys are the game's again, but the W held
        // through it stays up until it's pressed again (Unreal's FlushPressedKeys).
        remove(app.world_mut(), name);
        assert_eq!(app.world().resource::<super::super::WidgetFocus>().0, None);
        run(&mut app, 0.3);
        assert!(!saw(&app), "W held while typing doesn't go on");
        key(&mut app, KeyCode::KeyW, ButtonState::Released);
        key(&mut app, KeyCode::KeyE, ButtonState::Released);
        run(&mut app, 0.05);
        key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
        run(&mut app, 0.3);
        assert!(saw(&app), "W pressed again is held");

        // Stop forgets any focus.
        app.world_mut().resource_mut::<super::super::WidgetFocus>().0 = Some(Entity::PLACEHOLDER);
        stop(&mut app);
        assert_eq!(app.world().resource::<super::super::WidgetFocus>().0, None);
    }

    #[test]
    fn the_focus_follows_a_redrawn_box_and_goes_when_it_is_hidden() {
        use crate::widget::{input::typing, PlacedWidget, TextCommit, WidgetEvent, WidgetFocus, WidgetSays};
        use bevy::input::{
            keyboard::{Key, KeyboardInput},
            ButtonState,
        };
        let typed = |text: &str| KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: Key::Character(text.into()),
            state: ButtonState::Pressed,
            text: Some(text.into()),
            repeat: false,
            window: Entity::PLACEHOLDER,
        };
        let focus = |app: &App| app.world().resource::<WidgetFocus>().0;
        let lost = |app: &App, text: &str| {
            let events = app.world().resource::<Events<WidgetEvent>>();
            let says = WidgetSays::Committed(text.into(), TextCommit::FocusLost);
            events.get_cursor().read(events).any(|e| e.says == says)
        };
        let mut app = test_app_with(60.0, WidgetPlugin);
        screen(&mut app);
        let world = app.world_mut();
        let root = create_on_screen(world, 0);
        let label = add(world, root, WidgetType::Text, "Label").unwrap();
        let name = add(world, root, WidgetType::TextBox, "Name").unwrap();
        run(&mut app, 0.2);
        let old = node(&mut app, name).unwrap();
        app.world_mut().resource_mut::<WidgetFocus>().0 = Some(old);
        app.update();

        // Its widget drawn again, by a change to a sibling and to the box itself:
        // the focus moves to the new node and typing goes on.
        for changed in [label, name] {
            set_colour(app.world_mut(), changed, Color::srgb(1.0, 0.0, 0.0));
            app.update();
            app.update();
        }
        let new = node(&mut app, name).unwrap();
        assert_ne!(new, old, "drawn again");
        assert_eq!(focus(&app), Some(new));
        app.world_mut().send_event(typed("A"));
        app.update();
        app.update();
        assert_eq!(text(app.world(), name), "A");
        assert!(typing(app.world()));

        // Hidden: the focus goes, the box says it lost it, the keys are the game's.
        set_visible(app.world_mut(), name, false);
        app.update();
        assert_eq!(focus(&app), None);
        assert!(lost(&app, "A"));
        app.update();
        assert!(!typing(app.world()));
        app.world_mut().send_event(typed("B"));
        app.update();
        assert_eq!(text(app.world(), name), "A", "nothing typed into a hidden box");

        // On a panel whose object is hidden: the same.
        let settings = PlacedWidget { size: [2.0, 2.0], lines: 100, ..default() };
        let data = LevelObjectData::new("Keypad", Transform::from_xyz(0.0, 0.0, -1.5), ObjectKind::Panel(settings));
        let keypad = spawn_object(app.world_mut(), &data);
        let world = app.world_mut();
        let on_panel = create_on_panel(world, keypad).unwrap();
        let code = add(world, on_panel, WidgetType::TextBox, "Code").unwrap();
        set_text(world, code, "12");
        run(&mut app, 0.2);
        app.world_mut().resource_mut::<WidgetFocus>().0 = node(&mut app, code);
        app.update();
        assert!(typing(app.world()));
        *app.world_mut().get_mut::<Visibility>(keypad).unwrap() = Visibility::Hidden;
        app.update();
        assert_eq!(focus(&app), None);
        assert!(lost(&app, "12"));

        // Waiting to be drawn again (its node gone, its element there), a click
        // elsewhere still ends it with FocusLost; Enter's end doesn't come back.
        let world = app.world_mut();
        let pin = add(world, root, WidgetType::TextBox, "Pin").unwrap();
        set_text(world, pin, "7");
        run(&mut app, 0.1);
        app.world_mut().resource_mut::<WidgetFocus>().0 = node(&mut app, pin);
        app.update();
        let gone = node(&mut app, pin).unwrap();
        app.world_mut().despawn(gone);
        app.update();
        assert_eq!(focus(&app), Some(gone), "waits");
        assert!(!typing(app.world()), "the keys are the game's meanwhile");
        let click = |app: &mut App, pressed: bool| {
            let mut pointer = app.world_mut().resource_mut::<crate::widget::WidgetPointer>();
            (pointer.pressed, pointer.position) = (pressed, Some(Vec2::new(-100.0, -100.0)));
        };
        click(&mut app, true);
        app.update();
        click(&mut app, false);
        assert_eq!(focus(&app), None);
        assert!(lost(&app, "7"));
        app.update();
        app.update();
        click(&mut app, true);
        app.update();
        click(&mut app, false);
        assert!(!lost(&app, "7"), "said once");
    }

    #[test]
    fn numbers_that_arent_are_refused_and_ranges_kept() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let world = app.world_mut();
        let root = create_on_screen(world, 0);
        let volume = add(world, root, WidgetType::Slider, "Volume").unwrap();
        set_range(world, volume, 0.0, 10.0, 1.0);
        set_value(world, volume, 7.0);
        // A smaller range takes the value with it.
        set_range(world, volume, 0.0, 5.0, 1.0);
        assert_eq!(value(world, volume), 5.0);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            set_range(world, volume, bad, bad, 1.0);
            set_range(world, volume, 0.0, 5.0, bad);
            set_value(world, volume, bad);
        }
        let ElementKind::Slider(look) = &world.get::<WidgetElement>(volume).unwrap().0.kind else { panic!() };
        assert_eq!((look.min, look.max, look.step), (0.0, 5.0, 1.0), "kept");

        // Nothing else panics or takes them either.
        let text = add(world, root, WidgetType::Text, "Text").unwrap();
        let frame = add(world, root, WidgetType::Box, "Frame").unwrap();
        for bad in [f32::NAN, f32::INFINITY, -1.0] {
            set_opacity(world, frame, bad);
            set_translation(world, frame, bad, 0.0);
            set_corners(world, frame, bad);
            set_edge(world, frame, bad, Color::BLACK);
            set_outline(world, text, bad, Color::BLACK);
            play(world, frame, Change::Fade { from: bad, to: 1.0 }, bad, Ease::Linear);
            play(world, frame, Change::Move { from: [bad, 0.0], to: [0.0, 0.0] }, 1.0, Ease::Linear);
            play(world, frame, Change::Blink { every: bad, shown: bad }, bad, Ease::Linear);
        }
        let element = world.get::<WidgetElement>(frame).unwrap().0.clone();
        assert!(element.opacity.is_finite() && element.translation == [-1.0, 0.0], "only -1 taken: {:?}", element.translation);
        assert!(matches!(element.kind, ElementKind::Border { edge_width, corners, .. } if edge_width == 0.0 && corners == 0.0));
        app.update();
        app.update();
    }

    #[test]
    fn a_text_box_takes_no_more_than_its_most_letters() {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let world = app.world_mut();
        let root = create_on_screen(world, 0);
        let name = add(world, root, WidgetType::TextBox, "Name").unwrap();
        set_text(world, name, "ÅSA-LENA");
        set_max_length(world, name, 3);
        assert_eq!(text(world, name), "ÅSA", "cut to it, a letter at a time");
        set_text(world, name, "BENGT");
        assert_eq!(text(world, name), "BEN");
        set_max_length(world, name, 0);
        set_text(world, name, "BENGT");
        assert_eq!(text(world, name), "BENGT", "no limit");
    }

    fn value_of(world: &World, element: Entity) -> f32 {
        value(world, element)
    }

    #[test]
    fn opacity_moves_and_animations_change_what_is_drawn_in_place() {
        // A quarter of a second a frame.
        let mut app = test_app_with(4.0, WidgetPlugin);
        screen(&mut app);
        let world = app.world_mut();
        let root = create_on_screen(world, 0);
        let frame = add(world, root, WidgetType::Box, "Frame").unwrap();
        set_colour(world, frame, Color::srgba(0.0, 0.0, 0.0, 0.8));
        let words = add(world, frame, WidgetType::Text, "Words").unwrap();
        app.update();
        app.update();
        let (frame_node, words_node) = (node(&mut app, frame).unwrap(), node(&mut app, words).unwrap());
        let background = |app: &App| app.world().get::<BackgroundColor>(frame_node).unwrap().0.alpha();
        let writing = |app: &App| app.world().get::<TextColor>(words_node).unwrap().0.alpha();
        let left = |app: &App, n: Entity| app.world().get::<Node>(n).unwrap().left;
        let close = |a: f32, b: f32| (a - b).abs() < 0.01;

        // Opacity reaches inside; translation moves only it (2.25 picture pixels each).
        set_opacity(app.world_mut(), frame, 0.5);
        set_translation(app.world_mut(), words, 10.0, 0.0);
        app.update();
        assert!(close(background(&app), 0.4) && close(writing(&app), 0.5), "{} {}", background(&app), writing(&app));
        assert_eq!(left(&app, words_node), Val::Px(22.5));
        assert_eq!(left(&app, frame_node), Val::Auto);

        // A fade plays over time and stays as it ends.
        play(app.world_mut(), words, Change::Fade { from: 1.0, to: 0.0 }, 1.0, Ease::Linear);
        app.update();
        app.update();
        assert!(close(writing(&app), 0.25), "half way, inside a half frame: {}", writing(&app));
        assert!(is_animating(app.world(), words));
        for _ in 0..3 {
            app.update();
        }
        assert!(!is_animating(app.world(), words));
        assert_eq!(app.world().get::<WidgetElement>(words).unwrap().0.opacity, 0.0, "its opacity from now on");
        assert_eq!(writing(&app), 0.0);

        // A move, stopped half way: back to its own translation.
        play(app.world_mut(), words, Change::Move { from: [0.0, 0.0], to: [0.0, 40.0] }, 1.0, Ease::Linear);
        app.update();
        app.update();
        assert_eq!(app.world().get::<Node>(words_node).unwrap().top, Val::Px(45.0));
        stop_animations(app.world_mut(), words);
        app.update();
        assert_eq!((left(&app, words_node), app.world().get::<Node>(words_node).unwrap().top), (Val::Px(22.5), Val::Px(0.0)));

        // A blink goes on until stopped.
        set_opacity(app.world_mut(), frame, 1.0);
        play(app.world_mut(), frame, Change::Blink { every: 1.0, shown: 0.5 }, 1.0, Ease::Linear);
        let seen: Vec<bool> = (0..4)
            .map(|_| {
                app.update();
                background(&app) > 0.0
            })
            .collect();
        assert_eq!(seen, [true, false, false, true]);
        assert!(is_animating(app.world(), frame));
        // On while the game is paused too: a menu's.
        crate::pause::set_paused(app.world_mut(), true);
        let seen: Vec<bool> = (0..4)
            .map(|_| {
                app.update();
                background(&app) > 0.0
            })
            .collect();
        assert_eq!(seen, [true, false, false, true]);
        crate::pause::set_paused(app.world_mut(), false);
        stop_animations(app.world_mut(), frame);
        app.update();
        assert!(close(background(&app), 0.8), "as it was: {}", background(&app));

        // None of it drew them again.
        assert_eq!((node(&mut app, frame), node(&mut app, words)), (Some(frame_node), Some(words_node)));
    }
    /// The game's own pause: a menu's animations go on, those of widgets in the
    /// world stand still with it. Held by the editor, all of them wait, and no
    /// control answers.
    #[test]
    fn widgets_in_the_world_stand_still_in_a_pause_and_all_do_while_held() {
        use crate::{
            pause::{set_held, set_paused},
            widget::{PlacedWidget, WidgetFocus},
        };
        let mut app = test_app_with(60.0, WidgetPlugin);
        screen(&mut app);
        let panel = LevelObjectData::new("Sign", Transform::IDENTITY, ObjectKind::Panel(PlacedWidget::default()));
        let panel = spawn_object(app.world_mut(), &panel);
        let camera = LevelObjectData::new("Camera", Transform::IDENTITY, ObjectKind::Camera(default()));
        let camera = spawn_object(app.world_mut(), &camera);
        let world = app.world_mut();
        let roots = [create_on_screen(world, 0), create_on_panel(world, panel).unwrap(), create_on_camera(world, camera).unwrap()];
        let words = roots.map(|root| {
            let frame = add(world, root, WidgetType::Box, "Frame").unwrap();
            add(world, frame, WidgetType::Text, "Words").unwrap()
        });
        let fade = |app: &mut App| words.map(|w| play(app.world_mut(), w, Change::Fade { from: 1.0, to: 0.0 }, 0.5, Ease::Linear));
        let fading = |app: &App| words.map(|w| is_animating(app.world(), w));
        fade(&mut app);
        set_paused(app.world_mut(), true);
        run(&mut app, 1.0);
        assert_eq!(fading(&app), [false, true, true], "only the screen's went on");
        set_paused(app.world_mut(), false);
        run(&mut app, 1.0);
        assert_eq!(fading(&app), [false; 3]);

        let name = add(app.world_mut(), roots[0], WidgetType::TextBox, "Name").unwrap();
        run(&mut app, 0.1);
        app.world_mut().resource_mut::<WidgetFocus>().0 = node(&mut app, name);
        fade(&mut app);
        set_held(app.world_mut(), true);
        app.update();
        let letter = |text: &str| bevy::input::keyboard::KeyboardInput {
            key_code: KeyCode::KeyA,
            logical_key: bevy::input::keyboard::Key::Character(text.into()),
            state: bevy::input::ButtonState::Pressed,
            text: Some(text.into()),
            repeat: false,
            window: Entity::PLACEHOLDER,
        };
        app.world_mut().send_event(letter("A"));
        run(&mut app, 1.0);
        app.world_mut().send_event(letter("B"));
        app.update();
        assert_eq!((fading(&app), text(app.world(), name)), ([true; 3], String::new()));
        set_held(app.world_mut(), false);
        app.update();
        app.world_mut().send_event(letter("C"));
        run(&mut app, 1.0);
        assert_eq!((fading(&app), text(app.world(), name)), ([false; 3], "C".into()), "what was typed meanwhile isn't for it");
    }
}
