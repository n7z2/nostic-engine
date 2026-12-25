//! Controls that answer the mouse and keys: buttons, check boxes, sliders, text
//! boxes and scroll boxes.
//!
//! The engine finds what the mouse is over itself, from where the UI was laid
//! out, in pixels of the picture the widget is drawn on: for the player's
//! screen widgets the screen's own pixels ([`NosRenderTarget::screen`]), whatever
//! the render scale. [`WidgetPointer`] says where the mouse is; what the
//! controls do comes out as [`WidgetEvent`]s.

use std::mem::discriminant;

use bevy::{
    ecs::system::SystemParam,
    input::{
        keyboard::{Key, KeyboardInput},
        mouse::{MouseScrollUnit, MouseWheel},
        ButtonState, InputSystem,
    },
    prelude::*,
    window::CursorGrabMode,
};

use super::{
    anim::Unfaded,
    build::{show_widgets, WidgetPart, WidgetRoot},
    colour, ButtonLook, Rgba, SliderLook, TextBoxLook,
};
use crate::{
    detached_view::is_view_detached,
    game_window::{GamesWindow, InputAway},
    pause::{not_held, GamePause},
    render::{NosRenderTarget, NosScreenCamera},
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<WidgetPointer>()
        .init_resource::<WidgetFocus>()
        .init_resource::<KeysTaken>()
        .init_resource::<FocusedElement>()
        .init_resource::<PictureCursor>()
        .add_event::<WidgetEvent>()
        .add_event::<KeyboardInput>()
        .add_event::<MouseWheel>()
        .configure_sets(PreUpdate, (super::WidgetSet::Focus.after(InputSystem), super::WidgetSet::Pointer.after(InputSystem)))
        .add_systems(PreUpdate, (read_mouse.in_set(super::WidgetSet::Pointer), forget_lost_focus.in_set(super::WidgetSet::Focus)))
        .add_systems(OnExit(crate::EngineMode::Playing), |mut focus: ResMut<WidgetFocus>, mut element: ResMut<FocusedElement>| {
            (focus.0, element.0) = (None, None);
        })
        .add_systems(Update, use_controls.in_set(super::WidgetSet::Controls))
        .add_systems(PostUpdate, show_controls.after(show_widgets).before(bevy::ui::UiSystem::Prepare));
}

/// The mouse, for widgets: where it is on which camera's picture, and its left
/// button this frame. The engine fills it in for the screen ([`NosScreenCamera`]);
/// tests and other tools may set it themselves.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct WidgetPointer {
    /// The camera whose picture the mouse is on.
    pub camera: Option<Entity>,
    /// In the picture's pixels, from its top left corner.
    pub position: Option<Vec2>,
    /// The button is down.
    pub held: bool,
    /// It went down this frame.
    pub pressed: bool,
    /// It came up this frame.
    pub released: bool,
    /// Lines the wheel turned this frame, up is positive.
    pub scroll: f32,
}

/// Where the mouse is on the screen ([`NosRenderTarget::screen`]), set by
/// whatever shows it in the main window; a window of the game's own
/// ([`game_window`](crate::game_window)) is always filled by it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub enum PictureCursor {
    /// The screen fills the window, as in a game.
    #[default]
    FillsWindow,
    /// Shown somewhere else, such as the editor's viewport: the mouse is here,
    /// in the screen's pixels, or not on it.
    At(Option<Vec2>),
}

/// The text box being typed in, if any (its drawn node). Keys typed then are
/// meant for it, not the game: as Slate takes the keys of a focused editable
/// text, `input.is_down` / `just_pressed` and the player's own keys read none
/// while it's there ([`WidgetFocus::typing`]).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct WidgetFocus(pub Option<Entity>);

impl WidgetFocus {
    /// Whether a text box that's still there has the keys; `control` finds a
    /// drawn control.
    pub fn typing<'a>(&self, control: impl FnOnce(Entity) -> Option<&'a WidgetControl>) -> bool {
        self.0.and_then(control).is_some_and(WidgetControl::is_text_box)
    }
}

/// A text box took this frame's keys, also the Enter or Escape it was left with.
/// Set by the controls ([`WidgetSet::Controls`](super::WidgetSet::Controls)),
/// forgotten as the next frame starts ([`WidgetSet::Focus`](super::WidgetSet::Focus)).
#[derive(Resource, Default)]
pub struct KeysTaken(pub(crate) bool);

/// Whether a text box has the keys: one has the focus, or one took this
/// frame's keys (the Escape that ended the typing too). As a system parameter
/// (`keys: TextBoxKeys`, then `keys.taken()`), or as the run condition
/// [`text_box_has_keys`]. Like Slate giving a focused editable text the keys
/// before the game's input. The game's console line counts as one while it's
/// open ([`GameConsole`](crate::console::GameConsole)).
#[derive(SystemParam)]
pub struct TextBoxKeys<'w, 's> {
    focus: Option<Res<'w, WidgetFocus>>,
    taken: Option<Res<'w, KeysTaken>>,
    console: Option<Res<'w, crate::console::GameConsole>>,
    controls: Query<'w, 's, &'static WidgetControl>,
}

impl TextBoxKeys<'_, '_> {
    pub fn taken(&self) -> bool {
        self.taken.as_ref().is_some_and(|t| t.0)
            || self.console.as_ref().is_some_and(|c| c.is_open())
            || self.focus.as_ref().is_some_and(|f| f.typing(|e| self.controls.get(e).ok()))
    }
}

/// Run condition: a text box has the keys ([`TextBoxKeys`]). A system reading
/// keys for the game runs with `.run_if(not(text_box_has_keys))`; one in
/// `Update` goes `.after(WidgetSet::Controls)` too, so it also sees the key
/// that ended the typing, and one in `PreUpdate` `.after(WidgetSet::Focus)`.
pub fn text_box_has_keys(keys: TextBoxKeys) -> bool {
    keys.taken()
}

/// Whether a text box (or the game's console line) has the keys, or took this
/// frame's, looked up in `world`.
pub(crate) fn typing(world: &World) -> bool {
    text_box_typing(world) || world.get_resource::<crate::console::GameConsole>().is_some_and(|c| c.is_open())
}

/// [`typing`], leaving out the game's console.
pub(crate) fn text_box_typing(world: &World) -> bool {
    world.get_resource::<KeysTaken>().is_some_and(|k| k.0)
        || world.get_resource::<WidgetFocus>().is_some_and(|f| f.typing(|e| world.get::<WidgetControl>(e)))
}

/// The element made from code that the focused text box shows, kept so the
/// focus can follow it when its widget is drawn again (new nodes).
#[derive(Resource, Default)]
struct FocusedElement(Option<Entity>);

/// Keeps the focus right before a frame's keys are used (none taken yet):
/// - its widget drawn again (an `edit` of it or of anything in its root), it
///   moves to the new node showing the same element, as Slate's focus stays on
///   a widget that's still there;
/// - its element removed, it goes (`remove` sees to that; a box shown without
///   an element goes when its node does);
/// - hidden (the box, its widget, or the panel object it's on), it goes and the
///   box says `Committed(text, FocusLost)`, as Slate drops the focus of a
///   collapsed widget. So too when a tool takes the view from the player, unless
///   the game is held: then nothing of it changes until it goes on.
fn forget_lost_focus(world: &mut World) {
    world.resource_mut::<KeysTaken>().0 = false;
    let Some(mut node) = world.resource::<WidgetFocus>().0 else { return };
    let is_box = |world: &World, node: Entity| world.get::<WidgetControl>(node).is_some_and(WidgetControl::is_text_box);
    if !is_box(world, node) {
        let element = world.resource::<FocusedElement>().0.filter(|e| world.get::<super::WidgetElement>(*e).is_some());
        let Some(element) = element else {
            world.resource_mut::<WidgetFocus>().0 = None;
            world.resource_mut::<FocusedElement>().0 = None;
            return;
        };
        let mut parts = world.query::<(Entity, &WidgetPart, &WidgetControl)>();
        let drawn = parts.iter(world).find(|(_, part, control)| part.element == Some(element) && control.is_text_box());
        // Not drawn yet (its picture's camera isn't there): it waits, the keys
        // going to the game meanwhile.
        let Some((drawn, ..)) = drawn else { return };
        node = drawn;
        world.resource_mut::<WidgetFocus>().0 = Some(node);
    }
    let Some(part) = world.get::<WidgetPart>(node).cloned() else { return };
    world.resource_mut::<FocusedElement>().0 = part.element;
    let widget = world.get::<WidgetControl>(node).map(|c| c.widget).unwrap_or(node);
    let on = world.get::<super::element::PanelRoot>(widget).map(|p| p.0);
    let held = world.get_resource::<GamePause>().is_some_and(|p| !p.runs_this_frame());
    let hidden = (is_view_detached(world) && !held)
        || super::world::is_hidden(world, node)
        || super::world::is_hidden(world, widget)
        || on.is_some_and(|object| super::world::is_hidden(world, object));
    if hidden {
        let text = match world.get::<WidgetValue>(node) {
            Some(WidgetValue::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let says = WidgetSays::Committed(text, TextCommit::FocusLost);
        world.send_event(WidgetEvent { widget, part: part.name, says, element: part.element });
        world.resource_mut::<WidgetFocus>().0 = None;
        world.resource_mut::<FocusedElement>().0 = None;
    }
}

/// A control in a shown widget, and what the mouse is doing to it.
#[derive(Component, Clone, Debug)]
pub struct WidgetControl {
    /// The widget it's in (the entity with [`ShownWidget`](super::ShownWidget)).
    pub widget: Entity,
    /// The mouse is over it.
    pub hovered: bool,
    /// The button went down on it and is still down.
    pub held: bool,
    pub(crate) kind: ControlKind,
}

impl WidgetControl {
    pub fn is_text_box(&self) -> bool {
        matches!(self.kind, ControlKind::TextBox { .. })
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ControlKind {
    Button(ButtonLook),
    CheckBox { mark: Entity, colour: Rgba },
    Slider { look: SliderLook, fill: Entity, handle: Entity },
    TextBox { look: TextBoxLook, typed: Entity, hint: Entity },
    /// Dragged around and zoomed, so many times as fast as usual, from where the
    /// mouse was on it last.
    Model { turning: f32, zooming: f32, from: Option<Vec2> },
}

/// What the mouse was doing to controls of `widget` (`were`) goes on with the nodes it
/// was just drawn with again, as Slate keeps the mouse with a widget that's still there.
pub(super) fn keep_held(world: &mut World, widget: Entity, were: &[(WidgetPart, WidgetControl)]) {
    let mut controls = world.query::<(&WidgetPart, &mut WidgetControl)>();
    for (part, mut control) in controls.iter_mut(world).filter(|(_, c)| c.widget == widget) {
        let same = |was: &WidgetPart| if was.element.is_some() { was.element == part.element } else { was == part };
        let was = were.iter().find(|(p, was)| same(p) && discriminant(&was.kind) == discriminant(&control.kind));
        let Some((_, was)) = was else { continue };
        (control.hovered, control.held) = (was.hovered, was.held);
        if let (ControlKind::Model { from, .. }, ControlKind::Model { from: last, .. }) = (&mut control.kind, &was.kind) {
            *from = *last;
        }
    }
}

/// What a control holds now: a check box's tick, a slider's number, a text
/// box's writing.
#[derive(Component, Clone, Debug, PartialEq)]
pub enum WidgetValue {
    Checked(bool),
    Number(f32),
    Text(String),
}

/// Something a control did, from the widget it's in.
#[derive(Event, Clone, Debug, PartialEq)]
pub struct WidgetEvent {
    /// The entity with the [`ShownWidget`](super::ShownWidget).
    pub widget: Entity,
    /// The control's name in the widget.
    pub part: String,
    pub says: WidgetSays,
    /// The element game code made (`widgets.add`); none for a [`ShownWidget`](super::ShownWidget)
    /// put together by hand.
    pub element: Option<Entity>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WidgetSays {
    /// A button was clicked: pressed and let go on it (`OnClicked`).
    Clicked,
    /// A check box, slider or text box changed (`OnValueChanged`, `OnTextChanged`).
    Changed(WidgetValue),
    /// A text box was done with: Enter pressed in it, clicked off, or Escape
    /// (`OnTextCommitted`, with `ETextCommit`).
    Committed(String, TextCommit),
}

/// How the player was done with a text box. In C: `NOS_TEXT_COMMIT_*`, this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum TextCommit {
    /// Enter pressed in it (Unreal `ETextCommit::OnEnter`).
    Enter,
    /// The mouse or pointer pressed somewhere else (`OnUserMovedFocus`).
    FocusLost,
    /// Escape pressed in it; what's typed stays (`OnCleared`).
    Escape,
}

/// Scrolled by the wheel.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct ScrollArea {
    pub widget: Entity,
}

/// Wheel lines in picture pixels, at a 480-line design height.
const LINE: f32 = 20.0;

fn read_mouse(
    mut pointer: ResMut<WidgetPointer>,
    cursor: Res<PictureCursor>,
    target: Option<Res<NosRenderTarget>>,
    cameras: Query<(Entity, &Camera), With<NosScreenCamera>>,
    window: GamesWindow,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut wheel: EventReader<MouseWheel>,
    away: InputAway,
) {
    // Nothing shows the screen: leave the pointer to whoever sets it.
    let Some(target) = target else { return };
    if away.get() {
        // The mouse is a tool's.
        wheel.clear();
        *pointer = WidgetPointer::default();
        return;
    }
    let screen = target.screen_size();
    let camera = cameras.iter().filter(|(_, c)| c.is_active).max_by_key(|(_, c)| c.order).map(|(e, _)| e);
    let in_own = window.own.is_some();
    let window = window.get();
    let locked = window.is_some_and(|w| w.cursor_options.grab_mode != CursorGrabMode::None);
    let position = if locked {
        // Looking around with the mouse: it points at the middle.
        Some(screen.as_vec2() / 2.0)
    } else {
        match *cursor {
            PictureCursor::At(at) if !in_own => at,
            _ => window.and_then(|w| Some(picture_point(w.cursor_position()?, w.size(), screen))),
        }
    };
    let button = |f: fn(&ButtonInput<MouseButton>) -> bool| buttons.as_deref().is_some_and(f);
    *pointer = WidgetPointer {
        camera,
        position,
        held: button(|b| b.pressed(MouseButton::Left)),
        pressed: button(|b| b.just_pressed(MouseButton::Left)),
        released: button(|b| b.just_released(MouseButton::Left)),
        scroll: wheel
            .read()
            .map(|w| match w.unit {
                MouseScrollUnit::Line => w.y,
                MouseScrollUnit::Pixel => w.y / LINE,
            })
            .sum(),
    };
}

/// Whether a laid-out UI node covers `point`, in pixels of its camera's picture.
pub fn covers(node: &ComputedNode, at: &GlobalTransform, point: Vec2) -> bool {
    Rect::from_center_size(at.translation().truncate(), node.size()).contains(point)
}

/// A point in a window, in the picture that fills it.
pub(crate) fn picture_point(cursor: Vec2, window: Vec2, picture: UVec2) -> Vec2 {
    cursor / window.max(Vec2::ONE) * picture.as_vec2()
}

#[allow(clippy::type_complexity)]
fn use_controls(
    mut pointer: ResMut<WidgetPointer>,
    mut focus: ResMut<WidgetFocus>,
    roots: Query<&WidgetRoot>,
    mut controls: Query<(
        Entity,
        &mut WidgetControl,
        Option<&mut WidgetValue>,
        &WidgetPart,
        &ComputedNode,
        &GlobalTransform,
        Option<&InheritedVisibility>,
    )>,
    mut scrolls: Query<(&ScrollArea, &mut ScrollPosition, &ComputedNode, &GlobalTransform, Option<&InheritedVisibility>)>,
    mut keys: EventReader<KeyboardInput>,
    mut events: EventWriter<WidgetEvent>,
    mut taken: ResMut<KeysTaken>,
    mut focused: ResMut<FocusedElement>,
    elements: Query<&super::WidgetElement>,
    parents: Query<&super::ElementOf>,
    mut models: Query<&mut super::ModelView>,
    pause: Option<Res<GamePause>>,
    away: InputAway,
) {
    if !not_held(pause) {
        // Held by the editor: no control answers, and what was typed isn't for them.
        keys.clear();
        return;
    }
    let on_picture = |widget: Entity| pointer.camera.is_some() && roots.get(widget).is_ok_and(|r| Some(r.camera) == pointer.camera);
    let under = |node: &ComputedNode, at: &GlobalTransform, shown: Option<&InheritedVisibility>| {
        shown.is_none_or(|v| v.get()) && pointer.position.is_some_and(|p| covers(node, at, p))
    };

    // The control on top under the mouse.
    let top = controls
        .iter()
        .filter(|(_, control, _, _, node, at, shown)| on_picture(control.widget) && under(node, at, *shown))
        .max_by_key(|(_, _, _, _, node, _, _)| node.stack_index)
        .map(|(entity, ..)| entity);
    let mut typing_in = None;
    let mut scroll = pointer.scroll;
    let list = scrolls
        .iter()
        .filter(|(area, _, node, at, shown)| on_picture(area.widget) && under(node, at, *shown))
        .map(|(_, _, node, ..)| node.stack_index)
        .max();

    for (entity, mut control, value, part, node, at, _) in &mut controls {
        let hovered = top == Some(entity);
        if control.held && !(pointer.held || pointer.pressed || pointer.released) {
            // Let go of while the game was held: not a click.
            control.held = false;
        }
        if control.hovered != hovered {
            control.hovered = hovered;
        }
        if pointer.pressed && control.held != hovered {
            control.held = hovered;
        }
        if let ControlKind::Model { turning, zooming, from } = control.kind {
            let is_held = control.held && pointer.held;
            if let Some(mut model) = part.element.and_then(|e| models.get_mut(e).ok()) {
                if let (Some(from), Some(now), true) = (from, pointer.position, is_held && turning != 0.0) {
                    model.drag((now - from) / node.size().min_element().max(1.0) * turning);
                }
                // Not the scroll box's it's in or over; one over it has the wheel.
                if hovered && zooming != 0.0 && scroll != 0.0 && list.is_none_or(|list| node.stack_index > list) {
                    model.wheel(scroll * zooming);
                    scroll = 0.0;
                }
            }
            control.kind = ControlKind::Model { turning, zooming, from: pointer.position.filter(|_| is_held) };
            if pointer.released {
                control.held = false;
            }
            continue;
        }
        let (widget, name, element) = (control.widget, part.name.clone(), part.element);
        let says = move |says: WidgetSays| WidgetEvent { widget, part: name.clone(), says, element };
        let Some(mut value) = value else {
            // A button.
            if pointer.released && control.held {
                control.held = false;
                if hovered {
                    events.write(says(WidgetSays::Clicked));
                }
            }
            continue;
        };
        let mut changed = None;
        match (&control.kind, value.as_mut()) {
            (ControlKind::CheckBox { .. }, WidgetValue::Checked(checked)) if pointer.released && control.held && hovered => {
                *checked = !*checked;
                changed = Some(WidgetValue::Checked(*checked));
            }
            (ControlKind::Slider { look, .. }, WidgetValue::Number(number)) if control.held && pointer.held => {
                // Follows the mouse while held, even off the bar.
                if let Some(p) = pointer.position {
                    let left = at.translation().x - node.size().x / 2.0;
                    let along = ((p.x - left) / node.size().x.max(1.0)).clamp(0.0, 1.0);
                    let new = look.snap(look.min + along * (look.max - look.min));
                    if new != *number {
                        *number = new;
                        changed = Some(WidgetValue::Number(new));
                    }
                }
            }
            (ControlKind::TextBox { .. }, _) if pointer.pressed && hovered => typing_in = Some((entity, part.element)),
            _ => {}
        }
        if let Some(value) = changed {
            events.write(says(WidgetSays::Changed(value)));
        }
        if pointer.released {
            control.held = false;
        }
    }
    if pointer.pressed && focus.0 != typing_in.map(|(node, _)| node) {
        // The one that had it is done with, also if it's waiting to be drawn again.
        if let Some((_, control, Some(value), part, ..)) = focus.0.and_then(|f| controls.get(f).ok()) {
            if let (true, WidgetValue::Text(text)) = (control.is_text_box(), value) {
                let says = WidgetSays::Committed(text.clone(), TextCommit::FocusLost);
                events.write(WidgetEvent { widget: control.widget, part: part.name.clone(), says, element: part.element });
            }
        } else if let Some((element, held)) = focus.0.and(focused.0).and_then(|e| elements.get(e).ok().map(|held| (e, held))) {
            if let super::ElementKind::TextBox(look) = &held.0.kind {
                let mut root = element;
                while let Ok(parent) = parents.get(root) {
                    root = parent.0;
                }
                let says = WidgetSays::Committed(look.text.text.clone(), TextCommit::FocusLost);
                events.write(WidgetEvent { widget: root, part: held.0.name.clone(), says, element: Some(element) });
            }
        }
        focus.0 = typing_in.map(|(node, _)| node);
        focused.0 = typing_in.and_then(|(_, element)| element);
    }

    // Typing into the text box with focus, which keeps it while the keys are a
    // tool's.
    let typed: Vec<KeyboardInput> = keys.read().filter(|k| k.state == ButtonState::Pressed).cloned().collect();
    let types_in = focus.0.filter(|_| !away.get());
    if let Some((_, control, Some(mut value), part, ..)) = types_in.and_then(|f| controls.get_mut(f).ok()) {
        if let (ControlKind::TextBox { look, .. }, WidgetValue::Text(text)) = (&control.kind, value.as_mut()) {
            taken.0 = true;
            let (widget, name, element) = (control.widget, &part.name, part.element);
            let says = |says: WidgetSays| WidgetEvent { widget, part: name.clone(), says, element };
            let (changed, done) = type_into(text, look.max_length, &typed);
            if changed {
                events.write(says(WidgetSays::Changed(WidgetValue::Text(text.clone()))));
            }
            if let Some(how) = done {
                events.write(says(WidgetSays::Committed(text.clone(), how)));
                (focus.0, focused.0) = (None, None);
            }
        }
    }

    // The wheel scrolls the scroll box under the mouse.
    if scroll != 0.0 {
        let top = scrolls
            .iter_mut()
            .filter(|(area, _, node, at, shown)| on_picture(area.widget) && under(node, at, *shown))
            .max_by_key(|(_, _, node, ..)| node.stack_index);
        if let Some((area, mut position, ..)) = top {
            let height = roots.get(area.widget).map_or(480, |r| r.height) as f32;
            // Bevy keeps it from going past the end.
            position.offset_y = (position.offset_y - scroll * LINE * height / 480.0).max(0.0);
        }
    }
    (pointer.pressed, pointer.released, pointer.scroll) = (false, false, 0.0);
}

/// Types `keys` into `text`. Gives whether it changed, and whether it was
/// finished, with Enter or Escape.
fn type_into(text: &mut String, max_length: u32, keys: &[KeyboardInput]) -> (bool, Option<TextCommit>) {
    let mut changed = false;
    for key in keys {
        match &key.logical_key {
            Key::Backspace => changed |= text.pop().is_some(),
            Key::Enter => return (changed, Some(TextCommit::Enter)),
            Key::Escape => return (changed, Some(TextCommit::Escape)),
            _ => {
                for letter in key.text.as_deref().unwrap_or("").chars().filter(|c| !c.is_control()) {
                    if max_length == 0 || text.chars().count() < max_length as usize {
                        text.push(letter);
                        changed = true;
                    }
                }
            }
        }
    }
    (changed, None)
}

/// Controls look like what's happening to them. One that's faded keeps the
/// colour it should have for the fading to start from.
#[allow(clippy::type_complexity)]
pub(super) fn show_controls(
    focus: Res<WidgetFocus>,
    mut controls: Query<(Entity, Ref<WidgetControl>, Option<Ref<WidgetValue>>, Option<&mut BackgroundColor>, Option<&mut Unfaded>)>,
    mut pieces: Query<(&mut BackgroundColor, &mut Node, Option<&mut Unfaded>), Without<WidgetControl>>,
    mut texts: Query<&mut Text, Without<WidgetControl>>,
) {
    for (entity, control, value, background, unfaded) in &mut controls {
        let focus_moved = focus.is_changed();
        if !control.is_changed() && !value.as_ref().is_some_and(|v| v.is_changed()) && !focus_moved {
            continue;
        }
        match (&control.kind, value.as_deref()) {
            (ControlKind::Button(look), _) => {
                let now = match (control.hovered, control.held) {
                    (_, true) => look.pressed,
                    (true, false) => look.hovered,
                    _ => look.normal,
                };
                if let Some(mut background) = background {
                    background.set_if_neq(BackgroundColor(colour(now)));
                }
                if let Some(mut unfaded) = unfaded {
                    unfaded.background = Some(colour(now));
                }
            }
            (ControlKind::CheckBox { mark, colour: c }, Some(WidgetValue::Checked(checked))) => {
                if let Ok((mut mark, _, unfaded)) = pieces.get_mut(*mark) {
                    let now = colour(*c).with_alpha(if *checked { c[3] } else { 0.0 });
                    mark.set_if_neq(BackgroundColor(now));
                    if let Some(mut unfaded) = unfaded {
                        unfaded.background = Some(now);
                    }
                }
            }
            (ControlKind::Slider { look, fill, handle }, Some(WidgetValue::Number(number))) => {
                let along = Val::Percent(look.fraction(*number) * 100.0);
                if let Ok((_, mut node, _)) = pieces.get_mut(*fill) {
                    if node.width != along {
                        node.width = along;
                    }
                }
                if let Ok((_, mut node, _)) = pieces.get_mut(*handle) {
                    if node.left != along {
                        node.left = along;
                    }
                }
            }
            (ControlKind::TextBox { look, typed, hint }, Some(WidgetValue::Text(text))) => {
                let focused = focus.0 == Some(entity);
                let caret = if focused { "_" } else { "" };
                if let Ok(mut shown) = texts.get_mut(*typed) {
                    shown.set_if_neq(Text(format!("{text}{caret}")));
                }
                if let Ok(mut shown) = texts.get_mut(*hint) {
                    let hint = if text.is_empty() && !focused { look.hint.clone() } else { String::new() };
                    shown.set_if_neq(Text(hint));
                }
            }
            _ => {}
        }
    }
}
