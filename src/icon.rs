//! The app mark: a crab with its claws up, cut from flat facets. Shared by the
//! window icon and `build.rs`, which embeds it in the executable.

type Rgb = [u8; 3];

/// One facet: its colour on the lit (left) and shaded (right) side, and its
/// outline on the right half of a 100 x 100 canvas. The left half mirrors it.
pub struct Facet {
    pub lit: Rgb,
    pub shaded: Rgb,
    pub points: &'static [(f32, f32)],
}

const fn facet(lit: Rgb, shaded: Rgb, points: &'static [(f32, f32)]) -> Facet {
    Facet { lit, shaded, points }
}

/// Painted in order, later facets on top.
pub const FACETS: &[Facet] = &[
    // Legs
    facet([176, 42, 28], [140, 28, 26], &[(74., 58.), (97., 62.), (90., 68.), (72., 70.)]),
    facet([176, 42, 28], [140, 28, 26], &[(70., 68.), (90., 80.), (81., 83.), (62., 80.)]),
    // Arm
    facet([200, 56, 30], [164, 38, 28], &[(66., 50.), (76., 34.), (89., 36.), (82., 58.)]),
    // Claw: outer and inner pincer
    facet([255, 128, 48], [240, 92, 38], &[(74., 40.), (83., 25.), (91., 3.), (99., 19.), (98., 33.), (89., 43.)]),
    facet([240, 92, 38], [206, 62, 32], &[(74., 40.), (65., 28.), (66., 13.), (75., 4.), (74., 18.), (83., 25.)]),
    // Shell: brow, cheek and chin
    facet([255, 128, 48], [240, 92, 38], &[(50., 40.), (64., 36.), (78., 45.), (80., 58.), (50., 62.)]),
    facet([240, 92, 38], [206, 62, 32], &[(50., 58.), (80., 56.), (74., 74.), (50., 84.)]),
    facet([200, 56, 30], [164, 38, 28], &[(50., 76.), (74., 72.), (63., 87.), (50., 95.)]),
    // Eye
    facet([44, 14, 24], [44, 14, 24], &[(54., 60.), (73., 49.), (72., 62.), (61., 67.)]),
    facet([255, 240, 214], [255, 240, 214], &[(60., 60.), (70., 54.), (69., 61.), (63., 63.5)]),
];

/// Rasterize the mark at `size` x `size` RGBA with 8x8 supersampling.
pub fn rasterize_mark(size: u32) -> Vec<u8> {
    const GRID: u32 = 8;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
        let (px, py) = (i as u32 % size, i as u32 / size);
        let mut covered = 0u32;
        let mut sum = [0u32; 3];
        for sample in 0..GRID * GRID {
            let at = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / GRID as f32) * 100.0 / size as f32;
            if let Some(color) = color_at(at(px, sample % GRID), at(py, sample / GRID)) {
                covered += 1;
                for (acc, v) in sum.iter_mut().zip(color) {
                    *acc += u32::from(v);
                }
            }
        }
        for (out, acc) in pixel.iter_mut().zip(sum) {
            *out = acc.checked_div(covered).unwrap_or(0) as u8;
        }
        pixel[3] = (covered * 255 / (GRID * GRID)) as u8;
    }
    rgba
}

fn color_at(x: f32, y: f32) -> Option<Rgb> {
    let left = x < 50.0;
    let x = if left { 100.0 - x } else { x };
    let top = FACETS.iter().rev().find(|f| contains(f.points, x, y))?;
    Some(if left { top.lit } else { top.shaded })
}

fn contains(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for (i, &(xi, yi)) in poly.iter().enumerate() {
        let (xj, yj) = poly[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_fills_the_middle_and_leaves_the_corners_clear() {
        let rgba = rasterize_mark(48);
        assert_eq!(rgba.len(), 48 * 48 * 4);
        assert_eq!(rgba[3], 0);
        assert_eq!(rgba[(24 * 48 + 24) * 4 + 3], 255);
    }
}
