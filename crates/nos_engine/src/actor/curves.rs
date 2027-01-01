//! Curve assets for game code: every `.curve.ron` of `assets/` ([`Curve`]) read as
//! play starts, and read along by name with [`CurvesGroup::value`] (C++
//! `curves.value(curve, time)`), `colour` and `vector`. As Unreal's
//! `UCurveFloat::GetFloatValue`, `UCurveLinearColor::GetLinearColorValue` and
//! `UCurveVector::GetVectorValue`, Unity's `AnimationCurve.Evaluate`, Godot's
//! `Curve.sample`.
//!
//! - Read from where the data assets are ([`DataAssets::folder`]), or from the text a
//!   tool gave instead ([`DataAssets::read_instead`]); let go at Stop.
//! - One changed while playing (its file, where files are watched, or a tool calling
//!   [`read_curve_again`]) is read again at once.
//! - A curve is found by its path in `assets/` or only its name, in any case for the
//!   ending, as a data table is.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;

use super::{
    data::{ends_in, files_under, name_without, DataFile},
    group::CurvesGroup,
    ActorContext, DataAssets,
};
use crate::curve::{Curve, CurveKind, CURVE_EXTENSION};

/// The curves read for this play, by their path in `assets/` (with `/`s); none while
/// editing.
#[derive(Resource, Default)]
pub struct Curves {
    loaded: BTreeMap<String, Curve>,
    /// Keeps Bevy telling when one of the files changes, where files are watched.
    watched: Vec<Handle<DataFile>>,
}

impl Curves {
    /// The curve at `path`, read for this play: for a Bevy system, which has no
    /// [`ActorContext`]; classes ask [`CurvesGroup`].
    pub fn get(&self, path: &str) -> Option<&Curve> {
        self.loaded.get(path)
    }
}

/// Reads every curve, as play starts: from its file, or from the text a tool gave
/// instead ([`DataAssets::read_instead`]).
pub(crate) fn read_all(world: &mut World) {
    world.resource_scope(|world, mut curves: Mut<Curves>| {
        curves.loaded.clear();
        let Some(assets) = world.get_resource::<DataAssets>() else { return };
        let folder = assets.folder();
        let instead = assets.read_instead_of_files();
        let given = instead.keys().filter(|path| ends_in(path, CURVE_EXTENSION)).cloned();
        let paths: BTreeSet<String> = files_under(&folder, CURVE_EXTENSION).into_iter().chain(given).collect();
        for path in paths {
            let read = match instead.get(&path) {
                Some(text) => Curve::from_text(text).map_err(|why| format!("{path}: {why}")),
                None => Curve::load(&folder.join(&path)),
            };
            match read {
                Ok(curve) => {
                    curves.loaded.insert(path, curve);
                }
                Err(why) => error!("Curve left out, it can't be read: {why}"),
            }
        }
        let Some(server) = world.get_resource::<AssetServer>().filter(|server| server.watching_for_changes()) else { return };
        curves.watched = curves.loaded.keys().filter(|path| folder.join(path).is_file()).map(|path| server.load(std::path::PathBuf::from(path))).collect();
    });
}

/// Gives the curve at `path` (in `assets/`), changed while playing, the keys its file's
/// `text` says now; nothing while editing, or for a curve play didn't start with (it's
/// read at the next Play). Text that can't be read leaves it as it was, said in the
/// log. For tools that change curves while playing, as
/// [`read_table_again`](super::read_table_again) is for tables; files changed outside
/// are read again by themselves where files are watched (the editor). Unreal: a curve
/// asset changed in the Curve Editor during Play.
pub fn read_curve_again(world: &mut World, path: &str, text: &str) {
    let Some(mut curves) = world.get_resource_mut::<Curves>() else { return };
    let Some(curve) = curves.loaded.get_mut(path) else { return };
    match Curve::from_text(text) {
        Ok(now) => {
            *curve = now;
            info!("Curve {path} read again");
        }
        Err(why) => error!("Curve {path} can't be read as it is now, and stays as it was: {why}"),
    }
}

/// After the last `on_end`.
pub(crate) fn let_go(mut curves: ResMut<Curves>) {
    curves.loaded.clear();
    curves.watched.clear();
}

/// The curve `name` says (its path in `assets/`, or its file's name without
/// `.curve.ron`), if it's of the kind `kind`; none, said in the log after `said` (the
/// function asked), if there's no such curve or it's of another kind. Of several of one
/// name the first by path, said too.
fn find<'a>(ctx: &'a mut ActorContext, name: &str, kind: Option<CurveKind>, said: &str) -> Option<&'a Curve> {
    let name = name.trim().replace('\\', "/");
    let found: Vec<String> = match ctx.ecs.get_resource::<Curves>() {
        Some(curves) if curves.loaded.contains_key(&name) => vec![name.clone()],
        Some(curves) => curves.loaded.keys().filter(|path| name_without(path, CURVE_EXTENSION) == name).cloned().collect(),
        None => Vec::new(),
    };
    let is = found.first().and_then(|path| ctx.ecs.get_resource::<Curves>()?.loaded.get(path)).map(|curve| curve.kind);
    // What's wrong, and whether the curve is read all the same.
    let problem = match (found.len(), is) {
        _ if name.is_empty() => Some((format!("{said}: no curve given"), false)),
        (0, _) | (_, None) => Some((format!("{said}: there's no curve called \"{name}\""), false)),
        (_, Some(is)) if kind.is_some_and(|kind| kind != is) => {
            let (is, read) = match is {
                CurveKind::Number => ("number", "curves.value"),
                CurveKind::Vector => ("vector", "curves.vector"),
                CurveKind::Colour => ("colour", "curves.colour"),
            };
            Some((format!("{said}: {} is a {is} curve: read it with {read}", found[0]), false))
        }
        (1, _) => None,
        (n, _) => Some((format!("{said}: {n} curves are called \"{name}\": the first is used, {}", found[0]), true)),
    };
    if let Some((problem, read_all_the_same)) = problem {
        ctx.log().warning(&problem);
        if !read_all_the_same {
            return None;
        }
    }
    ctx.ecs.get_resource::<Curves>()?.loaded.get(&found[0])
}

impl CurvesGroup<'_, '_> {
    /// The value of the number curve `curve` at `time`: a `.curve.ron` of `assets/` by
    /// its path there ("Data/Flicker.curve.ron", best a class's field of
    /// `AssetKind::Curve`) or only its name ("Flicker"), its time in whatever the curve
    /// is drawn in (seconds, hours, a share from 0 to 1). Before its first key and after
    /// its last as it says (held, straight on, repeated). None, and a warning in the
    /// log, if there's no such curve or it isn't a number curve; of several of one name,
    /// the first by path (and a warning). Unreal: `UCurveFloat::GetFloatValue`; Unity:
    /// `AnimationCurve.Evaluate`; Godot: `Curve.sample`.
    pub fn value(self, curve: &str, time: f32) -> Option<f32> {
        find(self.ctx, curve, Some(CurveKind::Number), "curves.value").map(|curve| curve.values_at(time)[0])
    }

    /// The colour of the colour curve `curve` at `time`, as [`value`](Self::value):
    /// each of R, G, B and A its own keys, as a colour picker shows them (sRGB), A 1
    /// where it has none. Unreal: `UCurveLinearColor::GetLinearColorValue`; Unity: a
    /// `Gradient`'s `Evaluate`; Godot: `Gradient.sample`.
    pub fn colour(self, curve: &str, time: f32) -> Option<Color> {
        let parts = find(self.ctx, curve, Some(CurveKind::Colour), "curves.colour")?.values_at(time);
        Some(Color::srgba(parts[0], parts[1], parts[2], parts[3]))
    }

    /// The vector of the vector curve `curve` at `time`, as [`value`](Self::value):
    /// each of X, Y and Z its own keys. Unreal: `UCurveVector::GetVectorValue`.
    pub fn vector(self, curve: &str, time: f32) -> Option<Vec3> {
        let parts = find(self.ctx, curve, Some(CurveKind::Vector), "curves.vector")?.values_at(time);
        Some(Vec3::new(parts[0], parts[1], parts[2]))
    }

    /// The time of the first key of the curve `curve` (of any kind) and of its last, of
    /// all its parts: how long it takes to play through once. None if it has no keys;
    /// none, and a warning, if there's no such curve. Unreal: `UCurveBase::GetTimeRange`.
    pub fn time_range(self, curve: &str) -> Option<(f32, f32)> {
        find(self.ctx, curve, None, "curves.time_range")?.time_range()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::{Actor, ActorAppExt, ActorData, ClassFields},
        level::{spawn_object, LevelObjectData, ObjectKind},
        testing::{run, stop, test_app},
    };
    use serde::{Deserialize, Serialize};

    /// What [`Reader`] read.
    #[derive(Resource, Default)]
    struct Log(Vec<String>);

    #[derive(Component, Default, Serialize, Deserialize, ClassFields)]
    #[serde(default)]
    struct Reader {
        curve: String,
    }

    impl Actor for Reader {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            let number = ctx.curves().value(&self.curve, 0.5);
            let colour = ctx.curves().colour("Fade", 1.0).map(|c| c.to_srgba());
            let vector = ctx.curves().vector("Sway", 3.0);
            let wrong = (ctx.curves().colour(&self.curve, 0.0), ctx.curves().value("Nowhere", 0.0), ctx.curves().value("", 0.0));
            let range = ctx.curves().time_range("Fade");
            let said = format!("{number:?} {colour:?} {vector:?} {wrong:?} {range:?}");
            ctx.ecs.resource_mut::<Log>().0.push(said);
        }

        fn on_tick(&mut self, ctx: &mut ActorContext, _: f32) {
            let now = ctx.curves().value("Lamp", 0.5);
            ctx.ecs.resource_mut::<Log>().0.push(format!("{now:?}"));
        }
    }

    /// Curves read by path and by name as play starts, each of its own kind; none (said
    /// in the log) for one that isn't there or of another kind; read again when changed
    /// while playing; gone after Stop.
    #[test]
    fn curves_are_read_by_name_each_by_its_own_kind_and_again_when_changed() {
        let folder = std::env::temp_dir().join(format!("nos_curves_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("Data/Lamps")).unwrap();
        let lamp = "(kind: Number, channels: [(keys: [(time: 0.0, value: 0.0, interpolation: Linear), (time: 1.0, value: 2.0)])])";
        std::fs::write(folder.join("Data/Lamps/Lamp.curve.ron"), lamp).unwrap();
        let fade = "(kind: Colour, channels: [(keys: [(time: 0.0, value: 1.0, interpolation: Linear), (time: 2.0, value: 0.0)]), (), (keys: [(time: 0.0, value: 0.25)])])";
        std::fs::write(folder.join("Fade.CURVE.ron"), fade).unwrap();
        std::fs::write(folder.join("Data/Sway.curve.ron"), "(kind: Vector, channels: [(), (keys: [(time: 0.0, value: 1.0, interpolation: Linear), (time: 1.0, value: 2.0)], after: RepeatOffset)])").unwrap();
        std::fs::write(folder.join("Data/Broken.curve.ron"), "(kind: Number, keys: [])").unwrap();

        let mut app = test_app(60.0);
        app.init_resource::<Log>().add_actor::<Reader>();
        app.world_mut().resource_mut::<DataAssets>().read_from(&folder);
        let mut fields = ActorData::new("Reader");
        fields.set("curve", r#""Data/Lamps/Lamp.curve.ron""#).unwrap();
        let reader = LevelObjectData::new("Reader", Transform::IDENTITY, ObjectKind::Empty).with_actor(fields);
        spawn_object(app.world_mut(), &reader);
        run(&mut app, 0.05);
        let log = app.world().resource::<Log>().0.clone();
        let colour = Srgba::new(0.5, 0.0, 0.25, 1.0);
        assert_eq!(log[0], format!("Some(1.0) Some({colour:?}) Some(Vec3(0.0, 4.0, 0.0)) (None, None, None) Some((0.0, 2.0))"));
        assert_eq!(log[1], "Some(1.0)", "by its name too");
        let loaded: Vec<&String> = app.world().resource::<Curves>().loaded.keys().collect();
        assert_eq!(loaded, ["Data/Lamps/Lamp.curve.ron", "Data/Sway.curve.ron", "Fade.CURVE.ron"], "one that can't be read left out");

        read_curve_again(app.world_mut(), "Data/Lamps/Lamp.curve.ron", "(kind: Number, channels: [(keys: [(time: 0.0, value: 7.0)])])");
        read_curve_again(app.world_mut(), "Data/Sway.curve.ron", "(not a curve)");
        run(&mut app, 0.02);
        assert_eq!(app.world().resource::<Log>().0.last().unwrap(), "Some(7.0)", "read again at once");
        assert!(app.world().resource::<Curves>().get("Data/Sway.curve.ron").is_some(), "one that can't be read now stays as it was");
        stop(&mut app);
        assert!(app.world().resource::<Curves>().loaded.is_empty(), "let go at Stop");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
