//! Particles: dust, smoke, sparks, rain. An emitter is an object in the level
//! ([`Particles`]); it also runs while editing.
//!
//! Like on the PS2 they're small squares that face the camera, worked out on the
//! processor. All of one emitter are a single mesh.

use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::{
        mesh::{Indices, PrimitiveTopology},
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::NoFrustumCulling,
    },
};
use serde::{Deserialize, Serialize};

use crate::{
    level::{components::kind_of, LevelObject, ObjectComponent, ObjectKind},
    render::{linear_rgb, NosCamera, NosMaterial},
    shadows::Effect,
};

/// Most one emitter can have at a time.
const MOST: usize = 3000;

pub struct ParticlesPlugin;

impl Plugin for ParticlesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (begin, simulate).chain());
    }
}

/// Settings of an emitter. Colours are sRGB with alpha.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Particles {
    /// New ones per second.
    pub rate: f32,
    /// Seconds each one lives: random between these.
    pub life: [f32; 2],
    /// Size of the box they appear in, in metres.
    pub area: [f32; 3],
    /// Metres per second, along the object's axes.
    pub speed: [f32; 3],
    /// Random extra speed in every direction.
    pub spread: f32,
    /// 1 falls like a stone, below 0 rises.
    pub gravity: f32,
    /// Slows down by itself.
    pub drag: f32,
    /// Wanders around, in metres per second.
    pub wander: f32,
    /// Metres, at the start and the end of its life.
    pub size: [f32; 2],
    pub color: [f32; 4],
    pub end_color: [f32; 4],
    /// `None` is a soft round dot.
    pub texture: Option<String>,
    /// Full brightness; otherwise light falls on them.
    pub glow: bool,
    /// Brightens what's behind it: fire, sparks.
    pub add: bool,
    /// Stretched along their way: seconds of movement. Rain.
    pub streak: f32,
}

impl Default for Particles {
    fn default() -> Self {
        Self::smoke()
    }
}

impl Particles {
    pub fn smoke() -> Self {
        Self {
            rate: 12.0,
            life: [2.5, 4.0],
            area: [0.2, 0.05, 0.2],
            speed: [0.0, 0.6, 0.0],
            spread: 0.15,
            gravity: 0.0,
            drag: 0.2,
            wander: 0.15,
            size: [0.15, 0.9],
            color: [0.45, 0.45, 0.48, 0.35],
            end_color: [0.35, 0.35, 0.38, 0.0],
            texture: None,
            glow: true,
            add: false,
            streak: 0.0,
        }
    }

    /// Specks that hang in the air of a room.
    pub fn dust() -> Self {
        Self {
            rate: 14.0,
            life: [5.0, 9.0],
            area: [4.0, 2.2, 4.0],
            speed: [0.0, -0.02, 0.0],
            spread: 0.04,
            drag: 0.0,
            wander: 0.05,
            size: [0.012, 0.012],
            color: [0.9, 0.88, 0.8, 0.55],
            end_color: [0.9, 0.88, 0.8, 0.0],
            ..Self::smoke()
        }
    }

    pub fn fire() -> Self {
        Self {
            rate: 45.0,
            life: [0.5, 1.0],
            area: [0.3, 0.05, 0.3],
            speed: [0.0, 1.3, 0.0],
            spread: 0.25,
            wander: 0.3,
            size: [0.38, 0.08],
            color: [1.0, 0.55, 0.15, 0.8],
            end_color: [0.8, 0.1, 0.02, 0.0],
            add: true,
            ..Self::smoke()
        }
    }

    pub fn sparks() -> Self {
        Self {
            rate: 25.0,
            life: [0.3, 0.9],
            area: [0.03; 3],
            speed: [0.0, 1.5, 0.0],
            spread: 2.2,
            gravity: 1.0,
            drag: 0.0,
            wander: 0.0,
            size: [0.025, 0.012],
            color: [1.0, 0.85, 0.5, 1.0],
            end_color: [1.0, 0.35, 0.1, 0.6],
            add: true,
            streak: 0.04,
            ..Self::smoke()
        }
    }

    /// Emit it above the place it should fall on.
    pub fn rain() -> Self {
        Self {
            rate: 500.0,
            life: [0.9, 1.0],
            area: [10.0, 0.5, 10.0],
            speed: [0.6, -9.0, 0.0],
            spread: 0.3,
            drag: 0.0,
            wander: 0.0,
            size: [0.012, 0.012],
            color: [0.65, 0.72, 0.85, 0.35],
            end_color: [0.65, 0.72, 0.85, 0.35],
            streak: 0.05,
            ..Self::smoke()
        }
    }

    pub fn snow() -> Self {
        Self {
            rate: 120.0,
            life: [5.0, 6.0],
            area: [10.0, 0.5, 10.0],
            speed: [0.2, -1.1, 0.0],
            spread: 0.15,
            drag: 0.0,
            wander: 0.4,
            size: [0.035, 0.035],
            color: [0.95, 0.96, 1.0, 0.9],
            end_color: [0.95, 0.96, 1.0, 0.7],
            ..Self::smoke()
        }
    }

    /// Low over the floor.
    pub fn mist() -> Self {
        Self {
            rate: 5.0,
            life: [7.0, 11.0],
            area: [6.0, 0.2, 6.0],
            speed: [0.08, 0.0, 0.03],
            spread: 0.05,
            wander: 0.06,
            size: [1.6, 2.6],
            color: [0.5, 0.54, 0.62, 0.13],
            end_color: [0.5, 0.54, 0.62, 0.0],
            ..Self::smoke()
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    at: Vec3,
    speed: Vec3,
    age: f32,
    life: f32,
    /// Its own place in the wandering.
    seed: f32,
}

/// The particles of an emitter, on the mesh that shows them.
#[derive(Component)]
struct Cloud {
    emitter: Entity,
    particles: Vec<Particle>,
    /// Part of a particle that's still to come.
    due: f32,
    random: u32,
    /// What the material was made for.
    made_for: Option<Particles>,
}

impl Cloud {
    /// 0 to 1.
    fn random(&mut self) -> f32 {
        // Xorshift: good enough to scatter things.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random % 100_000) as f32 / 100_000.0
    }

    fn random_vec(&mut self) -> Vec3 {
        Vec3::new(self.random(), self.random(), self.random()) * 2.0 - 1.0
    }

    fn step(&mut self, settings: &Particles, emitter: &GlobalTransform, dt: f32) {
        self.due = (self.due + settings.rate.max(0.0) * dt).min(MOST as f32);
        while self.due >= 1.0 {
            self.due -= 1.0;
            if self.particles.len() >= MOST {
                break;
            }
            let place = self.random_vec() * Vec3::from(settings.area) / 2.0;
            let (_, rotation, _) = emitter.to_scale_rotation_translation();
            let extra = self.random_vec().clamp_length_max(1.0) * settings.spread;
            let [shortest, longest] = settings.life;
            let life = shortest + (longest - shortest) * self.random();
            let particle = Particle {
                at: emitter.transform_point(place),
                speed: rotation * Vec3::from(settings.speed) + extra,
                // Not all at the start of the frame.
                age: self.random() * dt,
                life: life.max(0.02),
                seed: self.random() * 100.0,
            };
            self.particles.push(particle);
        }
        for p in &mut self.particles {
            p.age += dt;
            p.speed.y -= 9.81 * settings.gravity * dt;
            p.speed *= (1.0 - settings.drag * dt).max(0.0);
            let t = p.age * 1.3 + p.seed;
            let wander = Vec3::new((t * 1.7).sin(), (t * 1.1 + 2.0).sin() * 0.5, (t * 1.4 + 4.0).sin());
            p.at += (p.speed + wander * settings.wander) * dt;
        }
        self.particles.retain(|p| p.age < p.life);
    }

    fn draw(&self, settings: &Particles, camera: &GlobalTransform) -> Mesh {
        let count = self.particles.len();
        let mut positions = Vec::with_capacity(count * 4);
        let mut colors = Vec::with_capacity(count * 4);
        let (mut uvs, mut indices) = (Vec::with_capacity(count * 4), Vec::with_capacity(count * 6));
        let (right, up, eye) = (camera.right(), camera.up(), camera.translation());
        let linear = |c: [f32; 4]| linear_rgb(Color::srgb(c[0], c[1], c[2])).extend(c[3]);
        let (first, last) = (linear(settings.color), linear(settings.end_color));
        let mut order: Vec<(f32, &Particle)> =
            self.particles.iter().map(|p| (p.at.distance_squared(eye), p)).collect();
        if !settings.add {
            // The furthest first, or near ones get cut out.
            order.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        for (_, p) in order {
            let part = p.age / p.life;
            let half = (settings.size[0] + (settings.size[1] - settings.size[0]) * part) / 2.0;
            let mut color = first.lerp(last, part);
            // They appear softly.
            color.w *= (p.age / (p.life * 0.15)).min(1.0);
            let (mut x, mut y) = (*right * half, *up * half);
            if settings.streak > 0.0 {
                y = p.speed * settings.streak / 2.0;
                x = y.cross(eye - p.at).normalize_or(*right) * half;
            }
            let start = positions.len() as u32;
            for (corner, uv) in
                [(-x - y, [0.0, 1.0]), (x - y, [1.0, 1.0]), (x + y, [1.0, 0.0]), (y - x, [0.0, 0.0])]
            {
                positions.push((p.at + corner).to_array());
                uvs.push(uv);
                colors.push(color.to_array());
            }
            indices.extend([start, start + 1, start + 2, start, start + 2, start + 3]);
        }
        let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
            .with_inserted_indices(Indices::U32(indices))
    }
}

/// Gives new emitters their mesh: objects and components of their kind.
fn begin(
    mut commands: Commands,
    emitters: Query<(Entity, Option<&LevelObject>, Option<&ObjectComponent>), Or<(Added<LevelObject>, Added<ObjectComponent>)>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    for (emitter, object, component) in &emitters {
        if matches!(kind_of(object, component), Some(ObjectKind::Particles(_))) {
            let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, Vec::<[f32; 3]>::new());
            commands.spawn((
                Cloud {
                    emitter,
                    particles: Vec::new(),
                    due: 0.0,
                    random: emitter.index().wrapping_mul(2_654_435_769) | 1,
                    made_for: None,
                },
                Effect,
                Mesh3d(meshes.add(mesh)),
                Transform::IDENTITY,
                Visibility::default(),
                NoFrustumCulling,
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn simulate(
    mut commands: Commands,
    time: Res<Time>,
    emitters: Query<(Option<&LevelObject>, Option<&ObjectComponent>, &GlobalTransform, &InheritedVisibility)>,
    mut clouds: Query<(Entity, &mut Cloud, &Mesh3d, &mut Visibility)>,
    cameras: Query<(&GlobalTransform, &Camera), With<NosCamera>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<NosMaterial>>,
    mut images: ResMut<Assets<Image>>,
    server: Res<AssetServer>,
    show: Option<Res<crate::render::draw_mode::ShowFlags>>,
    mut dot: Local<Option<Handle<Image>>>,
) {
    let shown = show.is_none_or(|s| s.particles);
    let camera = cameras.iter().find(|(_, c)| c.is_active).map(|(at, _)| *at).unwrap_or_default();
    for (entity, mut cloud, mesh, mut visibility) in &mut clouds {
        let Some((settings, at, visible)) = emitters.get(cloud.emitter).ok().and_then(|(object, component, at, visible)| match kind_of(object, component) {
            Some(ObjectKind::Particles(settings)) => Some((settings, at, visible)),
            _ => None,
        }) else {
            commands.entity(entity).despawn();
            continue;
        };
        let visible = visible.get() && shown;
        visibility.set_if_neq(if visible { Visibility::Inherited } else { Visibility::Hidden });
        if !visible {
            continue;
        }
        if cloud.made_for.as_ref() != Some(settings) {
            let look = |p: &Particles| (p.texture.clone(), p.glow, p.add);
            if cloud.made_for.as_ref().map(look) != Some(look(settings)) {
                let texture = match &settings.texture {
                    Some(path) => server.load(path.clone()),
                    None => dot.get_or_insert_with(|| images.add(soft_dot())).clone(),
                };
                let material = materials.add(NosMaterial {
                    texture: Some(texture),
                    unlit: settings.glow,
                    vertex_color_is_lighting: false,
                    alpha_mode: if settings.add { AlphaMode::Add } else { AlphaMode::Blend },
                    ..default()
                });
                commands.entity(entity).insert(MeshMaterial3d(material));
            }
            if cloud.made_for.is_none() {
                // As if it had been there for a while.
                let life = settings.life[1].min(20.0);
                (0..60).for_each(|_| cloud.step(settings, at, life / 60.0));
            }
            cloud.made_for = Some(settings.clone());
        }
        cloud.step(settings, at, time.delta_secs().min(0.1));
        if let Some(mesh) = meshes.get_mut(&mesh.0) {
            *mesh = cloud.draw(settings, &camera);
        }
    }
}

/// White, fading out from the middle.
fn soft_dot() -> Image {
    const SIZE: u32 = 32;
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let from_middle = |v: u32| (v as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
            let distance = Vec2::new(from_middle(x), from_middle(y)).length();
            let alpha = (1.0 - distance).clamp(0.0, 1.0);
            let alpha = alpha * alpha * (3.0 - 2.0 * alpha);
            data.extend([255, 255, 255, (alpha * 255.0) as u8]);
        }
    }
    let size = Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let format = TextureFormat::Rgba8UnormSrgb;
    Image::new(size, TextureDimension::D2, data, format, RenderAssetUsages::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cloud() -> Cloud {
        Cloud { emitter: Entity::PLACEHOLDER, particles: vec![], due: 0.0, random: 12345, made_for: None }
    }

    #[test]
    fn as_many_as_the_settings_say() {
        let settings = Particles { rate: 100.0, life: [1.0, 1.0], ..Particles::sparks() };
        let mut cloud = cloud();
        for _ in 0..180 {
            cloud.step(&settings, &GlobalTransform::IDENTITY, 1.0 / 60.0);
        }
        assert!((90..=105).contains(&cloud.particles.len()), "{}", cloud.particles.len());
        let mesh = cloud.draw(&settings, &GlobalTransform::IDENTITY);
        assert_eq!(mesh.count_vertices(), cloud.particles.len() * 4);

        let silly = Particles { rate: 1e9, life: [100.0, 100.0], ..settings };
        cloud.step(&silly, &GlobalTransform::IDENTITY, 1.0);
        assert!(cloud.particles.len() <= MOST);
    }

    #[test]
    fn rain_falls_and_smoke_rises() {
        let middle = |settings: Particles| {
            let mut cloud = cloud();
            (0..60).for_each(|_| cloud.step(&settings, &GlobalTransform::IDENTITY, 1.0 / 60.0));
            cloud.particles.iter().map(|p| p.at.y).sum::<f32>() / cloud.particles.len() as f32
        };
        assert!(middle(Particles::rain()) < -2.0);
        assert!(middle(Particles::smoke()) > 0.1);
    }

    #[test]
    fn a_component_gives_off_particles_where_it_is() {
        use crate::level::{spawn_object, LevelObjectData, ObjectComponentData};
        let mut app = crate::testing::test_app_with(60.0, ParticlesPlugin);
        let mut chimney = LevelObjectData::new("Chimney", Transform::from_xyz(0.0, 3.0, 0.0), ObjectKind::Empty);
        let mut smoke = ObjectComponentData::new("Particles", "Smoke").unwrap();
        smoke.kind = ObjectKind::Particles(Particles::smoke());
        smoke.transform = (&Transform::from_xyz(0.0, 1.0, 0.0)).into();
        chimney.components.push(smoke);
        spawn_object(app.world_mut(), &chimney);
        crate::testing::run(&mut app, 0.5);
        let mut clouds = app.world_mut().query::<&Cloud>();
        let cloud = clouds.single(app.world()).expect("one cloud, of the component");
        assert!(!cloud.particles.is_empty());
        let lowest = cloud.particles.iter().map(|p| p.at.y).fold(f32::INFINITY, f32::min);
        assert!(lowest > 3.5, "from the component's place, 1 m over the object's: {lowest}");
    }
}
