#![allow(clippy::too_many_arguments)]

mod clock;
mod sim;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_live_wallpaper::{
    LiveWallpaperCamera, LiveWallpaperPlugin, WallpaperPointerState, WallpaperSurfaceInfo,
    WallpaperTargetMonitor,
};
use clap::Parser;
use clock::ClockField;
use sim::{FluidSim, GRID_SIZE, TIME_STEP};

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

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// target monitor
    #[arg(short, long, default_value_t = 0)]
    target: usize,
    #[arg(short, long)]
    all: bool,
}

fn main() {
    let mut app = App::new();

    // Platform-specific plugin setup
    #[cfg(any(feature = "wayland", feature = "x11"))]
    {
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: None,
            exit_condition: bevy::window::ExitCondition::DontExit,
            ..default()
        }));
    }

    #[cfg(target_os = "windows")]
    {
        // On Windows we must start as BorderlessFullscreen so the WorkerW child covers the monitor.
        app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                decorations: false,
                ..default()
            }),
            ..default()
        }));
    }

    let args = Args::parse();

    app.add_plugins(LiveWallpaperPlugin {
        target_monitor: if args.all {
            WallpaperTargetMonitor::All
        } else {
            WallpaperTargetMonitor::Index(args.target)
        },
    })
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
            sync_canvas_size,
        )
            .chain(),
    )
    .run();
}

fn setup_scene(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let extent = Extent3d {
        width: GRID_SIZE as u32,
        height: GRID_SIZE as u32,
        depth_or_array_layers: 1,
    };

    let image = Image::new_fill(
        extent,
        TextureDimension::D2,
        &[0, 0, 0, 0],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    let image_handle = images.add(image);

    commands.spawn((Camera2d, LiveWallpaperCamera));

    commands.spawn((
        Sprite {
            image: image_handle.clone(),
            ..default()
        },
        Transform::default(),
    ));

    commands.insert_resource(SimImage {
        handle: image_handle,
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
    mut images: ResMut<Assets<Image>>,
    sim_image: Res<SimImage>,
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

    if let Some(image) = images.get_mut(&sim_image.handle)
        && let Some(bytes) = image.data.as_mut()
    {
        let render_w = image.texture_descriptor.size.width as usize;
        let render_h = image.texture_descriptor.size.height as usize;
        let grid_w = sim.w as f32;
        let grid_h = sim.h as f32;

        for y in 0..render_h {
            let gy = ((y as f32 + 0.5) / render_h as f32) * (grid_h - 1.0);
            let y0 = gy.floor() as usize;
            let y1 = usize::min(y0 + 1, sim.h - 1);
            let ty = gy - y0 as f32;

            for x in 0..render_w {
                let gx = ((x as f32 + 0.5) / render_w as f32) * (grid_w - 1.0);
                let x0 = gx.floor() as usize;
                let x1 = usize::min(x0 + 1, sim.w - 1);
                let tx = gx - x0 as f32;

                let idx00 = y0 * sim.w + x0;
                let idx10 = y0 * sim.w + x1;
                let idx01 = y1 * sim.w + x0;
                let idx11 = y1 * sim.w + x1;

                // Sample density, temperature, and vector fields with bilinear interpolation.
                let dens = bilerp_scalar(&sim.dens, idx00, idx10, idx01, idx11, tx, ty);
                let temp = bilerp_scalar(&sim.temp, idx00, idx10, idx01, idx11, tx, ty);

                let brightness = tone_map_density(dens);
                let temp = tone_map_temperature(temp);

                let mut out = [0.0_f32; 4];

                let (r, g, b) = hue_to_rgb(0.6 + 0.5 * temp);

                out[0] = r;
                out[1] = g;
                out[2] = b;
                out[3] = brightness;

                let base = (y * render_w + x) * 4;

                let mask_idx = y0 * sim.w + x0;
                if obstacles.mask.get(mask_idx).copied().unwrap_or(false) {
                    out[0] = 0.;
                    out[1] = 0.;
                    out[2] = 0.;
                    out[3] = 1.;
                }

                bytes[base] = (out[0] * 255.0) as u8; // R
                bytes[base + 1] = (out[1] * 255.0) as u8; // G
                bytes[base + 2] = (out[2] * 255.0) as u8; // B
                bytes[base + 3] = (out[3] * 255.0) as u8; // A
            }
        }
    }
}

fn sync_canvas_size(surface: Res<WallpaperSurfaceInfo>, mut sprite: Single<&mut Sprite>) {
    let size = surface.size;
    if sprite.custom_size != Some(size) {
        sprite.custom_size = Some(size);
    }
}

fn tone_map_density(d: f32) -> f32 {
    // Density is usually small; lift low values and compress highs.
    const EXPOSURE: f32 = 2.5;
    let v = (d * EXPOSURE) / (1.0 + d * EXPOSURE);
    const INV_GAMMA: f32 = 1.0 / 1.3;
    v.powf(INV_GAMMA).clamp(0.0, 1.0)
}

fn tone_map_temperature(t: f32) -> f32 {
    // Temperature is positive; slightly flatter curve to expose mid-range.
    const EXPOSURE: f32 = 2.;
    let v = (t * EXPOSURE) / (1.0 + t * EXPOSURE);
    const INV_GAMMA: f32 = 1.0 / 1.15;
    v.powf(INV_GAMMA).clamp(0.0, 1.0)
}

fn bilerp_scalar(
    f: &[f32],
    idx00: usize,
    idx10: usize,
    idx01: usize,
    idx11: usize,
    tx: f32,
    ty: f32,
) -> f32 {
    let x0 = f[idx00] * (1.0 - tx) + f[idx10] * tx;
    let x1 = f[idx01] * (1.0 - tx) + f[idx11] * tx;
    x0 * (1.0 - ty) + x1 * ty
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

fn hue_to_rgb(h: f32) -> (f32, f32, f32) {
    let h = h.fract() * 6.0;
    let c = 1.0;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = 0.0;
    (r1 + m, g1 + m, b1 + m)
}
