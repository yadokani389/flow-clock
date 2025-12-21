use std::path::Path;

use bevy::ecs::resource::Resource;
use bevy_live_wallpaper::{WallpaperDisplayMode, WallpaperTargetMonitor};
use serde::Deserialize;

#[derive(Deserialize, Resource, Debug, Clone)]
#[serde(default)]
pub struct AppConfig {
    pub wallpaper_target: WallpaperTarget,
    // Simulation Physics
    pub viscosity: f32,
    pub diffusion: f32,
    pub density_decay: f32,
    pub temperature_decay: f32,
    pub velocity_decay: f32,
    pub buoyancy_force: f32,
    // Rendering & Color
    pub temp_color_offset: f32,
    pub temp_color_scale: f32,
    pub density_exposure: f32,
    pub density_inv_gamma: f32,
    pub temp_exposure: f32,
    pub temp_inv_gamma: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            wallpaper_target: WallpaperTarget::Primary,
            // Simulation Physics
            viscosity: 0.00001,
            diffusion: 0.00003,
            density_decay: 0.98,
            temperature_decay: 0.985,
            velocity_decay: 0.975,
            buoyancy_force: 1.2,
            // Rendering & Color
            temp_color_offset: 0.667,
            temp_color_scale: 0.35,
            density_exposure: 1.5,
            density_inv_gamma: 1.0,
            temp_exposure: 2.0,
            temp_inv_gamma: 0.8,
        }
    }
}

impl AppConfig {
    pub fn load_from_file(path: &Path) -> Self {
        let config_str = std::fs::read_to_string(path).unwrap_or_default();
        let config: Self = toml::from_str(&config_str).unwrap();
        config
    }
}

#[derive(Deserialize, PartialEq, Debug, Clone, Copy)]
pub enum WallpaperTarget {
    Primary,
    Index(usize),
    All,
    Windowed,
}

impl From<WallpaperTarget> for WallpaperTargetMonitor {
    fn from(target: WallpaperTarget) -> Self {
        match target {
            WallpaperTarget::Primary => WallpaperTargetMonitor::Primary,
            WallpaperTarget::Index(index) => WallpaperTargetMonitor::Index(index),
            WallpaperTarget::All => WallpaperTargetMonitor::All,
            WallpaperTarget::Windowed => WallpaperTargetMonitor::Primary,
        }
    }
}

impl From<WallpaperTarget> for WallpaperDisplayMode {
    fn from(target: WallpaperTarget) -> Self {
        match target {
            WallpaperTarget::Windowed => WallpaperDisplayMode::Windowed,
            _ => WallpaperDisplayMode::Wallpaper,
        }
    }
}
