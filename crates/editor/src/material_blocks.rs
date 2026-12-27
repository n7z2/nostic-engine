//! The blocks of a material built from them, in the Material tab: the graph its shader is
//! made from ([`nos_engine::material::graph`]; Unreal: the Material Editor's graph panel),
//! in our own look: rounded blocks with a coloured edge by kind, square pins, a dotted
//! background.
//!
//! - Right-click the empty graph for the blocks to add there, in groups.
//! - A click selects a block (its settings are at the side, in Block), a drag moves it;
//!   Delete takes the selected one away (never the Output).
//! - Drag from an output to an input, or back, to join them: an input takes one line, a new
//!   one replaces it. Alt+click a pin to take its lines away (Unreal's).
//! - Drag with the right or middle button to move round the graph; the wheel zooms.
//! - What's wrong is written under its block, which is outlined in red.
//! - The blocks listed are those its kind of material can have (a screen effect's, a
//!   widget's, a block group's); a Group block's pins are its group's.

use bevy_egui::egui;
use nos_engine::material::graph::{Block, BlockGroup, BlockKind, Compiled, MaterialGraph, MaterialKind, Pins, Width};

use crate::theme;

/// A block's width, and the Output's.
const WIDTH: f32 = 150.0;
const OUTPUT_WIDTH: f32 = 160.0;
/// Its name's height, and each row's.
const TITLE: f32 = 24.0;
const ROW: f32 = 20.0;
/// A pin's size, and how near the mouse must be to take it.
const PIN: f32 = 8.0;
const NEAR: f32 = 9.0;
/// How far the mouse may move in a click, in points.
const CLICK: f32 = 5.0;
/// How far apart the background's dots are, at zoom 1.
const DOTS: f32 = 24.0;

/// How the graph of one open material is seen and what's being done in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct GraphView {
    /// Where the graph's 0, 0 is from the canvas' top left, and how big it's drawn.
    pan: egui::Vec2,
    zoom: f32,
    /// The block chosen, whose settings show at the side.
    pub(crate) selected: Option<u32>,
    drag: Option<Drag>,
    /// The right or middle button down here, and how far it moved since: a click opens the
    /// list of blocks, a drag moves round.
    pressed: Option<(egui::Pos2, f32)>,
    /// Where the list of blocks to add is open: on the screen, and in the graph.
    menu: Option<(egui::Pos2, [f32; 2])>,
    framed: bool,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    Block { id: u32, grab: egui::Vec2 },
    Line { from: Pin },
}

/// A block's input or output.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pin {
    In(u32, usize),
    Out(u32, usize),
}

/// The colour of what goes along a line of `width` (`None`: as wide as what goes in).
fn pin_colour(width: Option<Width>) -> egui::Color32 {
    match width {
        Some(Width::Number) => theme::TEXT,
        Some(Width::Uv) => theme::kind::SOUND,
        Some(Width::Colour) => theme::ACCENT_LIGHT,
        None => theme::TEXT_DIM,
    }
}

/// The colour of a block's edge and name, by its group.
fn group_colour(kind: &BlockKind) -> egui::Color32 {
    match kind.group() {
        BlockGroup::Output => theme::ACCENT,
        BlockGroup::Inputs => theme::kind::MODEL,
        BlockGroup::Values => theme::kind::DATA,
        BlockGroup::Maths => theme::kind::EVENT,
        BlockGroup::Groups => theme::kind::SOUND,
    }
}

/// The pins of the blocks of the graph shown: as compiled (a Group block's its group's), or
/// for one added since, as its kind has them.
#[derive(Clone, Copy)]
pub(crate) struct PinsOf<'a> {
    compiled: &'a Compiled,
    kind: MaterialKind,
}

impl<'a> PinsOf<'a> {
    pub(crate) fn new(compiled: &'a Compiled, kind: MaterialKind) -> Self {
        Self { compiled, kind }
    }

    fn of(&self, block: &Block) -> Pins {
        self.compiled.pins.get(&block.id).cloned().unwrap_or_else(|| block.kind.pins(self.kind))
    }
}

/// A block's width (in the graph).
fn width_of(block: &Block) -> f32 {
    if block.kind == BlockKind::Output { OUTPUT_WIDTH } else { WIDTH }
}

/// What a block shows of its values under its pins, if anything.
fn summary(block: &Block) -> Option<String> {
    let short = |v: f32| format!("{}", (v * 100.0).round() / 100.0);
    match &block.kind {
        BlockKind::Number { value } => Some(short(*value)),
        BlockKind::Colour { .. } => Some(String::new()),
        BlockKind::Texture { file } => Some(file.as_deref().map_or("None".into(), |file| crate::content::file_name(file).to_owned())),
        BlockKind::Uv { tiling: [x, y] } => Some(format!("× {}, {}", short(*x), short(*y))),
        BlockKind::MovingUv { speed: [x, y] } => Some(format!("{}, {} /s", short(*x), short(*y))),
        BlockKind::Noise { scale } => Some(format!("size {}", short(*scale))),
        BlockKind::Frames { columns, rows, speed } => Some(format!("{columns} × {rows}, {} /s", short(*speed))),
        BlockKind::Code { code, gives, .. } => {
            let first = code.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
            let first: String = first.chars().take(20).collect();
            Some(format!("{first}… → {}", gives.name()))
        }
        BlockKind::GroupInput { takes, .. } => Some(takes.name().to_owned()),
        _ => None,
    }
}

/// What a block's name says: its kind, then its parameter's or input's name, or its group.
fn title_of(block: &Block) -> String {
    let named = match &block.kind {
        BlockKind::Group { file } if file.trim().is_empty() => Some("None".to_owned()),
        BlockKind::Group { file } => Some(crate::content::shown_name(file, Some(crate::content::ContentKind::BlockGroup)).to_owned()),
        BlockKind::GroupInput { name, .. } | BlockKind::GroupOutput { name } => Some(name.trim().to_owned()),
        _ => block.parameter.as_deref().map(str::trim).filter(|name| !name.is_empty() && block.kind.takes_parameter()).map(str::to_owned),
    };
    match named {
        Some(name) => format!("{}  ·  {name}", block.kind.name()),
        None => block.kind.name().to_owned(),
    }
}

/// A block's size in the graph.
fn size_of(block: &Block, pins: PinsOf) -> egui::Vec2 {
    let own = pins.of(block);
    let rows = own.inputs.len().max(own.outputs.len()) + usize::from(summary(block).is_some());
    egui::vec2(width_of(block), TITLE + rows as f32 * ROW + 6.0)
}

/// Where a pin's middle is, in the graph.
fn pin_place(block: &Block, pin: Pin) -> egui::Pos2 {
    let [x, y] = block.at;
    match pin {
        Pin::In(_, nth) => egui::pos2(x, y + TITLE + (nth as f32 + 0.5) * ROW),
        Pin::Out(_, nth) => egui::pos2(x + width_of(block), y + TITLE + (nth as f32 + 0.5) * ROW),
    }
}

/// Every pin of `block`, with the width of what goes along it and its name.
fn pins_of(block: &Block, pins: PinsOf) -> Vec<(Pin, Option<Width>, String)> {
    let own = pins.of(block);
    let ins = own.inputs.into_iter().enumerate().map(|(nth, input)| (Pin::In(block.id, nth), input.width, input.name));
    let outs = own.outputs.into_iter().enumerate().map(|(nth, output)| (Pin::Out(block.id, nth), output.width, output.name));
    ins.chain(outs).collect()
}

/// Its blocks in the order they're drawn: the chosen one last, on top.
fn on_top(graph: &MaterialGraph, selected: Option<u32>) -> impl DoubleEndedIterator<Item = &Block> {
    let others = graph.blocks.iter().filter(move |block| Some(block.id) != selected);
    others.chain(selected.and_then(|id| graph.block(id)))
}

impl GraphView {
    /// How big the graph is drawn (for tests: where its pins are).
    #[cfg(test)]
    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }

    fn to_screen(&self, rect: egui::Rect, at: egui::Pos2) -> egui::Pos2 {
        rect.min + self.pan + at.to_vec2() * self.zoom
    }

    fn to_graph(&self, rect: egui::Rect, at: egui::Pos2) -> egui::Pos2 {
        ((at - rect.min - self.pan) / self.zoom).to_pos2()
    }

    /// The pin under `at` (on the screen), if any.
    fn pin_at(&self, graph: &MaterialGraph, pins: PinsOf, rect: egui::Rect, at: egui::Pos2) -> Option<Pin> {
        on_top(graph, self.selected).rev().flat_map(|block| pins_of(block, pins)).map(|(pin, ..)| pin).find(|pin| {
            let block = graph.block(match pin {
                Pin::In(id, _) | Pin::Out(id, _) => *id,
            });
            block.is_some_and(|block| self.to_screen(rect, pin_place(block, *pin)).distance(at) <= NEAR * self.zoom.max(0.7))
        })
    }

    /// The block under `at` (on the screen), the one drawn last first.
    fn block_at(&self, graph: &MaterialGraph, pins: PinsOf, rect: egui::Rect, at: egui::Pos2) -> Option<u32> {
        let at = self.to_graph(rect, at);
        on_top(graph, self.selected).rev().find(|block| egui::Rect::from_min_size(egui::pos2(block.at[0], block.at[1]), size_of(block, pins)).contains(at)).map(|block| block.id)
    }

    /// Sees all its blocks, at zoom 1 if they fit.
    fn frame(&mut self, graph: &MaterialGraph, pins: PinsOf, rect: egui::Rect) {
        let mut bounds = egui::Rect::NOTHING;
        for block in &graph.blocks {
            bounds = bounds.union(egui::Rect::from_min_size(egui::pos2(block.at[0], block.at[1]), size_of(block, pins)));
        }
        if !bounds.is_positive() {
            (self.pan, self.zoom) = (egui::vec2(40.0, 40.0), 1.0);
            return;
        }
        let room = rect.size() - egui::vec2(60.0, 60.0);
        self.zoom = (room.x / bounds.width()).min(room.y / bounds.height()).clamp(0.4, 1.0);
        self.pan = rect.size() / 2.0 - bounds.center().to_vec2() * self.zoom;
    }
}

/// Draws the graph where `ui` has room and takes the mouse there, changing `graph` (of a
/// material of `kind`) as it's edited. `compiled`: what's wrong with it, shown on its
/// blocks, and their pins. `keys`: Delete is ours.
pub(crate) fn draw(ui: &mut egui::Ui, graph: &mut MaterialGraph, view: &mut GraphView, compiled: &Compiled, kind: MaterialKind, keys: bool) {
    let pins = PinsOf::new(compiled, kind);
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
    if !view.framed {
        view.frame(graph, pins, rect);
        view.framed = true;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, theme::BG_DARKEST);
    // The dots, moving with the graph.
    let step = DOTS * view.zoom;
    if step > 6.0 {
        let start = rect.min + egui::vec2(view.pan.x.rem_euclid(step), view.pan.y.rem_euclid(step));
        let mut y = start.y;
        while y < rect.max.y {
            let mut x = start.x;
            while x < rect.max.x {
                painter.circle_filled(egui::pos2(x, y), 1.0, theme::BG_HOVER);
                x += step;
            }
            y += step;
        }
    }

    mouse(ui, rect, graph, view, pins);
    if keys && !ui.ctx().wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Delete)) {
        if let Some(id) = view.selected.take() {
            graph.remove(id);
        }
    }

    let zoom = view.zoom;
    let font = |size: f32| egui::FontId::proportional(size * zoom);
    // Lines under the blocks.
    let joined = |pin: Pin| {
        graph.lines.iter().any(|line| match pin {
            Pin::In(id, nth) => line.to == id && line.input == nth,
            Pin::Out(id, nth) => line.from == id && line.output == nth,
        })
    };
    for line in &graph.lines {
        let (Some(from), Some(to)) = (graph.block(line.from), graph.block(line.to)) else { continue };
        if line.output >= pins.of(from).outputs.len() || line.input >= pins.of(to).inputs.len() {
            continue;
        }
        let width = pins_of(from, pins).into_iter().find(|(pin, ..)| *pin == Pin::Out(from.id, line.output)).and_then(|(_, width, _)| width);
        let (a, b) = (view.to_screen(rect, pin_place(from, Pin::Out(from.id, line.output))), view.to_screen(rect, pin_place(to, Pin::In(to.id, line.input))));
        curve(&painter, a, b, pin_colour(width), zoom);
    }
    // The blocks.
    for block in on_top(graph, view.selected) {
        let at = view.to_screen(rect, egui::pos2(block.at[0], block.at[1]));
        let body = egui::Rect::from_min_size(at, size_of(block, pins) * zoom);
        let wrong = compiled.mistakes.get(&block.id);
        let edge = group_colour(&block.kind);
        let radius = (6.0 * zoom) as u8;
        painter.rect_filled(body, radius, theme::BG_PANEL);
        // Its edge on the left, in its group's colour.
        let strip = egui::Rect::from_min_size(body.min, egui::vec2(3.0 * zoom, body.height()));
        painter.rect_filled(strip, egui::CornerRadius { nw: radius, sw: radius, ne: 0, se: 0 }, edge);
        let stroke = match (wrong.is_some(), view.selected == Some(block.id)) {
            (true, _) => egui::Stroke::new(2.0_f32, theme::STOP),
            (false, true) => egui::Stroke::new(2.0_f32, theme::ACCENT),
            (false, false) => egui::Stroke::new(1.0_f32, theme::BG_HOVER),
        };
        painter.rect_stroke(body, radius, stroke, egui::StrokeKind::Outside);
        let title = title_of(block);
        painter.text(body.min + egui::vec2(10.0, TITLE / 2.0) * zoom, egui::Align2::LEFT_CENTER, title, font(12.5), edge);
        // Its pins and their names.
        for (pin, width, name) in pins_of(block, pins) {
            let middle = view.to_screen(rect, pin_place(block, pin));
            let square = egui::Rect::from_center_size(middle, egui::Vec2::splat(PIN * zoom));
            let colour = pin_colour(width);
            match joined(pin) {
                true => painter.rect_filled(square, (2.0 * zoom) as u8, colour),
                false => painter.rect_stroke(square, (2.0 * zoom) as u8, egui::Stroke::new(1.5_f32, colour), egui::StrokeKind::Inside),
            };
            let (align, by) = match pin {
                Pin::In(..) => (egui::Align2::LEFT_CENTER, 10.0),
                Pin::Out(..) => (egui::Align2::RIGHT_CENTER, -10.0),
            };
            if !name.is_empty() {
                painter.text(middle + egui::vec2(by * zoom, 0.0), align, name, font(11.5), theme::TEXT);
            }
        }
        if let Some(text) = summary(block) {
            let own = pins.of(block);
            let rows = own.inputs.len().max(own.outputs.len()) as f32;
            let left = body.min + egui::vec2(10.0, TITLE + (rows + 0.5) * ROW) * zoom;
            match &block.kind {
                BlockKind::Colour { value: [r, g, b, _] } => {
                    let swatch = egui::Rect::from_min_size(left - egui::vec2(0.0, 6.0 * zoom), egui::vec2(WIDTH - 40.0, 12.0) * zoom);
                    // (sRGB, as the colour picker shows it.)
                    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    painter.rect_filled(swatch, (2.0 * zoom) as u8, egui::Color32::from_rgb(byte(*r), byte(*g), byte(*b)));
                    painter.rect_stroke(swatch, (2.0 * zoom) as u8, egui::Stroke::new(1.0_f32, theme::BG_HOVER), egui::StrokeKind::Inside);
                }
                _ => drop(painter.text(left, egui::Align2::LEFT_CENTER, text, font(11.5), theme::TEXT_DIM)),
            }
        }
        // What's wrong, under it: readable however far it's zoomed out.
        if let Some(wrong) = wrong {
            let (size, wrap) = ((11.5 * zoom).max(11.0), ((WIDTH + 60.0) * zoom).max(220.0));
            let galley = painter.layout(wrong.join("\n"), egui::FontId::proportional(size), theme::STOP, wrap);
            // Kept inside the graph where the block is at its right edge.
            let x = body.min.x.min(rect.max.x - galley.size().x - 8.0).max(rect.min.x + 8.0);
            painter.galley(egui::pos2(x, body.max.y + 4.0 * zoom), galley, theme::STOP);
        }
    }
    // The line being drawn.
    if let (Some(Drag::Line { from }), Some(pointer)) = (view.drag, ui.input(|i| i.pointer.hover_pos())) {
        let (id, out) = match from {
            Pin::In(id, _) => (id, false),
            Pin::Out(id, _) => (id, true),
        };
        if let Some(block) = graph.block(id) {
            let pin = view.to_screen(rect, pin_place(block, from));
            let colour = pins_of(block, pins).into_iter().find(|(p, ..)| *p == from).and_then(|(_, width, _)| width);
            let (a, b) = if out { (pin, pointer) } else { (pointer, pin) };
            curve(&painter, a, b, pin_colour(colour), zoom);
        }
    }
    for (nth, trouble) in compiled.trouble.iter().enumerate() {
        painter.text(rect.min + egui::vec2(10.0, 10.0 + nth as f32 * 16.0), egui::Align2::LEFT_TOP, trouble, egui::FontId::proportional(12.5), theme::STOP);
    }
    let hint = "Right-click to add a block · drag from an output to an input to join them · Alt+click a pin to take its lines away";
    let hint = painter.layout(hint.to_owned(), egui::FontId::proportional(11.0), theme::TEXT_DIM, (rect.width() - 20.0).max(40.0));
    painter.galley(rect.left_bottom() + egui::vec2(10.0, -10.0 - hint.size().y), hint, theme::TEXT_DIM);
    add_menu(ui, graph, view, kind);
}

/// A line from an output at `a` to an input at `b`, curving out of and into them.
fn curve(painter: &egui::Painter, a: egui::Pos2, b: egui::Pos2, colour: egui::Color32, zoom: f32) {
    let bend = ((b.x - a.x).abs() * 0.5).max(40.0 * zoom);
    let points = [a, a + egui::vec2(bend, 0.0), b - egui::vec2(bend, 0.0), b];
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(points, false, egui::Color32::TRANSPARENT, egui::Stroke::new(2.0 * zoom.max(0.6), colour)));
}

/// What the mouse does in the graph.
fn mouse(ui: &egui::Ui, rect: egui::Rect, graph: &mut MaterialGraph, view: &mut GraphView, pins: PinsOf) {
    use egui::PointerButton::{Middle, Primary, Secondary};
    let pointer = ui.input(|i| i.pointer.clone());
    let alt = ui.input(|i| i.modifiers.alt);
    let over = pointer.hover_pos().filter(|at| rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
    if let Some(at) = over {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            let fixed = view.to_graph(rect, at);
            view.zoom = (view.zoom * (1.0 + scroll / 400.0)).clamp(0.3, 2.0);
            view.pan = at - rect.min - fixed.to_vec2() * view.zoom;
        }
    }
    // The left button: a pin, a block or nothing.
    if let (Some(at), true) = (over, pointer.button_pressed(Primary)) {
        view.menu = None;
        match view.pin_at(graph, pins, rect, at) {
            Some(pin) if alt => match pin {
                Pin::In(id, nth) => graph.lines.retain(|line| !(line.to == id && line.input == nth)),
                Pin::Out(id, nth) => graph.lines.retain(|line| !(line.from == id && line.output == nth)),
            },
            Some(pin) => view.drag = Some(Drag::Line { from: pin }),
            None => match view.block_at(graph, pins, rect, at) {
                Some(id) => {
                    view.selected = Some(id);
                    let block = graph.block(id).map_or([0.0; 2], |block| block.at);
                    view.drag = Some(Drag::Block { id, grab: view.to_graph(rect, at) - egui::pos2(block[0], block[1]) });
                }
                None => view.selected = None,
            },
        }
    }
    match (view.drag, pointer.hover_pos()) {
        (Some(Drag::Block { id, grab }), Some(at)) if pointer.button_down(Primary) => {
            let to = view.to_graph(rect, at) - grab;
            if let Some(block) = graph.block_mut(id) {
                let to = [to.x.round(), to.y.round()];
                if block.at != to {
                    block.at = to;
                }
            }
        }
        (Some(Drag::Line { from }), Some(at)) if !pointer.button_down(Primary) => {
            view.drag = None;
            match (from, view.pin_at(graph, pins, rect, at)) {
                (Pin::Out(from, output), Some(Pin::In(to, input))) | (Pin::In(to, input), Some(Pin::Out(from, output))) if from != to => graph.join(from, output, to, input),
                _ => {}
            }
        }
        (Some(_), _) if !pointer.button_down(Primary) => view.drag = None,
        _ => {}
    }
    // The right or middle button: a click opens the list of blocks, a drag moves round.
    if let (Some(at), true) = (over, pointer.button_pressed(Secondary) || pointer.button_pressed(Middle)) {
        view.pressed = Some((at, 0.0));
    }
    if let Some((at, moved)) = &mut view.pressed {
        let by = pointer.delta();
        *moved += by.length();
        if *moved > CLICK {
            view.pan += by;
        }
        if !pointer.button_down(Secondary) && !pointer.button_down(Middle) {
            let (at, moved) = (*at, *moved);
            view.pressed = None;
            if moved <= CLICK && pointer.button_released(Secondary) && view.block_at(graph, pins, rect, at).is_none() {
                let in_graph = view.to_graph(rect, at);
                view.menu = Some((at, [in_graph.x.round(), in_graph.y.round()]));
            }
        }
    }
}

/// The list of blocks to add, where it was asked for: those a material of `kind` can have
/// (Unreal: the graph's right-click palette).
fn add_menu(ui: &egui::Ui, graph: &mut MaterialGraph, view: &mut GraphView, kind: MaterialKind) {
    let Some((screen, at)) = view.menu else { return };
    let area = egui::Area::new(ui.id().with("add block")).fixed_pos(screen).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::menu(ui.style()).show(ui, |ui| {
            ui.set_min_width(170.0);
            let mut chosen = None;
            for (group, title) in [(BlockGroup::Inputs, "INPUTS"), (BlockGroup::Values, "VALUES"), (BlockGroup::Maths, "MATHS"), (BlockGroup::Groups, "GROUPS")] {
                ui.weak(title);
                for block in BlockKind::every_new().into_iter().filter(|block| block.group() == group && block.is_allowed_in(kind)) {
                    if ui.button(block.name()).on_hover_text(block.about()).clicked() {
                        chosen = Some(block);
                    }
                }
            }
            chosen
        })
        .inner
    });
    if let Some(kind) = area.inner {
        view.selected = Some(graph.add(kind, at));
        view.menu = None;
    } else if area.response.clicked_elsewhere() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        view.menu = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_are_found_where_they_are_drawn() {
        let graph = MaterialGraph::from_settings([1.0; 4], Some("a.png".into()), [1.0; 2], [0.0; 2], false);
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 600.0));
        let mut view = GraphView { zoom: 1.5, pan: egui::vec2(-30.0, 20.0), ..default() };
        let compiled = graph.compile();
        let pins = PinsOf::new(&compiled, MaterialKind::Surface);
        for block in &graph.blocks {
            for (pin, ..) in pins_of(block, pins) {
                let at = view.to_screen(rect, pin_place(block, pin));
                assert_eq!(view.pin_at(&graph, pins, rect, at), Some(pin));
                assert_eq!(view.to_graph(rect, at), pin_place(block, pin));
            }
            let middle = view.to_screen(rect, egui::pos2(block.at[0], block.at[1]) + size_of(block, pins) / 2.0);
            assert_eq!(view.block_at(&graph, pins, rect, middle), Some(block.id));
        }
        view.frame(&graph, pins, rect);
        for block in &graph.blocks {
            let corner = view.to_screen(rect, egui::pos2(block.at[0], block.at[1]));
            assert!(rect.contains(corner) && rect.contains(corner + size_of(block, pins) * view.zoom), "all of it seen");
        }
    }

    fn default<T: Default>() -> T {
        T::default()
    }
}
