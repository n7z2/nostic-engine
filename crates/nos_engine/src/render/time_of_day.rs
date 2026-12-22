//! Time of day: a [`Sky`] with a [`time`](Sky::time) moves its sun and moon and
//! changes the level's light with them: the sky's colours and stars, the sun
//! of Level Settings (its direction, colour and brightness), the ambient light,
//! the fog and the clouds. Like Unreal's Sun and Sky actor (its Solar Time),
//! or a directional light turned from code with the sky following it. How
//! fast time goes by is the game's (rule 13): nothing here moves the time.
//!
//! What's placed and saved stays as it is: the level's own
//! [`NosEnvironment`] and [`Sky`] are only read, and what they are at that time
//! is worked out next to them ([`DayNow`]), so saving and undo never see it.
//! What draws the light reads [`EnvironmentNow`], which is the level's own,
//! untouched, where no sky has a time.
//!
//! At 12:00 the level's light is as set in Level Settings, shining from the
//! sky's Height and Direction. The sun rises at 6:00 a quarter turn to the left
//! of that Direction and sets at 18:00 to the right of it, its light gone as it
//! touches the horizon; the moon takes its place when both give no light, so
//! nothing jumps.

use bevy::{ecs::system::SystemParam, prelude::*};

use super::{
    sky::{Clouds, Sky},
    NosEnvironment,
};
use crate::level::{LevelObject, ObjectKind};

pub struct TimeOfDayPlugin;

impl Plugin for TimeOfDayPlugin {
    fn build(&self, app: &mut App) {
        // Before everything that draws with it, so all of it is of one time.
        app.init_resource::<DayNow>().add_systems(PreUpdate, work_out_day);
    }
}

/// How high the sun is, as a share of its height at noon, where the day's
/// colours are full; below the horizon as much, the night's (about 16:40 and
/// 19:20). Dawn's and dusk's are in between, at 0.
const FULL_DAY: f32 = 0.35;
/// As [`FULL_DAY`], where the sun's light is as bright as at noon.
const FULL_SUN: f32 = 0.3;
/// How far below the horizon (the same share) the sun gives way to the moon
/// (about 18:35, and 5:25 back).
const MOON_TAKES_OVER: f32 = 0.15;
/// The full moon's light, as a share of the sun's.
const MOONLIGHT: f32 = 0.12;
/// Its colour: blue, as eyes see the night by, not the near white of the disc.
const MOONLIGHT_COLOR: [f32; 3] = [0.5, 0.65, 1.0];
/// The ambient light's share and colour at night and at dusk (by day, 1).
const NIGHT_AMBIENT: (f32, [f32; 3]) = (0.35, [0.6, 0.75, 1.0]);
const DUSK_AMBIENT: (f32, [f32; 3]) = (0.65, [1.0, 0.82, 0.78]);
/// The clouds' and a sky picture's colours at dusk (by day, 1).
const DUSK_CLOUDS: [f32; 3] = [0.95, 0.66, 0.58];

/// A level's light and sky at a time of day.
#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub environment: NosEnvironment,
    pub sky: Sky,
    /// How much of the sun or moon shows, 0 to 1: none as one gives way to the
    /// other.
    pub disc: f32,
    /// What the clouds' colours are multiplied with.
    pub clouds: [f32; 3],
}

/// The level's light and sky at the time its sky has; `None` without one (the
/// level's own are used). Worked out at the start of each frame.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct DayNow(pub Option<Day>);

/// The light, fog and picture settings to draw with: the level's
/// [`NosEnvironment`], or what it is at the sky's time of day ([`DayNow`]).
/// What edits or saves the level uses `NosEnvironment` itself.
#[derive(SystemParam)]
pub struct EnvironmentNow<'w> {
    level: Res<'w, NosEnvironment>,
    day: Option<Res<'w, DayNow>>,
}

impl EnvironmentNow<'_> {
    pub fn is_changed(&self) -> bool {
        self.level.is_changed() || self.day.as_ref().is_some_and(|day| day.is_changed())
    }
}

impl std::ops::Deref for EnvironmentNow<'_> {
    type Target = NosEnvironment;

    fn deref(&self) -> &NosEnvironment {
        self.day.as_ref().and_then(|day| day.0.as_ref()).map_or(&self.level, |day| &day.environment)
    }
}

pub(crate) fn work_out_day(
    objects: Query<(&LevelObject, &InheritedVisibility)>,
    level: Res<NosEnvironment>,
    mut now: ResMut<DayNow>,
) {
    // The sky that's drawn (`sky`).
    let sky = objects.iter().filter(|(_, visible)| visible.get()).find_map(|(object, _)| match &object.0 {
        ObjectKind::Sky(sky) => Some(sky),
        _ => None,
    });
    now.set_if_neq(DayNow(sky.and_then(|sky| Some(day_at(time_of(sky)?, sky, &level)))));
}

/// The time of day a sky has, 0 up to 24. `None` without one, or if it isn't a
/// number (NaN or infinite, written by hand in a level file).
pub fn time_of(sky: &Sky) -> Option<f32> {
    sky.time.filter(|hours| hours.is_finite()).map(within_a_day)
}

/// `hours` within a day: 25.5 is 1.5, -1 is 23.
pub fn within_a_day(hours: f32) -> f32 {
    let hours = hours.rem_euclid(24.0);
    // A hair below 0 rounds up to 24.
    if hours >= 24.0 { 0.0 } else { hours }
}

/// From 0 at `from` to 1 at `to`, without corners.
fn ease(from: f32, to: f32, at: f32) -> f32 {
    let s = ((at - from) / (to - from)).clamp(0.0, 1.0);
    s * s * (3.0 - 2.0 * s)
}

fn mix(a: [f32; 3], b: [f32; 3], s: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s)
}

fn times(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (a[i] * b[i]).clamp(0.0, 1.0))
}

fn share(a: [f32; 3], of: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] / of[i])
}

fn tinted(color: Color, tint: [f32; 3]) -> Color {
    let c = color.to_srgba();
    Color::srgb_from_array(times([c.red, c.green, c.blue], tint))
}

/// Towards the sun at `hours`, for a sun that's towards `noon` at 12:00.
fn to_sun(hours: f32, noon: &Sky) -> Vec3 {
    let turn = ((hours - 12.0) * 15.0).to_radians();
    let noon = Sky { disc_height: noon.disc_height.clamp(0.0, 90.0), ..noon.clone() };
    let west = Sky { disc_height: 0.0, disc_direction: noon.disc_direction + 90.0, ..noon.clone() };
    noon.disc_dir() * turn.cos() + west.disc_dir() * turn.sin()
}

/// What a level's `sky` and light (`level`) are at `hours` (0 to 24).
pub fn day_at(hours: f32, sky: &Sky, level: &NosEnvironment) -> Day {
    let hours = within_a_day(hours);
    // How high the sun is, as a share of noon's: 1 at noon, 0 at 6:00 and
    // 18:00, -1 at midnight.
    let up = ((hours - 12.0) * 15.0).to_radians().cos();
    // Night to dusk to day.
    let (from_night, to_day) = (ease(-FULL_DAY, 0.0, up), ease(0.0, FULL_DAY, up));
    let blend = |night: [f32; 3], dusk: [f32; 3], day: [f32; 3]| mix(mix(night, dusk, from_night), day, to_day);
    let blend_one = |night: f32, dusk: f32, day: f32| blend([night; 3], [dusk; 3], [day; 3])[0];
    let (night, dusk, day) = (Sky::night(), Sky::dusk(), Sky::day());

    let horizon = blend(night.horizon, dusk.horizon, day.horizon);
    let clouds = blend(share(Clouds::default().color, Clouds::day().color), DUSK_CLOUDS, [1.0; 3]);
    let sun = to_sun(hours, sky);
    let is_moon = up < -MOON_TAKES_OVER;
    let disc = if is_moon {
        ease(MOON_TAKES_OVER, FULL_DAY, -up)
    } else {
        ease(-MOON_TAKES_OVER, 0.0, up)
    };
    // The moon is across from the sun: highest at midnight.
    let to_light = if is_moon { -sun } else { sun };
    // Red low down, white (the level's own colour) higher.
    let low_sun = mix(dusk.disc_color, [1.0; 3], ease(0.0, 0.5, up));

    let sky = Sky {
        top: match sky.texture {
            // The picture's own colours, lit by the time.
            Some(_) => times(sky.top, clouds),
            None => blend(night.top, dusk.top, day.top),
        },
        horizon,
        ground: blend(night.ground, dusk.ground, day.ground),
        stars: blend_one(night.stars, dusk.stars, day.stars),
        disc_color: if is_moon { night.disc_color } else { mix(dusk.disc_color, day.disc_color, to_day) },
        disc_glow: if is_moon { night.disc_glow } else { blend_one(dusk.disc_glow, dusk.disc_glow, day.disc_glow) },
        disc_height: to_light.y.clamp(-1.0, 1.0).asin().to_degrees(),
        disc_direction: to_light.x.atan2(-to_light.z).to_degrees(),
        ..sky.clone()
    };
    let (night_ambient, dusk_ambient) = (NIGHT_AMBIENT, DUSK_AMBIENT);
    let environment = NosEnvironment {
        ambient_color: tinted(level.ambient_color, blend(night_ambient.1, dusk_ambient.1, [1.0; 3])),
        ambient_intensity: level.ambient_intensity * blend_one(night_ambient.0, dusk_ambient.0, 1.0),
        sun_direction: -to_light,
        sun_color: if is_moon { Color::srgb_from_array(MOONLIGHT_COLOR) } else { tinted(level.sun_color, low_sun) },
        sun_intensity: level.sun_intensity * if is_moon { MOONLIGHT * disc } else { ease(0.0, FULL_SUN, up) },
        // It moves: never baked, whatever its Directional Light's Mobility.
        sun_mobility: super::LightMobility::Dynamic,
        // As the horizon's changes: the level's own by day; the horizon's
        // itself for a fog that takes its colour from the sky.
        fog_color: if level.fog_colour_from_sky { Color::srgb_from_array(horizon) } else { tinted(level.fog_color, share(horizon, day.horizon)) },
        ..level.clone()
    };
    Day { environment, sky, disc, clouds }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        level::{spawn_object, LevelObjectData},
        testing::test_app_with,
    };

    fn at(hours: f32) -> Day {
        day_at(hours, &Sky { disc_direction: 180.0, disc_height: 40.0, ..Sky::night() }, &NosEnvironment::default())
    }

    #[test]
    fn noon_is_the_levels_own_light_from_the_skys_height_and_direction() {
        let level = NosEnvironment::default();
        let noon = at(12.0);
        let env = &noon.environment;
        assert_eq!((env.sun_intensity, env.ambient_intensity), (level.sun_intensity, level.ambient_intensity));
        for (now, own) in
            [(env.sun_color, level.sun_color), (env.ambient_color, level.ambient_color), (env.fog_color, level.fog_color)]
        {
            assert!(now.to_srgba().to_vec3().abs_diff_eq(own.to_srgba().to_vec3(), 1e-5), "{now:?} {own:?}");
        }
        assert!((noon.sky.disc_height - 40.0).abs() < 0.01 && (noon.sky.disc_direction.abs() - 180.0).abs() < 0.01);
        assert_eq!((noon.sky.top, noon.sky.stars, noon.disc), (Sky::day().top, 0.0, 1.0));
        assert_eq!(noon.clouds, [1.0; 3]);
    }

    #[test]
    fn the_sun_rises_to_one_side_and_sets_to_the_other_and_its_light_comes_from_the_disc() {
        // At noon to the south (+Z): up in the east (+X), down in the west.
        assert!(at(6.0).sky.disc_dir().distance(Vec3::X) < 1e-3, "{}", at(6.0).sky.disc_dir());
        assert!(at(18.0).sky.disc_dir().distance(Vec3::NEG_X) < 1e-3);
        assert!(at(0.0).sky.disc_dir().distance(at(12.0).sky.disc_dir()) < 1e-3, "the moon, highest at midnight");
        for quarter in 0..96 {
            let day = at(quarter as f32 / 4.0);
            assert!(day.environment.sun_direction.distance(-day.sky.disc_dir()) < 1e-3, "at {quarter} quarters");
            if day.environment.sun_intensity > 0.0 {
                assert!(day.environment.sun_direction.y < 0.0, "light from below at {quarter} quarters");
            }
        }
    }

    #[test]
    fn night_is_dark_blue_with_stars_and_dusk_is_red() {
        let (night, dusk, noon) = (at(0.0), at(18.0), at(12.0));
        assert_eq!((night.sky.top, night.sky.stars), (Sky::night().top, Sky::night().stars));
        assert_eq!(dusk.sky.horizon, Sky::dusk().horizon);
        let env = &night.environment;
        assert!(env.sun_intensity > 0.0 && env.sun_intensity < noon.environment.sun_intensity * 0.2, "moonlight");
        let moonlight = env.sun_color.to_srgba();
        assert!(moonlight.blue > moonlight.red * 1.5, "blue, whatever the sun's colour: {moonlight:?}");
        assert!(env.ambient_intensity < dusk.environment.ambient_intensity);
        assert!(dusk.environment.ambient_intensity < noon.environment.ambient_intensity);
        let fog = |day: &Day| day.environment.fog_color.to_srgba();
        assert!(fog(&night).red < fog(&noon).red * 0.3);
        assert!(fog(&dusk).red > fog(&dusk).blue, "{:?}", fog(&dusk));
        assert_eq!(dusk.environment.sun_intensity, 0.0, "nothing from a sun on the horizon");
        // Without a sun there's no moonlight either.
        let no_sun = NosEnvironment { sun_intensity: 0.0, ..default() };
        assert_eq!(day_at(0.0, &Sky::night(), &no_sun).environment.sun_intensity, 0.0);
    }

    #[test]
    fn nothing_jumps_through_the_day() {
        let light = |day: &Day| {
            let env = &day.environment;
            let sun = env.sun_color.to_srgba().to_vec3() * env.sun_intensity;
            // What it gives a floor and a wall, and how bright the disc is.
            [
                sun * -env.sun_direction.y,
                sun * env.sun_direction.x.max(0.0),
                env.ambient_color.to_srgba().to_vec3() * env.ambient_intensity,
                env.fog_color.to_srgba().to_vec3(),
                Vec3::from(day.sky.top),
                Vec3::from(day.sky.horizon),
                Vec3::from(day.sky.disc_color) * day.disc,
                day.sky.disc_dir() * day.disc,
                Vec3::from(day.clouds),
                Vec3::new(day.sky.stars, day.sky.disc_glow * day.disc, 0.0),
            ]
        };
        // Each minute, round midnight too.
        let mut before = light(&at(-1.0 / 60.0));
        for minute in 0..24 * 60 {
            let now = light(&at(minute as f32 / 60.0));
            for (i, (a, b)) in before.iter().zip(&now).enumerate() {
                assert!(a.distance(*b) < 0.08, "{i} jumps at {}:{:02}: {a} to {b}", minute / 60, minute % 60);
            }
            before = now;
        }
    }

    #[test]
    fn a_picture_keeps_its_own_colours_by_day_and_gets_dark_at_night() {
        let sky = Sky { texture: Some("a.png".into()), top: [0.8, 0.9, 1.0], ..Sky::day() };
        let env = NosEnvironment::default();
        assert_eq!(day_at(12.0, &sky, &env).sky.top, sky.top);
        assert!(day_at(0.0, &sky, &env).sky.top[0] < 0.5);
    }

    #[test]
    fn hours_go_round() {
        assert_eq!((within_a_day(24.0), within_a_day(25.5), within_a_day(-1.0), within_a_day(-1e-9)), (0.0, 1.5, 23.0, 0.0));
    }

    #[test]
    fn only_a_sky_with_a_time_changes_what_is_drawn_and_never_the_level() {
        #[derive(Resource, Default)]
        struct Seen(Option<NosEnvironment>);
        let mut app = test_app_with(60.0, TimeOfDayPlugin);
        app.init_resource::<Seen>().add_systems(Update, |env: EnvironmentNow, mut seen: ResMut<Seen>| {
            seen.0 = Some(env.clone());
        });
        let level = app.world().resource::<NosEnvironment>().clone();
        let sky = LevelObjectData::new("Sky", Transform::IDENTITY, ObjectKind::Sky(Sky::day()));
        let id = spawn_object(app.world_mut(), &sky);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<DayNow>().0, None);
        assert_eq!(app.world().resource::<Seen>().0.as_ref(), Some(&level), "the level's own");

        let timed = ObjectKind::Sky(Sky { time: Some(0.0), ..Sky::day() });
        app.world_mut().entity_mut(id).insert(LevelObject(timed.clone()));
        app.update();
        let seen = app.world().resource::<Seen>().0.clone().unwrap();
        assert!(seen.sun_intensity < level.sun_intensity * 0.2, "night");
        assert_eq!(app.world().resource::<NosEnvironment>(), &level, "what's saved stays");
        assert_eq!(app.world().get::<LevelObject>(id).unwrap().0, timed);

        // Not a number, as a level file written by hand can have: no time.
        for text in ["NaN", "inf", "-inf"] {
            let kind: ObjectKind = ron::from_str(&format!("Sky((time: Some({text})))")).unwrap();
            app.world_mut().entity_mut(id).insert(LevelObject(kind));
            app.update();
            assert_eq!(app.world().resource::<DayNow>().0, None, "{text}");
            assert_eq!(app.world().resource::<Seen>().0.as_ref(), Some(&level), "{text}");
        }
        app.world_mut().entity_mut(id).insert(LevelObject(timed));
        app.update();
        assert!(app.world().resource::<DayNow>().0.is_some());

        // A hidden sky isn't drawn, so it doesn't count.
        app.world_mut().entity_mut(id).insert(Visibility::Hidden);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Seen>().0.as_ref(), Some(&level));
    }
}
