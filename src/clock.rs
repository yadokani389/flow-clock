use crate::sim::GRID_SIZE;
use bevy::prelude::Resource;
use chrono::{Local, Timelike};

// Bigger, wide layout to fill screen
const CELL_W: usize = 2; // pixel width for bitmap font
const CELL_H: usize = 5; // pixel height (double the width to stretch vertically)
const DIGIT_COLS: usize = 5;
const DIGIT_ROWS: usize = 5;
const DIGIT_W: usize = DIGIT_COLS * CELL_W;
const DIGIT_H: usize = DIGIT_ROWS * CELL_H;
const DIGIT_SPACING: usize = 8;
const COLON_W: usize = CELL_W;
const COLON_H: usize = CELL_H;
const COLON_GAP: usize = CELL_H;

pub fn init_mask() -> Vec<f32> {
    vec![0.0; GRID_SIZE * GRID_SIZE]
}

#[derive(Clone, Resource)]
pub struct ClockField {
    pub current: Vec<f32>,
    pub last_minute: i32,
}

impl ClockField {
    pub fn new() -> Self {
        let mut current = init_mask();
        let (h, m) = now_hm();
        draw_time(&mut current, h, m);
        Self {
            current,
            last_minute: m,
        }
    }

    pub fn update(&mut self) {
        let (h, m) = now_hm();
        if m != self.last_minute {
            self.last_minute = m;
            draw_time(&mut self.current, h, m);
        }
    }
}

fn now_hm() -> (i32, i32) {
    let now = Local::now();
    (now.hour() as i32, now.minute() as i32)
}

fn draw_time(buf: &mut [f32], hour: i32, minute: i32) {
    buf.fill(0.0);
    let h1 = hour / 10;
    let h2 = hour % 10;
    let m1 = minute / 10;
    let m2 = minute % 10;

    // layout
    let total_w = DIGIT_W * 4 + DIGIT_SPACING * 4 + COLON_W;
    let origin_x = (GRID_SIZE.saturating_sub(total_w)) / 2;
    let origin_y = (GRID_SIZE.saturating_sub(DIGIT_H)) / 2;

    let mut x = origin_x;
    draw_digit(buf, h1 as u8, x, origin_y);
    x += DIGIT_W + DIGIT_SPACING;
    draw_digit(buf, h2 as u8, x, origin_y);
    x += DIGIT_W + DIGIT_SPACING;
    draw_colon(buf, x, origin_y + COLON_GAP);
    x += COLON_W + DIGIT_SPACING;
    draw_digit(buf, m1 as u8, x, origin_y);
    x += DIGIT_W + DIGIT_SPACING;
    draw_digit(buf, m2 as u8, x, origin_y);

    blur_once(buf);
}

fn draw_colon(buf: &mut [f32], x: usize, y: usize) {
    fill_rect(buf, x, y, COLON_W, COLON_H, 1.0);
    fill_rect(buf, x, y + COLON_H + COLON_GAP, COLON_W, COLON_H, 1.0);
}

fn draw_digit(buf: &mut [f32], d: u8, x: usize, y: usize) {
    // 7x10 bitmap font; '#'=fill, '.'=empty (outline only)
    const DIGIT_BITMAP: [[&str; 5]; 10] = [
        ["#####", "#...#", "#...#", "#...#", "#####"], // 0
        ["..#..", "..#..", "..#..", "..#..", "..#.."], // 1
        ["#####", "....#", "#####", "#....", "#####"], // 2
        ["#####", "....#", "#####", "....#", "#####"], // 3
        ["#...#", "#...#", "#####", "....#", "....#"], // 4
        ["#####", "#....", "#####", "....#", "#####"], // 5
        ["#####", "#....", "#####", "#...#", "#####"], // 6
        ["#####", "....#", "....#", "....#", "....#"], // 7
        ["#####", "#...#", "#####", "#...#", "#####"], // 8
        ["#####", "#...#", "#####", "....#", "#####"], // 9
    ];

    let bmp = &DIGIT_BITMAP[d as usize];
    for (row, line) in bmp.iter().enumerate() {
        for (col, ch) in line.bytes().enumerate() {
            if ch == b'#' {
                fill_rect(buf, x + col * CELL_W, y + row * CELL_H, CELL_W, CELL_H, 1.0);
            }
        }
    }
}

fn fill_rect(buf: &mut [f32], x: usize, y: usize, w: usize, h: usize, v: f32) {
    let xmax = (x + w).min(GRID_SIZE);
    let ymax = (y + h).min(GRID_SIZE);
    for yy in y..ymax {
        let row = yy * GRID_SIZE;
        for xx in x..xmax {
            buf[row + xx] = v;
        }
    }
}

fn blur_once(buf: &mut [f32]) {
    // simple 3x3 box blur
    let tmp = buf.to_vec();
    for y in 1..GRID_SIZE - 1 {
        let row = y * GRID_SIZE;
        for x in 1..GRID_SIZE - 1 {
            let mut acc = 0.0;
            for ky in -1..=1 {
                for kx in -1..=1 {
                    let iy = y as isize + ky;
                    let ix = x as isize + kx;
                    let idx = (iy as usize) * GRID_SIZE + ix as usize;
                    acc += tmp[idx];
                }
            }
            buf[row + x] = acc / 9.0;
        }
    }
}
