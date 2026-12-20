//! What a model's file says of its clips, and a clip played by a tool.

use serde_json::Value;

/// Frames in a second where a clip's keys don't tell: the engine's own timelines'.
const USUAL_RATE: f32 = 30.0;

/// The rates a clip can have been made at.
const RATES: std::ops::RangeInclusive<f32> = 10.0..=240.0;

/// One clip of a model's file.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipFacts {
    pub name: String,
    pub seconds: f32,
    /// Frames in a second, as it was made: from how close its keys are, as Blender writes
    /// one for each frame (a file has only seconds).
    pub rate: f32,
}

impl ClipFacts {
    /// The frame at `seconds`, from 0; between two of them not a whole one.
    pub fn frame(&self, seconds: f32) -> f32 {
        seconds * self.rate
    }

    /// The whole frame nearest to `seconds`, in seconds, and no later than the clip's end.
    pub fn snapped(&self, seconds: f32) -> f32 {
        (self.frame(seconds).round() / self.rate).clamp(0.0, self.seconds)
    }
}

/// The clips of a model's file, from its text, as they're known by name while it plays.
pub(crate) fn clips_in(gltf: &Value) -> Vec<ClipFacts> {
    let all: Vec<&Value> = gltf["animations"].as_array().into_iter().flatten().collect();
    // If any has a name, those without can't be asked for.
    let named = all.iter().any(|clip| clip["name"].is_string());
    let name = |nth: usize, clip: &Value| match clip["name"].as_str() {
        Some(name) => Some(name.to_owned()),
        None => (!named).then(|| format!("Anim{nth}")),
    };
    let facts = |(nth, clip): (usize, &&Value)| {
        let keys = clip["samplers"].as_array().into_iter().flatten().filter_map(|sampler| gltf["accessors"].get(sampler["input"].as_u64()? as usize));
        let (mut seconds, mut most, mut rate) = (0.0f64, 1, f64::from(USUAL_RATE));
        for keys in keys {
            let (first, last) = (keys["min"][0].as_f64().unwrap_or(0.0), keys["max"][0].as_f64().unwrap_or(0.0));
            let count = keys["count"].as_u64().unwrap_or(0);
            seconds = seconds.max(last);
            if count > most && last > first {
                (most, rate) = (count, (count - 1) as f64 / (last - first));
            }
        }
        let whole = rate.round() as f32;
        let rate = if RATES.contains(&whole) && (rate as f32 - whole).abs() < 0.02 * whole { whole } else { USUAL_RATE };
        Some(ClipFacts { name: name(nth, clip)?, seconds: seconds as f32, rate })
    };
    all.iter().enumerate().filter_map(facts).collect()
}

/// A clip played by a tool rather than by a game: stopped, scrubbed and stepped. It tells
/// no events.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPlay {
    pub clip: String,
    /// Where it is, in seconds.
    pub at: f32,
    /// 1 as it was made, less than 0 backwards.
    pub speed: f32,
    pub looping: bool,
    pub playing: bool,
}

impl ClipPlay {
    /// `clip` from its start, not playing yet.
    pub fn new(clip: impl Into<String>) -> Self {
        Self { clip: clip.into(), at: 0.0, speed: 1.0, looping: true, playing: false }
    }

    /// Plays it or stops it where it is, forwards or backwards. One that's at its end
    /// starts again from the other.
    pub fn play(&mut self, playing: bool, backwards: bool, length: f32) {
        self.playing = playing;
        self.speed = if backwards { -self.speed.abs() } else { self.speed.abs() };
        if playing && !self.looping {
            match backwards {
                true if self.at <= 0.0 => self.at = length,
                false if self.at >= length => self.at = 0.0,
                _ => {}
            }
        }
    }

    /// Goes on by `seconds`; stops at the end of the clip, `length` seconds long, unless
    /// it's looping.
    pub fn go_on(&mut self, seconds: f32, length: f32) {
        if !self.playing || length <= 0.0 {
            return;
        }
        let to = self.at + seconds * self.speed;
        if self.looping {
            self.at = to.rem_euclid(length);
        } else {
            self.at = to.clamp(0.0, length);
            self.playing = to > 0.0 && to < length;
        }
    }

    /// Stops `frames` whole frames on from where it is, or back; round the end if it's
    /// looping.
    pub fn step(&mut self, frames: i32, clip: &ClipFacts) {
        self.playing = false;
        let last = clip.frame(clip.seconds);
        // (A little more or less than the frame it's on is that frame.)
        let now = clip.frame(self.at);
        let from = if (now - now.round()).abs() < 0.01 { now.round() } else if frames > 0 { now.floor() } else { now.ceil() };
        let to = from + frames as f32;
        let past = |to: f32| to < -0.01 || to > last + 0.01;
        self.at = match self.looping && past(to) {
            true if frames > 0 => 0.0,
            true => clip.seconds,
            false => (to / clip.rate).clamp(0.0, clip.seconds),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_clips_length_and_frames_are_read_from_its_keys() {
        let keys = |count: u32, min: f64, max: f64| json!({"count": count, "min": [min], "max": [max]});
        let clip = |name: &str, inputs: &[u32]| json!({"name": name, "samplers": inputs.iter().map(|input| json!({"input": input})).collect::<Vec<_>>()});
        let gltf = json!({
            "accessors": [keys(49, 0.0, 2.0), keys(2, 0.0, 2.0), keys(60, 1.0 / 30.0, 2.0), keys(2, 0.0, 1.5)],
            "animations": [clip("At 24", &[1, 0]), clip("From Frame 1", &[2]), clip("Two Keys", &[3]), {"samplers": [{"input": 0}]}, clip("Empty", &[])],
        });
        let all: Vec<_> = clips_in(&gltf).into_iter().map(|clip| (clip.name, clip.seconds, clip.rate)).collect();
        let wanted = [("At 24", 2.0, 24.0), ("From Frame 1", 2.0, 30.0), ("Two Keys", 1.5, 30.0), ("Empty", 0.0, 30.0)];
        assert_eq!(all, wanted.map(|(name, seconds, rate)| (name.to_owned(), seconds, rate)));
        let unnamed = json!({"animations": [{}, {}]});
        assert_eq!(clips_in(&unnamed).into_iter().map(|clip| clip.name).collect::<Vec<_>>(), ["Anim0", "Anim1"]);
        assert!(clips_in(&json!({})).is_empty());
    }

    #[test]
    fn a_tools_clip_plays_both_ways_stops_at_its_end_and_steps_whole_frames() {
        let facts = ClipFacts { name: "Walk".into(), seconds: 1.0, rate: 10.0 };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a}, not {b}");
        let mut play = ClipPlay::new("Walk");
        play.go_on(0.5, 1.0);
        assert_eq!(play.at, 0.0, "not playing yet");
        play.play(true, false, 1.0);
        play.go_on(1.25, 1.0);
        near(play.at, 0.25);
        play.play(true, true, 1.0);
        play.go_on(0.5, 1.0);
        near(play.at, 0.75);
        play.looping = false;
        play.go_on(2.0, 1.0);
        assert_eq!((play.at, play.playing), (0.0, false), "stops at its start");
        play.play(true, true, 1.0);
        assert_eq!(play.at, 1.0, "again from the end");
        play.go_on(0.35, 1.0);
        play.step(1, &facts);
        near(play.at, 0.7);
        assert!(!play.playing);
        play.step(1, &facts);
        near(play.at, 0.8);
        play.step(-2, &facts);
        near(play.at, 0.6);
        play.step(20, &facts);
        near(play.at, 1.0);
        play.looping = true;
        play.step(1, &facts);
        near(play.at, 0.0);
        play.step(-1, &facts);
        near(play.at, 1.0);
        play.step(-1, &facts);
        near(play.at, 0.9);
        near(facts.snapped(0.44), 0.4);
        near(facts.snapped(3.0), 1.0);
    }
}
