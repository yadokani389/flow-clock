#import bevy_sprite::mesh2d_vertex_output::VertexOutput

struct FlowParams {
    grid_size: vec2<f32>,
    screen_size: vec2<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var field_tex: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var<uniform> params: FlowParams;

fn tone_map_density(d: f32) -> f32 {
    let exposure = 2.5;
    let v = (d * exposure) / (1.0 + d * exposure);
    let inv_gamma = 1.0 / 1.3;
    return clamp(pow(v, inv_gamma), 0.0, 1.0);
}

fn tone_map_temperature(t: f32) -> f32 {
    let exposure = 2.0;
    let v = (t * exposure) / (1.0 + t * exposure);
    let inv_gamma = 1.0 / 1.15;
    return clamp(pow(v, inv_gamma), 0.0, 1.0);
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
    let grid = params.grid_size - vec2(1.0, 1.0);
    let gpos = uv_clamped * grid;
    let base = floor(gpos);
    let frac = fract(gpos);

    let max_x = i32(params.grid_size.x) - 1;
    let max_y = i32(params.grid_size.y) - 1;

    let x0 = clamp(i32(base.x), 0, max_x);
    let y0 = clamp(i32(base.y), 0, max_y);
    let x1 = clamp(x0 + 1, 0, max_x);
    let y1 = clamp(y0 + 1, 0, max_y);

    let p00 = textureLoad(field_tex, vec2<i32>(x0, y0), 0);
    let p10 = textureLoad(field_tex, vec2<i32>(x1, y0), 0);
    let p01 = textureLoad(field_tex, vec2<i32>(x0, y1), 0);
    let p11 = textureLoad(field_tex, vec2<i32>(x1, y1), 0);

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
    let uv_raw = input.world_position.xy / params.screen_size + vec2(0.5, 0.5);
    let uv = vec2(uv_raw.x, 1.0 - uv_raw.y);

    let fields = sample_fields(uv);
    let texel = vec2(1.0, 1.0) / params.grid_size;

    let s_n = sample_fields(uv + vec2(0.0, -texel.y));
    let s_s = sample_fields(uv + vec2(0.0, texel.y));
    let s_e = sample_fields(uv + vec2(texel.x, 0.0));
    let s_w = sample_fields(uv + vec2(-texel.x, 0.0));

    let obs_center = fields.z;
    let obs_edge = max(max(s_n.z, s_s.z), max(s_e.z, s_w.z));

    if obs_center > 0.5 {
        return vec4(0.0, 0.0, 0.0, 1.0);
    }

    // 1px colored outline on non-obstacle pixels touching an obstacle.
    if obs_edge > 0.5 {
        let dens_n = max(fields.x, 0.2);
        let temp_n = fields.y;
        let brightness = max(tone_map_density(dens_n), 0.6);
        let tt = tone_map_temperature(temp_n);
        let rgb = hue_to_rgb(0.6 + 0.5 * tt);
        return vec4(rgb * brightness, 1.0);
    }

    let brightness = tone_map_density(fields.x);
    let tt = tone_map_temperature(fields.y);
    let rgb = hue_to_rgb(0.6 + 0.5 * tt);
    // Multiply color by brightness so low-density areas stay dark while hue follows temperature.
    return vec4(rgb * brightness, brightness);
}
