//! Animation.
//!
//! * [`AnimatedModel`] – spawn a skinned glTF (Blender or Mixamo-converted),
//!   every animation in the file becomes a named clip in an
//!   [`AnimationLibrary`]. Play clips with [`PlayAnimation`].
//! * [`events`] – names on moments of a clip, told to the object's class as it
//!   plays.
//! * [`states`] – animation states: which clips a model plays, chosen by values game
//!   code sets, with blends (Unreal's Animation Blueprint state machine).
//! * [`sequence`] – a keyframe sequencer (UE "Level Sequence" style): object
//!   and bone transform tracks, saved as RON, convertible to an
//!   `AnimationClip`.
//! * [`SkeletonBakeJob`] – "bake to control rig": samples a playing clip
//!   frame by frame into a [`sequence::Sequence`] with one track per bone,
//!   so it can be hand-edited on the timeline.

mod clips;
pub mod events;
pub mod sequence;
pub mod states;

pub(crate) use clips::clips_in;
pub use clips::{ClipFacts, ClipPlay};

use std::{collections::HashMap, time::Duration};

use bevy::{
    animation::{AnimationTarget, RepeatAnimation},
    gltf::Gltf,
    prelude::*,
};

use sequence::{ActiveSequence, Sequence};

pub struct AnimPlugin;

impl Plugin for AnimPlugin {
    fn build(&self, app: &mut App) {
        events::build(app);
        states::build(app);
        app.add_systems(PostUpdate, states::play_states.before(events::tell_events).before(bevy::animation::advance_animations));
        sequence::build(app);
        app.add_systems(
            Update,
            (
                instantiate_animated_models,
                attach_animation_players,
                handle_play_requests,
                run_skeleton_bake_job,
                sequence::drive_active_sequence,
            )
                .chain(),
        );
    }
}

/// Spawn with a glTF handle; the scene and its animations are set up for you.
#[derive(Component, Clone, Debug)]
pub struct AnimatedModel {
    pub gltf: Handle<Gltf>,
    /// Clip to loop once loaded (defaults to the first clip alphabetically).
    pub autoplay: Option<String>,
}

impl AnimatedModel {
    pub fn new(gltf: Handle<Gltf>) -> Self {
        Self {
            gltf,
            autoplay: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ClipEntry {
    pub node: AnimationNodeIndex,
    pub clip: Handle<AnimationClip>,
}

/// Inserted on the [`AnimatedModel`] root once the glTF is loaded.
#[derive(Component, Clone, Debug)]
pub struct AnimationLibrary {
    pub graph: Handle<AnimationGraph>,
    pub clips: HashMap<String, ClipEntry>,
    /// The entity holding the `AnimationPlayer` (set once the scene spawned).
    pub player: Option<Entity>,
}

impl AnimationLibrary {
    /// The clips of `gltf`, ready to be played.
    pub(crate) fn of(gltf: &Gltf, graphs: &mut Assets<AnimationGraph>) -> Self {
        let mut named: Vec<(String, Handle<AnimationClip>)> = gltf
            .named_animations
            .iter()
            .map(|(name, clip)| (name.to_string(), clip.clone()))
            .collect();
        if named.is_empty() {
            named = gltf
                .animations
                .iter()
                .enumerate()
                .map(|(i, clip)| (format!("Anim{i}"), clip.clone()))
                .collect();
        }
        named.sort_by(|a, b| a.0.cmp(&b.0));

        let mut graph = AnimationGraph::new();
        let mut clips = HashMap::new();
        for (name, clip) in named {
            let node = graph.add_clip(clip.clone(), 1.0, graph.root);
            clips.insert(name, ClipEntry { node, clip });
        }
        Self { graph: graphs.add(graph), clips, player: None }
    }

    /// The clip `model` plays as it comes: its [`AnimatedModel::autoplay`], or the first.
    fn starts_with(&self, model: &AnimatedModel) -> Option<&ClipEntry> {
        self.clips.get(&model.autoplay.clone().or_else(|| self.clip_names().into_iter().next())?)
    }

    pub fn clip_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.clips.keys().cloned().collect();
        names.sort();
        names
    }

    /// The clip it plays now and where it is in it, for the model built anew.
    pub(crate) fn playing(&self, players: &Query<&AnimationPlayer>) -> Option<GoingOn> {
        self.playing_on(players.get(self.player?).ok()?)
    }

    /// The clip `player` (its player) plays now and where it is in it.
    pub(crate) fn playing_on(&self, player: &AnimationPlayer) -> Option<GoingOn> {
        // (Two while one fades into the other: the one that started last.)
        let newest = player.playing_animations().min_by(|(_, a), (_, b)| a.elapsed().total_cmp(&b.elapsed()));
        let (node, active) = newest?;
        let name = self.clips.iter().find(|(_, clip)| clip.node == *node)?.0.clone();
        Some(GoingOn { name, at: active.seek_time(), repeat: active.repeat_mode(), speed: active.speed(), paused: active.is_paused() })
    }
}

/// On a model whose file was read again: what it was playing, to go on with.
#[derive(Component, Clone, Debug)]
pub(crate) struct GoingOn {
    name: String,
    at: f32,
    repeat: RepeatAnimation,
    speed: f32,
    paused: bool,
}

/// Insert on an [`AnimatedModel`] root to cross-fade to a clip.
#[derive(Component, Clone, Debug)]
pub struct PlayAnimation {
    pub name: String,
    pub blend: Duration,
    pub repeat: bool,
    /// Seconds into the clip to start from (a sequence jumped into its middle); 0
    /// plays it as it comes.
    pub start: f32,
}

impl PlayAnimation {
    pub fn looping(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            blend: Duration::from_millis(200),
            repeat: true,
            start: 0.0,
        }
    }
}

fn instantiate_animated_models(
    mut commands: Commands,
    models: Query<(Entity, &AnimatedModel), Without<AnimationLibrary>>,
    gltfs: Res<Assets<Gltf>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
) {
    for (entity, model) in &models {
        let Some(gltf) = gltfs.get(&model.gltf) else {
            continue; // still loading
        };
        let Some(scene) = gltf
            .default_scene
            .clone()
            .or_else(|| gltf.scenes.first().cloned())
        else {
            warn!("glTF has no scenes");
            continue;
        };

        commands.entity(entity).insert((SceneRoot(scene), AnimationLibrary::of(gltf, &mut graphs)));
    }
}

fn attach_animation_players(
    mut commands: Commands,
    mut players: Query<(Entity, &mut AnimationPlayer), Added<AnimationPlayer>>,
    parents: Query<&ChildOf>,
    mut libraries: Query<(&mut AnimationLibrary, &AnimatedModel, Option<&GoingOn>, Has<states::StatesPlay>)>,
) {
    for (player_entity, mut player) in &mut players {
        // Walk up to the AnimatedModel root.
        let mut current = player_entity;
        let mut found = None;
        loop {
            if libraries.contains(current) {
                found = Some(current);
                break;
            }
            match parents.get(current) {
                Ok(parent) => current = parent.parent(),
                Err(_) => break,
            }
        }
        let Some(root) = found else { continue };
        let Ok((mut library, model, going_on, has_states)) = libraries.get_mut(root) else {
            continue;
        };
        library.player = Some(player_entity);
        commands.entity(root).remove::<GoingOn>();

        let mut transitions = AnimationTransitions::new();
        let went_on = going_on.and_then(|going_on| Some((going_on, library.clips.get(&going_on.name)?)));
        if let (Some(gone), None) = (going_on, &went_on) {
            warn!("A model's file has no clip {:?} any more, which it was playing", gone.name);
        }
        if let Some((going_on, entry)) = went_on {
            let active = transitions.play(&mut player, entry.node, Duration::ZERO);
            active.set_repeat(going_on.repeat).set_speed(going_on.speed).seek_to(going_on.at);
            if going_on.paused {
                active.pause();
            }
        } else if let Some(entry) = library.starts_with(model).filter(|_| !has_states) {
            // (One that plays animation states starts in theirs.)
            transitions.play(&mut player, entry.node, Duration::ZERO).repeat();
        }
        commands
            .entity(player_entity)
            .insert((AnimationGraphHandle(library.graph.clone()), transitions));
    }
}

fn handle_play_requests(
    mut commands: Commands,
    requests: Query<(Entity, &PlayAnimation, &AnimationLibrary, Has<states::StatesPlay>)>,
    mut players: Query<(&mut AnimationPlayer, &mut AnimationTransitions)>,
) {
    for (entity, request, library, has_states) in &requests {
        if has_states {
            // Its animation states choose what it plays.
            warn!("Not playing clip {:?}: the model plays animation states", request.name);
            commands.entity(entity).remove::<PlayAnimation>();
            continue;
        }
        let Some(player_entity) = library.player else {
            continue; // scene not spawned yet, try next frame
        };
        if let (Some(entry), Ok((mut player, mut transitions))) = (
            library.clips.get(&request.name),
            players.get_mut(player_entity),
        ) {
            let active = transitions.play(&mut player, entry.node, request.blend);
            // (Said either way: one that's played again keeps what it had.)
            active.set_repeat(if request.repeat { RepeatAnimation::Forever } else { RepeatAnimation::Never });
            if request.start > 0.0 {
                active.seek_to(request.start);
            }
        } else {
            warn!("No animation clip named {:?}", request.name);
        }
        commands.entity(entity).remove::<PlayAnimation>();
    }
}

// ---------------------------------------------------------------------------
// Bake a clip into an editable sequence ("bake to control rig")
// ---------------------------------------------------------------------------

/// Insert this resource to sample a clip into [`ActiveSequence`], one
/// transform track per bone. Use [`SkeletonBakeJob::start`].
#[derive(Resource, Debug)]
pub struct SkeletonBakeJob {
    pub player: Entity,
    pub node: AnimationNodeIndex,
    pub duration: f32,
    pub fps: f32,
    pub frame: u32,
    pub sequence: Sequence,
    track_of: HashMap<u128, usize>,
}

impl SkeletonBakeJob {
    /// Returns `None` if the model / clip isn't ready.
    pub fn start(
        library: &AnimationLibrary,
        clip_name: &str,
        clips: &Assets<AnimationClip>,
        fps: f32,
    ) -> Option<Self> {
        let player = library.player?;
        let entry = library.clips.get(clip_name)?;
        let duration = clips.get(&entry.clip)?.duration();
        Some(Self {
            player,
            node: entry.node,
            duration,
            fps,
            frame: 0,
            sequence: Sequence {
                name: format!("{clip_name}_baked"),
                length: duration,
                fps,
                ..default()
            },
            track_of: HashMap::new(),
        })
    }
}

fn bone_path(entity: Entity, stop_at: Entity, names: &Query<&Name>, parents: &Query<&ChildOf>) -> Vec<String> {
    let mut path = Vec::new();
    let mut current = entity;
    loop {
        if let Some(name) = names.get(current).ok().filter(|name| !name.is_empty()) {
            path.push(name.as_str().to_owned());
        }
        if current == stop_at {
            break;
        }
        match parents.get(current) {
            Ok(p) => current = p.parent(),
            Err(_) => break,
        }
    }
    path.reverse();
    path
}

#[allow(clippy::too_many_arguments)]
fn run_skeleton_bake_job(
    mut commands: Commands,
    job: Option<ResMut<SkeletonBakeJob>>,
    mut players: Query<&mut AnimationPlayer>,
    targets: Query<(Entity, &AnimationTarget, &Transform)>,
    names: Query<&Name>,
    parents: Query<&ChildOf>,
    mut active: ResMut<ActiveSequence>,
) {
    let Some(mut job) = job else { return };
    let Ok(mut player) = players.get_mut(job.player) else {
        commands.remove_resource::<SkeletonBakeJob>();
        return;
    };

    // Transforms now reflect the seek done last frame (animation is applied
    // in PostUpdate) – record them.
    if job.frame > 0 {
        let t = (job.frame - 1) as f32 / job.fps;
        let job = &mut *job;
        for (entity, target, transform) in &targets {
            if target.player != job.player {
                continue;
            }
            let id = target.id.0.as_u128();
            let index = *job.track_of.entry(id).or_insert_with(|| {
                job.sequence.tracks.push(sequence::TransformTrack {
                    target: bone_path(entity, job.player, &names, &parents),
                    target_id: Some(id),
                    keys: Vec::new(),
                });
                job.sequence.tracks.len() - 1
            });
            job.sequence.tracks[index].set_key(sequence::TransformKey::from_transform(
                t,
                transform,
                sequence::Interp::Linear,
            ));
        }
    }

    let t = job.frame as f32 / job.fps;
    if t > job.duration + 0.5 / job.fps {
        // Done – hand the sequence to the sequencer and stop the clip so
        // the sequence (not the player) drives the bones.
        player.stop_all();
        let mut baked = std::mem::take(&mut job.sequence);
        baked.length = job.duration;
        // (What the sequence before it moved is still to go back.)
        *active = ActiveSequence {
            sequence: baked,
            binding: Some(job.player),
            poses: active.poses,
            before: std::mem::take(&mut active.before),
            ..default()
        };
        active.scrubbed = true;
        info!("Baked clip into {} bone tracks", active.sequence.tracks.len());
        commands.remove_resource::<SkeletonBakeJob>();
        return;
    }

    if !player.is_playing_animation(job.node) {
        player.play(job.node);
    }
    if let Some(anim) = player.animation_mut(job.node) {
        anim.seek_to(t.min(job.duration));
        anim.pause();
    }
    job.frame += 1;
}
