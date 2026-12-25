//! Subtitles: the lines of text a voice line says, told to the game as they come so
//! its own widget shows them (rule 13: the engine shows nothing itself). Like
//! Unreal's subtitles on a `USoundWave` (`FSubtitleCue`: a text from a time into it)
//! told through `UAudioComponent::OnQueueSubtitles` (rule 14).
//!
//! - A sound's lines are in its import settings ([`SubtitleLine`]); whatever plays it
//!   (a placed sound, `sound.play`, a sequence) has them told as it gets to each one.
//! - A sequence's subtitle track ([`crate::anim::sequence::SubtitleKey`]) tells its
//!   lines the same way, with no voice.
//! - Each is told to every class that has begun, objects' and components' alike
//!   ([`Actor::on_subtitle`](super::Actor::on_subtitle)): a game's HUD class, or any,
//!   shows it. A line that's cut short (its voice stopped or gone, its sequence
//!   skipped) is followed by one with no text, to take it off.

use bevy::prelude::*;

use super::{call_actor, ActorData, Begun, Call, PlaySet, StopSet};
use crate::{
    import::SubtitleLine,
    sound::{SoundFile, SoundPlace, Voice},
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<LinesShown>()
        .add_systems(Update, tell_voices_lines.after(PlaySet::Overlaps).run_if(in_state(EngineMode::Playing)))
        .add_systems(OnExit(EngineMode::Playing), forget_lines.in_set(StopSet::Cleanup));
}

/// A line of subtitles, as a class is told it ([`Actor::on_subtitle`](super::Actor::on_subtitle)).
/// Unreal: an `FSubtitleCue` with its duration, as `OnQueueSubtitles` gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subtitle {
    /// What's said; empty to take the last line of `voice` (or of a sequence, with
    /// none) off the screen before its time, as it was cut short.
    pub text: String,
    /// How long to show it, in seconds: until the next line, or its sound's end; 0
    /// with no text.
    pub seconds: f32,
    /// The voice saying it (`sound.play` gives it); none for a sequence's own line.
    pub voice: Option<Entity>,
    /// The object it comes from (the voice is on it, following it); none for a voice
    /// heard everywhere or a sequence's line.
    pub speaker: Option<Entity>,
}

/// Tells every class that has begun (objects' and components') a line of subtitles.
pub(crate) fn tell(world: &mut World, line: &Subtitle) {
    let mut classes = world.query_filtered::<Entity, (With<ActorData>, With<Begun>)>();
    let classes: Vec<Entity> = classes.iter(world).collect();
    for class in classes {
        call_actor(world, class, Call::Subtitle(line));
    }
}

/// Where each voice with subtitles has got to in them.
#[derive(Component, Default)]
struct LinesSaid {
    /// The next of its lines to tell.
    next: usize,
    /// Its time when last looked at, to see it go round.
    last: f32,
    /// In its file's seconds, when the line it told last ends; none once it has.
    showing_until: Option<f32>,
}

/// The voices whose last line told is still shown, to take it off if they go: each
/// with the object it's on and the game's time (`Time::elapsed_secs`) its line ends.
#[derive(Resource, Default)]
struct LinesShown(Vec<(Entity, Option<Entity>, f32)>);

fn tell_voices_lines(world: &mut World) {
    let mut told = Vec::new();
    let mut voices = world.query::<(Entity, &Voice, Has<LinesSaid>)>();
    let mut found = Vec::new();
    {
        let files = world.resource::<Assets<SoundFile>>();
        for (voice, playing, has) in voices.iter(world) {
            let Some(file) = files.get(playing.file()) else { continue };
            if file.subtitles().is_empty() || !has && playing.is_stopping() {
                continue;
            }
            let speaker = match playing.place() {
                SoundPlace::On(object) => Some(object),
                _ => None,
            };
            let facts = (playing.time(), playing.file_speed(), playing.is_stopping(), speaker);
            found.push((voice, has, file.subtitle_lines(), file.seconds(), facts));
        }
    }
    for (voice, has, lines, length, (time, speed, stopping, speaker)) in found {
        if !has {
            world.entity_mut(voice).insert(LinesSaid::default());
        }
        let Some(mut said) = world.get_mut::<LinesSaid>(voice) else { continue };
        if time < said.last {
            // Round its loop: from its first line again.
            said.next = 0;
        }
        said.last = time;
        let mut passed = None;
        while said.next < lines.len() && lines[said.next].time <= time {
            passed = Some(said.next);
            said.next += 1;
        }
        if let Some(index) = passed.filter(|_| !stopping) {
            let end = lines[index].ends(lines.get(index + 1).map_or(length, |next: &SubtitleLine| next.time));
            said.showing_until = Some(end);
            let seconds = ((end - time) / speed).max(0.0);
            told.push(Subtitle { text: lines[index].text.clone(), seconds, voice: Some(voice), speaker });
        } else if stopping && said.showing_until.take().is_some_and(|end| time < end) {
            told.push(Subtitle { voice: Some(voice), speaker, ..default() });
        } else if said.showing_until.is_some_and(|end| time >= end) {
            said.showing_until = None;
        }
    }
    // Lines of voices gone before their end are taken off: not one that ended with
    // its sound (gone as its last line's time was up, but for a frame).
    let now = world.resource::<Time>().elapsed_secs();
    let shown = std::mem::take(&mut world.resource_mut::<LinesShown>().0);
    let mut still = Vec::new();
    for (voice, speaker, until) in shown {
        let told_now = told.iter().any(|line| line.voice == Some(voice));
        match world.get::<LinesSaid>(voice) {
            Some(said) if said.showing_until.is_some() && !told_now => still.push((voice, speaker, until)),
            Some(_) => {}
            None if told_now || now + CUT_SHORT >= until => {}
            None => told.push(Subtitle { voice: Some(voice), speaker, ..default() }),
        }
    }
    for line in &told {
        if let (false, Some(voice)) = (line.text.is_empty(), line.voice) {
            still.push((voice, line.speaker, now + line.seconds));
        }
    }
    world.resource_mut::<LinesShown>().0 = still;
    for line in &told {
        tell(world, line);
    }
}

/// A line whose voice is gone with less than this left of it (seconds) ended with
/// its sound, and isn't taken off.
const CUT_SHORT: f32 = 0.1;

fn forget_lines(mut shown: ResMut<LinesShown>) {
    shown.0.clear();
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ClassFields},
        level::{spawn_object, LevelObjectData, ObjectKind},
        sound::{SoundData, SoundSource},
        testing::test_app_with,
    };

    /// Runs the app's frames of a tenth of a second for `seconds`.
    fn tenths(app: &mut App, seconds: f32) {
        for _ in 0..(seconds * 10.0).round() as u32 {
            app.update();
        }
    }

    /// Writes down the subtitles it's told.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Reader {
        #[serde(skip)]
        read: Vec<Subtitle>,
    }

    impl Actor for Reader {
        const TICKS: bool = false;
        fn on_subtitle(&mut self, _: &mut ActorContext, line: &Subtitle) {
            self.read.push(line.clone());
        }
    }

    fn line(time: f32, text: &str) -> SubtitleLine {
        SubtitleLine { time, text: text.into(), ..default() }
    }

    /// A silent file of `seconds` that says `lines`, kept loaded.
    fn voice_file(app: &mut App, path: &str, seconds: f32, lines: Vec<SubtitleLine>) {
        use kira::{sound::static_sound::{StaticSoundData, StaticSoundSettings}, Frame};
        let data = StaticSoundData { sample_rate: 1000, frames: vec![Frame::ZERO; (seconds * 1000.0) as usize].into(), settings: StaticSoundSettings::default(), slice: None };
        let handle: Handle<SoundFile> = app.world().resource::<AssetServer>().load(path.to_owned());
        let file = SoundFile::from(SoundData::Decoded(data)).with_subtitles(lines);
        app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, file);
        app.world_mut().spawn(Keep(handle));
    }

    #[derive(Component)]
    struct Keep(#[allow(dead_code)] Handle<SoundFile>);

    fn reader(app: &mut App) -> Entity {
        let data = LevelObjectData::new("Reader", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Reader"));
        spawn_object(app.world_mut(), &data)
    }

    fn read(app: &mut App, reader: Entity) -> Vec<Subtitle> {
        std::mem::take(&mut app.world_mut().get_mut::<Reader>(reader).unwrap().read)
    }

    #[test]
    fn a_voices_lines_are_told_as_it_gets_to_them() {
        let mut app = test_app_with(10.0, |app: &mut App| {
            app.add_actor::<Reader>();
        });
        voice_file(&mut app, "line.wav", 3.0, vec![line(1.0, "Is anyone there?"), line(0.0, "Hello.")]);
        let reader = reader(&mut app);
        let speaker = spawn_object(app.world_mut(), &LevelObjectData::new("Man", Transform::IDENTITY, ObjectKind::Empty));
        tenths(&mut app, 0.1);
        let source = SoundSource { sound: "line.wav".into(), ..default() };
        let voice = crate::sound::play(app.world_mut(), source, SoundPlace::On(speaker)).unwrap();
        app.update();
        let first = read(&mut app, reader);
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!((first[0].text.as_str(), first[0].voice, first[0].speaker), ("Hello.", Some(voice), Some(speaker)), "sorted by time");
        assert!((first[0].seconds - 1.0).abs() < 0.11, "until the next: {}", first[0].seconds);
        tenths(&mut app, 1.0);
        let second = read(&mut app, reader);
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].text, "Is anyone there?");
        assert!((second[0].seconds - 2.0).abs() < 0.11, "until its end: {}", second[0].seconds);

        // Cut short: a line with no text takes it off.
        ActorContext { ecs: app.world_mut(), entity: reader }.sound().fade_out(voice, 0.1);
        tenths(&mut app, 0.5);
        assert_eq!(read(&mut app, reader), vec![Subtitle { voice: Some(voice), speaker: Some(speaker), ..default() }]);
        tenths(&mut app, 0.5);
        assert!(read(&mut app, reader).is_empty(), "once");
    }

    /// A line with its own seconds is shown for them (never past the next line); one
    /// written before lines had seconds reads as shown until the next.
    #[test]
    fn a_line_with_its_own_seconds_is_shown_for_them() {
        let mut app = test_app_with(10.0, |app: &mut App| {
            app.add_actor::<Reader>();
        });
        let short = SubtitleLine { seconds: 0.5, ..line(0.0, "Wait.") };
        let long = SubtitleLine { seconds: 9.0, ..line(1.0, "Listen.") };
        voice_file(&mut app, "timed.wav", 3.0, vec![short.clone(), long, line(2.0, "There.")]);
        let reader = reader(&mut app);
        tenths(&mut app, 0.1);
        let source = SoundSource { sound: "timed.wav".into(), ..default() };
        crate::sound::play(app.world_mut(), source, SoundPlace::Everywhere).unwrap();
        tenths(&mut app, 3.5);
        let seconds: Vec<(String, f32)> = read(&mut app, reader).into_iter().map(|line| (line.text, (line.seconds * 10.0).round() / 10.0)).collect();
        let texts: Vec<&str> = seconds.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["Wait.", "Listen.", "There."], "nothing taken off between: {seconds:?}");
        assert!((seconds[0].1 - 0.5).abs() < 0.11 && (seconds[1].1 - 1.0).abs() < 0.11, "its own, then cut at the next: {seconds:?}");

        let old: crate::import::SoundImport = ron::from_str(r#"(subtitles: [(time: 1.0, text: "Hello.")])"#).unwrap();
        assert_eq!(old.subtitles, vec![line(1.0, "Hello.")], "an older file reads, shown until the next");
        let written = ron::to_string(&crate::import::SoundImport { subtitles: vec![short.clone(), line(1.0, "Hello.")], ..default() }).unwrap();
        assert!(written.contains("seconds:0.5") && written.matches("seconds").count() == 1, "only where it has some: {written}");
        assert_eq!((short.ends(2.0), short.ends(0.3), line(1.0, "").ends(2.0)), (0.5, 0.3, 2.0));
    }

    #[test]
    fn a_voice_gone_takes_its_line_off_and_one_played_to_its_end_doesnt() {
        let mut app = test_app_with(10.0, |app: &mut App| {
            app.add_actor::<Reader>();
        });
        voice_file(&mut app, "short.wav", 0.5, vec![line(0.0, "Run.")]);
        let reader = reader(&mut app);
        tenths(&mut app, 0.1);
        let source = || SoundSource { sound: "short.wav".into(), ..default() };
        crate::sound::play(app.world_mut(), source(), SoundPlace::Everywhere).unwrap();
        tenths(&mut app, 1.5);
        let lines = read(&mut app, reader);
        assert_eq!(lines.len(), 1, "told, then over by itself: {lines:?}");
        assert_eq!(lines[0].speaker, None, "heard everywhere");

        let voice = crate::sound::play(app.world_mut(), source(), SoundPlace::Everywhere).unwrap();
        tenths(&mut app, 0.2);
        app.world_mut().despawn(voice);
        tenths(&mut app, 0.2);
        let lines = read(&mut app, reader);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[1], Subtitle { voice: Some(voice), ..default() });
    }
}
