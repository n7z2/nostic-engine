//! Number fields as Unreal's spin boxes (`SSpinBox` / `SNumericEntryBox`): drag
//! the box, or the name of its row, to change the value; click it to type a
//! value, a sum (`2*1.5`, `(1+2)/4`) or a value in another unit of the same kind
//! (`50 cm` in metres, `1 rad` in degrees), counted on Enter or when the box is
//! left (Esc keeps the old value); the unit shown after the number (`1.50 m`,
//! `90.0°`, `10.0 kg`). Shift drags ten times faster, Ctrl ten times slower, as
//! Unreal's.
//!
//! A row's name drags its number while the row is drawn inside [`with_name_drag`]
//! and its number made with [`number`] or [`slider`]: a row with several numbers
//! (a vector) is dragged on each box, as Unreal's.

use std::ops::RangeInclusive;

use bevy_egui::egui::{self, emath::Numeric};

/// The row being drawn, at a fixed key of egui's memory: what its name was
/// dragged by this frame, and how many numbers it has so far.
#[derive(Clone, Copy, Default)]
struct Row {
    id: Option<egui::Id>,
    /// Points dragged on the name this frame, times [`drag_factor`].
    dragged: f32,
    numbers: u32,
    /// A number of it is greyed out.
    greyed: bool,
}

fn row_key() -> egui::Id {
    egui::Id::new("number field row")
}

/// Draws a row's value with `widget`, so that dragging on `name` (the row's name
/// cell) changes its number, as dragging its box does. Only a row with one number
/// in it can be dragged so (it's known after its first frame); the name shows the
/// left-right cursor then. Greyed-out rows don't change. `hint` is the name's
/// tooltip: the part of the name that drags covers the name's own, so it shows
/// it instead.
pub(crate) fn with_name_drag<R>(ui: &mut egui::Ui, name: &egui::Response, label: &str, hint: &str, widget: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let id = name.id.with(("number field name", label));
    let draggable: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false) && ui.is_enabled();
    let sense = if draggable { egui::Sense::drag() } else { egui::Sense::hover() };
    let handle = ui.interact(name.rect, id, sense);
    let mut dragged = 0.0;
    if draggable {
        if handle.drag_started() {
            ui.data_mut(|d| d.remove::<f64>(id));
        }
        if handle.hovered() || handle.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if handle.dragged() {
            dragged = handle.drag_delta().x * drag_factor(ui) as f32;
        }
        if !hint.is_empty() {
            handle.on_hover_text(hint);
        }
    }
    let outer: Row = ui.data_mut(|d| d.get_temp(row_key())).unwrap_or_default();
    ui.data_mut(|d| d.insert_temp(row_key(), Row { id: Some(id), dragged, numbers: 0, greyed: false }));
    let shown = widget(ui);
    let row: Row = ui.data(|d| d.get_temp(row_key())).unwrap_or_default();
    ui.data_mut(|d| {
        d.insert_temp(id, row.numbers == 1 && !row.greyed);
        d.insert_temp(row_key(), outer);
    });
    shown
}

/// How much faster a drag goes with the keys held, as Unreal's spin boxes:
/// Shift ten times faster, Ctrl ten times slower (both, or neither: as fast as
/// without).
fn drag_factor(ui: &egui::Ui) -> f64 {
    ui.input(|i| match (i.modifiers.shift, i.modifiers.ctrl) {
        (true, false) => 10.0,
        (false, true) => 0.1,
        _ => 1.0,
    })
}

/// Counts a number of the row being drawn; gives the points its name was
/// dragged by and the row's id, if this is its only number so far.
fn name_dragged(ui: &egui::Ui) -> Option<(egui::Id, f32)> {
    let mut row: Row = ui.data(|d| d.get_temp(row_key()))?;
    let id = row.id?;
    row.numbers += 1;
    row.greyed |= !ui.is_enabled();
    ui.data_mut(|d| d.insert_temp(row_key(), row));
    (row.numbers == 1 && row.dragged != 0.0 && !row.greyed).then_some((id, row.dragged))
}

/// Applies a drag on the row's name to `value`: `speed` per point, kept in its
/// range, rounded as the box shows it (whole numbers whole), the exact value
/// remembered while dragging so slow drags add up.
fn drag_by_name<N: Numeric>(ui: &egui::Ui, value: &mut N, speed: f64, range: &RangeInclusive<N>) {
    let Some((id, points)) = name_dragged(ui) else { return };
    let (low, high) = (range.start().to_f64(), range.end().to_f64());
    let exact: f64 = ui.data(|d| d.get_temp(id)).unwrap_or(value.to_f64());
    let exact = (exact + points as f64 * speed).clamp(low.min(high), high.max(low));
    ui.data_mut(|d| d.insert_temp(id, exact));
    let decimals = if N::INTEGRAL { 0 } else { (-speed.abs().log10()).ceil().clamp(0.0, 4.0) as i32 };
    let step = 10f64.powi(decimals);
    *value = N::from_f64((exact * step).round() / step);
}

fn show_units_id() -> egui::Id {
    egui::Id::new("number field show units")
}

/// Preferences > Interface > Show Units (Unreal's Display Units): whether
/// number boxes show their unit after the number; on until set.
pub(crate) fn set_show_units(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(show_units_id(), on));
}

/// `unit`, or nothing when Show Units is off (for a number box's suffix).
/// What's typed is still read in `unit`.
pub(crate) fn shown_unit<'a>(ui: &egui::Ui, unit: &'a str) -> &'a str {
    match ui.data(|d| d.get_temp::<bool>(show_units_id())).unwrap_or(true) {
        true => unit,
        false => "",
    }
}

/// A number box as Unreal's: dragged (on it or on its row's name), or typed
/// into, a sum or a value in another unit of the kind of `unit` taken (see
/// [`parse`]); what's typed counts on Enter or when the box is left. `unit` is
/// shown after the number (`" m"`, `"°"`, `""` for none).
pub(crate) fn number<'a, N: Numeric>(ui: &egui::Ui, value: &'a mut N, speed: f64, range: RangeInclusive<N>, unit: &'static str) -> egui::DragValue<'a> {
    drag_by_name(ui, value, speed, &range);
    // Shift and Ctrl as Unreal's (`drag_factor`), only for the box being dragged
    // (no other box uses its speed). egui slows a drag with Shift alone to a
    // tenth itself: that's made up for.
    let dragging = ui.ctx().dragged_id().is_some();
    let egui_slows = dragging && ui.input(|i| i.modifiers.shift_only());
    let factor = if dragging { drag_factor(ui) } else { 1.0 } * if egui_slows { 10.0 } else { 1.0 };
    // The decimals shown stay those of `speed`, whatever is held.
    let aim = ui.input(|i| i.aim_radius() as f64);
    let decimals = (aim / speed.abs()).log10().ceil().clamp(0.0, 15.0) as usize + 2;
    egui::DragValue::new(value)
        .speed(speed * factor)
        .max_decimals(decimals)
        .range(range)
        .suffix(shown_unit(ui, unit))
        .custom_formatter(shown)
        .custom_parser(move |text| parse(text, unit))
        .update_while_editing(false)
}

/// A slider whose value box takes sums and units as [`number`]'s, and that its
/// row's name drags too (the whole range in 200 points).
pub(crate) fn slider<'a, N: Numeric>(ui: &egui::Ui, value: &'a mut N, range: RangeInclusive<N>, unit: &'static str) -> egui::Slider<'a> {
    let span = (range.end().to_f64() - range.start().to_f64()).abs();
    let speed = if N::INTEGRAL { (span / 200.0).max(0.05) } else { span / 200.0 };
    drag_by_name(ui, value, speed, &range);
    egui::Slider::new(value, range).suffix(shown_unit(ui, unit)).custom_formatter(shown).custom_parser(move |text| parse(text, unit))
}

/// A number as Unreal's spin boxes show it: up to the last decimal `decimals`
/// allows, without zeros at the end but with one decimal at least (`1.0`,
/// `0.25`, `-9.0`); whole numbers (no decimals allowed) whole. The first of
/// `decimals` is egui's guess from the drag speed, not asked for: left out.
pub(crate) fn shown(value: f64, decimals: RangeInclusive<usize>) -> String {
    let text = format!("{value:.*}", *decimals.end());
    // A tiny number under nought shown as nought isn't "-0".
    let text = match text.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_owned(),
        _ => text,
    };
    let Some((whole, part)) = text.split_once('.') else { return text };
    let mut part = part.trim_end_matches('0').to_owned();
    if part.is_empty() {
        part.push('0');
    }
    format!("{whole}.{part}")
}

/// What a unit measures; units of one kind convert into each other.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Length,
    Angle,
    Mass,
    Time,
    Pixels,
    Percent,
}

/// A unit's kind and its size in the first unit of that kind (metres, degrees,
/// kilograms, seconds).
fn unit(name: &str) -> Option<(Kind, f64)> {
    Some(match name {
        "m" => (Kind::Length, 1.0),
        "cm" => (Kind::Length, 0.01),
        "mm" => (Kind::Length, 0.001),
        "km" => (Kind::Length, 1000.0),
        "°" | "deg" => (Kind::Angle, 1.0),
        "rad" => (Kind::Angle, 180.0 / std::f64::consts::PI),
        "kg" => (Kind::Mass, 1.0),
        "g" => (Kind::Mass, 0.001),
        "s" => (Kind::Time, 1.0),
        "ms" => (Kind::Time, 0.001),
        "min" => (Kind::Time, 60.0),
        "px" => (Kind::Pixels, 1.0),
        "%" => (Kind::Percent, 1.0),
        _ => return None,
    })
}

/// What's typed into a number box, in the box's `unit` (as shown after the
/// number: `" m"`, `"°"`, `" m/s"`, `""`), as Unreal's math in numeric fields:
/// numbers, `+ - * / ^` and brackets (`2*1.5`, `-(1+2)/4`, `2^3`), a number with a
/// unit of the same kind converted (`50 cm` or `50cm` is 0.5 in metres, `1 rad`
/// 57.3 in degrees, `500 g` 0.5 in kilograms, `250 ms` 0.25 in seconds) and the
/// box's own unit allowed anywhere (`2 m/s` in metres per second). `None` for
/// anything else (another kind of unit, a division by 0, words): the old value
/// stays.
pub(crate) fn parse(text: &str, unit: &str) -> Option<f64> {
    let unit = unit.trim();
    // A unit made of others (m/s, °/s, /s): its own name only, taken out first.
    let compound = !unit.is_empty() && self::unit(unit).is_none();
    let text = if compound { text.replace(unit, " ") } else { text.to_owned() };
    let field = if compound { None } else { self::unit(unit) };
    let chars: Vec<char> = text.chars().map(|c| if c == '−' { '-' } else { c }).collect();
    let mut parser = Parser { chars, at: 0, field, has_unit: !unit.is_empty() };
    let value = parser.sum()?;
    parser.skip_spaces();
    (parser.at == parser.chars.len() && value.is_finite()).then_some(value)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    /// The box's unit, if it's one [`unit`] knows.
    field: Option<(Kind, f64)>,
    /// Whether the box has a unit at all (a compound one included).
    has_unit: bool,
}

impl Parser {
    fn skip_spaces(&mut self) {
        while self.chars.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: char) -> bool {
        self.skip_spaces();
        let found = self.chars.get(self.at) == Some(&c);
        self.at += found as usize;
        found
    }

    /// `a + b - c`
    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat('+') {
                value += self.product()?;
            } else if self.eat('-') {
                value -= self.product()?;
            } else {
                return Some(value);
            }
        }
    }

    /// `a * b / c`
    fn product(&mut self) -> Option<f64> {
        let mut value = self.signed()?;
        loop {
            if self.eat('*') {
                value *= self.signed()?;
            } else if self.eat('/') {
                let by = self.signed()?;
                if by == 0.0 {
                    return None;
                }
                value /= by;
            } else {
                return Some(value);
            }
        }
    }

    /// `-a`, `+a`: looser than `^`, so `-2^2` is -4.
    fn signed(&mut self) -> Option<f64> {
        if self.eat('-') {
            return Some(-self.signed()?);
        }
        if self.eat('+') {
            return self.signed();
        }
        self.power()
    }

    /// `a ^ b`, from the right: `2^3^2` is 2^9.
    fn power(&mut self) -> Option<f64> {
        let base = self.single()?;
        if self.eat('^') {
            return Some(base.powf(self.signed()?));
        }
        Some(base)
    }

    /// A number with its unit, or a sum in brackets.
    fn single(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.sum()?;
            return self.eat(')').then_some(value);
        }
        self.skip_spaces();
        let start = self.at;
        while self.chars.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
            self.at += 1;
        }
        // 1e3, 2.5e-2
        if self.at > start && matches!(self.chars.get(self.at), Some('e' | 'E')) {
            let mark = self.at;
            self.at += 1;
            if matches!(self.chars.get(self.at), Some('+' | '-')) {
                self.at += 1;
            }
            let digits = self.at;
            while self.chars.get(self.at).is_some_and(char::is_ascii_digit) {
                self.at += 1;
            }
            if self.at == digits {
                self.at = mark;
            }
        }
        let value: f64 = self.chars[start..self.at].iter().collect::<String>().parse().ok()?;
        self.with_unit(value)
    }

    /// The unit after a number, if any, converted into the box's.
    fn with_unit(&mut self, value: f64) -> Option<f64> {
        self.skip_spaces();
        let start = self.at;
        while self.chars.get(self.at).is_some_and(|c| c.is_alphabetic() || matches!(c, '°' | '%')) {
            self.at += 1;
        }
        if self.at == start {
            return Some(value);
        }
        let name: String = self.chars[start..self.at].iter().collect();
        let (kind, size) = unit(&name)?;
        // Only into a box with a unit of the same kind.
        let (field_kind, field_size) = self.field.filter(|_| self.has_unit)?;
        (kind == field_kind).then_some(value * size / field_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_worked_out() {
        let sum = |text| parse(text, "");
        assert_eq!(sum("2*1.5"), Some(3.0));
        assert_eq!(sum(" (1 + 2) * 3 "), Some(9.0));
        assert_eq!(sum("10/4"), Some(2.5));
        assert_eq!(sum("-2^2"), Some(-4.0));
        assert_eq!(sum("2^3^2"), Some(512.0));
        assert_eq!(sum("−1.5"), Some(-1.5), "the minus sign as a hyphen");
        assert_eq!(sum("1e3 - 2.5e-1"), Some(999.75));
        assert_eq!(sum(".5+.25"), Some(0.75));
        for wrong in ["", "abc", "1/0", "2*", "(1+2", "1 2", "1..2", "5 m"] {
            assert_eq!(sum(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn units_are_shown_unless_turned_off() {
        let ctx = egui::Context::default();
        let texts = |ctx: &egui::Context| {
            let mut texts = Vec::new();
            for _ in 0..2 {
                let output = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut metres = 1.5;
                        ui.add(number(ui, &mut metres, 0.1, 0.0..=10.0, " m"));
                    });
                });
                texts = output
                    .shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
            }
            texts
        };
        assert_eq!(texts(&ctx), ["1.5 m"], "on until set");
        set_show_units(&ctx, false);
        assert_eq!(texts(&ctx), ["1.5"]);
        set_show_units(&ctx, true);
        assert_eq!(texts(&ctx), ["1.5 m"]);
    }

    #[test]
    fn numbers_are_shown_as_unreals() {
        assert_eq!(shown(1.0, 0..=2), "1.0");
        assert_eq!(shown(0.25, 0..=3), "0.25");
        assert_eq!(shown(-9.0, 2..=2), "-9.0");
        assert_eq!(shown(10.7, 1..=2), "10.7");
        assert_eq!(shown(0.123456, 0..=3), "0.123");
        assert_eq!(shown(40.0, 0..=0), "40");
        assert_eq!(shown(-0.0, 0..=2), "0.0");
        assert_eq!(shown(-0.0000001, 0..=3), "0.0", "rounds to nought");
        assert_eq!(shown(-0.0001, 0..=0), "0");
    }

    #[test]
    fn units_of_the_same_kind_are_converted() {
        assert_eq!(parse("50cm", " m"), Some(0.5));
        assert_eq!(parse("2 m + 50 cm", " m"), Some(2.5));
        assert_eq!(parse("1.5km", " m"), Some(1500.0));
        assert_eq!(parse("90deg", "°"), Some(90.0));
        assert_eq!(parse("45°*2", "°"), Some(90.0));
        assert!((parse("1 rad", "°").unwrap() - 57.29578).abs() < 1e-4);
        assert_eq!(parse("500 g", " kg"), Some(0.5));
        assert_eq!(parse("250ms", " s"), Some(0.25));
        assert_eq!(parse("1 min", " s"), Some(60.0));
        assert_eq!(parse("40%", "%"), Some(40.0));
        assert_eq!(parse("256 px", " px"), Some(256.0));
        // A unit made of others: only its own name.
        assert_eq!(parse("2 m/s * 3", " m/s"), Some(6.0));
        assert_eq!(parse("10°/s", "°/s"), Some(10.0));
        assert_eq!(parse("2 m", " m/s"), None);
        // Another kind of unit, or one the box hasn't: nothing.
        assert_eq!(parse("1 kg", " m"), None);
        assert_eq!(parse("3 cm", "°"), None);
        assert_eq!(parse("3 furlongs", " m"), None);
    }

    /// One frame of a row named "Mass" with `numbers` boxes of 0..=100 at 0.5 a
    /// point; gives the name's centre and the first box's.
    fn row(ctx: &egui::Context, values: &mut [f32], enabled: bool, events: Vec<egui::Event>) -> (egui::Pos2, egui::Pos2) {
        row_with(ctx, values, enabled, egui::RawInput { events, ..Default::default() })
    }

    /// [`row`] with this input.
    fn row_with(ctx: &egui::Context, values: &mut [f32], enabled: bool, input: egui::RawInput) -> (egui::Pos2, egui::Pos2) {
        let mut at = (egui::Pos2::ZERO, egui::Pos2::ZERO);
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let name = ui.label("Mass");
                    at.0 = name.rect.center();
                    with_name_drag(ui, &name, "Mass", "", |ui| {
                        if !enabled {
                            ui.disable();
                        }
                        for value in values.iter_mut() {
                            let field = ui.add(number(ui, value, 0.5, 0.0..=100.0, " kg"));
                            if at.1 == egui::Pos2::ZERO {
                                at.1 = field.rect.center();
                            }
                        }
                    });
                });
            });
        });
        at
    }

    fn drag(ctx: &egui::Context, values: &mut [f32], enabled: bool, from: egui::Pos2, by: f32) {
        drag_holding(ctx, values, enabled, from, by, egui::Modifiers::NONE);
    }

    /// [`drag`] with `keys` held.
    fn drag_holding(ctx: &egui::Context, values: &mut [f32], enabled: bool, from: egui::Pos2, by: f32, keys: egui::Modifiers) {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: keys };
        let frame = |values: &mut [f32], events: Vec<egui::Event>| {
            row_with(ctx, values, enabled, egui::RawInput { events, modifiers: keys, ..Default::default() })
        };
        frame(values, vec![egui::Event::PointerMoved(from)]);
        frame(values, vec![button(from, true)]);
        for step in 1..=4 {
            frame(values, vec![egui::Event::PointerMoved(from + egui::vec2(by * step as f32 / 4.0, 0.0))]);
        }
        let to = from + egui::vec2(by, 0.0);
        frame(values, vec![button(to, false)]);
    }

    #[test]
    fn shift_drags_ten_times_faster_and_ctrl_ten_times_slower() {
        let ctx = egui::Context::default();
        let mut mass = [10.0];
        let (name, field) = row(&ctx, &mut mass, true, vec![]);
        // 0.5 a point; with Shift 5, with Ctrl 0.05.
        drag_holding(&ctx, &mut mass, true, name, 8.0, egui::Modifiers::SHIFT);
        assert_eq!(mass, [50.0], "the name, with Shift");
        drag_holding(&ctx, &mut mass, true, name, 40.0, egui::Modifiers::CTRL);
        assert!((mass[0] - 52.0).abs() < 1e-4, "the name, with Ctrl: {mass:?}");
        // The box: egui starts a drag on it only after a few points, so the
        // same drag is compared with and without the keys.
        let moved = |keys| {
            let mut mass = [0.0];
            drag_holding(&ctx, &mut mass, true, field, 16.0, keys);
            mass[0]
        };
        let plain = moved(egui::Modifiers::NONE);
        assert!(plain > 0.0);
        assert!((moved(egui::Modifiers::SHIFT) - plain * 10.0).abs() < 1e-3, "the box, with Shift");
        assert!((moved(egui::Modifiers::CTRL) - plain / 10.0).abs() < 1e-3, "the box, with Ctrl");
        assert_eq!(moved(egui::Modifiers::SHIFT | egui::Modifiers::CTRL), plain, "both: as without");
    }

    #[test]
    fn dragging_on_a_name_changes_its_one_number() {
        let ctx = egui::Context::default();
        let mut mass = [10.0];
        // The first frame finds out that the row has one number.
        let (name, _) = row(&ctx, &mut mass, true, vec![]);
        drag(&ctx, &mut mass, true, name, 40.0);
        assert_eq!(mass, [30.0], "40 points at 0.5 a point");
        drag(&ctx, &mut mass, true, name, -200.0);
        assert_eq!(mass, [0.0], "kept in its range");

        // Greyed out: nothing.
        let mut mass = [10.0];
        row(&ctx, &mut mass, false, vec![]);
        drag(&ctx, &mut mass, false, name, 40.0);
        assert_eq!(mass, [10.0]);

        // A row of several numbers (a vector) is dragged on its boxes only.
        let ctx = egui::Context::default();
        let mut xyz = [1.0, 2.0, 3.0];
        let (name, _) = row(&ctx, &mut xyz, true, vec![]);
        drag(&ctx, &mut xyz, true, name, 40.0);
        assert_eq!(xyz, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_draggable_names_tooltip_still_shows() {
        let ctx = egui::Context::default();
        let mut mass = 10.0;
        let mut frame = |events: Vec<egui::Event>, time: f64| {
            let input = egui::RawInput { events, time: Some(time), ..Default::default() };
            let mut name_at = egui::Pos2::ZERO;
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        let name = ui.label("Mass");
                        name_at = name.rect.center();
                        name.clone().on_hover_text("How heavy it is");
                        with_name_drag(ui, &name, "Mass", "How heavy it is", |ui| drop(ui.add(number(ui, &mut mass, 0.5, 0.0..=100.0, " kg"))));
                    });
                });
            });
            let shown = output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "How heavy it is"));
            (name_at, shown)
        };
        // The first frame finds out that the name drags a number.
        let (name, _) = frame(vec![], 0.0);
        frame(vec![], 0.1);
        let mut shown = false;
        for step in 0..30 {
            shown |= frame(vec![egui::Event::PointerMoved(name)], 0.2 + step as f64 * 0.1).1;
        }
        assert!(shown, "the name's tooltip, though it drags");
    }

    #[test]
    fn a_typed_sum_counts_on_enter_and_esc_keeps_the_old_value() {
        let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let ctx = egui::Context::default();
        let mut mass = [10.0];
        let (_, field) = row(&ctx, &mut mass, true, vec![]);
        let type_in = |mass: &mut [f32; 1], text: &str, end: egui::Key| {
            row(&ctx, mass, true, vec![egui::Event::PointerMoved(field), button(field, true)]);
            row(&ctx, mass, true, vec![button(field, false)]);
            // Clicked: the box is a text field, its text selected, so typing replaces it.
            row(&ctx, mass, true, vec![]);
            row(&ctx, mass, true, vec![egui::Event::Text(text.into())]);
            let typing = *mass;
            row(&ctx, mass, true, vec![key(end)]);
            row(&ctx, mass, true, vec![]);
            typing
        };
        assert_eq!(type_in(&mut mass, "2*1.5", egui::Key::Enter), [10.0], "nothing while typing");
        assert_eq!(mass, [3.0]);
        type_in(&mut mass, "500 g + 1kg", egui::Key::Enter);
        assert_eq!(mass, [1.5]);
        type_in(&mut mass, "7", egui::Key::Escape);
        assert_eq!(mass, [1.5], "Esc keeps the old value");
        type_in(&mut mass, "3 m", egui::Key::Enter);
        assert_eq!(mass, [1.5], "metres can't go into kilograms");
    }
}
