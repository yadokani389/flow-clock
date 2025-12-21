#![allow(clippy::too_many_arguments)]

use bevy::prelude::*;
use bevy::render::storage::ShaderStorageBuffer;
use bevy::sprite_render::MeshMaterial2d;
use bevy_live_wallpaper::{
    LiveWallpaperCamera, LiveWallpaperPlugin, WallpaperPointerState, WallpaperSurfaceInfo,
};

use crate::clock::ClockField;
use crate::config::{AppConfig, WallpaperTarget};
use crate::flow_shader::{FlowShader, FlowShaderPlugin};
use crate::sim::{FluidSim, GRID_SIZE, TIME_STEP};

mod clock;
mod config;
mod flow_shader;
mod sim;

const SMOKE_EMIT_RADIUS: usize = 5;
const SMOKE_DENSITY_INJECT: f32 = 16.0;
const SMOKE_TEMP_INJECT: f32 = 4.0;
const POINTER_EMIT_RADIUS: usize = 6;
const TEMP_COOL_BAND: usize = GRID_SIZE / 12;
const TEMP_COOL_FACTOR: f32 = 0.8;

#[derive(Default)]
struct FixedStepAccum {
    accum: f32,
}

#[derive(Resource)]
struct Obstacles {
    mask: Vec<bool>,
}

#[derive(Component)]
struct BillBoardQuad;

fn main() {
    let mut app = App::new();

    let config =
        AppConfig::load_from_file(&dirs::config_dir().unwrap().join("flow-clock/config.toml"));

    let mut window_plugin = WindowPlugin::default();

    if config.wallpaper_target != WallpaperTarget::Windowed {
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

    app.add_plugins((
        DefaultPlugins.set(window_plugin),
        LiveWallpaperPlugin {
            target_monitor: config.wallpaper_target.into(),
            display_mode: config.wallpaper_target.into(),
            ..Default::default()
        },
        FlowShaderPlugin,
    ))
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(ClockField::new())
    .insert_resource(Obstacles {
        mask: vec![false; GRID_SIZE * GRID_SIZE],
    })
    .insert_resource(config)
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
            flow_shader::update_gpu_data,
            size_quad,
        )
            .chain(),
    )
    .run();
}

fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut flow_shaders: ResMut<Assets<FlowShader>>,
    mut buffers: ResMut<Assets<ShaderStorageBuffer>>,
    config: Res<AppConfig>,
) {
    commands.spawn((Camera2d, LiveWallpaperCamera));

    let sim = buffers.add(ShaderStorageBuffer::from(
        [0; GRID_SIZE * GRID_SIZE * 4 * std::mem::size_of::<f32>()],
    ));

    commands.spawn((
        Mesh2d(meshes.add(Rectangle::default())),
        MeshMaterial2d(flow_shaders.add(FlowShader {
            sim,
            uniforms: flow_shader::FlowShaderUniforms {
                temp_color_offset: config.temp_color_offset,
                temp_color_scale: config.temp_color_scale,
                density_exposure: config.density_exposure,
                density_inv_gamma: config.density_inv_gamma,
                temp_exposure: config.temp_exposure,
                temp_inv_gamma: config.temp_inv_gamma,
            },
        })),
        Transform::from_translation(Vec3::ZERO),
        BillBoardQuad,
    ));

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

fn apply_buoyancy(mut sim: ResMut<FluidSim>, config: Res<AppConfig>) {
    // Apply upward force proportional to temperature.
    for i in 0..sim.vy_prev.len() {
        let t = sim.temp[i];
        sim.vy_prev[i] -= t * config.buoyancy_force;
    }
}

fn advance_sim(
    mut sim: ResMut<FluidSim>,
    time: Res<Time>,
    obstacles: Res<Obstacles>,
    mut accum: Local<FixedStepAccum>,
    config: Res<AppConfig>,
) {
    accum.accum += time.delta_secs();
    let mut steps = 0;
    while accum.accum >= TIME_STEP && steps < 2 {
        sim.step(
            TIME_STEP,
            config.viscosity,
            config.diffusion,
            config.density_decay,
            config.temperature_decay,
            config.velocity_decay,
        );
        apply_obstacles(&mut sim, &obstacles.mask);
        accum.accum -= TIME_STEP;
        steps += 1;
    }
}

fn size_quad(
    surface: Res<WallpaperSurfaceInfo>,
    mut query: Query<&mut Transform, With<BillBoardQuad>>,
) {
    let size = surface.size;
    if size.x == 0.0 || size.y == 0.0 {
        return;
    }

    for mut transform in &mut query {
        transform.scale = Vec3::new(size.x, size.y, 1.0);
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
