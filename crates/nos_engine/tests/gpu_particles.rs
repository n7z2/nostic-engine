//! Particles worked out on the graphics card (`particles::gpu`), drawn for real
//! ([`drawing`]): where the processor's would be, as many, facing the view, streaked
//! along their way, in both lighting methods.

mod drawing;

use bevy::prelude::*;
use drawing::{no_effects, Drawing, SIZE};
use nos_engine::{
    level::{LevelObject, ObjectKind},
    particles::{ColorKey, Particles, ParticlesPlugin, SimulateOn},
    prelude::*,
    render::lighting::LightingMethodOverride,
};

/// No fog, every colour as it is.
fn plain() -> NosEnvironment {
    NosEnvironment { fog_enabled: false, color_levels: 0.0, dither: false, ..default() }
}

/// White squares that stay where they're given off, in a box 2 m wide and high, 4 m along
/// the view.
fn squares(on: SimulateOn) -> Particles {
    Particles {
        rate: 0.0,
        burst: 150,
        life: [100.0, 100.0],
        area: [2.0, 2.0, 0.0],
        speed: [0.0; 3],
        spread: 0.0,
        gravity: 0.0,
        drag: 0.0,
        wander: 0.0,
        size: [0.4, 0.4],
        color_over_life: vec![ColorKey { at: 0.0, color: [1.0; 4] }],
        glow: true,
        simulate_on: on,
        ..Particles::dust()
    }
}

fn view() -> Drawing {
    Drawing::with((plain(), no_effects()), |app| {
        app.add_plugins(ParticlesPlugin);
    })
}

fn place(view: &mut Drawing, particles: Particles, at: Vec3) -> Entity {
    view.app.world_mut().spawn((LevelObject(ObjectKind::Particles(particles)), Transform::from_translation(at), Visibility::default())).id()
}

/// Pixels brighter than `least` in each of red, green and blue, and where they are on
/// average, in shares of the picture from its top left.
fn bright(image: &Image, least: f32) -> (usize, Vec2) {
    let (mut count, mut sum) = (0, Vec2::ZERO);
    for y in 0..SIZE.y {
        for x in 0..SIZE.x {
            let colour = image.get_color_at(x, y).unwrap().to_linear();
            if colour.red.min(colour.green).min(colour.blue) > least {
                count += 1;
                sum += Vec2::new(x as f32 / SIZE.x as f32, y as f32 / SIZE.y as f32);
            }
        }
    }
    (count, sum / count.max(1) as f32)
}

/// The same squares on the graphics card as on the processor: as many pixels, in the same
/// place in the middle of the view, the picture's edges dark; per pixel and per vertex.
#[test]
fn particles_on_the_graphics_card_are_drawn_as_the_processors() {
    for method in [LightingMethod::PerPixel, LightingMethod::PerVertex] {
        let mut drawn = Vec::new();
        for on in [SimulateOn::Processor, SimulateOn::GraphicsCard] {
            let mut view = view();
            view.app.insert_resource(LightingMethodOverride(Some(method)));
            place(&mut view, squares(on), Vec3::new(0.0, 0.0, -4.0));
            let image = view.draw();
            drawn.push(bright(&image, 0.8));
            for (x, y) in [(0.02, 0.02), (0.98, 0.98), (0.02, 0.98), (0.98, 0.02)] {
                assert!(drawing::color_at(&image, x, y).max_element() < 0.05, "{method:?} {on:?}: dark at the edges");
            }
        }
        let [(processor, its_middle), (card, middle)] = [drawn[0], drawn[1]];
        assert!(processor > 400, "{method:?}: the processor's are drawn: {processor} pixels");
        let share = card as f32 / processor as f32;
        assert!((0.75..1.33).contains(&share), "{method:?}: as many pixels on the graphics card: {card} of the processor's {processor}");
        assert!(middle.distance(Vec2::splat(0.5)) < 0.05 && its_middle.distance(Vec2::splat(0.5)) < 0.05, "{method:?}: in the middle: {middle} {its_middle}");
    }
}

/// The box of the pixels brighter than half, in pixels: its least and most corners.
fn lit_box(image: &Image) -> (UVec2, UVec2) {
    let (mut least, mut most) = (UVec2::MAX, UVec2::ZERO);
    for y in 0..SIZE.y {
        for x in 0..SIZE.x {
            if image.get_color_at(x, y).unwrap().to_linear().red > 0.5 {
                (least, most) = (least.min(UVec2::new(x, y)), most.max(UVec2::new(x, y)));
            }
        }
    }
    (least, most)
}

/// Moving on the graphics card, and streaked along their way: one going down, a tall thin
/// line further down the view a moment later.
#[test]
fn particles_on_the_graphics_card_move_and_are_streaked() {
    let mut view = view();
    let drop = Particles { burst: 1, area: [0.0; 3], speed: [0.0, -1.0, 0.0], streak: 1.0, size: [0.15, 0.15], ..squares(SimulateOn::GraphicsCard) };
    place(&mut view, drop, Vec3::new(0.0, 1.0, -4.0));
    let (top, bottom) = lit_box(&view.draw());
    let size = bottom.saturating_sub(top) + UVec2::ONE;
    assert!(size.y > 8 && size.y > size.x * 3, "a line down, not a dot: {size} pixels ({top} to {bottom})");
    // A few frames of a tenth of a second each (the most a frame steps), so it's at least
    // 0.3 s on however fast the frames come.
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(110));
        view.app.update();
    }
    let (later, _) = lit_box(&view.draw());
    assert!(later.y > top.y + 5, "gone down: from {top} to {later}");
}

/// A ring grown as its emitter needs more room keeps what it had out: the squares of a
/// burst still drawn after a larger burst is asked for (more room, nothing new given off
/// until it starts again), as many and where they were.
#[test]
fn particles_on_the_graphics_card_stay_as_their_room_grows() {
    let mut view = view();
    let made = place(&mut view, squares(SimulateOn::GraphicsCard), Vec3::new(0.0, 0.0, -4.0));
    let (before, its_middle) = bright(&view.draw(), 0.8);
    assert!(before > 400, "drawn: {before} pixels");
    let mut object = view.app.world_mut().get_mut::<LevelObject>(made).unwrap();
    let ObjectKind::Particles(settings) = &mut object.0 else { unreachable!() };
    settings.burst = 3000;
    let (after, middle) = bright(&view.draw(), 0.8);
    let share = after as f32 / before as f32;
    assert!((0.9..1.1).contains(&share), "as many drawn in the larger ring: {after} of {before}");
    assert!(middle.distance(its_middle) < 0.02, "where they were: {middle} {its_middle}");
}
