//! Sequences played from game code: a cutscene's camera cuts, object moves, clips,
//! sounds, subtitle lines and events, each at its time on a timeline
//! ([`Sequence`], a file of `assets/`). Like Unreal's `ULevelSequencePlayer`
//! (`CreateLevelSequencePlayer`, `Play`, `Pause`, `Stop`, `GoToEndAndStop`,
//! `SetPlaybackPosition`, `OnFinished`) (rule 14).
//!
//! - `sequences.play(file)` starts one from its start and gives its player (an
//!   entity) to pause, go on, jump, stop or skip it with. It goes with the game's
//!   time: it stands still while the game is paused, faster or slower with its time
//!   scale. Several can play at once.
//! - As play passes a key it's done: a camera cut has the player see through that
//!   camera (`camera.see_through`, its blend in with ease in and out), a clip
//!   starts on that model, a sound plays (its subtitle lines told as it goes: a voice
//!   line), a subtitle line is told to every class (`on_subtitle`), an event is sent
//!   to that object as `events.send` would, from the player. Object moves are put
//!   where their track says every frame. Objects are found by their name in the level.
//! - At its end the actor that started it is told (`on_sequence_finished`), the view
//!   goes back to the player's own over its blend out if it cut to a camera, and the
//!   player is gone. What it moved and played stays as it ended (Unreal's Keep State).
//!   Skipping (`skip_to_end`) puts everything as it is at the end, at once, and is
//!   told the same; stopping (`stop`) leaves it where it got to, and isn't told.
//! - The sounds it started stop with it (skipped, stopped, or at its end), their
//!   lines taken off.
//! - Jumping (`set_time`) puts moves, the camera cut and each model's clip as they are
//!   there; the sounds, lines and events it jumps over aren't done, and its sounds
//!   playing stop (Unreal's jump, `EUpdatePositionMethod::Jump`).
//! - All of it is over when play stops; the level comes back as it was.

use std::{sync::Arc, time::Duration};

use bevy::{animation::AnimationTarget, prelude::*};

use super::{
    call_actor, group::SequencesGroup, see_through, subtitles::{self, Subtitle}, ActorEvents, Call, PlaySet, StopSet,
};
use crate::{
    anim::{sequence::Sequence, states, PlayAnimation},
    level::LevelObject,
    pause::not_held,
    sound::{self, SoundPlace, SoundSource, Voice},
    widget::Ease,
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<Finished>()
        .add_systems(
            Update,
            run_sequences
                .after(PlaySet::Actors)
                .before(PlaySet::Movement)
                .run_if(in_state(EngineMode::Playing))
                .run_if(not_held),
        )
        .add_systems(OnExit(EngineMode::Playing), end_all.in_set(StopSet::Cleanup));
}

/// A sequence playing: on its own entity, what `sequences.play` gives. Unreal: a
/// `ULevelSequencePlayer` (its `ALevelSequenceActor`).
#[derive(Component)]
pub(crate) struct SequencePlayer {
    sequence: Arc<Sequence>,
    /// The actor that started it, told when it ends.
    owner: Entity,
    /// Seconds into it.
    time: f32,
    /// Up to where its keys are done; none before its first frame.
    done_to: Option<f32>,
    paused: bool,
    /// The object each of its move tracks puts, once found.
    movers: Vec<Option<Entity>>,
    /// The sounds it started.
    voices: Vec<Entity>,
    /// The camera it cut to last, if it did.
    cut_to: Option<Entity>,
    /// It told a line of its own that's still shown.
    line_shown: bool,
}

/// Sequences that ended, for their actors to be told: the actor and the player.
#[derive(Resource, Default)]
struct Finished(Vec<(Entity, Entity)>);

/// Reads a sequence's file of `assets/`.
fn read(file: &str) -> Result<Sequence, String> {
    let path = crate::asset_root().join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Sequence::from_text(&text).map_err(|e| format!("{file}: {e}"))
}

/// Starts `sequence` from its start for `owner`, which is told as it ends: its player.
pub(crate) fn play(world: &mut World, sequence: Sequence, owner: Entity, name: &str) -> Entity {
    let movers = vec![None; sequence.tracks.len()];
    let player = SequencePlayer {
        sequence: Arc::new(sequence),
        owner,
        time: 0.0,
        done_to: None,
        paused: false,
        movers,
        voices: Vec::new(),
        cut_to: None,
        line_shown: false,
    };
    world.spawn((Name::new(format!("Sequence: {name}")), player)).id()
}

/// The first object of the level with this name.
fn find(world: &mut World, name: &str) -> Option<Entity> {
    if name.is_empty() {
        return None;
    }
    let mut objects = world.query_filtered::<(Entity, &Name), With<LevelObject>>();
    objects.iter(world).find(|(_, n)| n.as_str() == name).map(|(e, _)| e)
}

/// The object a move track puts: a bone by its id, else an object by its name.
fn find_mover(world: &mut World, sequence: &Sequence, track: usize) -> Option<Entity> {
    let track = &sequence.tracks[track];
    if let Some(id) = track.target_id {
        let mut bones = world.query::<(Entity, &AnimationTarget)>();
        return bones.iter(world).find(|(_, target)| target.id.0.as_u128() == id).map(|(e, _)| e);
    }
    find(world, track.target.last()?)
}

fn player_mut(world: &mut World, player: Entity) -> Option<Mut<'_, SequencePlayer>> {
    world.get_mut::<SequencePlayer>(player)
}

/// Puts the objects its tracks move where they are at `time`.
fn put_movers(world: &mut World, player: Entity, time: f32) {
    let Some(sequence) = world.get::<SequencePlayer>(player).map(|p| p.sequence.clone()) else { return };
    for track in 0..sequence.tracks.len() {
        let known = world.get::<SequencePlayer>(player).and_then(|p| p.movers[track]);
        let mover = match known.filter(|e| world.get_entity(*e).is_ok()) {
            Some(mover) => Some(mover),
            None => {
                let found = find_mover(world, &sequence, track);
                if let Some(mut p) = player_mut(world, player) {
                    p.movers[track] = found;
                }
                found
            }
        };
        let (Some(mover), Some(at)) = (mover, sequence.tracks[track].sample(time)) else { continue };
        if let Some(mut transform) = world.get_mut::<Transform>(mover) {
            if *transform != at {
                *transform = at;
            }
        }
    }
}

/// Has the player see through the camera cut to at `time` (blending in over `blend`
/// seconds, if it may), or their own view before the first cut.
fn cut_to(world: &mut World, player: Entity, name: &str, blend: f32) {
    let Some(camera) = find(world, name) else {
        warn!("Sequence: no object {name:?} to cut to");
        return;
    };
    see_through::see_through(world, Some(camera), blend, Ease::InOut);
    if let Some(mut p) = player_mut(world, player) {
        p.cut_to = Some(camera);
    }
}

/// Plays a clip on the model of the object named `object`, `into` seconds in.
fn play_clip(world: &mut World, object: &str, clip: &str, looping: bool, blend: f32, into: f32) {
    let Some(model) = find(world, object).and_then(|object| states::model_of(world, object)) else {
        warn!("Sequence: no animated model on {object:?} to play {clip:?} on");
        return;
    };
    let blend = Duration::from_secs_f32(if blend.is_finite() { blend.max(0.0) } else { 0.0 });
    world.entity_mut(model).insert(PlayAnimation { name: clip.to_owned(), blend, repeat: looping, start: into.max(0.0) });
}

/// Stops the sounds it started, and takes its own line off the screen.
fn hush(world: &mut World, player: Entity) {
    let Some(mut p) = player_mut(world, player) else { return };
    let voices = std::mem::take(&mut p.voices);
    let line_shown = std::mem::take(&mut p.line_shown);
    for voice in voices {
        if let Some(mut voice) = world.get_mut::<Voice>(voice) {
            voice.stop(0.1);
        }
    }
    if line_shown {
        subtitles::tell(world, &Subtitle::default());
    }
}

/// Puts what doesn't wait for keys as it is at `time`: moves, the camera cut (at
/// once), each model's clip.
fn put_as_at(world: &mut World, player: Entity, time: f32) {
    let Some(sequence) = world.get::<SequencePlayer>(player).map(|p| p.sequence.clone()) else { return };
    put_movers(world, player, time);
    if let Some(cut) = sequence.camera_cut_at(time) {
        let camera = cut.camera.clone();
        cut_to(world, player, &camera, 0.0);
    }
    for key in sequence.animations_at(time) {
        play_clip(world, &key.object, &key.clip, key.looping, 0.0, time - key.time);
    }
}

/// Does the keys of `player` from where it got to up to `to` seconds.
fn do_keys(world: &mut World, player: Entity, to: f32) {
    let Some((sequence, done_to)) = world.get::<SequencePlayer>(player).map(|p| (p.sequence.clone(), p.done_to)) else { return };
    let due = |time: f32| done_to.is_none_or(|done| time > done) && time <= to;
    if let Some(cut) = sequence.camera_cuts.iter().filter(|cut| due(cut.time)).max_by(|a, b| a.time.total_cmp(&b.time)) {
        cut_to(world, player, &cut.camera, cut.blend);
    }
    for key in sequence.animations.iter().filter(|key| due(key.time)) {
        play_clip(world, &key.object, &key.clip, key.looping, key.blend, to - key.time);
    }
    for key in sequence.sounds.iter().filter(|key| due(key.time)) {
        let place = if key.object.is_empty() {
            SoundPlace::Everywhere
        } else if let Some(object) = find(world, &key.object) {
            SoundPlace::On(object)
        } else {
            warn!("Sequence: no object {:?} to play {:?} on", key.object, key.sound);
            continue;
        };
        let source = SoundSource { sound: key.sound.clone(), volume: key.volume.max(0.0), group: key.group.clone(), ..default() };
        if let Some(voice) = sound::play_from(world, source, place, to - key.time) {
            if let Some(mut p) = player_mut(world, player) {
                p.voices.push(voice);
            }
        }
    }
    if let Some(key) = sequence.subtitles.iter().filter(|key| due(key.time)).max_by(|a, b| a.time.total_cmp(&b.time)) {
        let seconds = key.seconds - (to - key.time);
        if seconds > 0.0 {
            subtitles::tell(world, &Subtitle { text: key.text.clone(), seconds, ..default() });
            if let Some(mut p) = player_mut(world, player) {
                p.line_shown = true;
            }
        }
    }
    for key in sequence.events.iter().filter(|key| due(key.time)) {
        match find(world, &key.object) {
            Some(to) => world.resource_mut::<ActorEvents>().send(to, player, &key.event),
            None => warn!("Sequence: no object {:?} to send {:?} to", key.object, key.event),
        }
    }
    if let Some(mut p) = player_mut(world, player) {
        p.done_to = Some(to);
        if p.line_shown && sequence.subtitle_at(to).is_none() {
            p.line_shown = false;
        }
    }
}

/// Ends a sequence: its sounds stopped, the view back to the player's own if it cut
/// to a camera (over `blend` seconds), its player gone, and its actor told unless
/// it was stopped.
fn end(world: &mut World, player: Entity, blend: f32, tell: bool) {
    hush(world, player);
    let Some(p) = world.get::<SequencePlayer>(player) else { return };
    let (owner, cut) = (p.owner, p.cut_to);
    if cut.is_some() && see_through::seen_through(world) == cut {
        see_through::see_through(world, None, blend, Ease::InOut);
    }
    world.despawn(player);
    if tell {
        world.resource_mut::<Finished>().0.push((owner, player));
    }
}

fn run_sequences(world: &mut World) {
    let dt = world.resource::<Time>().delta_secs();
    let mut players = world.query_filtered::<Entity, With<SequencePlayer>>();
    let players: Vec<Entity> = players.iter(world).collect();
    for player in players {
        let Some(p) = world.get::<SequencePlayer>(player) else { continue };
        if p.paused {
            continue;
        }
        let length = p.sequence.length.max(0.0);
        let to = if p.done_to.is_some() { (p.time + dt).min(length) } else { p.time };
        do_keys(world, player, to);
        put_movers(world, player, to);
        let Some(mut p) = player_mut(world, player) else { continue };
        p.time = to;
        let blend = p.sequence.blend_out;
        if to >= length {
            end(world, player, blend, true);
        }
    }
    let finished = std::mem::take(&mut world.resource_mut::<Finished>().0);
    for (owner, player) in finished {
        call_actor(world, owner, Call::SequenceFinished(player));
    }
}

fn end_all(world: &mut World) {
    let mut players = world.query_filtered::<Entity, With<SequencePlayer>>();
    let players: Vec<Entity> = players.iter(world).collect();
    for player in players {
        world.despawn(player);
    }
    world.resource_mut::<Finished>().0.clear();
}

impl SequencesGroup<'_, '_> {
    /// Plays the sequence of `file` (a sequence's file of `assets/`, best a field of
    /// the class) from its start, from this frame: its camera cuts, moves, clips,
    /// sounds, subtitle lines and events, each at its time, going with the game's time.
    /// Gives its player, for the others; this actor is told as it ends
    /// (`on_sequence_finished`). Nothing (and said in the log) if the file can't be
    /// read. Unreal: `ULevelSequencePlayer::CreateLevelSequencePlayer`, then `Play`.
    pub fn play(self, file: &str) -> Option<Entity> {
        match read(file) {
            Ok(sequence) => Some(play(self.ctx.ecs, sequence, self.ctx.entity, file)),
            Err(why) => {
                warn!("Sequence: {why}");
                None
            }
        }
    }

    /// Holds a sequence where it is: nothing more of it is done until it goes on
    /// (`resume`). The sounds it started play on. Unreal: `UMovieSceneSequencePlayer::Pause`.
    pub fn pause(self, player: Entity) {
        if let Some(mut p) = player_mut(self.ctx.ecs, player) {
            p.paused = true;
        }
    }

    /// Has a paused sequence go on from where it is. Unreal: `Play` on a paused one.
    pub fn resume(self, player: Entity) {
        if let Some(mut p) = player_mut(self.ctx.ecs, player) {
            p.paused = false;
        }
    }

    /// Ends a sequence where it got to: what it moved stays there, its sounds stop,
    /// the view is the player's own again at once if it cut to a camera, and its player
    /// is gone. Its actor isn't told it finished. Unreal: `UMovieSceneSequencePlayer::Stop`.
    pub fn stop(self, player: Entity) {
        if self.ctx.ecs.get::<SequencePlayer>(player).is_some() {
            end(self.ctx.ecs, player, 0.0, false);
        }
    }

    /// Skips the rest of a sequence (a cutscene the player skips): what it moves and
    /// the clips it plays are put as they are at its end, at once, its sounds stop and
    /// their lines are taken off, the view is the player's own again at once, and its
    /// actor is told it finished, in this frame's sequence step (after `on_tick`).
    /// The sounds, lines and events it skips over aren't done. Unreal:
    /// `UMovieSceneSequencePlayer::GoToEndAndStop`.
    pub fn skip_to_end(self, player: Entity) {
        let world = &mut *self.ctx.ecs;
        let Some(length) = world.get::<SequencePlayer>(player).map(|p| p.sequence.length.max(0.0)) else { return };
        put_as_at(world, player, length);
        end(world, player, 0.0, true);
    }

    /// Jumps a sequence to `seconds` from its start (within its length): moves, the
    /// camera cut and each model's clip are put as they are there, and it goes on
    /// from there (or waits there, paused). Its sounds playing stop; the sounds, lines
    /// and events it jumps over aren't done. Unreal:
    /// `UMovieSceneSequencePlayer::SetPlaybackPosition` with `Jump`.
    pub fn set_time(self, player: Entity, seconds: f32) {
        let world = &mut *self.ctx.ecs;
        let Some(length) = world.get::<SequencePlayer>(player).map(|p| p.sequence.length.max(0.0)) else { return };
        let to = if seconds.is_finite() { seconds.clamp(0.0, length) } else { 0.0 };
        hush(world, player);
        put_as_at(world, player, to);
        if let Some(mut p) = player_mut(world, player) {
            (p.time, p.done_to) = (to, Some(to));
        }
    }

    /// Seconds from a sequence's start to where it is; 0 if it isn't playing (ended,
    /// or never was). Unreal: `UMovieSceneSequencePlayer::GetCurrentTime`.
    pub fn time(self, player: Entity) -> f32 {
        self.ctx.ecs.get::<SequencePlayer>(player).map_or(0.0, |p| p.time)
    }

    /// How long a sequence is, in seconds; 0 if it isn't playing. Unreal:
    /// `UMovieSceneSequencePlayer::GetDuration`.
    pub fn length(self, player: Entity) -> f32 {
        self.ctx.ecs.get::<SequencePlayer>(player).map_or(0.0, |p| p.sequence.length.max(0.0))
    }

    /// Whether a sequence plays: started and not ended, nor paused. Unreal:
    /// `UMovieSceneSequencePlayer::IsPlaying`.
    pub fn is_playing(self, player: Entity) -> bool {
        self.ctx.ecs.get::<SequencePlayer>(player).is_some_and(|p| !p.paused)
    }

    /// Whether a sequence is paused (`pause`). Unreal: `UMovieSceneSequencePlayer::IsPaused`.
    pub fn is_paused(self, player: Entity) -> bool {
        self.ctx.ecs.get::<SequencePlayer>(player).is_some_and(|p| p.paused)
    }
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields, Subtitle},
        anim::sequence::{CameraCut, EventKey, SoundKey, SubtitleKey, TransformKey, TransformTrack, Interp},
        cctv::SecurityCamera,
        import::SubtitleLine,
        level::{spawn_object, LevelObjectData, ObjectKind},
        sound::{SoundData, SoundFile},
        testing::{floor, player_camera, stop, test_app_with},
    };

    /// Runs the app's frames of a tenth of a second for `seconds`.
    fn tenths(app: &mut App, seconds: f32) {
        for _ in 0..(seconds * 10.0).round() as u32 {
            app.update();
        }
    }

    /// Plays sequences and writes down what it's told.
    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Director {
        #[serde(skip)]
        finished: Vec<Entity>,
        #[serde(skip)]
        lines: Vec<Subtitle>,
        #[serde(skip)]
        events: Vec<(String, Entity)>,
    }

    impl Actor for Director {
        const TICKS: bool = false;
        fn on_sequence_finished(&mut self, _: &mut ActorContext, player: Entity) {
            self.finished.push(player);
        }
        fn on_subtitle(&mut self, _: &mut ActorContext, line: &Subtitle) {
            self.lines.push(line.clone());
        }
        fn on_event(&mut self, _: &mut ActorContext, name: &str, from: Entity) {
            self.events.push((name.to_owned(), from));
        }
    }

    struct Scene {
        app: App,
        director: Entity,
        lamp: Entity,
        boxed: Entity,
        shot: Entity,
    }

    fn scene() -> Scene {
        let mut app = test_app_with(10.0, |app: &mut App| {
            app.add_actor::<Director>();
        });
        spawn_object(app.world_mut(), &floor());
        spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        app.world_mut().spawn(player_camera());
        let class = |name: &str| LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Director"));
        let director = spawn_object(app.world_mut(), &class("Director"));
        let lamp = spawn_object(app.world_mut(), &class("Lamp"));
        let boxed = spawn_object(app.world_mut(), &LevelObjectData::new("Box", Transform::IDENTITY, ObjectKind::Empty));
        let shot_at = Transform::from_xyz(0.0, 2.0, 6.0);
        let shot = spawn_object(app.world_mut(), &LevelObjectData::new("Shot", shot_at, ObjectKind::Camera(SecurityCamera::default())));
        tenths(&mut app, 0.2);
        Scene { app, director, lamp, boxed, shot }
    }

    /// One second: the box moved 2 m along x, a cut to the shot, a line at 0.2 s and
    /// the lamp pinged at 0.5 s.
    fn cutscene() -> Sequence {
        let key = |time: f32, x: f32| TransformKey::from_transform(time, &Transform::from_xyz(x, 0.0, 0.0), Interp::Linear);
        Sequence {
            length: 1.0,
            tracks: vec![TransformTrack { target: vec!["Box".into()], target_id: None, keys: vec![key(0.0, 0.0), key(1.0, 2.0)] }],
            camera_cuts: vec![CameraCut { time: 0.0, camera: "Shot".into(), blend: 0.0 }],
            subtitles: vec![SubtitleKey { time: 0.2, text: "It's late.".into(), seconds: 0.3 }],
            events: vec![EventKey { time: 0.5, object: "Lamp".into(), event: "ping".into() }],
            ..default()
        }
    }

    fn ctx(scene: &mut Scene) -> ActorContext<'_> {
        ActorContext { ecs: scene.app.world_mut(), entity: scene.director }
    }

    fn x_of(scene: &Scene, object: Entity) -> f32 {
        scene.app.world().get::<Transform>(object).unwrap().translation.x
    }

    fn director(app: &mut App, of: Entity) -> Mut<'_, Director> {
        app.world_mut().get_mut::<Director>(of).unwrap()
    }

    #[test]
    fn a_sequence_moves_cuts_tells_and_ends() {
        let mut scene = scene();
        let player = play(scene.app.world_mut(), cutscene(), scene.director, "cutscene");
        scene.app.update();
        assert_eq!(see_through::seen_through(scene.app.world()), Some(scene.shot), "cut to at once");
        assert!(ctx(&mut scene).sequences().is_playing(player));
        assert_eq!(ctx(&mut scene).sequences().length(player), 1.0);
        tenths(&mut scene.app, 0.55);
        let at = ctx(&mut scene).sequences().time(player);
        assert!((0.5..0.8).contains(&at), "{at}");
        assert!((x_of(&scene, scene.boxed) - at * 2.0).abs() < 1e-4, "moved with it");
        let lines = std::mem::take(&mut director(&mut scene.app, scene.director).lines);
        assert_eq!(lines, vec![Subtitle { text: "It's late.".into(), seconds: 0.3, ..default() }]);
        assert_eq!(std::mem::take(&mut director(&mut scene.app, scene.lamp).events), vec![("ping".to_owned(), player)], "from its player");
        assert_eq!(director(&mut scene.app, scene.lamp).lines.len(), 1, "every class is told a line");

        tenths(&mut scene.app, 0.5);
        assert_eq!(director(&mut scene.app, scene.director).finished, vec![player], "told at its end");
        assert!(director(&mut scene.app, scene.lamp).finished.is_empty(), "only the actor that played it");
        assert!((x_of(&scene, scene.boxed) - 2.0).abs() < 1e-4, "kept where it ended");
        assert_eq!(see_through::seen_through(scene.app.world()), None, "the player's own view");
        assert!(scene.app.world().get_entity(player).is_err() && !ctx(&mut scene).sequences().is_playing(player));
        assert_eq!(ctx(&mut scene).sequences().time(player), 0.0);
        assert!(ctx(&mut scene).sequences().play("sequences/none such.ron").is_none(), "no file");
    }

    #[test]
    fn a_skipped_sequence_ends_as_at_its_end_and_a_stopped_one_where_it_got_to() {
        let mut scene = scene();
        let player = play(scene.app.world_mut(), cutscene(), scene.director, "cutscene");
        tenths(&mut scene.app, 0.3);
        ctx(&mut scene).sequences().skip_to_end(player);
        assert!((x_of(&scene, scene.boxed) - 2.0).abs() < 1e-4, "at once");
        assert_eq!(see_through::seen_through(scene.app.world()), None);
        assert!(!ctx(&mut scene).sequences().is_playing(player));
        scene.app.update();
        assert_eq!(director(&mut scene.app, scene.director).finished, vec![player], "told");
        let lines = std::mem::take(&mut director(&mut scene.app, scene.director).lines);
        assert_eq!(lines.last(), Some(&Subtitle::default()), "its line taken off: {lines:?}");
        tenths(&mut scene.app, 0.5);
        assert!(director(&mut scene.app, scene.lamp).events.is_empty(), "what it skipped over isn't done");

        let player = play(scene.app.world_mut(), cutscene(), scene.director, "cutscene");
        tenths(&mut scene.app, 0.3);
        ctx(&mut scene).sequences().stop(player);
        let x = x_of(&scene, scene.boxed);
        assert!((0.4..0.8).contains(&x), "where it got to: {x}");
        assert_eq!(see_through::seen_through(scene.app.world()), None, "back at once");
        tenths(&mut scene.app, 1.0);
        assert_eq!(director(&mut scene.app, scene.director).finished.len(), 1, "a stopped one isn't told");
        assert_eq!(x_of(&scene, scene.boxed), x);
    }

    #[test]
    fn a_sequence_pauses_and_jumps() {
        let mut scene = scene();
        let player = play(scene.app.world_mut(), cutscene(), scene.director, "cutscene");
        tenths(&mut scene.app, 0.3);
        ctx(&mut scene).sequences().pause(player);
        let at = ctx(&mut scene).sequences().time(player);
        tenths(&mut scene.app, 0.5);
        assert_eq!(ctx(&mut scene).sequences().time(player), at, "held");
        assert!(ctx(&mut scene).sequences().is_paused(player) && !ctx(&mut scene).sequences().is_playing(player));
        ctx(&mut scene).sequences().set_time(player, 0.75);
        assert!((x_of(&scene, scene.boxed) - 1.5).abs() < 1e-4, "put there at once, paused");
        ctx(&mut scene).sequences().resume(player);
        tenths(&mut scene.app, 0.15);
        assert!(director(&mut scene.app, scene.lamp).events.is_empty(), "jumped over");
        ctx(&mut scene).sequences().set_time(player, f32::NAN);
        assert_eq!(ctx(&mut scene).sequences().time(player), 0.0, "not a time: its start");
        stop(&mut scene.app);
        assert!(scene.app.world().get_entity(player).is_err(), "over with play");
    }

    #[test]
    fn a_sequences_voice_line_tells_its_lines_and_stops_with_it() {
        let mut scene = scene();
        use kira::{sound::static_sound::{StaticSoundData, StaticSoundSettings}, Frame};
        let data = StaticSoundData { sample_rate: 1000, frames: vec![Frame::ZERO; 3000].into(), settings: StaticSoundSettings::default(), slice: None };
        let lines = vec![SubtitleLine { time: 0.0, text: "Listen.".into() }];
        let file = SoundFile::from(SoundData::Decoded(data)).with_subtitles(lines);
        let handle: Handle<SoundFile> = scene.app.world().resource::<AssetServer>().load("voice.wav");
        scene.app.world_mut().resource_mut::<Assets<SoundFile>>().insert(&handle, file);
        scene.app.world_mut().spawn(Keep(handle));
        let mut sequence = cutscene();
        sequence.sounds = vec![SoundKey { time: 0.1, sound: "voice.wav".into(), object: "Lamp".into(), ..default() }];
        sequence.subtitles.clear();
        let player = play(scene.app.world_mut(), sequence, scene.director, "voice");
        tenths(&mut scene.app, 0.35);
        let lines = std::mem::take(&mut director(&mut scene.app, scene.director).lines);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!((lines[0].text.as_str(), lines[0].speaker), ("Listen.", Some(scene.lamp)));
        let voice = lines[0].voice.unwrap();
        ctx(&mut scene).sequences().skip_to_end(player);
        assert!(scene.app.world().get::<Voice>(voice).is_none_or(Voice::is_stopping), "stopped with it");
        tenths(&mut scene.app, 0.3);
        let lines = std::mem::take(&mut director(&mut scene.app, scene.director).lines);
        assert_eq!(lines, vec![Subtitle { voice: Some(voice), speaker: Some(scene.lamp), ..default() }], "taken off");
    }

    #[derive(Component)]
    struct Keep(#[allow(dead_code)] Handle<SoundFile>);
}
