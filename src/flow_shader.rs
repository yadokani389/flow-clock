use bevy::{
    asset::embedded_asset,
    prelude::*,
    render::{
        render_resource::{AsBindGroup, ShaderType},
        storage::ShaderStorageBuffer,
    },
    shader::ShaderRef,
    sprite_render::{Material2d, Material2dPlugin},
};

use crate::{Obstacles, sim::FluidSim};

pub struct FlowShaderPlugin;

impl Plugin for FlowShaderPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "flow_shader.wgsl");
        app.add_plugins(Material2dPlugin::<FlowShader>::default())
            .add_systems(Update, update_gpu_data);
    }
}

#[derive(Asset, AsBindGroup, TypePath, Debug, Clone, Default)]
pub struct FlowShader {
    #[storage(0, read_only)]
    pub sim: Handle<ShaderStorageBuffer>,
    #[uniform(1)]
    pub uniforms: FlowShaderUniforms,
}

#[derive(ShaderType, Debug, Clone, Default)]
pub struct FlowShaderUniforms {
    pub temp_color_offset: f32,
    pub temp_color_scale: f32,
    pub density_exposure: f32,
    pub density_inv_gamma: f32,
    pub temp_exposure: f32,
    pub temp_inv_gamma: f32,
}

impl Material2d for FlowShader {
    fn fragment_shader() -> ShaderRef {
        "embedded://flow_clock/flow_shader.wgsl".into()
    }
}

pub fn update_gpu_data(
    sim: Res<FluidSim>,
    obstacles: Res<Obstacles>,
    mut shader: ResMut<Assets<FlowShader>>,
    mut buffers: ResMut<Assets<ShaderStorageBuffer>>,
) {
    let Some((_, shader)) = shader.iter_mut().next() else {
        return;
    };

    let Some(data) = buffers.get_mut(&shader.sim).and_then(|b| b.data.as_mut()) else {
        return;
    };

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

        data[base..base + 4].copy_from_slice(&dens_bytes);
        data[base + 4..base + 8].copy_from_slice(&temp_bytes);
        data[base + 8..base + 12].copy_from_slice(&obs_bytes);
    }
}
