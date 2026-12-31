//! The background pictures of the new tab page. They are painted here, for the size of
//! the screen, instead of being shipped: that keeps the program small, the pictures sharp
//! and lets some of them wear the colour of the theme.

use std::path::{Path, PathBuf};

use crate::jpeg;
use crate::settings::SCENES;

type Color = [f32; 3];

/// Longer sides are left to the engine to stretch; more would only take memory.
const MOST: usize = 2560;
const LEAST: usize = 64;
const QUALITY: u16 = 91;
/// Raised when a scene is painted differently, so that nobody keeps the old picture.
const EDITION: u32 = 1;

fn rgb(color: u32) -> Color {
    [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.0)
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn times(a: Color, by: f32) -> Color {
    a.map(|v| v * by)
}

/// Light laid over light: never brighter than white.
fn glow(a: Color, b: Color) -> Color {
    std::array::from_fn(|i| 1.0 - (1.0 - a[i].clamp(0.0, 1.0)) * (1.0 - b[i].clamp(0.0, 1.0)))
}

/// 0 below `from`, 1 above `to`, and a soft way between.
fn smooth(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Colours from top to bottom, each with where it is reached.
fn along(stops: &[(f32, u32)], at: f32) -> Color {
    let next = stops.iter().position(|(from, _)| *from >= at).unwrap_or(stops.len() - 1);
    let (to, b) = stops[next];
    let (from, a) = stops[next.saturating_sub(1)];
    mix(rgb(a), rgb(b), if to > from { (at - from) / (to - from) } else { 1.0 })
}

/// Always the same number from 0 to 1 for the same place.
fn chance(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77) ^ seed.wrapping_mul(0xc2b2_ae3d);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

/// Smooth hills between random heights, from 0 to 1.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (left, top) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (soft(x - left), soft(y - top));
    let (i, j) = (left as i32, top as i32);
    let at = |dx, dy| chance(i + dx, j + dy, seed);
    let above = at(0, 0) + (at(1, 0) - at(0, 0)) * u;
    let below = at(0, 1) + (at(1, 1) - at(0, 1)) * u;
    above + (below - above) * v
}

/// Hills with smaller hills on them.
fn hills(x: f32, y: f32, layers: u32, seed: u32) -> f32 {
    let (mut sum, mut part, mut size, mut whole) = (0.0, 0.5, 1.0, 0.0);
    for layer in 0..layers {
        sum += part * noise(x * size, y * size, seed + layer);
        whole += part;
        part *= 0.5;
        size *= 2.03;
    }
    sum / whole
}

/// The colour of a place. `x` goes from left to right with 0 in the middle, `y` from 0 at
/// the top to 1 at the bottom; both are measured in heights of the picture.
fn color(scene: &str, accent: u32, x: f32, y: f32) -> Color {
    match scene {
        "ridge" => ridge(x, y),
        "dune" => dune(x, y),
        "contour" => contour(x, y),
        "nebula" => nebula(x, y),
        "horizon" => horizon(x, y),
        "fold" => fold(accent, x, y),
        "reed" => reed(x, y),
        "borealis" => aurora(x, y),
        "pines" => pines(x, y),
        "canyon" => canyon(x, y),
        "bloom" => bloom(x, y),
        _ => silk(accent, x, y),
    }
}

/// The accent of any theme as a deep, a full and a light tone.
fn tones(accent: u32) -> [Color; 3] {
    let own = rgb(accent);
    let most = own.iter().fold(0.01f32, |a, b| a.max(*b));
    let least = own.iter().fold(1.0f32, |a, b| a.min(*b));
    // More of what makes it a colour, whether it was made for light or for dark windows.
    let pure = own.map(|v| ((v - least * 0.72) / (most - least * 0.72)).clamp(0.0, 1.0));
    let deep = mix(times(pure, 0.16), [0.035, 0.035, 0.055], 0.45);
    [deep, times(pure, 0.66), mix(pure, [1.0; 3], 0.35)]
}

/// Cloth in long folds, with the light from the upper right.
fn silk(accent: u32, x: f32, y: f32) -> Color {
    let [deep, full, light] = tones(accent);
    let height = |x: f32, y: f32| {
        let bend = hills(x * 0.62 + 3.0, y * 0.70 + 1.0, 2, 11);
        let flow = (y * 1.02 - x * 0.50) * 5.2 + bend * 7.5;
        let small = hills(x * 0.85 + 8.0, y * 0.85, 2, 29);
        flow.sin() + 0.42 * (flow * 1.93 + small * 7.0).sin() + 0.16 * (flow * 3.7 - small * 9.0).sin()
    };
    const STEP: f32 = 0.002;
    const DEEP: f32 = 0.105;
    let here = height(x, y);
    let (nx, ny) = ((here - height(x + STEP, y)) / STEP * DEEP, (here - height(x, y + STEP)) / STEP * DEEP);
    let long = (nx * nx + ny * ny + 1.0).sqrt();
    let toward = |lx: f32, ly: f32, lz: f32| ((nx * lx + ny * ly + lz) / long).max(0.0);
    let lit = toward(0.46, -0.62, 0.635);
    let shine = toward(0.25, -0.34, 0.906).powi(26);
    // It sinks into the dark at the top, where nothing should distract.
    let room = 0.16 + 0.84 * smooth(0.05, 1.05, y * 0.85 + x * 0.16 + 0.12);
    let cloth = mix(deep, full, lit.powf(1.7) * room);
    glow(cloth, times(light, shine * room * 0.30))
}

/// Mountains, one behind the other, before the sun is up.
fn ridge(x: f32, y: f32) -> Color {
    let sky = along(&[(0.0, 0x15243c), (0.20, 0x38506f), (0.37, 0x8f7f90), (0.52, 0xdcab8f)], y);
    let sun = ((x - 0.42).powi(2) + (y - 0.50).powi(2)).sqrt();
    let mut picture = glow(sky, times(rgb(0xffcf9a), (-sun * 4.6).exp() * 0.5));
    const FAR: u32 = 0x8b7c90;
    const NEAR: u32 = 0x0b1520;
    for layer in 0..6u32 {
        let depth = layer as f32 / 5.0;
        let wide = 1.1 + depth * 0.9;
        let shape = hills(x * wide + layer as f32 * 7.3, layer as f32 * 3.1, 6, 40 + layer);
        let top = 0.43 + depth * 0.42 - (shape - 0.5) * (0.46 + depth * 0.10);
        let inside = smooth(-0.0012, 0.0012, y - top);
        if inside > 0.0 {
            let rock = mix(rgb(FAR), rgb(NEAR), depth.powf(0.7));
            // Mist lies at the foot of each and thins out in front.
            let mist = smooth(-0.04, 0.24, y - 0.43 - depth * 0.42) * (1.0 - depth) * 0.70;
            picture = mix(picture, mix(rock, rgb(0xd9ab96), mist), inside);
        }
    }
    picture
}

/// Sand at sunset: one side of each crest has the light, the other the shadow.
fn dune(x: f32, y: f32) -> Color {
    let sky = along(&[(0.0, 0x1d1a3a), (0.30, 0x5b3560), (0.50, 0xc6645c), (0.62, 0xf3a26a)], y);
    let sun = ((x + 0.44).powi(2) + (y - 0.40).powi(2)).sqrt();
    let mut picture = glow(sky, times(rgb(0xffc07a), (-sun * 5.0).exp() * 0.6));
    picture = mix(picture, rgb(0xffd9a0), smooth(0.062, 0.059, sun));
    for layer in 0..4u32 {
        let n = layer as f32;
        let crest = |x: f32| {
            let s = x * (1.15 - n * 0.13) + n * 2.37;
            0.53 + n * 0.115 + 0.085 * (s * 1.9).sin() * (0.7 + 0.3 * (s * 0.7 + 1.0).sin())
                + 0.03 * (s * 4.1 + 0.6).sin()
        };
        let top = crest(x);
        let inside = smooth(-0.001, 0.001, y - top);
        if inside <= 0.0 {
            continue;
        }
        let down = y - top;
        let slope = (crest(x + 0.012) - crest(x - 0.012)) / 0.024;
        // The edge between light and shadow runs down from the crest in a long curve.
        let turn = slope * 2.2 + (down * 5.0 + x * 1.3 + n).sin() * 0.55 - down * 1.4;
        let lit = smooth(-0.35, 0.45, turn);
        let ripple = ((down * 190.0 + (x * 7.0 + n).sin() * 5.0 + noise(x * 9.0, y * 26.0, 77 + layer) * 5.0).sin() * 0.5 + 0.5)
            * (0.035 + 0.02 * n) * smooth(0.0, 0.05, down);
        let near = n / 3.0;
        let bright = mix(rgb(0xd9785a), rgb(0xa9503f), near);
        let shade = mix(rgb(0x7a3d5c), rgb(0x24132c), near);
        let sand = mix(shade, bright, (lit - ripple).max(0.0));
        picture = mix(picture, mix(sand, rgb(0x1a0f22), smooth(0.10, 0.55, down) * (0.25 + near * 0.55)), inside);
    }
    picture
}

/// A map of high ground, drawn with lines of equal height.
fn contour(x: f32, y: f32) -> Color {
    let height = |x: f32, y: f32| {
        let bend = hills(x * 0.8 + 9.0, y * 0.8, 2, 5);
        hills(x * 1.05 + bend * 0.9, y * 1.05 + bend * 0.6, 4, 61)
    };
    let here = height(x, y);
    const STEP: f32 = 0.0008;
    let steep = ((height(x + STEP, y) - here).powi(2) + (height(x, y + STEP) - here).powi(2)).sqrt() / STEP;
    const LINES: f32 = 26.0;
    let level = here * LINES;
    let off = (level - level.round()).abs() / (steep * LINES).max(0.4);
    let is_main = (level.round() as i32).rem_euclid(5) == 0;
    let line = 1.0 - smooth(0.0, if is_main { 0.0026 } else { 0.0017 }, off);
    let high = smooth(0.28, 0.74, here);
    let ground = mix(rgb(0x0a1a20), rgb(0x16383a), high);
    let ink = mix(rgb(0x2b7a78), rgb(0xe9b872), smooth(0.5, 0.78, here));
    mix(ground, ink, line * if is_main { 0.78 } else { 0.36 })
}

/// Stars, a few of them bright.
fn stars(x: f32, y: f32, most: f32) -> f32 {
    let mut sum = 0.0;
    for (size, share, seed) in [(130.0, 0.10, 3u32), (62.0, 0.09, 4), (24.0, 0.07, 6)] {
        let (cx, cy) = ((x * size).floor(), (y * size).floor());
        let (i, j) = (cx as i32, cy as i32);
        if chance(i, j, seed) > share {
            continue;
        }
        let place = |s| 0.25 + 0.5 * chance(i, j, seed + s);
        let off = ((x * size - cx - place(10)).powi(2) + (y * size - cy - place(20)).powi(2)).sqrt() / size;
        let bright = chance(i, j, seed + 30);
        let wide = 0.0007 + 0.0011 * bright * bright * (62.0 / size).min(1.6);
        sum += (-(off / wide).powi(2)).exp() * (0.25 + 0.75 * bright);
    }
    (sum * most).min(1.0)
}

fn nebula(x: f32, y: f32) -> Color {
    let (a, b) = (hills(x * 1.3 + 4.0, y * 1.3, 4, 91), hills(x * 1.3, y * 1.3 + 8.0, 4, 97));
    let cloud = hills(x * 1.5 + a * 1.9, y * 1.5 + b * 1.9, 5, 103);
    let thin = hills(x * 3.2 + b * 2.4, y * 3.2 + a * 2.0, 5, 131);
    // A band of light from the lower left to the upper right.
    let band = (-((y - 0.60 + x * 0.36).powi(2) * 5.5)).exp();
    let dense = smooth(0.26, 0.70, cloud) * band;
    let mut picture = mix(rgb(0x060814), rgb(0x0d1230), y);
    picture = glow(picture, times(rgb(0x3a3fb0), dense * 0.70));
    picture = glow(picture, times(rgb(0xc03f8f), smooth(0.38, 0.76, thin) * band * smooth(0.22, 0.62, a) * 0.72));
    picture = glow(picture, times(rgb(0x2fa3b8), smooth(0.38, 0.72, b) * dense * 0.62));
    let dust = smooth(0.50, 0.72, hills(x * 2.3 + a * 2.0, y * 2.3 - b, 5, 151)) * band;
    picture = mix(picture, rgb(0x05060f), dust * 0.55);
    glow(picture, times([0.93, 0.95, 1.0], stars(x, y, 0.95)))
}

/// The edge of a planet with the sun about to rise over it.
fn horizon(x: f32, y: f32) -> Color {
    const RADIUS: f32 = 1.9;
    let (dx, dy) = (x, y - 0.70 - RADIUS);
    let far = (dx * dx + dy * dy).sqrt() - RADIUS;
    let toward = (-((x - 0.34) * 1.35).powi(2)).exp();
    let night = mix(rgb(0x05070f), rgb(0x0a1226), y);
    if far > 0.0 {
        let sky = glow(night, times([0.9, 0.94, 1.0], stars(x, y, 0.75) * smooth(0.0, 0.3, far)));
        let air = (-far * 13.0).exp() * (0.16 + 0.84 * toward);
        let rim = (-far * 90.0).exp() * (0.10 + 0.90 * toward);
        let sky = glow(sky, times(rgb(0x2f6be0), air * 0.62));
        let sky = glow(sky, times(rgb(0xff9b63), (-far * 30.0).exp() * toward.powi(3) * 0.60));
        return glow(sky, times(rgb(0xffe9d2), rim * 0.95));
    }
    let deep = -far;
    let ground = mix(rgb(0x04060c), rgb(0x070c18), hills(x * 3.0, y * 9.0, 4, 171));
    let edge = (-deep * 60.0).exp() * (0.10 + 0.90 * toward);
    glow(ground, times(rgb(0x4d8bff), edge * 0.55 + (-deep * 9.0).exp() * toward * 0.16))
}

/// Sheets of paper, each with its shadow on the next.
fn fold(accent: u32, x: f32, y: f32) -> Color {
    let [deep, full, light] = tones(accent);
    let sheet = |n: f32, x: f32| {
        let s = x * 0.9 + n * 1.7;
        0.10 + n * 0.155 + 0.13 * (s * 1.25 + 0.5).sin() + 0.045 * (s * 2.9).sin() + x * (0.10 - n * 0.02)
    };
    let mut picture = mix(times(deep, 0.72), deep, y);
    for layer in 0..6u32 {
        let n = layer as f32;
        let down = y - sheet(n, x);
        let tone = mix(deep, full, 0.12 + n * 0.155);
        let paper = mix(times(tone, 1.10), times(tone, 0.80), smooth(0.0, 0.34, down));
        // The shadow of this sheet falls on the one behind it.
        picture = times(picture, 1.0 - 0.46 * (down.min(0.0) * 26.0).exp());
        let inside = smooth(-0.0011, 0.0011, down);
        let edge = (-down.max(0.0) * 420.0).exp() * 0.20;
        picture = mix(picture, glow(paper, times(light, edge)), inside);
    }
    picture
}

/// Coloured light behind fluted glass.
fn reed(x: f32, y: f32) -> Color {
    const FLUTES: f32 = 21.0;
    let place = x * FLUTES;
    let across = place - place.floor() - 0.5;
    // Each flute shows a wide part of what is behind it, turned around.
    let behind = (place.floor() + 0.5) / FLUTES - across * 0.34;
    let spot = |cx: f32, cy: f32, wide: f32| (-((behind - cx).powi(2) + (y - cy).powi(2)) / (wide * wide)).exp();
    let mut picture = mix(rgb(0x0c0d1c), rgb(0x141029), y);
    for (cx, cy, wide, tone, much) in [
        (-0.62, 0.92, 0.52, 0x3b2fd0, 0.95),
        (0.10, 1.05, 0.46, 0xd0357f, 0.92),
        (0.66, 0.80, 0.40, 0xff7a3d, 0.90),
        (0.92, 0.30, 0.30, 0x6a2fb8, 0.55),
        (-0.10, 0.62, 0.30, 0x4c44c8, 0.45),
    ] {
        picture = glow(picture, times(rgb(tone), spot(cx, cy, wide) * much));
    }
    let round = 1.0 - (across * 2.0).powi(2) * 0.42;
    let shine = (-((across + 0.33) * 15.0).powi(2)).exp() * 0.10 * smooth(-0.1, 0.8, y);
    glow(times(picture, round), [shine; 3])
}

/// Northern lights over a dark ridge.
fn aurora(x: f32, y: f32) -> Color {
    let mut picture = along(&[(0.0, 0x040814), (0.55, 0x081b2a), (0.86, 0x123c44)], y);
    picture = glow(picture, times([0.9, 0.95, 1.0], stars(x, y, 0.8) * smooth(0.9, 0.3, y)));
    for (n, foot, tall, low, high, much) in [
        (0.0, 0.50, 0.40, 0x35e0a1, 0x3b55c8, 0.42),
        (1.0, 0.67, 0.34, 0x2fd6b4, 0x7a3fc0, 0.62),
        (2.0, 0.80, 0.26, 0x7cf0a0, 0x2f8fd0, 0.50),
    ] {
        let along_x = x * (1.05 + n * 0.22) + n * 3.7;
        let foot = foot + 0.16 * (along_x * 1.7 + 2.2 * noise(along_x * 0.9, n, 211)).sin() - x * 0.10;
        let up = foot - y;
        // Rays stand upright and are not all as tall.
        let rays = 0.45 + 0.55 * noise(along_x * 17.0 + (along_x * 3.0).sin() * 2.0, n, 223);
        let reach = tall * (0.45 + 0.75 * noise(along_x * 3.1, n + 5.0, 227));
        let light = if up >= 0.0 { (-up / reach).exp() * smooth(-0.004, 0.03, up) } else { 0.0 };
        let patch = smooth(0.24, 0.62, noise(along_x * 1.3 + 9.0, n, 229));
        let tone = mix(rgb(low), rgb(high), up / (tall * 1.1));
        picture = glow(picture, times(tone, light * rays * patch * much));
    }
    let edge = 0.90 - 0.07 * hills(x * 1.9 + 2.0, 0.5, 5, 233) - 0.03 * (x * 1.4).cos();
    mix(picture, mix(rgb(0x050d14), rgb(0x02060a), (y - edge) * 9.0), smooth(-0.0012, 0.0012, y - edge))
}

/// How far a row of firs reaches up at `x`, from 0 to 1.
fn firs(x: f32, y: f32, dense: f32, seed: u32) -> f32 {
    let place = x * dense;
    let mut most = 0.0f32;
    for i in -1..=1 {
        let cell = place.floor() as i32 + i;
        let middle = cell as f32 + 0.5 + 0.7 * (chance(cell, 1, seed) - 0.5);
        let tall = 0.55 + 0.45 * chance(cell, 2, seed);
        let off = (place - middle).abs();
        // Branches: the outline goes in and out on the way up.
        let up = off * 2.0;
        let steps = (y * dense * 3.4 - up * 0.5 + chance(cell, 3, seed) * 6.0).rem_euclid(1.0);
        most = most.max(tall * (1.0 - up * (1.05 + 0.75 * steps) - 0.10 * (1.0 - up).max(0.0).powi(6)));
    }
    most
}

/// Firs on hills, with fog between them.
fn pines(x: f32, y: f32) -> Color {
    let mut picture = along(&[(0.0, 0x1d3a47), (0.34, 0x3d6470), (0.62, 0x7f9d9f)], y);
    let sun = ((x - 0.52).powi(2) + (y - 0.42).powi(2)).sqrt();
    picture = glow(picture, times(rgb(0xffd9a8), (-sun * 4.6).exp() * 0.42));
    for n in 0..6u32 {
        let near = n as f32 / 5.0;
        let slope = 0.46 + near * 0.50 - 0.15 * hills(x * (1.5 - near * 0.6) + n as f32 * 5.3, 0.3, 3, 241 + n) + 0.05 * (x * 2.0 + n as f32 * 2.1).sin();
        let dense = 34.0 - near * 24.0;
        let top = slope - firs(x, y, dense, 251 + n) * (0.050 + near * 0.115);
        let tone = mix(rgb(0x5b7f86), rgb(0x06151a), near.powf(0.62));
        // Fog gathers at the foot of each row.
        let fog = smooth(0.02, 0.26, y - slope + 0.06) * (1.0 - near) * 0.62;
        let trees = mix(tone, rgb(0x8dabad), fog);
        picture = mix(picture, trees, smooth(-0.0012, 0.0012, y - top));
    }
    picture
}

/// Walls of a narrow canyon, washed smooth, with the light coming from above.
fn canyon(x: f32, y: f32) -> Color {
    let bend = hills(x * 0.9 + 2.0, y * 0.9 + 5.0, 3, 263);
    let flow = x * 1.5 + 0.55 * (y * 2.6 + bend * 4.2).sin() + bend * 1.7;
    let wave = flow * 4.4;
    let across = wave - wave.floor();
    let wall = wave.floor() as i32;
    // Each wall rises softly and breaks off at a sharp edge.
    let lit = (smooth(0.0, 1.0, across).powf(1.5) * smooth(1.0, 0.985, across)) * (0.55 + 0.45 * chance(wall, 7, 269));
    let layers = noise(flow * 3.0, (y + bend * 0.6) * 30.0, 271) * 0.62 + noise(flow * 9.0, (y + bend * 0.6) * 84.0, 277) * 0.38;
    let sun = smooth(-0.7, 0.9, x * 0.9 + y * 0.85 - 0.25);
    let tone = along(&[(0.0, 0x170a12), (0.32, 0x5a1d1f), (0.62, 0xb1482a), (0.86, 0xf08c48), (1.0, 0xffc98a)], (lit * (0.20 + 0.80 * sun)).clamp(0.0, 1.0));
    times(tone, 0.80 + 0.32 * layers)
}

/// A flower, seen from very near.
fn bloom(x: f32, y: f32) -> Color {
    let (dx, dy) = (x - 0.50, y - 0.98);
    let far = (dx * dx + dy * dy).sqrt();
    let turn = dy.atan2(dx);
    let mut picture = along(&[(0.0, 0x120a1e), (1.0, 0x2a1030)], y);
    for n in 0..9u32 {
        let k = n as f32;
        let size = 1.62 - k * 0.165;
        // Eight petals in a ring, each ring turned against the one below it.
        let place = (turn + k * 0.47 + 0.10 * (far * 5.0 + k).sin()) * 8.0 / std::f32::consts::TAU;
        let off = place - place.floor() - 0.5;
        let reach = size * (0.60 + 0.40 * (off * std::f32::consts::PI).cos().max(0.0).powf(0.55));
        let inside = reach - far;
        let deep = 0.16 + k * 0.088;
        let base = along(&[(0.0, 0x2a0f3c), (0.35, 0x7a2160), (0.68, 0xd9527c), (1.0, 0xffb59a)], deep);
        let curl = smooth(0.0, 0.46, inside);
        let vein = 0.965 + 0.05 * (off * 46.0).sin() * smooth(0.0, 0.2, inside);
        let petal = times(mix(times(base, 1.22), times(base, 0.50), curl), vein * (1.0 - 0.32 * (off * 2.0).abs().powi(3)));
        picture = times(picture, 1.0 - 0.42 * (inside.min(0.0) * 13.0).exp());
        picture = mix(picture, petal, smooth(-0.0013, 0.0013, inside));
    }
    // Dark at the top, where the clock is.
    times(picture, 0.42 + 0.58 * smooth(0.10, 0.95, y + x * 0.22))
}

/// Paint a scene, three bytes for every pixel.
pub fn paint(scene: &str, accent: u32, width: usize, height: usize) -> Vec<u8> {
    let mut picture = vec![0u8; width * height * 3];
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 12);
    let rows = height.div_ceil(threads);
    std::thread::scope(|scope| {
        for (part, lines) in picture.chunks_mut(rows * width * 3).enumerate() {
            scope.spawn(move || {
                for (row, line) in lines.chunks_exact_mut(width * 3).enumerate() {
                    let down = part * rows + row;
                    for (left, pixel) in line.chunks_exact_mut(3).enumerate() {
                        let x = (left as f32 + 0.5 - width as f32 / 2.0) / height as f32;
                        let y = (down as f32 + 0.5) / height as f32;
                        // A little grain hides the steps between dark tones.
                        let grain = (chance(left as i32, down as i32, 1) + chance(left as i32, down as i32, 2) - 1.0) * 2.6;
                        for (byte, v) in pixel.iter_mut().zip(color(scene, accent, x, y)) {
                            *byte = (v * 255.0 + grain).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            });
        }
    });
    picture
}

/// Colours of the scene from top to bottom, for the moment before the picture is there.
pub fn outline(scene: &str, accent: u32) -> Vec<(f64, u32)> {
    const STEPS: u32 = 12;
    const ACROSS: i32 = 9;
    let average = |y: f32| {
        let sum = (0..ACROSS).fold([0.0; 3], |sum: Color, i| {
            let here = color(scene, accent, (i - ACROSS / 2) as f32 * 0.19, y);
            std::array::from_fn(|part| sum[part] + here[part] / ACROSS as f32)
        });
        sum.iter().fold(0, |all, v| (all << 8) | (v.clamp(0.0, 1.0) * 255.0) as u32)
    };
    (0..=STEPS)
        .map(|i| (f64::from(i) / f64::from(STEPS), average(i as f32 / STEPS as f32)))
        .collect()
}

pub const ROUTE: &str = "/scene/";

/// What an address like `/scene/silk-9db2ff-1920x1080` asks for.
#[derive(Debug, PartialEq, Eq)]
struct Wish {
    scene: &'static str,
    accent: u32,
    width: usize,
    height: usize,
}

fn read_wish(uri: &str) -> Option<Wish> {
    let (_, name) = uri.split_once(ROUTE)?;
    let mut parts = name.split(['?', '#']).next()?.split('-');
    let (scene, accent, size) = (parts.next()?, parts.next()?, parts.next()?);
    let (width, height) = size.split_once('x')?;
    let (width, height): (usize, usize) = (width.parse().ok()?, height.parse().ok()?);
    let limit = |side: usize| (LEAST..=16_384).contains(&side);
    if parts.next().is_some() || accent.len() != 6 || !limit(width) || !limit(height) {
        return None;
    }
    let shrink = (MOST as f64 / width.max(height) as f64).min(1.0);
    let fit = |side: usize| ((side as f64 * shrink).round() as usize).max(LEAST);
    Some(Wish {
        scene: SCENES.iter().copied().find(|s| *s == scene)?,
        accent: u32::from_str_radix(accent, 16).ok()?,
        width: fit(width),
        height: fit(height),
    })
}

/// Paints pictures when they are asked for and keeps the large ones on disk.
#[derive(Clone)]
pub struct Scenery {
    folder: PathBuf,
}

impl Scenery {
    pub fn new(data_dir: &Path) -> Self {
        Self { folder: data_dir.join("scenery") }
    }

    /// The picture that an address of the UI stands for, if it is one of a scene.
    pub fn load(&self, uri: &str) -> Option<Vec<u8>> {
        let wish = read_wish(uri)?;
        let draw = || {
            let Wish { scene, accent, width, height } = wish;
            jpeg::encode(&paint(scene, accent, width, height), width, height, QUALITY)
        };
        if wish.width < 800 {
            return Some(draw());
        }
        // Only two scenes wear the accent; the others are the same with any.
        let accent = if wears_accent(wish.scene) { wish.accent } else { 0 };
        let name = format!("{}-{accent:06x}-{}x{}-{EDITION}.jpg", wish.scene, wish.width, wish.height);
        let file = self.folder.join(name);
        if let Ok(kept) = std::fs::read(&file) {
            if kept.ends_with(&[0xff, 0xd9]) {
                return Some(kept);
            }
        }
        let picture = draw();
        self.keep(&file, &picture);
        Some(picture)
    }

    /// Keep a few, so that going back to one is quick and the folder stays small.
    fn keep(&self, file: &Path, picture: &[u8]) {
        const KEPT: usize = 10;
        let _ = std::fs::create_dir_all(&self.folder);
        let mut old: Vec<_> = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        old.sort();
        let many = (old.len() + 1).saturating_sub(KEPT);
        for (_, path) in &old[..many] {
            let _ = std::fs::remove_file(path);
        }
        if let Err(e) = std::fs::write(file, picture) {
            crate::log_error!("a background picture could not be kept: {e}");
        }
    }
}

pub fn wears_accent(scene: &str) -> bool {
    matches!(scene, "silk" | "fold")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_name_a_scene_a_colour_and_a_size() {
        let wish = |uri: &str| read_wish(uri);
        let good = wish("http://chrome-ui.app/scene/silk-9db2ff-1920x1080").unwrap();
        assert_eq!((good.scene, good.accent, good.width, good.height), ("silk", 0x9db2ff, 1920, 1080));
        let large = wish("/scene/nebula-000000-3840x2160?x").unwrap();
        assert_eq!((large.width, large.height), (2560, 1440));
        for bad in ["/scene/silk-9db2ff-0x9", "/scene/silk-9db2ff-99999x9", "/scene/x-9db2ff-90x90",
            "/scene/silk-9db2f-90x90", "/scene/silk-9db2ff-90x90-1", "/wallpaper"] {
            assert_eq!(wish(bad), None, "{bad}");
        }
    }

    #[test]
    fn white_text_can_be_read_on_every_scene() {
        for scene in SCENES {
            // The middle, where the search box and the shortcuts are.
            let mut sum = 0.0;
            for (i, j) in (0..15).flat_map(|i| (0..8).map(move |j| (i, j))) {
                let [r, g, b] = color(scene, 0x9db2ff, (i - 7) as f32 * 0.07, 0.15 + j as f32 * 0.05);
                sum += (0.2126 * r.powf(2.2) + 0.7152 * g.powf(2.2) + 0.0722 * b.powf(2.2)) / 120.0;
            }
            assert!(1.05 / (sum + 0.05) >= 3.6, "{scene}: {:.1}", 1.05 / (sum + 0.05));
        }
    }

    #[test]
    fn a_picture_is_the_same_whoever_paints_it() {
        let picture = paint("ridge", 0, 96, 64);
        assert_eq!(picture.len(), 96 * 64 * 3);
        assert_eq!(picture, paint("ridge", 0, 96, 64));
        assert!(outline("ridge", 0).len() > 6);
    }

    #[test]
    #[ignore]
    fn draw_all() {
        let to = std::env::var("DRAW_TO").unwrap();
        for scene in SCENES.into_iter().filter(|s| std::env::var("DRAW_ONLY").map_or(true, |only| only.contains(s))) {
            let start = std::time::Instant::now();
            let (w, h) = (960, 540);
            let rgb = paint(scene, 0x9db2ff, w, h);
            let painted = start.elapsed();
            let jpg = jpeg::encode(&rgb, w, h, QUALITY);
            println!("{scene} {painted:?} {:?} {} KB", start.elapsed() - painted, jpg.len() / 1024);
            std::fs::write(format!("{to}/{scene}.jpg"), jpg).unwrap();
        }
    }
}
