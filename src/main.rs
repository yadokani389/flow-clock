#![allow(clippy::too_many_arguments)]

mod clock;
mod sim;

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{Material2d, Material2dPlugin, MeshMaterial2d};
use bevy_live_wallpaper::{
    LiveWallpaperCamera, LiveWallpaperPlugin, WallpaperDisplayMode, WallpaperPointerState,
    WallpaperSurfaceInfo, WallpaperTargetMonitor,
};
use clap::Parser;
use clock::ClockField;
use sim::{FluidSim, GRID_SIZE, TIME_STEP};
use std::marker::PhantomData;
use uuid::Uuid;

const SMOKE_EMIT_RADIUS: usize = 2;
const SMOKE_DENSITY_INJECT: f32 = 8.0;
const SMOKE_TEMP_INJECT: f32 = 4.0;
const POINTER_EMIT_RADIUS: usize = 6;
const BUOYANCY_FORCE: f32 = 1.2;
const TEMP_COOL_BAND: usize = GRID_SIZE / 16;
const TEMP_COOL_FACTOR: f32 = 0.8;

#[derive(Resource)]
struct SimImage {
    handle: Handle<Image>,
}

#[derive(Resource, Default)]
struct FixedStepAccum {
    accum: f32,
}

#[derive(Resource)]
struct Obstacles {
    mask: Vec<bool>,
}

#[derive(Resource)]
struct FlowMaterialHandle {
    material: Handle<FlowMaterial>,
}
#[derive(Component)]
struct FlowQuad;

const FLOW_SHADER: &str = include_str!("flow.wgsl");
const FLOW_SHADER_HANDLE: Handle<Shader> = Handle::Uuid(
    Uuid::from_u128(0xfeed_cafe_dead_beef_0123_4567_89ab_cdef),
    PhantomData,
);

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Target monitor index (ignored if --all)
    #[arg(short, long, default_value_t = 0)]
    target: usize,
    /// Use all monitors as one desktop span
    #[arg(short, long)]
    all: bool,
    /// run in normal window instead of desktop wallpaper
    #[arg(long)]
    windowed: bool,
}

fn main() {
    let mut app = App::new();

    let args = Args::parse();

    let mut window_plugin = WindowPlugin::default();

    if !args.windowed {
        #[cfg(any(feature = "wayland", feature = "x11"))]
        {
            window_plugin.primary_window = None;
            window_plugin.exit_condition = bevy::window::ExitCondition::DontExit;
        }

        #[cfg(target_os = "windows")]
        {
            window_plugin.primary_window = Some(Window {
                decorations: false,
                ..default()
            });
        }
    }

    app.add_plugins(DefaultPlugins.set(window_plugin));

    app.add_plugins(LiveWallpaperPlugin {
        target_monitor: if args.all {
            WallpaperTargetMonitor::All
        } else {
            WallpaperTargetMonitor::Index(args.target)
        },
        display_mode: if args.windowed {
            WallpaperDisplayMode::Windowed
        } else {
            WallpaperDisplayMode::Wallpaper
        },
        ..Default::default()
    })
    .add_plugins(Material2dPlugin::<FlowMaterial>::default())
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(FixedStepAccum::default())
    .insert_resource(ClockField::new())
    .insert_resource(Obstacles {
        mask: vec![false; GRID_SIZE * GRID_SIZE],
    })
    .add_systems(Startup, setup_scene)
    .add_systems(
        Update,
        (
            update_clock_field,
            update_obstacles,
            inject_pointer_inputs,
            inject_smoke,
            cool_temperature_top,
            apply_buoyancy,
            advance_sim,
            upload_sim_texture,
            sync_canvas_size,
        )
            .chain(),
    )
    .run();
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
struct FlowMaterial {
    #[texture(0)]
    field: Handle<Image>,
    #[uniform(1)]
    params: FlowParamsUniform,
}

#[derive(ShaderType, Clone, Copy, Debug)]
struct FlowParamsUniform {
    grid_size: Vec2,
    screen_size: Vec2,
}

impl Material2d for FlowMaterial {
    fn fragment_shader() -> ShaderRef {
        FLOW_SHADER_HANDLE.clone().into()
    }
}

fn setup_scene(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut shaders: ResMut<Assets<Shader>>,
    mut materials: ResMut<Assets<FlowMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let extent = Extent3d {
        width: GRID_SIZE as u32,
        height: GRID_SIZE as u32,
        depth_or_array_layers: 1,
    };

    let mut image = Image::new_fill(
        extent,
        TextureDimension::D2,
        &[0u8; 16],
        TextureFormat::Rgba32Float,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    let image_handle = images.add(image);

    let _ = shaders.insert(
        FLOW_SHADER_HANDLE.id(),
        Shader::from_wgsl(FLOW_SHADER, "flow.wgsl"),
    );

    let material_handle = materials.add(FlowMaterial {
        field: image_handle.clone(),
        params: FlowParamsUniform {
            grid_size: Vec2::splat(GRID_SIZE as f32),
            screen_size: Vec2::ONE, // updated on first sync
        },
    });

    commands.spawn((Camera2d, LiveWallpaperCamera));

    commands.spawn((
        Mesh2d(meshes.add(Rectangle::default())),
        MeshMaterial2d(material_handle.clone()),
        Transform::default(),
        FlowQuad,
    ));

    commands.insert_resource(SimImage {
        handle: image_handle,
    });
    commands.insert_resource(FlowMaterialHandle {
        material: material_handle,
    });
    commands.insert_resource(FluidSim::new(GRID_SIZE, GRID_SIZE));
}

fn update_clock_field(mut clock: ResMut<ClockField>) {
    clock.update();
}

fn update_obstacles(clock: Res<ClockField>, mut obstacles: ResMut<Obstacles>) {
    for (mask_cell, &m) in obstacles.mask.iter_mut().zip(clock.current.iter()) {
        *mask_cell = m > 0.1;
    }
}

fn inject_pointer_inputs(
    state: Res<WallpaperPointerState>,
    surface: Res<WallpaperSurfaceInfo>,
    mut sim: ResMut<FluidSim>,
) {
    let Some(sample) = &state.last else { return };

    // Convert screen position to wallpaper-local coordinates (origin: top-left of wallpaper).
    let local = sample.position - surface.offset_position;
    if local.x < 0.0 || local.y < 0.0 || local.x >= surface.size.x || local.y >= surface.size.y {
        return;
    }

    let gx = (local.x / surface.size.x) * sim.w as f32;
    let gy = (local.y / surface.size.y) * sim.h as f32;
    let cx = gx.floor() as isize;
    let cy = gy.floor() as isize;

    let r = POINTER_EMIT_RADIUS.max(1) as isize;
    let x_start = (cx - r).clamp(0, sim.w as isize - 1) as usize;
    let x_end = (cx + r).clamp(0, sim.w as isize - 1) as usize;
    let y_start = (cy - r).clamp(0, sim.h as isize - 1) as usize;
    let y_end = (cy + r).clamp(0, sim.h as isize - 1) as usize;

    let left_pressed = sample.pressed.contains(&MouseButton::Left);
    let right_pressed = sample.pressed.contains(&MouseButton::Right);
    if !left_pressed && !right_pressed {
        return;
    }

    for y in y_start..=y_end {
        let dy = y as isize - cy;
        let row = y * sim.w;
        for x in x_start..=x_end {
            let dx = x as isize - cx;
            if dx * dx + dy * dy > r * r {
                continue;
            }

            let idx = row + x;

            if left_pressed {
                // Inject heat and smoke at the pointer location.
                sim.temp_prev[idx] += SMOKE_TEMP_INJECT;
                sim.dens_prev[idx] += SMOKE_DENSITY_INJECT;
            }

            if right_pressed {
                // Add density and clamp temperature to zero at the pointer location.
                sim.dens_prev[idx] += SMOKE_DENSITY_INJECT;
                sim.temp[idx] = 0.0;
                sim.temp_prev[idx] = 0.0;
            }
        }
    }
}

fn inject_smoke(mut sim: ResMut<FluidSim>) {
    // Inject warm, colored smoke from a small emitter near the bottom center.
    let cx = sim.w / 2;
    let cy = sim.h.saturating_sub(2); // one row above the bottom to avoid boundary artifacts
    let r2 = SMOKE_EMIT_RADIUS.max(1).pow(2);

    let y_start = cy.saturating_sub(SMOKE_EMIT_RADIUS);
    let y_end = usize::min(sim.h - 1, cy + SMOKE_EMIT_RADIUS);
    let x_start = cx.saturating_sub(SMOKE_EMIT_RADIUS);
    let x_end = usize::min(sim.w - 1, cx + SMOKE_EMIT_RADIUS);

    for y in y_start..=y_end {
        let dy = y as isize - cy as isize;
        let row = y * sim.w;
        for x in x_start..=x_end {
            let dx = x as isize - cx as isize;
            if dx * dx + dy * dy <= r2 as isize {
                let idx = row + x;
                sim.dens_prev[idx] += SMOKE_DENSITY_INJECT;
                sim.temp_prev[idx] += SMOKE_TEMP_INJECT;
            }
        }
    }
}

fn cool_temperature_top(mut sim: ResMut<FluidSim>) {
    // Actively cool the top band to prevent runaway heat accumulation.
    let band = TEMP_COOL_BAND.max(1).min(sim.h);
    for y in 0..band {
        let row = y * sim.w;
        for x in 0..sim.w {
            let idx = row + x;
            sim.temp[idx] *= TEMP_COOL_FACTOR;
        }
    }
}

fn apply_buoyancy(mut sim: ResMut<FluidSim>) {
    // Apply upward force proportional to temperature.
    for i in 0..sim.vy_prev.len() {
        let t = sim.temp[i];
        sim.vy_prev[i] -= t * BUOYANCY_FORCE;
    }
}

fn advance_sim(
    mut sim: ResMut<FluidSim>,
    time: Res<Time>,
    obstacles: Res<Obstacles>,
    mut accum: ResMut<FixedStepAccum>,
) {
    accum.accum += time.delta_secs();
    let mut steps = 0;
    while accum.accum >= TIME_STEP && steps < 2 {
        sim.step(TIME_STEP);
        apply_obstacles(&mut sim, &obstacles.mask);
        accum.accum -= TIME_STEP;
        steps += 1;
    }
}

fn upload_sim_texture(
    sim: Res<FluidSim>,
    obstacles: Res<Obstacles>,
    mut images: ResMut<Assets<Image>>,
    sim_image: Res<SimImage>,
) {
    let Some(image) = images.get_mut(&sim_image.handle) else {
        return;
    };

    let expected_len = sim.w * sim.h * 4 * std::mem::size_of::<f32>();
    let data = image.data.get_or_insert_with(|| vec![0; expected_len]);
    if data.len() != expected_len {
        data.resize(expected_len, 0);
    }

    for i in 0..sim.dens.len() {
        let base = i * 16;
        let dens_bytes = sim.dens[i].to_le_bytes();
        let temp_bytes = sim.temp[i].to_le_bytes();
        let obs = if obstacles.mask.get(i).copied().unwrap_or(false) {
            1.0_f32
        } else {
            0.0_f32
        };
        let obs_bytes = obs.to_le_bytes();
        let a_bytes = 1.0_f32.to_le_bytes();

        data[base..base + 4].copy_from_slice(&dens_bytes);
        data[base + 4..base + 8].copy_from_slice(&temp_bytes);
        data[base + 8..base + 12].copy_from_slice(&obs_bytes);
        data[base + 12..base + 16].copy_from_slice(&a_bytes);
    }
}

fn sync_canvas_size(
    surface: Res<WallpaperSurfaceInfo>,
    mut quad: Single<&mut Transform, With<FlowQuad>>,
    mut materials: ResMut<Assets<FlowMaterial>>,
    mat_handle: Res<FlowMaterialHandle>,
) {
    let size = surface.size;
    let mut changed = false;
    if quad.scale.x != size.x {
        quad.scale.x = size.x;
        changed = true;
    }
    if quad.scale.y != size.y {
        quad.scale.y = size.y;
        changed = true;
    }
    if changed {
        quad.scale.z = 1.0;
    }

    if let Some(mat) = materials.get_mut(&mat_handle.material) {
        mat.params.screen_size = size;
    }
}
fn apply_obstacles(sim: &mut FluidSim, mask: &[bool]) {
    for (i, &obs) in mask.iter().enumerate() {
        if obs {
            sim.dens[i] = 0.0;
            sim.temp[i] = 0.0;
            sim.dens_prev[i] = 0.0;
            sim.temp_prev[i] = 0.0;
            sim.vx[i] = 0.0;
            sim.vy[i] = 0.0;
            sim.vx_prev[i] = 0.0;
            sim.vy_prev[i] = 0.0;
        }
    }
}
