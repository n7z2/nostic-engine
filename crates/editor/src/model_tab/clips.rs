//! The clips of a model in its tab: listed, one of them played, stopped, stepped and
//! scrubbed on a timeline under the picture, with the events on it ([`ClipEvent`]) added,
//! named, dragged, moved by numbers and deleted. (Unreal: the Animation Sequence Editor
//! with its Notifies track.)

use nos_engine::{
    anim::{ClipFacts, ClipPlay},
    import::{trouble_with_events, ClipEvent, EventTrouble},
};

use super::{points::{name_field, sentence}, *};
use crate::{
    asset_picker::{dropdown_button, dropdown_menu},
    details::field,
};

/// How high the timeline's numbers are, and each row of events under them.
const RULER: f32 = 20.0;
const LANE: f32 = 20.0;
/// The most rows of events: more are in the last.
const LANES: usize = 5;
/// The room beside the timeline's start and end.
const EDGE: f32 = 14.0;

/// What an event is drawn as.
const MARK: f32 = 5.5;

impl OpenModel {
    /// The clip that's chosen, as the file has it; none if it hasn't (any more).
    pub(super) fn clip(&self) -> Option<&ClipFacts> {
        let play = self.clip.as_ref()?;
        self.clips().iter().find(|clip| clip.name == play.clip)
    }

    pub(super) fn clips(&self) -> &[ClipFacts] {
        self.facts.as_ref().and_then(|facts| facts.file.as_ref()).map_or(&[], |file| &file.clips)
    }

    /// Shows the clip called `name` from its start; what was chosen of another isn't any more.
    pub(super) fn choose_clip(&mut self, name: Option<&str>) {
        if self.clip.as_ref().map(|play| play.clip.as_str()) != name {
            let before = self.clip.take();
            // Played on as the one before was.
            self.clip = name.map(|name| match before {
                Some(before) => ClipPlay { clip: name.to_owned(), at: 0.0, ..before },
                None => ClipPlay::new(name),
            });
            self.chosen.take_if(|chosen| matches!(chosen, Chosen::Event(_)));
        }
    }

    /// Chooses the event `nth`: its clip stands at it.
    pub(super) fn choose_event(&mut self, nth: usize) {
        let Some(event) = self.settings.model().events.get(nth).cloned() else { return };
        self.choose_clip(Some(&event.clip));
        if let Some(play) = &mut self.clip {
            (play.playing, play.at) = (false, event.at);
        }
        self.chosen = Some(Chosen::Event(nth));
    }
}

/// The clips of `events` that the file hasn't got, each once.
fn missing(events: &[ClipEvent], clips: &[ClipFacts]) -> Vec<String> {
    let mut gone: Vec<String> = Vec::new();
    for event in events {
        if !clips.iter().any(|clip| clip.name == event.clip) && !gone.contains(&event.clip) {
            gone.push(event.clip.clone());
        }
    }
    gone
}

/// A new event in `clip` at `at`; gives which it is.
pub(super) fn add(events: &mut Vec<ClipEvent>, clip: &str, at: f32) -> usize {
    events.push(ClipEvent { name: "Event".into(), clip: clip.to_owned(), at: tidy(at) });
    events.len() - 1
}

/// Another one like the `nth` after it, where it is: dragged away from there. Its name may
/// be the same: each is told.
pub(super) fn duplicate(events: &mut Vec<ClipEvent>, nth: usize) -> Option<usize> {
    let copy = events.get(nth)?.clone();
    events.insert(nth + 1, copy);
    Some(nth + 1)
}

/// No more digits than mean something: a hundredth of a millisecond.
fn tidy(seconds: f32) -> f32 {
    (seconds * 1e5).round() / 1e5
}

/// "12", or "12.4" between two frames.
fn frame_text(frame: f32) -> String {
    let whole = (frame - frame.round()).abs() < 0.02;
    if whole { format!("{:.0}", frame.round()) } else { format!("{frame:.1}") }
}

/// The clips, the events in the chosen one, and the chosen one's settings.
pub(super) fn rows(panel: &mut Panel, one: &mut OpenModel, model: &mut ModelImport, snap: bool) {
    let clips = one.clips().to_vec();
    // Nothing is missing while the model is still being read.
    let gone = if one.facts.is_some() { missing(&model.events, &clips) } else { Vec::new() };
    if clips.is_empty() && gone.is_empty() {
        return;
    }
    let saved = if let ImportSettings::Model(saved) = &one.settings.saved { saved.events.clone() } else { Vec::new() };
    panel.section("Clips", "animations play events notify add name time frame missing", |ui, _| {
        let all = clips.iter().map(|clip| (clip.name.as_str(), Some(clip))).chain(gone.iter().map(|name| (name.as_str(), None)));
        for (name, clip) in all {
            let chosen = one.clip.as_ref().is_some_and(|play| play.clip == name);
            let events = model.events.iter().filter(|event| event.clip == name).count();
            let count = match events {
                0 => String::new(),
                1 => "1 event".to_owned(),
                many => format!("{many} events"),
            };
            let note = match clip {
                Some(clip) if events == 0 => format!("{:.2} s", clip.seconds),
                Some(clip) => format!("{count}   {:.2} s", clip.seconds),
                None => format!("missing   {count}"),
            };
            let (icon, color) = if clip.is_some() { (icons::PERSON_SIMPLE_RUN, theme::kind::CHARACTER) } else { (icons::WARNING, theme::WARNING) };
            let row = theme::Row { depth: 0, open: None, icon, color, text: name, note: &note, selected: chosen, faded: false, room: 0.0 };
            let row = row.show(ui, ui.id().with(("clip", name))).0;
            let row = match clip {
                Some(clip) => row.on_hover_text(format!("{} frames, {} a second", frame_text(clip.frame(clip.seconds)), clip.rate)),
                None => row.on_hover_text("The file has no such clip (any more). Its events are kept, but never told"),
            };
            if row.clicked() {
                one.choose_clip((!chosen).then_some(name));
            }
        }
        let Some(play) = one.clip.clone() else {
            let hint = if clips.is_empty() { "" } else { "Choose one to play it and to put events on it." };
            if !hint.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(hint).color(theme::TEXT_DIM)).wrap());
            }
            return;
        };
        if gone.contains(&play.clip) {
            move_all(ui, one, model, &play.clip, &clips);
        }
        let trouble = trouble_with_events(&model.events, &clips);
        let mut of_clip: Vec<usize> = (0..model.events.len()).filter(|nth| model.events[*nth].clip == play.clip).collect();
        of_clip.sort_by(|a, b| model.events[*a].at.total_cmp(&model.events[*b].at));
        if !of_clip.is_empty() {
            theme::menu_heading(ui, &format!("Events in {}", play.clip));
        }
        let rate = clips.iter().find(|clip| clip.name == play.clip).cloned();
        for nth in of_clip {
            let event = &model.events[nth];
            let chosen = one.chosen == Some(Chosen::Event(nth));
            let note = match &rate {
                Some(clip) => format!("{}   {:.2} s", frame_text(clip.frame(event.at)), event.at),
                None => format!("{:.2} s", event.at),
            };
            let (icon, color) = if trouble[nth].is_some() { (icons::WARNING, theme::WARNING) } else { (icons::DIAMOND, theme::kind::EVENT) };
            let row = theme::Row { depth: 0, open: None, icon, color, text: &event.name, note: &note, selected: chosen, faded: false, room: 0.0 };
            let row = row.show(ui, ui.id().with(("event", nth))).0;
            let row = match &trouble[nth] {
                Some(trouble) => row.on_hover_text(sentence(&trouble.said(event))),
                None => row,
            };
            if row.clicked() {
                if chosen { one.chosen = None } else { one.choose_event(nth) }
            }
        }
        let Some(Chosen::Event(nth)) = one.chosen else { return };
        if let Some((Some(EventTrouble::PastEnd(_)), event)) = trouble.get(nth).cloned().zip(model.events.get(nth)) {
            let said = sentence(&EventTrouble::PastEnd(rate.as_ref().map_or(0.0, |clip| clip.seconds)).said(event));
            ui.add(egui::Label::new(egui::RichText::new(format!("{}  {said}", icons::WARNING)).color(theme::WARNING)).wrap());
        }
        let Some(event) = model.events.get_mut(nth) else { return };
        let before = event.clone();
        details::grid(ui, "clip event", |ui| event_rows(ui, nth, event, saved.get(nth), &clips, rate.as_ref(), snap));
        if event.clip != before.clip {
            // Followed to where it is now.
            let (clip, at) = (event.clip.clone(), event.at);
            one.choose_clip(Some(&clip));
            one.clip.iter_mut().for_each(|play| play.at = at);
            one.chosen = Some(Chosen::Event(nth));
        } else if event.at != before.at {
            let at = event.at;
            one.clip.iter_mut().for_each(|play| (play.at, play.playing) = (at, false));
        }
    });
}

/// For a clip the file hasn't got any more: its events put on another, as one of another
/// name after an export.
fn move_all(ui: &mut egui::Ui, one: &mut OpenModel, model: &mut ModelImport, from: &str, clips: &[ClipFacts]) {
    let said = "The file has no such clip (any more): it may have been renamed. Its events are kept, but never told.";
    ui.add(egui::Label::new(egui::RichText::new(format!("{}  {said}", icons::WARNING)).color(theme::WARNING)).wrap());
    if clips.is_empty() {
        return;
    }
    let popup = ui.id().with("move events to");
    let button = dropdown_button(ui, popup, "Move Its Events To", theme::TEXT, 200.0);
    dropdown_menu(ui, popup, &button, |ui| {
        ui.set_min_width(200.0);
        for clip in clips {
            if ui.button(&clip.name).clicked() {
                model.events.iter_mut().filter(|event| event.clip == from).for_each(|event| event.clip.clone_from(&clip.name));
                one.choose_clip(Some(&clip.name));
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

/// One of the events, as its settings show it.
fn event_rows(ui: &mut egui::Ui, nth: usize, event: &mut ClipEvent, saved: Option<&ClipEvent>, clips: &[ClipFacts], now: Option<&ClipFacts>, snap: bool) {
    let hint = "What the object's class is told: on_event(name, from). Several may have the same";
    name_field(ui, ("event name", nth), &mut event.name, saved.map(|saved| saved.name.clone()), hint);
    let usual = ClipEvent::default();
    let last = now.map_or(f32::MAX, |clip| clip.seconds.max(event.at));
    field(ui, "Time", "Seconds from the clip's start", &mut event.at, &usual.at, |ui, at| {
        ui.add(crate::number_field::number(ui, at, 0.01, 0.0..=last, " s").max_decimals(3));
    });
    if let Some(clip) = now {
        let mut frame = clip.frame(event.at);
        let before = frame;
        let hint = "The same in frames from its start, which is 0. The file has only seconds: how many frames they are is worked out from its keys";
        field(ui, "Frame", hint, &mut frame, &0.0, |ui, frame| {
            let number = crate::number_field::number(ui, frame, if snap { 1.0 } else { 0.1 }, 0.0..=clip.frame(last), "");
            ui.add(number.max_decimals(if snap { 0 } else { 1 }));
        });
        if frame != before {
            event.at = if snap { frame.round() } else { frame } / clip.rate;
        }
    }
    event.at = tidy(event.at);
    let mut clip = event.clip.clone();
    field(ui, "Clip", "The clip it's in", &mut clip, &event.clip.clone(), |ui, clip| {
        let popup = ui.id().with("clip of an event");
        let there = clips.iter().any(|one| one.name == *clip);
        let (text, colour) = if there { (clip.clone(), theme::TEXT) } else { (format!("{clip} (missing)"), theme::WARNING) };
        let button = dropdown_button(ui, popup, &text, colour, 200.0);
        dropdown_menu(ui, popup, &button, |ui| {
            ui.set_min_width(200.0);
            for one in clips {
                if ui.radio(*clip == one.name, &one.name).clicked() {
                    clip.clone_from(&one.name);
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        });
    });
    event.clip = clip;
}

// ---------------------------------------------------------------------------
// The timeline
// ---------------------------------------------------------------------------

/// Where seconds are on the timeline.
#[derive(Clone, Copy)]
struct Scale {
    left: f32,
    width: f32,
    /// What it shows: the clip, or more if events are past its end.
    seconds: f32,
}

impl Scale {
    fn x(&self, seconds: f32) -> f32 {
        self.left + seconds / self.seconds * self.width
    }

    fn at(&self, x: f32) -> f32 {
        (x - self.left) / self.width * self.seconds
    }
}

/// Every how many frames there's a number, with `room` points for each frame.
fn numbered_every(room: f32, rate: f32) -> u32 {
    let second = rate.round().max(1.0) as u32;
    let steps = [1, 2, 5, 10].into_iter().filter(|step| *step < second).chain((0..12).map(|doubled| second << doubled));
    let mut last = second;
    for step in steps {
        last = step;
        if step as f32 * room >= 84.0 {
            break;
        }
    }
    last
}

/// The row each event is in, so that none covers another: `wide` from where to where each
/// is, from left to right.
fn lanes(wide: &[(f32, f32)]) -> Vec<usize> {
    let mut ends: Vec<f32> = Vec::new();
    let mut place = |(from, to): &(f32, f32)| {
        let lane = ends.iter().position(|end| end <= from).unwrap_or(ends.len()).min(LANES - 1);
        ends.resize(ends.len().max(lane + 1), f32::NEG_INFINITY);
        ends[lane] = ends[lane].max(*to);
        lane
    };
    wide.iter().map(&mut place).collect()
}

impl OpenModel {
    /// What's under the picture while a clip is chosen: its buttons and its timeline.
    pub(super) fn timeline(&mut self, ui: &mut egui::Ui, snap: &mut bool) {
        let (Some(clip), Some(mut play)) = (self.clip().cloned(), self.clip.clone()) else {
            self.moving = None;
            return;
        };
        let editable = self.settings.unreadable.is_none();
        let mut model = self.settings.model();
        egui::TopBottomPanel::bottom("model_clip").resizable(false).frame(egui::Frame::NONE.inner_margin(egui::Margin { top: 4, ..egui::Margin::ZERO })).show_inside(ui, |ui| {
            let add_it = transport(ui, &clip, &mut play, snap, editable);
            // (As it was before this frame's changes.)
            self.clip = Some(play.clone());
            let add_here = self.track(ui, &clip, &mut play, &mut model.events, *snap, editable);
            self.clip = Some(play.clone());
            if let Some(at) = add_here.or(add_it.then_some(play.at)) {
                let nth = add(&mut model.events, &clip.name, if *snap { clip.snapped(at) } else { at });
                self.choose_new(nth, &model.events);
                points::ask_name(ui.ctx());
            }
        });
        if model != self.settings.model() {
            self.settings.now = ImportSettings::Model(model);
        }
    }

    /// The event `nth` of `events`, which its settings don't have yet, is the chosen one.
    fn choose_new(&mut self, nth: usize, events: &[ClipEvent]) {
        self.chosen = Some(Chosen::Event(nth));
        self.events = events.to_vec();
        if let Some(play) = &mut self.clip {
            (play.playing, play.at) = (false, events[nth].at);
        }
    }

    /// The numbers, the events and the marker. Gives where an event was asked for.
    fn track(&mut self, ui: &mut egui::Ui, clip: &ClipFacts, play: &mut ClipPlay, events: &mut Vec<ClipEvent>, snap: bool, editable: bool) -> Option<f32> {
        let trouble = trouble_with_events(events, self.clips());
        let mut of_clip: Vec<usize> = (0..events.len()).filter(|nth| events[*nth].clip == clip.name).collect();
        of_clip.sort_by(|a, b| events[*a].at.total_cmp(&events[*b].at));
        let last = of_clip.last().map_or(0.0, |nth| events[*nth].at);
        let seconds = clip.seconds.max(last).max(1.0 / clip.rate);

        let width = ui.available_width();
        let scale = |left: f32| Scale { left: left + EDGE, width: (width - 2.0 * EDGE).max(10.0), seconds };
        let font = egui::FontId::proportional(11.5);
        let texts: Vec<_> = of_clip.iter().map(|nth| ui.painter().layout_no_wrap(events[*nth].name.clone(), font.clone(), theme::TEXT)).collect();
        // A name goes after its mark, or before it where there's no room after it.
        let before = |x: f32, text: &egui::Galley| x + MARK + text.size().x + 10.0 > scale(0.0).left + scale(0.0).width + EDGE;
        let wide: Vec<(f32, f32)> = of_clip
            .iter()
            .zip(&texts)
            .map(|(nth, text)| {
                let (x, long) = (scale(0.0).x(events[*nth].at), text.size().x + 10.0);
                if before(x, text) { (x - MARK - long, x + MARK) } else { (x - MARK, x + MARK + long) }
            })
            .collect();
        // While one is dragged they stay in their rows: else it would jump under the mouse.
        let rows = match &self.moving {
            Some(moving) if moving.lanes.len() == events.len() => of_clip.iter().map(|nth| moving.lanes[*nth]).collect(),
            _ => lanes(&wide),
        };
        let count = rows.iter().max().map_or(0, |most| most + 1).max(2);
        let (rect, back) = ui.allocate_exact_size(egui::vec2(width, RULER + count as f32 * LANE + 4.0), egui::Sense::click_and_drag());
        let scale = scale(rect.left());
        let painter = ui.painter_at(rect);
        self.ruler(&painter, rect, clip, scale);

        // The marker goes where the mouse is.
        if let (true, Some(at)) = (back.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()), back.interact_pointer_pos()) {
            let at = scale.at(at.x).clamp(0.0, clip.seconds);
            (play.at, play.playing) = (if snap { clip.snapped(at) } else { at }, false);
            if ui.input(|i| i.pointer.any_pressed()) {
                self.chosen.take_if(|chosen| matches!(chosen, Chosen::Event(_)));
            }
        }
        let mut asked = None;
        if editable {
            let here = ui.id().with("where the menu is");
            if let Some(at) = back.interact_pointer_pos().filter(|_| back.secondary_clicked()) {
                ui.data_mut(|d| d.insert_temp(here, scale.at(at.x).clamp(0.0, clip.seconds)));
            }
            back.context_menu(|ui| {
                let at = ui.data(|d| d.get_temp::<f32>(here)).unwrap_or(play.at);
                let text = format!("Add Event at Frame {}", frame_text(clip.frame(if snap { clip.snapped(at) } else { at })));
                if theme::menu_row(ui, icons::DIAMOND, &text, "", true).clicked() {
                    asked = Some(at);
                    ui.close_menu();
                }
            });
        }

        let was = self.moving.take();
        let mut act = None;
        for (((nth, text), lane), _) in of_clip.iter().copied().zip(texts).zip(&rows).zip(&wide) {
            let chosen = self.chosen == Some(Chosen::Event(nth));
            let at = egui::pos2(scale.x(events[nth].at), rect.top() + RULER + (*lane as f32 + 0.5) * LANE + 2.0);
            let ahead = before(at.x - rect.left(), &text);
            let (left, right) = if ahead { (MARK + text.size().x + 8.0, MARK + 2.0) } else { (MARK + 2.0, MARK + text.size().x + 8.0) };
            let whole = egui::Rect::from_min_max(at - egui::vec2(left, LANE / 2.0 - 1.0), at + egui::vec2(right, LANE / 2.0 - 1.0));
            let mark = ui.interact(whole, ui.id().with(("event on the timeline", nth)), egui::Sense::click_and_drag());
            let name = events[nth].name.clone();
            mark.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
            let colour = match (&trouble[nth], chosen) {
                (Some(_), _) => theme::WARNING,
                (None, true) => theme::ACCENT_LIGHT,
                (None, false) => theme::kind::EVENT,
            };
            if chosen || mark.hovered() {
                painter.rect_filled(whole, 3.0, if chosen { theme::SELECTED } else { theme::BG_HOVER });
            }
            let corners = [(0.0, -MARK), (MARK, 0.0), (0.0, MARK), (-MARK, 0.0)].map(|(x, y)| at + egui::vec2(x, y));
            painter.line_segment([egui::pos2(at.x, rect.top() + RULER), egui::pos2(at.x, at.y - MARK)], egui::Stroke::new(1.0_f32, colour.gamma_multiply(0.35)));
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), colour, egui::Stroke::NONE));
            let name_at = if ahead { egui::vec2(-MARK - 4.0 - text.size().x, -text.size().y / 2.0) } else { egui::vec2(MARK + 4.0, -text.size().y / 2.0) };
            painter.galley(at + name_at, text, theme::TEXT);

            let pressed = mark.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed());
            if pressed || mark.secondary_clicked() {
                self.chosen = Some(Chosen::Event(nth));
            }
            if mark.clicked() {
                (play.at, play.playing) = (events[nth].at.min(clip.seconds), false);
            }
            if editable && mark.double_clicked() {
                points::ask_name(ui.ctx());
            }
            if let (true, true, Some(mouse)) = (editable, mark.dragged_by(egui::PointerButton::Primary), mark.interact_pointer_pos()) {
                let moving = was.clone().filter(|moving| moving.event == nth).unwrap_or_else(|| {
                    let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(mouse);
                    let mut all = vec![0; events.len()];
                    of_clip.iter().zip(&rows).for_each(|(nth, lane)| all[*nth] = *lane);
                    Moving { event: nth, grabbed: scale.at(from.x) - events[nth].at, scale: scale.seconds, lanes: all }
                });
                // (As long as it was as it was grabbed: not shorter as the last one is moved in.)
                let to = (Scale { seconds: moving.scale, ..scale }.at(mouse.x) - moving.grabbed).clamp(0.0, clip.seconds);
                events[nth].at = tidy(if snap { clip.snapped(to) } else { to });
                (play.at, play.playing) = (events[nth].at, false);
                self.moving = Some(moving);
            }
            let mark = match &trouble[nth] {
                Some(trouble) => mark.on_hover_text(sentence(&trouble.said(&events[nth]))),
                None => mark.on_hover_text(format!("{}: frame {}, {:.2} s", events[nth].name, frame_text(clip.frame(events[nth].at)), events[nth].at)),
            };
            if editable {
                mark.context_menu(|ui| {
                    let keys = |ui: &egui::Ui, command| shortcuts::keymap(ui.ctx()).text(Key::Menu(command));
                    for (icon, name, command) in [(icons::PENCIL_SIMPLE, "Rename", MenuCommand::Rename), (icons::COPY, "Duplicate", MenuCommand::Duplicate), (icons::TRASH, "Delete", MenuCommand::Delete)] {
                        let keys = keys(ui, command);
                        if theme::menu_row(ui, icon, name, &keys, true).clicked() {
                            act = Some((command, nth));
                            ui.close_menu();
                        }
                    }
                });
            }
        }
        let x = scale.x(play.at);
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(1.5_f32, theme::PLAYHEAD));
        let top = [(-5.0, 0.0), (5.0, 0.0), (0.0, 7.0)].map(|(x_off, y)| egui::pos2(x + x_off, rect.top() + y));
        painter.add(egui::Shape::convex_polygon(top.to_vec(), theme::PLAYHEAD, egui::Stroke::NONE));

        match act {
            Some((MenuCommand::Rename, _)) => points::ask_name(ui.ctx()),
            Some((MenuCommand::Duplicate, nth)) => {
                if let Some(copy) = duplicate(events, nth) {
                    self.choose_new(copy, events);
                }
            }
            Some((_, nth)) => {
                events.remove(nth);
                (self.chosen, self.events) = (None, events.clone());
            }
            None => {}
        }
        asked
    }

    /// The frames with their numbers, and where the clip ends.
    fn ruler(&self, painter: &egui::Painter, rect: egui::Rect, clip: &ClipFacts, scale: Scale) {
        painter.rect_filled(rect, 3.0, theme::BG_BAR);
        let end = scale.x(clip.seconds);
        let of_clip = egui::Rect::from_min_max(egui::pos2(scale.left, rect.top() + RULER), egui::pos2(end, rect.bottom()));
        painter.rect_filled(of_clip, 0.0, theme::BG_PANEL);
        let room = scale.width / scale.seconds / clip.rate;
        let numbered = numbered_every(room, clip.rate);
        let last = (scale.seconds * clip.rate).floor() as u32;
        let step = if room >= 5.0 { 1 } else { numbered };
        for frame in (0..=last).step_by(step as usize) {
            let (x, number) = (scale.x(frame as f32 / clip.rate), frame % numbered == 0);
            let top = rect.top() + if number { RULER * 0.35 } else { RULER * 0.75 };
            painter.line_segment([egui::pos2(x, top), egui::pos2(x, rect.bottom())], egui::Stroke::new(1.0_f32, if number { theme::BG_HOVER } else { theme::BG_WIDGET }));
            // (Not over the end's.)
            if number && x + 70.0 < rect.right() {
                let text = painter.text(egui::pos2(x + 3.0, rect.top() + 2.0), egui::Align2::LEFT_TOP, frame, egui::FontId::proportional(11.0), theme::TEXT);
                let seconds = format!("{:.2} s", frame as f32 / clip.rate);
                painter.text(text.right_top() + egui::vec2(5.0, 1.0), egui::Align2::LEFT_TOP, seconds, egui::FontId::proportional(10.0), theme::TEXT_DIM);
            }
        }
        painter.line_segment([egui::pos2(end, rect.top() + RULER * 0.35), egui::pos2(end, rect.bottom())], egui::Stroke::new(1.0_f32, theme::TEXT_DIM));
    }
}

/// The clip's buttons. Gives whether an event is asked for where the marker is.
fn transport(ui: &mut egui::Ui, clip: &ClipFacts, play: &mut ClipPlay, snap: &mut bool, editable: bool) -> bool {
    let mut add = false;
    // (On two rows in a narrow tab.)
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let button = |ui: &mut egui::Ui, on: bool, icon: &str, hint: &str| theme::toggle(ui, on, egui::RichText::new(icon).size(15.0), hint).clicked();
        let backwards = play.speed < 0.0;
        if button(ui, false, icons::SKIP_BACK, "To its start") {
            (play.at, play.playing) = (0.0, false);
        }
        if button(ui, false, icons::CARET_LEFT, "A frame back") {
            play.step(-1, clip);
        }
        let on = play.playing && backwards;
        if button(ui, on, if on { icons::PAUSE } else { icons::REWIND }, if on { "Stop" } else { "Play backwards" }) {
            play.play(!on, true, clip.seconds);
        }
        let on = play.playing && !backwards;
        if button(ui, on, if on { icons::PAUSE } else { icons::PLAY }, if on { "Stop" } else { "Play" }) {
            play.play(!on, false, clip.seconds);
        }
        if button(ui, false, icons::CARET_RIGHT, "A frame on") {
            play.step(1, clip);
        }
        if button(ui, false, icons::SKIP_FORWARD, "To its end") {
            (play.at, play.playing) = (clip.seconds, false);
        }
        if button(ui, play.looping, icons::REPEAT, "Again and again") {
            play.looping = !play.looping;
        }
        ui.separator();
        let mut speed = play.speed.abs();
        ui.label(egui::RichText::new("Speed").color(theme::TEXT_DIM));
        if ui.add(crate::number_field::number(ui, &mut speed, 0.01, 0.01..=10.0, "×").max_decimals(2)).on_hover_text("How fast it plays here. Nothing is kept of it").changed() {
            play.speed = speed * if backwards { -1.0 } else { 1.0 };
        }
        ui.separator();
        ui.label(egui::RichText::new("Frame").color(theme::TEXT_DIM));
        let (mut frame, mut seconds) = (clip.frame(play.at), play.at);
        let decimals = if play.playing || *snap { 0 } else { 1 };
        if ui.add(crate::number_field::number(ui, &mut frame, 0.2, 0.0..=clip.frame(clip.seconds), "").max_decimals(decimals)).changed() {
            (play.at, play.playing) = ((if *snap { frame.round() } else { frame } / clip.rate).clamp(0.0, clip.seconds), false);
        }
        ui.label(egui::RichText::new(format!("of {}", frame_text(clip.frame(clip.seconds)))).color(theme::TEXT_DIM));
        if ui.add(crate::number_field::number(ui, &mut seconds, 0.01, 0.0..=clip.seconds, " s").max_decimals(2)).changed() {
            (play.at, play.playing) = (seconds, false);
        }
        ui.separator();
        if button(ui, *snap, icons::MAGNET_STRAIGHT, "To whole frames: the marker and events stop at them") {
            *snap = !*snap;
        }
        let hint = "A new event where the marker is. As the clip plays past it the object's class is told: on_event(name, from)";
        add = ui.add_enabled(editable, egui::Button::new(format!("{}  Add Event", icons::DIAMOND))).on_hover_text(hint).clicked();
    });
    add
}

/// An event dragged along the timeline.
#[derive(Clone, Debug)]
pub(super) struct Moving {
    event: usize,
    /// How far from it the mouse took it, in seconds.
    grabbed: f32,
    /// The seconds the timeline showed then.
    scale: f32,
    /// The rows all were in.
    lanes: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_near_each_other_get_rows_of_their_own() {
        assert_eq!(lanes(&[(0.0, 50.0), (10.0, 60.0), (55.0, 90.0), (58.0, 70.0), (60.0, 80.0)]), [0, 1, 0, 2, 1]);
        assert_eq!(lanes(&[(0.0, 9.0); 7]), [0, 1, 2, 3, 4, 4, 4], "the last takes what's left");
        assert!(lanes(&[]).is_empty());
    }

    #[test]
    fn numbers_on_the_timeline_have_room() {
        assert_eq!(numbered_every(100.0, 30.0), 1);
        assert_eq!(numbered_every(20.0, 30.0), 5);
        assert_eq!(numbered_every(4.0, 30.0), 30, "seconds rather than 20ths");
        assert_eq!(numbered_every(1.0, 24.0), 96);
    }
}
