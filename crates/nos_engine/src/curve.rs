//! Curves: values that change over time, drawn by hand as keys, kept as files of
//! `assets/` (`Name.curve.ron`) and read by game code at any time along them
//! (`curves.value(curve, time)`): a lamp's flicker, a fade, how bright the night is
//! over the hours. As Unreal's curve assets (`UCurveFloat`, `UCurveVector`,
//! `UCurveLinearColor`, each of `FRichCurve`s), Unity's `AnimationCurve` and Godot's
//! `Curve`.
//!
//! A [`Curve`] is a number, a vector (X, Y, Z) or a colour (R, G, B, A), each part a
//! [`CurveChannel`] of its own keys. Between two keys a channel holds, goes in a
//! straight line or bends smoothly by the keys' tangents ([`CurveInterpolation`]);
//! before its first key and after its last it holds, goes on straight, repeats or goes
//! back and forth ([`CurveExtrapolation`]). The time is whatever the game says it is:
//! seconds, hours of the night, a share of something from 0 to 1.
//!
//! The particle systems' keys over a particle's life are straight lines only, as the
//! graphics card takes them, and share how keys are found ([`straight_line_at`]).

use std::path::Path;

use serde::{Deserialize, Serialize};

/// Files end in `.curve.ron`.
pub const CURVE_EXTENSION: &str = "curve.ron";

/// A curve's file: what it gives, and a channel of keys for each of its parts.
/// Unreal: a `UCurveFloat` (one `FRichCurve`), `UCurveVector` (three) or
/// `UCurveLinearColor` (four); Unity: an `AnimationCurve` (one), Godot: a `Curve`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub kind: CurveKind,
    /// One a part, in the order [`CurveKind::channel_names`] gives: X, Y, Z of a vector,
    /// R, G, B, A of a colour. A part it has none for gives 0 (a colour's A, 1).
    #[serde(default)]
    pub channels: Vec<CurveChannel>,
}

/// What a curve gives at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CurveKind {
    /// A number (`curves.value`). Unreal: `UCurveFloat`.
    #[default]
    Number,
    /// A vector (`curves.vector`). Unreal: `UCurveVector`.
    Vector,
    /// A colour with alpha (`curves.colour`), each part as a colour picker shows it
    /// (sRGB). Unreal: `UCurveLinearColor` (which keeps linear colours).
    Colour,
}

impl CurveKind {
    /// The names of its parts, one a channel.
    pub fn channel_names(self) -> &'static [&'static str] {
        match self {
            CurveKind::Number => &["Value"],
            CurveKind::Vector => &["X", "Y", "Z"],
            CurveKind::Colour => &["R", "G", "B", "A"],
        }
    }
}

/// One part of a curve: its keys, in any order, and what it does before the first and
/// after the last. Unreal: an `FRichCurve` (`PreInfinityExtrap`, `PostInfinityExtrap`);
/// Unity: an `AnimationCurve` (`preWrapMode`, `postWrapMode`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CurveChannel {
    pub keys: Vec<CurveKey>,
    #[serde(skip_serializing_if = "is_default")]
    pub before: CurveExtrapolation,
    #[serde(skip_serializing_if = "is_default")]
    pub after: CurveExtrapolation,
}

/// A value at a time, and how the curve goes on from it to the next key. Unreal: an
/// `FRichCurveKey`; Unity: a `Keyframe`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveKey {
    pub time: f32,
    pub value: f32,
    /// How it goes from this key to the next.
    #[serde(default, skip_serializing_if = "is_default")]
    pub interpolation: CurveInterpolation,
    /// Whether its tangents are worked out or as set.
    #[serde(default, skip_serializing_if = "is_default")]
    pub tangents: CurveTangents,
    /// How steeply it arrives at the key (value per unit of time), where its tangents
    /// aren't [`Auto`](CurveTangents::Auto). Unreal: `ArriveTangent`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub arrive: f32,
    /// How steeply it leaves the key. Unreal: `LeaveTangent`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub leave: f32,
}

/// How a channel goes from one key to the next, as the first of the two says.
/// Unreal: `ERichCurveInterpMode`; Unity: a key's tangent mode (Constant, Linear,
/// Free).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CurveInterpolation {
    /// Its value until the next key, then at once the next's: a switch, a flicker.
    Constant,
    /// In a straight line.
    Linear,
    /// A smooth bend, leaving this key and arriving at the next by their tangents
    /// (a cubic curve). Unreal: Cubic.
    #[default]
    Smooth,
}

/// Whether a key's tangents are worked out from the keys beside it or set by hand.
/// Unreal: `ERichCurveTangentMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CurveTangents {
    /// Worked out from the keys beside it so the curve goes through smoothly, flat at a
    /// key higher or lower than both of them and never overshooting: a smooth curve
    /// with no tangents to set. Unreal: Auto (clamped).
    #[default]
    Auto,
    /// As set, both sides in one line through the key: what sets one sets the other
    /// (`arrive` and `leave` the same). Unreal: User.
    Manual,
    /// As set, each side its own: a sharp corner at the key. Unreal: Break.
    Split,
}

/// What a channel does before its first key or after its last. Unreal:
/// `ERichCurveExtrapolation`; Unity: `WrapMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CurveExtrapolation {
    /// The end key's value, for ever. Unreal: Constant; Unity: Clamp.
    #[default]
    Hold,
    /// On in a straight line from its end key along the tangent on the outside of that
    /// key: its leave tangent after the last key, its arrive tangent before the first
    /// (where the way beside it is Smooth; a Linear way's own slope, a Constant way's
    /// flat). Unreal: Linear.
    Extend,
    /// Its keys again and again. Unreal: Cycle; Unity: Loop.
    Repeat,
    /// Its keys again and again, each time from where the last ended, as a staircase
    /// climbs. Unreal: Cycle with Offset.
    RepeatOffset,
    /// Its keys forwards, then backwards, then forwards again. Unreal: Oscillate;
    /// Unity: PingPong.
    PingPong,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl Curve {
    /// One of the kind `kind` with a channel of no keys for each of its parts.
    pub fn new(kind: CurveKind) -> Self {
        Self { kind, channels: vec![CurveChannel::default(); kind.channel_names().len()] }
    }

    /// A number curve with one key at each `(time, value)`, all of `interpolation`.
    pub fn number(keys: &[(f32, f32)], interpolation: CurveInterpolation) -> Self {
        let keys = keys.iter().map(|&(time, value)| CurveKey { time, value, interpolation, ..Default::default() }).collect();
        Self { kind: CurveKind::Number, channels: vec![CurveChannel { keys, ..Default::default() }] }
    }

    /// From a file's text. One with anything else in it than a kind and channels of
    /// keys is refused, so that isn't lost on saving.
    pub fn from_text(text: &str) -> Result<Self, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    /// As it's saved: a key a line, what a key leaves as it is left out, its lines ending
    /// in `\n` on every system (the last too).
    pub fn to_text(&self) -> Result<String, String> {
        let config = ron::ser::PrettyConfig::default().struct_names(false).depth_limit(4).new_line("\n".into());
        ron::ser::to_string_pretty(self, config).map(|text| text + "\n").map_err(|e| e.to_string())
    }

    /// The curve in the file at `path`; why not, with the path, if it can't be read or
    /// isn't a curve.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes it to the file at `path` as [`Self::to_text`] gives it, written beside it
    /// first and then put in its place, so a file is never left half written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::level::write_safely(path, &self.to_text()?)
    }

    /// Its parts at `time`, one a channel of its kind (4 for a colour); a part with no
    /// channel or no keys gives 0, a colour's A 1. Unreal: `FRichCurve::Eval` of each.
    pub fn values_at(&self, time: f32) -> Vec<f32> {
        let parts = self.kind.channel_names().len();
        (0..parts)
            .map(|part| {
                let none = if self.kind == CurveKind::Colour && part == 3 { 1.0 } else { 0.0 };
                self.channels.get(part).and_then(|channel| channel.value_at(time)).unwrap_or(none)
            })
            .collect()
    }

    /// The first key's time and the last's, of all its channels; none without keys.
    /// Unreal: `UCurveBase::GetTimeRange`.
    pub fn time_range(&self) -> Option<(f32, f32)> {
        let ends = self.channels.iter().filter_map(CurveChannel::time_range);
        ends.reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }
}

impl CurveChannel {
    /// Its value at `time`; none without keys (at a time that is a number). Unreal:
    /// `FRichCurve::Eval`; Unity: `AnimationCurve.Evaluate`; Godot: `Curve.sample`.
    pub fn value_at(&self, time: f32) -> Option<f32> {
        let (first, last) = self.ends()?;
        let (start, end) = (self.keys[first].time, self.keys[last].time);
        if time < start || time > end {
            let (outside, key, into) = if time < start { (self.before, first, -1.0) } else { (self.after, last, 1.0) };
            let span = end - start;
            let wrapped = |time: f32| {
                let cycles = ((time - start) / span).floor();
                (start + (time - start) - cycles * span, cycles)
            };
            return Some(match outside {
                CurveExtrapolation::Hold => self.keys[key].value,
                CurveExtrapolation::Extend => self.keys[key].value + self.slope_out(key, into) * (time - self.keys[key].time),
                _ if span <= 0.0 || !span.is_finite() => self.keys[key].value,
                CurveExtrapolation::Repeat => self.inside(wrapped(time).0),
                CurveExtrapolation::RepeatOffset => {
                    let (at, cycles) = wrapped(time);
                    self.inside(at) + cycles * (self.keys[last].value - self.keys[first].value)
                }
                CurveExtrapolation::PingPong => {
                    let (at, cycles) = wrapped(time);
                    self.inside(if cycles.rem_euclid(2.0) == 1.0 { end - (at - start) } else { at })
                }
            });
        }
        Some(self.inside(time))
    }

    /// Its first key's time and its last's; none without keys.
    pub fn time_range(&self) -> Option<(f32, f32)> {
        self.ends().map(|(first, last)| (self.keys[first].time, self.keys[last].time))
    }

    /// The tangents the key `at` has as the curve goes through it, arriving and leaving
    /// (value per unit of time): as set where they're Manual or Split, else as Auto works
    /// them out from the keys beside it. For a tool drawing them. Unreal: a key's
    /// `ArriveTangent` / `LeaveTangent` after `FRichCurve::AutoSetTangents`.
    pub fn tangents(&self, at: usize) -> (f32, f32) {
        if at >= self.keys.len() || !self.keys[at].time.is_finite() {
            return (0.0, 0.0);
        }
        (self.tangent(at, false), self.tangent(at, true))
    }

    /// Where its first key and its last are in `keys` (by time; of two at one time, the
    /// one [`keys_around`] takes); none without keys at a time that is a number.
    fn ends(&self) -> Option<(usize, usize)> {
        let times = || self.keys.iter().enumerate().filter(|(_, key)| key.time.is_finite());
        let first = times().min_by(|a, b| a.1.time.total_cmp(&b.1.time))?.0;
        let (last, _) = keys_around(times().map(|(at, key)| (key.time, at)), f32::INFINITY);
        Some((first, last?.1))
    }

    /// Its value at `time`, from its first key's time to its last's.
    fn inside(&self, time: f32) -> f32 {
        let keys = self.keys.iter().enumerate().map(|(at, key)| (key.time, at));
        match keys_around(keys, time) {
            (Some((_, from)), Some((_, to))) => self.between(from, to, time),
            (Some((_, at)), None) | (None, Some((_, at))) => self.keys[at].value,
            (None, None) => 0.0,
        }
    }

    /// Its value at `time` from the key `from` to the next, `to`.
    fn between(&self, from: usize, to: usize, time: f32) -> f32 {
        let (a, b) = (&self.keys[from], &self.keys[to]);
        let length = b.time - a.time;
        let s = ((time - a.time) / length).clamp(0.0, 1.0);
        match a.interpolation {
            CurveInterpolation::Constant => a.value,
            CurveInterpolation::Linear => a.value + (b.value - a.value) * s,
            CurveInterpolation::Smooth => {
                let (leave, arrive) = (self.tangent(from, true) * length, self.tangent(to, false) * length);
                let (s2, s3) = (s * s, s * s * s);
                (2.0 * s3 - 3.0 * s2 + 1.0) * a.value + (s3 - 2.0 * s2 + s) * leave + (-2.0 * s3 + 3.0 * s2) * b.value + (s3 - s2) * arrive
            }
        }
    }

    /// The tangent of the key `at`, as it leaves it (`leave`) or arrives at it.
    fn tangent(&self, at: usize, leave: bool) -> f32 {
        let key = &self.keys[at];
        if key.tangents != CurveTangents::Auto {
            return if leave { key.leave } else { key.arrive };
        }
        let slope = |from: &CurveKey, to: &CurveKey| (to.value - from.value) / (to.time - from.time);
        match (self.next(at, -1.0), self.next(at, 1.0)) {
            (Some(before), Some(after)) => {
                let (before, after) = (&self.keys[before], &self.keys[after]);
                let (into, out) = (slope(before, key), slope(key, after));
                if into * out <= 0.0 {
                    return 0.0; // a key higher or lower than both beside it: flat
                }
                // Through the keys beside it, steep at most three times as either side
                // is, so it never overshoots (a monotone cubic).
                let through = slope(before, after);
                through.signum() * through.abs().min(3.0 * into.abs()).min(3.0 * out.abs())
            }
            // An end key goes on straight where the curve does, else it's flat.
            (None, Some(after)) if self.before == CurveExtrapolation::Extend => slope(key, &self.keys[after]),
            (Some(before), None) if self.after == CurveExtrapolation::Extend => slope(&self.keys[before], key),
            _ => 0.0,
        }
    }

    /// How steeply it goes on past the end key `at`, `into` -1 before it and 1 after.
    fn slope_out(&self, at: usize, into: f32) -> f32 {
        let Some(beside) = self.next(at, -into) else { return 0.0 };
        // The way between them goes as the earlier of the two says.
        let (from, to) = if into > 0.0 { (beside, at) } else { (at, beside) };
        match self.keys[from].interpolation {
            CurveInterpolation::Constant => 0.0,
            CurveInterpolation::Linear => (self.keys[to].value - self.keys[from].value) / (self.keys[to].time - self.keys[from].time),
            CurveInterpolation::Smooth => self.tangent(at, into > 0.0),
        }
    }

    /// The key nearest in time before the key `at` (`way` -1) or after it (1), at
    /// another time.
    fn next(&self, at: usize, way: f32) -> Option<usize> {
        let time = self.keys[at].time;
        let beyond = self.keys.iter().enumerate().filter(|(_, key)| key.time.is_finite() && (key.time - time) * way > 0.0);
        beyond.min_by(|a, b| ((a.1.time - time) * way).total_cmp(&((b.1.time - time) * way))).map(|(at, _)| at)
    }
}

/// The last of `keys` (each a time and what's there) at or before `time` and the first
/// after it, the keys in any order; a key at a time that isn't a number counts for
/// nothing. Of keys at one time, the last given is the one at or before it.
pub(crate) fn keys_around<T: Copy>(keys: impl Iterator<Item = (f32, T)>, time: f32) -> (Option<(f32, T)>, Option<(f32, T)>) {
    let (mut before, mut after): (Option<(f32, T)>, Option<(f32, T)>) = (None, None);
    for (at, value) in keys {
        if !at.is_finite() {
            continue;
        }
        if at <= time {
            if before.is_none_or(|(was, _)| at >= was) {
                before = Some((at, value));
            }
        } else if after.is_none_or(|(was, _)| at < was) {
            after = Some((at, value));
        }
    }
    (before, after)
}

/// The value of straight-line `keys` at `time`: `between` the two around it, or the
/// nearest's outside them; none without keys. As a particle's keys over its life go.
pub(crate) fn straight_line_at<T: Copy>(keys: impl Iterator<Item = (f32, T)>, time: f32, between: impl Fn(T, T, f32) -> T) -> Option<T> {
    match keys_around(keys, time) {
        (Some((from, a)), Some((to, b))) => Some(between(a, b, ((time - from) / (to - from)).clamp(0.0, 1.0))),
        (Some((_, a)), None) | (None, Some((_, a))) => Some(a),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(time: f32, value: f32, interpolation: CurveInterpolation) -> CurveKey {
        CurveKey { time, value, interpolation, ..Default::default() }
    }

    fn channel(keys: Vec<CurveKey>) -> CurveChannel {
        CurveChannel { keys, ..Default::default() }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn constant_keys_hold_and_linear_keys_go_straight_in_any_order() {
        use CurveInterpolation::*;
        let flicker = channel(vec![key(0.2, 0.1, Constant), key(0.0, 1.0, Constant), key(0.4, 1.0, Linear), key(0.6, 0.0, Linear)]);
        let at = |t: f32| flicker.value_at(t).unwrap();
        assert_eq!((at(0.0), at(0.19), at(0.2), at(0.39)), (1.0, 1.0, 0.1, 0.1), "a switch at each key");
        assert!(near(at(0.5), 0.5), "halfway down: {}", at(0.5));
        assert_eq!((at(-3.0), at(9.0)), (1.0, 0.0), "held before and after");
        assert_eq!(flicker.time_range(), Some((0.0, 0.6)));
        assert_eq!(channel(vec![]).value_at(0.0), None, "no keys, no value");
        assert_eq!(channel(vec![key(f32::NAN, 3.0, Linear)]).value_at(0.0), None, "a key at no time counts for nothing");
        assert_eq!(channel(vec![key(2.0, 3.0, Smooth)]).value_at(-1.0), Some(3.0), "one key: its value everywhere");
    }

    #[test]
    fn smooth_keys_bend_through_their_tangents_without_overshooting() {
        use CurveInterpolation::Smooth;
        // Auto tangents: flat at the ends and at a peak, so it stays between them.
        let hill = channel(vec![key(0.0, 0.0, Smooth), key(1.0, 1.0, Smooth), key(2.0, 0.0, Smooth)]);
        assert!(near(hill.value_at(0.5).unwrap(), 0.5), "symmetric: {:?}", hill.value_at(0.5));
        let samples: Vec<f32> = (0..=40).map(|i| hill.value_at(i as f32 * 0.05).unwrap()).collect();
        assert!(samples.iter().all(|v| (0.0..=1.0).contains(v)), "never above the peak: {samples:?}");
        assert!(near(hill.value_at(0.25).unwrap(), 0.15625), "eases in: {:?}", hill.value_at(0.25));
        // Rising through a middle key: on the way up, steep at most 3 times a side.
        let rise = channel(vec![key(0.0, 0.0, Smooth), key(1.0, 0.1, Smooth), key(1.1, 1.0, Smooth)]);
        let samples: Vec<f32> = (0..=110).map(|i| rise.value_at(i as f32 * 0.01).unwrap()).collect();
        assert!(samples.windows(2).all(|w| w[1] >= w[0] - 1e-6), "only ever up: {samples:?}");
        // Tangents set by hand: leaving at 2 a second, arriving flat.
        let mut set = channel(vec![key(0.0, 0.0, Smooth), key(1.0, 1.0, Smooth)]);
        set.keys[0].tangents = CurveTangents::Manual;
        set.keys[0].leave = 2.0;
        set.keys[1].tangents = CurveTangents::Split;
        let early = set.value_at(0.01).unwrap();
        assert!((early / 0.01 - 2.0).abs() < 0.05, "leaves at 2: {early}");
        assert!(near(set.value_at(1.0).unwrap(), 1.0) && near(set.value_at(0.5).unwrap(), 0.75), "{:?}", set.value_at(0.5));
    }

    #[test]
    fn a_keys_tangents_are_as_set_or_as_auto_works_them_out() {
        use CurveInterpolation::Smooth;
        let mut hill = channel(vec![key(0.0, 0.0, Smooth), key(1.0, 1.0, Smooth), key(2.0, 0.5, Smooth), key(3.0, 0.0, Smooth)]);
        assert_eq!(hill.tangents(1), (0.0, 0.0), "flat at the peak");
        let (arrive, leave) = hill.tangents(2);
        assert!(arrive == leave && near(leave, -0.5), "through the keys beside it: {leave}");
        assert_eq!(hill.tangents(0), (0.0, 0.0), "an end key held is flat");
        hill.keys[2].tangents = CurveTangents::Split;
        (hill.keys[2].arrive, hill.keys[2].leave) = (2.0, -3.0);
        assert_eq!(hill.tangents(2), (2.0, -3.0), "as set");
        assert_eq!(hill.tangents(9), (0.0, 0.0), "no such key");
    }

    #[test]
    fn before_and_after_its_keys_it_holds_goes_on_repeats_or_goes_back() {
        use CurveExtrapolation::*;
        use CurveInterpolation::Linear;
        let ramp = |before, after| CurveChannel { keys: vec![key(1.0, 0.0, Linear), key(2.0, 1.0, Linear)], before, after };
        let at = |c: &CurveChannel, t: f32| c.value_at(t).unwrap();
        assert_eq!((at(&ramp(Hold, Hold), 0.0), at(&ramp(Hold, Hold), 5.0)), (0.0, 1.0));
        let on = ramp(Extend, Extend);
        assert!(near(at(&on, 0.0), -1.0) && near(at(&on, 3.5), 2.5), "straight on: {} {}", at(&on, 0.0), at(&on, 3.5));
        let again = ramp(Repeat, Repeat);
        assert!(near(at(&again, 2.25), 0.25) && near(at(&again, 5.75), 0.75) && near(at(&again, 0.5), 0.5));
        let up = ramp(RepeatOffset, RepeatOffset);
        assert!(near(at(&up, 2.5), 1.5) && near(at(&up, 3.5), 2.5) && near(at(&up, 0.5), -0.5), "a staircase: {} {}", at(&up, 2.5), at(&up, 0.5));
        let back = ramp(PingPong, PingPong);
        assert!(near(at(&back, 2.25), 0.75) && near(at(&back, 3.25), 0.25) && near(at(&back, 0.75), 0.25), "{} {}", at(&back, 2.25), at(&back, 0.75));
        // One key, or keys all at one time: nothing to repeat, so it holds.
        let one = CurveChannel { keys: vec![key(1.0, 4.0, Linear)], before: Repeat, after: PingPong };
        assert_eq!((at(&one, -2.0), at(&one, 8.0)), (4.0, 4.0));
        // A smooth end key going on straight keeps the curve's slope there.
        let smooth = CurveChannel { keys: vec![key(0.0, 0.0, CurveInterpolation::Smooth), key(1.0, 2.0, CurveInterpolation::Smooth)], before: Extend, after: Extend };
        assert!(near(at(&smooth, 2.0), 4.0) && near(at(&smooth, -1.0), -2.0), "{} {}", at(&smooth, 2.0), at(&smooth, -1.0));
    }

    #[test]
    fn a_colour_curve_gives_each_part_and_a_file_reads_back_as_written() {
        let mut fade = Curve::new(CurveKind::Colour);
        fade.channels[0].keys = vec![key(0.0, 1.0, CurveInterpolation::Linear), key(2.0, 0.0, CurveInterpolation::Linear)];
        fade.channels.truncate(2); // no B or A channel
        assert_eq!(fade.values_at(1.0), [0.5, 0.0, 0.0, 1.0], "a part without keys 0, a colour's A 1");
        assert_eq!(fade.time_range(), Some((0.0, 2.0)));
        assert_eq!(Curve::new(CurveKind::Vector).values_at(3.0), [0.0; 3]);
        assert_eq!(Curve::new(CurveKind::Vector).time_range(), None);

        let text = fade.to_text().unwrap();
        assert_eq!(Curve::from_text(&text).unwrap(), fade);
        assert!(text.ends_with(")\n") && !text.contains('\r') && !text.contains("tangents") && !text.contains("before"), "{text}");
        assert!(text.lines().any(|line| line == "                (time: 0.0, value: 1.0, interpolation: Linear),"), "a key a line:\n{text}");
        let written = "(kind: Number, channels: [(keys: [(time: 0.0, value: 1.0), (time: 1.0, value: 0.0, interpolation: Constant)], after: PingPong)])";
        let read = Curve::from_text(written).unwrap();
        assert_eq!((read.channels[0].keys[0].interpolation, read.channels[0].after), (CurveInterpolation::Smooth, CurveExtrapolation::PingPong));
        assert!(Curve::from_text("(kind: Number, colour: 1)").is_err(), "what it doesn't know is refused, not lost");
        assert!(Curve::from_text("(kind: Sound)").is_err());
    }

    #[test]
    fn straight_line_keys_are_found_in_any_order() {
        let keys = [(1.0, 0.0), (0.0, 1.0), (0.25, 3.0)];
        let at = |t| straight_line_at(keys.iter().copied(), t, |a, b, s| a + (b - a) * s);
        assert_eq!((at(0.125), at(-1.0), at(2.0)), (Some(2.0), Some(1.0), Some(0.0)));
        assert_eq!(straight_line_at(std::iter::empty::<(f32, f32)>(), 0.5, |a, _, _| a), None);
    }
}
