use bevy::prelude::*;

pub const GRID_SIZE: usize = 128;
pub const DIFFUSION: f32 = 0.00003;
pub const VISCOSITY: f32 = 0.00001;
pub const ITERATIONS: usize = 8;
pub const DENSITY_DECAY: f32 = 0.98;
pub const TEMPERATURE_DECAY: f32 = 0.985;
pub const TEMPERATURE_MAX: f32 = 6.0;
pub const TIME_STEP: f32 = 1.0 / 60.0;
pub const VELOCITY_DECAY: f32 = 0.975;

#[derive(Resource)]
pub struct FluidSim {
    pub w: usize,
    pub h: usize,
    pub dens: Vec<f32>,
    pub dens_prev: Vec<f32>,
    pub temp: Vec<f32>,
    pub temp_prev: Vec<f32>,
    pub vx: Vec<f32>,
    pub vy: Vec<f32>,
    pub vx_prev: Vec<f32>,
    pub vy_prev: Vec<f32>,
    pub p: Vec<f32>,
    pub div: Vec<f32>,
}

impl FluidSim {
    pub fn new(w: usize, h: usize) -> Self {
        let size = w * h;
        Self {
            w,
            h,
            dens: vec![0.0; size],
            dens_prev: vec![0.0; size],
            temp: vec![2.0; size],
            temp_prev: vec![2.0; size],
            vx: vec![0.0; size],
            vy: vec![0.0; size],
            vx_prev: vec![0.0; size],
            vy_prev: vec![0.0; size],
            p: vec![0.0; size],
            div: vec![0.0; size],
        }
    }

    fn add_source(target: &mut [f32], source: &[f32], dt: f32) {
        for (t, s) in target.iter_mut().zip(source.iter()) {
            *t += dt * s;
        }
    }

    fn set_bnd(b: i32, x: &mut [f32], w: usize, h: usize) {
        for i in 1..w - 1 {
            x[i] = if b == 2 { -x[i + w] } else { x[i + w] };
            x[i + (h - 1) * w] = if b == 2 {
                -x[i + (h - 2) * w]
            } else {
                x[i + (h - 2) * w]
            };
        }
        for j in 1..h - 1 {
            x[j * w] = if b == 1 { -x[1 + j * w] } else { x[1 + j * w] };
            x[(w - 1) + j * w] = if b == 1 {
                -x[(w - 2) + j * w]
            } else {
                x[(w - 2) + j * w]
            };
        }
        x[0] = 0.5 * (x[1] + x[w]);
        x[w - 1] = 0.5 * (x[w - 2] + x[2 * w - 1]);
        x[(h - 1) * w] = 0.5 * (x[(h - 2) * w] + x[(h - 1) * w + 1]);
        x[w * h - 1] = 0.5 * (x[w * h - 2] + x[w * (h - 1) - 1]);
    }

    fn lin_solve(
        b: i32,
        x: &mut [f32],
        x0: &[f32],
        a: f32,
        c: f32,
        iter: usize,
        w: usize,
        h: usize,
    ) {
        for _ in 0..iter {
            for j in 1..h - 1 {
                for i in 1..w - 1 {
                    let idx = i + j * w;
                    x[idx] =
                        (x0[idx] + a * (x[idx - 1] + x[idx + 1] + x[idx - w] + x[idx + w])) / c;
                }
            }
            Self::set_bnd(b, x, w, h);
        }
    }

    fn diffuse(
        b: i32,
        x: &mut [f32],
        x0: &[f32],
        diff: f32,
        dt: f32,
        iter: usize,
        w: usize,
        h: usize,
    ) {
        let a = dt * diff * (w - 2) as f32 * (h - 2) as f32;
        Self::lin_solve(b, x, x0, a, 1.0 + 4.0 * a, iter, w, h);
    }

    fn project(
        vx: &mut [f32],
        vy: &mut [f32],
        p: &mut [f32],
        div: &mut [f32],
        iter: usize,
        w: usize,
        h: usize,
    ) {
        for j in 1..h - 1 {
            for i in 1..w - 1 {
                let idx = i + j * w;
                div[idx] =
                    -0.5 * (vx[idx + 1] - vx[idx - 1] + vy[idx + w] - vy[idx - w]) / (w as f32);
                p[idx] = 0.0;
            }
        }
        Self::set_bnd(0, div, w, h);
        Self::set_bnd(0, p, w, h);

        Self::lin_solve(0, p, div, 1.0, 4.0, iter, w, h);

        for j in 1..h - 1 {
            for i in 1..w - 1 {
                let idx = i + j * w;
                vx[idx] -= 0.5 * (p[idx + 1] - p[idx - 1]) * (w as f32);
                vy[idx] -= 0.5 * (p[idx + w] - p[idx - w]) * (h as f32);
            }
        }
        Self::set_bnd(1, vx, w, h);
        Self::set_bnd(2, vy, w, h);
    }

    fn advect(
        b: i32,
        d: &mut [f32],
        d0: &[f32],
        vx: &[f32],
        vy: &[f32],
        dt: f32,
        w: usize,
        h: usize,
    ) {
        let w_f = w as f32;
        let h_f = h as f32;
        for j in 1..h - 1 {
            for i in 1..w - 1 {
                let idx = i + j * w;
                let mut x = i as f32 - dt * vx[idx] * w_f;
                let mut y = j as f32 - dt * vy[idx] * h_f;

                x = x.clamp(0.5, w_f - 1.5);
                y = y.clamp(0.5, h_f - 1.5);

                let i0 = x.floor() as usize;
                let i1 = i0 + 1;
                let j0 = y.floor() as usize;
                let j1 = j0 + 1;

                let s1 = x - i0 as f32;
                let s0 = 1.0 - s1;
                let t1 = y - j0 as f32;
                let t0 = 1.0 - t1;

                d[idx] = s0 * (t0 * d0[i0 + j0 * w] + t1 * d0[i0 + j1 * w])
                    + s1 * (t0 * d0[i1 + j0 * w] + t1 * d0[i1 + j1 * w]);
            }
        }
        Self::set_bnd(b, d, w, h);
    }

    pub fn step(&mut self, dt: f32) {
        Self::add_source(&mut self.dens, &self.dens_prev, dt);
        Self::add_source(&mut self.temp, &self.temp_prev, dt);
        Self::add_source(&mut self.vx, &self.vx_prev, dt);
        Self::add_source(&mut self.vy, &self.vy_prev, dt);

        self.dens_prev.fill(0.0);
        self.temp_prev.fill(0.0);
        self.vx_prev.fill(0.0);
        self.vy_prev.fill(0.0);

        // Diffuse velocity
        Self::diffuse(
            1,
            &mut self.vx_prev,
            &self.vx,
            VISCOSITY,
            dt,
            ITERATIONS,
            self.w,
            self.h,
        );
        Self::diffuse(
            2,
            &mut self.vy_prev,
            &self.vy,
            VISCOSITY,
            dt,
            ITERATIONS,
            self.w,
            self.h,
        );

        // Project
        Self::project(
            &mut self.vx_prev,
            &mut self.vy_prev,
            &mut self.p,
            &mut self.div,
            ITERATIONS,
            self.w,
            self.h,
        );

        // Advect velocity
        Self::advect(
            1,
            &mut self.vx,
            &self.vx_prev,
            &self.vx_prev,
            &self.vy_prev,
            dt,
            self.w,
            self.h,
        );
        Self::advect(
            2,
            &mut self.vy,
            &self.vy_prev,
            &self.vx_prev,
            &self.vy_prev,
            dt,
            self.w,
            self.h,
        );

        // Project again
        Self::project(
            &mut self.vx,
            &mut self.vy,
            &mut self.p,
            &mut self.div,
            ITERATIONS,
            self.w,
            self.h,
        );

        // Diffuse density
        Self::diffuse(
            0,
            &mut self.dens_prev,
            &self.dens,
            DIFFUSION,
            dt,
            ITERATIONS,
            self.w,
            self.h,
        );
        Self::advect(
            0,
            &mut self.dens,
            &self.dens_prev,
            &self.vx,
            &self.vy,
            dt,
            self.w,
            self.h,
        );

        // Diffuse temperature
        Self::diffuse(
            0,
            &mut self.temp_prev,
            &self.temp,
            DIFFUSION,
            dt,
            ITERATIONS,
            self.w,
            self.h,
        );
        Self::advect(
            0,
            &mut self.temp,
            &self.temp_prev,
            &self.vx,
            &self.vy,
            dt,
            self.w,
            self.h,
        );

        // Decay
        for d in self.dens.iter_mut() {
            *d *= DENSITY_DECAY;
        }
        for t in self.temp.iter_mut() {
            *t *= TEMPERATURE_DECAY;
            *t = t.min(TEMPERATURE_MAX);
        }

        let (mut sum_vx, mut sum_vy) = (0.0, 0.0);

        for (vx, vy) in self.vx.iter_mut().zip(self.vy.iter_mut()) {
            *vx *= VELOCITY_DECAY;
            *vy *= VELOCITY_DECAY;
            sum_vx += *vx;
            sum_vy += *vy;
        }

        let count = (self.w * self.h) as f32;
        let mean_vx = sum_vx / count;
        let mean_vy = sum_vy / count;

        for (vx, vy) in self.vx.iter_mut().zip(self.vy.iter_mut()) {
            *vx -= mean_vx;
            *vy -= mean_vy;
        }
    }
}
