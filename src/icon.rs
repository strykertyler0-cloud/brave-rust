//! The app mark: a shield with a forward chevron cut out of it. Shared by the
//! window icon and `build.rs`, which embeds it in the executable.

const SHIELD: &[(f32, f32)] = &[
    (0.500, 0.040),
    (0.660, 0.115),
    (0.880, 0.165),
    (0.880, 0.470),
    (0.862, 0.590),
    (0.815, 0.700),
    (0.735, 0.800),
    (0.630, 0.890),
    (0.500, 0.965),
    (0.370, 0.890),
    (0.265, 0.800),
    (0.185, 0.700),
    (0.138, 0.590),
    (0.120, 0.470),
    (0.120, 0.165),
    (0.340, 0.115),
];

const CHEVRON: &[(f32, f32)] = &[
    (0.380, 0.265),
    (0.490, 0.265),
    (0.685, 0.490),
    (0.490, 0.715),
    (0.380, 0.715),
    (0.575, 0.490),
];

/// Rasterize the mark at `size` x `size` RGBA with 4x4 supersampling.
pub fn rasterize_mark(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let inv = 1.0 / size as f32;

    for py in 0..size {
        for px in 0..size {
            let mut covered = 0u32;
            let mut color = [0.0f32; 3];
            for sample in 0..16u32 {
                let x = (px as f32 + ((sample % 4) as f32 + 0.5) * 0.25) * inv;
                let y = (py as f32 + ((sample / 4) as f32 + 0.5) * 0.25) * inv;
                if !point_in_poly(x, y, SHIELD) {
                    continue;
                }
                covered += 1;
                let c = if point_in_poly(x, y, CHEVRON) {
                    [255.0, 247.0, 240.0]
                } else if x < 0.5 {
                    [214.0, 88.0, 42.0]
                } else {
                    [184.0, 67.0, 26.0]
                };
                for (acc, v) in color.iter_mut().zip(c) {
                    *acc += v;
                }
            }
            if covered > 0 {
                let idx = ((py * size + px) * 4) as usize;
                for (i, acc) in color.iter().enumerate() {
                    rgba[idx + i] = (acc / covered as f32).round() as u8;
                }
                rgba[idx + 3] = (covered * 255 / 16) as u8;
            }
        }
    }

    rgba
}

fn point_in_poly(x: f32, y: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}
