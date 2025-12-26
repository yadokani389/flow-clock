#import bevy_sprite::mesh2d_vertex_output::VertexOutput
#import bevy_render::view::View

struct Uniforms {
    temp_color_offset: f32,
    temp_color_scale: f32,
    density_exposure: f32,
    density_inv_gamma: f32,
    temp_exposure: f32,
    temp_inv_gamma: f32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<storage, read> sim: array<vec4<f32>, 16384>; // GRID_SIZE * GRID_SIZE
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var<uniform> uniforms: Uniforms;

const GRID_SIZE = 128;

fn s_curve(x: f32) -> f32 {
    return x * x * (3.0 - 2.0 * x);
}

fn tone_map_density(d: f32) -> f32 {
    let v = (d * uniforms.density_exposure) / (1.0 + d * uniforms.density_exposure);
    let y = clamp(pow(v, uniforms.density_inv_gamma), 0.0, 1.0);
    return s_curve(y);
}

fn tone_map_temperature(t: f32) -> f32 {
    let v = (t * uniforms.temp_exposure) / (1.0 + t * uniforms.temp_exposure);
    let y = clamp(pow(v, uniforms.temp_inv_gamma), 0.0, 1.0);
    return s_curve(s_curve(y));
}

fn hue_to_rgb(h: f32) -> vec3<f32> {
    let hh = fract(h) * 6.0;
    let c = 1.0;
    let x = c * (1.0 - abs((hh % 2.0) - 1.0));
    let region = i32(floor(hh));
    switch region {
        case 0: { return vec3(c, x, 0.0); }
        case 1: { return vec3(x, c, 0.0); }
        case 2: { return vec3(0.0, c, x); }
        case 3: { return vec3(0.0, x, c); }
        case 4: { return vec3(x, 0.0, c); }
        default: { return vec3(c, 0.0, x); }
    }
}

fn sample_fields(uv: vec2<f32>) -> vec3<f32> {
    let uv_clamped = clamp(uv, vec2(0.0, 0.0), vec2(1.0, 1.0));
    let grid = vec2(f32(GRID_SIZE), f32(GRID_SIZE));
    let gpos = uv_clamped * grid - vec2(0.5, 0.5);
    let base = floor(gpos);
    let frac = fract(gpos);

    let max_x = GRID_SIZE - 1;
    let max_y = GRID_SIZE - 1;

    let x0 = clamp(i32(base.x), 0, max_x);
    let y0 = clamp(i32(base.y), 0, max_y);
    let x1 = clamp(x0 + 1, 0, max_x);
    let y1 = clamp(y0 + 1, 0, max_y);

    let p00 = sim[y0 * GRID_SIZE + x0];
    let p10 = sim[y0 * GRID_SIZE + x1];
    let p01 = sim[y1 * GRID_SIZE + x0];
    let p11 = sim[y1 * GRID_SIZE + x1];

    let dens0 = mix(p00.x, p10.x, frac.x);
    let dens1 = mix(p01.x, p11.x, frac.x);
    let dens = mix(dens0, dens1, frac.y);

    let temp0 = mix(p00.y, p10.y, frac.x);
    let temp1 = mix(p01.y, p11.y, frac.x);
    let temp = mix(temp0, temp1, frac.y);

    let obs = max(max(p00.z, p10.z), max(p01.z, p11.z));

    return vec3(dens, temp, obs);
}

@fragment
fn fragment(input: VertexOutput) -> @location(0) vec4<f32> {
    // Derive UV from world position so it works even if mesh UVs are absent.
    // Flip Y because world Y+ is up, but texture V+ is down.
    let uv_raw = input.world_position.xy / view.viewport.zw + vec2(0.5, 0.5);
    let uv = vec2(uv_raw.x, 1.0 - uv_raw.y);

    let fields = sample_fields(uv);
    let texel = vec2(1.0, 1.0) / GRID_SIZE;

    let s_n = sample_fields(uv + vec2(0.0, -texel.y));
    let s_s = sample_fields(uv + vec2(0.0, texel.y));
    let s_e = sample_fields(uv + vec2(texel.x, 0.0));
    let s_w = sample_fields(uv + vec2(-texel.x, 0.0));
    let s_ne = sample_fields(uv + vec2(texel.x, -texel.y));
    let s_nw = sample_fields(uv + vec2(-texel.x, -texel.y));
    let s_se = sample_fields(uv + vec2(texel.x, texel.y));
    let s_sw = sample_fields(uv + vec2(-texel.x, texel.y));

    let obs_center = fields.z;
    let obs_edge = max(max(s_n.z, s_s.z), max(s_e.z, s_w.z));

    if 0.5 < obs_center {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }

    let dens_blur = (fields.x * 4.0 + (s_n.x + s_s.x + s_e.x + s_w.x) * 2.0 + (s_ne.x + s_nw.x + s_se.x + s_sw.x)) / 16.0;
    let temp_blur = (fields.y * 4.0 + (s_n.y + s_s.y + s_e.y + s_w.y) * 2.0 + (s_ne.y + s_nw.y + s_se.y + s_sw.y)) / 16.0;

    var brightness = tone_map_density(dens_blur);
    let tt = tone_map_temperature(temp_blur);
    let rgb = hue_to_rgb(uniforms.temp_color_offset + uniforms.temp_color_scale * tt);

    if 0.5 < obs_edge {
        brightness = max(brightness, 0.8);
    }

    // Multiply color by brightness so low-density areas stay dark while hue follows temperature.
    return vec4(rgb * brightness, brightness);
}
