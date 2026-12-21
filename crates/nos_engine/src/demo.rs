//! A small test level built from primitives, so the engine shows something
//! before you've imported any assets. It's defined as a [`Level`], so it goes
//! through the same spawn path as saved levels.

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use crate::{
    level::{
        EnvironmentData, Level, LevelCommand, LevelObjectData, ObjectKind, OrbitData, Shape,
        BUILTIN_CHECKER,
    },
    render::{LightMobility, NosPointLight},
};

pub struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (orbit, flicker));
    }
}

#[derive(Component, Clone, Debug)]
pub struct DemoOrbit {
    pub center: Vec3,
    pub radius: f32,
    pub speed: f32,
}

#[derive(Component, Clone, Debug)]
pub struct DemoFlicker {
    pub base_intensity: f32,
}

fn orbit(time: Res<Time>, mut q: Query<(&mut Transform, &DemoOrbit)>) {
    let t = time.elapsed_secs();
    for (mut transform, o) in &mut q {
        let a = t * o.speed;
        transform.translation = o.center + Vec3::new(a.cos() * o.radius, 0.0, a.sin() * o.radius);
    }
}

fn flicker(time: Res<Time>, mut q: Query<(&mut NosPointLight, &DemoFlicker)>) {
    let t = time.elapsed_secs();
    for (mut light, f) in &mut q {
        let n = (t * 13.0).sin() * 0.5 + (t * 7.3).sin() * 0.3 + (t * 23.0).sin() * 0.2;
        light.intensity = f.base_intensity * (0.85 + 0.15 * n);
    }
}

pub(crate) fn checker_image(size: u32, cells: u32, a: [u8; 3], b: [u8; 3]) -> Image {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    let cell = (size / cells).max(1);
    for y in 0..size {
        for x in 0..size {
            let c = if ((x / cell) + (y / cell)) % 2 == 0 { a } else { b };
            data.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

fn primitive(shape: Shape, color: [f32; 3]) -> ObjectKind {
    ObjectKind::Primitive {
        shape,
        color: [color[0], color[1], color[2], 1.0],
        texture: None,
        vertex_color_is_lighting: true,
        glow: false,
        glow_brightness: 1.0,
    }
}

/// The demo level as data.
pub fn demo_level() -> Level {
    let mut objects = crate::level::default_world_light();
    objects.push(LevelObjectData::new(
        "Ground",
        Transform::IDENTITY,
        ObjectKind::Primitive {
            shape: Shape::Plane {
                size: [40.0, 40.0],
                subdivisions: 59,
            },
            color: [1.0; 4],
            texture: Some(BUILTIN_CHECKER.into()),
            vertex_color_is_lighting: true,
            glow: false,
            glow_brightness: 1.0,
        },
    )
    .with_static());

    let stone = [0.7, 0.68, 0.62];
    let brick = [0.65, 0.4, 0.32];
    for i in 0..8 {
        let a = i as f32 / 8.0 * std::f32::consts::TAU;
        objects.push(
            LevelObjectData::new(
                format!("Pillar {i}"),
                Transform::from_xyz(a.cos() * 9.0, 2.0, a.sin() * 9.0),
                primitive(Shape::Cuboid { size: [1.0, 4.0, 1.0] }, stone),
            )
            .with_static(),
        );
    }
    objects.push(
        LevelObjectData::new(
            "Wall A",
            Transform::from_xyz(-3.0, 1.5, -5.0),
            primitive(Shape::Cuboid { size: [8.0, 3.0, 0.6] }, brick),
        )
        .with_static(),
    );
    objects.push(
        LevelObjectData::new(
            "Wall B",
            Transform::from_xyz(0.7, 1.5, -2.8),
            primitive(Shape::Cuboid { size: [0.6, 3.0, 5.0] }, brick),
        )
        .with_static(),
    );

    let mut torch = LevelObjectData::new(
        "Torch (dynamic)",
        Transform::from_xyz(6.0, 1.2, 0.0),
        ObjectKind::PointLight {
            color: [1.0, 0.55, 0.2],
            intensity: 2.5,
            range: 9.0,
            mode: LightMobility::Dynamic,
            length: 0.0,
            shadows: true,
            fog_glow: 1.0,
            fades_evenly: false,
            fade_curve: crate::render::FADE_CURVE,
            shine: 1.0,
            bounce: 1.0,
            bulb_size: 0.0,
            shadow_offset: crate::render::SHADOW_OFFSET,
            shadow_offset_on_slopes: crate::render::SHADOW_OFFSET_ON_SLOPES,
            shadows_in_fog: true,
            warmth: crate::render::WHITE_WARMTH,
            colour_from_warmth: false,
            groups: Default::default(),
        },
    );
    torch.orbit = Some(OrbitData {
        center: [0.0, 1.2, 0.0],
        radius: 6.0,
        speed: 0.6,
    });
    torch.flicker = true;
    objects.push(torch);

    objects.push(LevelObjectData::new(
        "Blue Lamp (baked)",
        Transform::from_xyz(-6.0, 2.5, -2.0),
        ObjectKind::PointLight {
            color: [0.3, 0.5, 1.0],
            intensity: 2.0,
            range: 10.0,
            mode: LightMobility::Baked,
            length: 0.0,
            shadows: true,
            fog_glow: 1.0,
            fades_evenly: false,
            fade_curve: crate::render::FADE_CURVE,
            shine: 1.0,
            bounce: 1.0,
            bulb_size: 0.0,
            shadow_offset: crate::render::SHADOW_OFFSET,
            shadow_offset_on_slopes: crate::render::SHADOW_OFFSET_ON_SLOPES,
            shadows_in_fog: true,
            warmth: crate::render::WHITE_WARMTH,
            colour_from_warmth: false,
            groups: Default::default(),
        },
    ));

    objects.push(
        LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 5.0), ObjectKind::Player)
            .with_blob_shadow(),
    );

    // Things to push around, including a small stack.
    let wood = [0.6, 0.42, 0.22];
    for (i, at) in [[-3.0, 0.4, 3.0], [-3.9, 0.4, 3.1], [-3.4, 1.2, 3.0]].into_iter().enumerate() {
        objects.push(
            LevelObjectData::new(
                format!("Crate {i}"),
                Transform::from_translation(Vec3::from_array(at)),
                primitive(Shape::Cuboid { size: [0.8; 3] }, wood),
            )
            .with_blob_shadow()
            .with_physics(30.0),
        );
    }
    objects.push(
        LevelObjectData::new(
            "Barrel",
            Transform::from_xyz(3.0, 0.5, 3.5),
            primitive(Shape::Cylinder { radius: 0.35, height: 1.0 }, [0.35, 0.42, 0.5]),
        )
        .with_blob_shadow()
        .with_physics(40.0),
    );

    objects.push(LevelObjectData::new(
        "TV",
        Transform::from_xyz(4.0, 0.0, -3.0).with_rotation(Quat::from_rotation_y(-0.5)),
        ObjectKind::Tv { video: None, camera: None },
    ));

    Level {
        name: "Demo".into(),
        environment: EnvironmentData::default(),
        world: default(),
        game: default(),
        folders: Vec::new(),
        objects,
    }
}

/// Replaces the current world with the demo level.
pub fn spawn_demo_level(events: &mut EventWriter<LevelCommand>) {
    events.write(LevelCommand::Replace(demo_level()));
}
