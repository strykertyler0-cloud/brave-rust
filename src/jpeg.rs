//! Writes JPEG files: baseline, with colour at half the resolution. Just enough for the
//! pictures that `scenery.rs` paints, in place of a library that can do everything.

/// The order in which the 64 numbers of a block are written, from coarse to fine.
#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// How coarsely brightness and colour are kept at medium quality, from the standard.
#[rustfmt::skip]
const COARSE: [[u16; 64]; 2] = [
    [
        16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69,
        56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81,
        104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
    ],
    [
        17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99,
        99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

/// The codes for the numbers, from the standard: how many there are of each length, and
/// what they stand for. Brightness first, then colour; averages before details.
#[rustfmt::skip]
const DC: [([u8; 16], &[u8]); 2] = [
    ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];
#[rustfmt::skip]
const AC: [([u8; 16], &[u8]); 2] = [
    ([0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d], &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
        0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
        0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
        0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
        0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
        0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
        0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
        0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
        0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
        0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
        0xf9, 0xfa,
    ]),
    ([0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77], &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
        0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
        0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
        0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
        0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
        0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
        0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
        0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
        0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
        0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
        0xf9, 0xfa,
    ]),
];

/// Code and length for each value.
type Codes = [(u16, u8); 256];

fn codes((counts, values): ([u8; 16], &[u8])) -> Codes {
    let mut codes = [(0, 0); 256];
    let (mut code, mut at) = (0u16, 0);
    for (length, count) in (1..).zip(counts) {
        for value in &values[at..at + usize::from(count)] {
            codes[usize::from(*value)] = (code, length);
            code += 1;
        }
        at += usize::from(count);
        code <<= 1;
    }
    codes
}

struct Bits {
    out: Vec<u8>,
    waiting: u32,
    count: u8,
}

impl Bits {
    fn put(&mut self, (code, length): (u16, u8)) {
        self.waiting = (self.waiting << length) | u32::from(code);
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.waiting >> self.count) as u8;
            self.out.push(byte);
            if byte == 0xff {
                self.out.push(0);
            }
        }
    }

    /// A number is written as its length in bits, coded, and then the bits themselves.
    fn number(&mut self, codes: &Codes, zeros: usize, value: i32) {
        let length = (32 - value.unsigned_abs().leading_zeros()) as u8;
        self.put(codes[(zeros << 4) | usize::from(length)]);
        let bits = if value < 0 { value - 1 + (1 << length) } else { value };
        if length > 0 {
            self.put((bits as u16, length));
        }
    }
}

/// `rgb` holds three bytes for every pixel, line by line. `quality` goes from 1 to 100.
pub fn encode(rgb: &[u8], width: usize, height: usize, quality: u16) -> Vec<u8> {
    let scale = if quality < 50 { 5000 / quality.max(1) } else { 200 - 2 * quality.min(100) };
    let coarse = COARSE.map(|table| table.map(|v| ((v * scale + 50) / 100).clamp(1, 255)));

    let mut out = vec![0xff, 0xd8];
    let mut part = |kind: u8, content: &[u8]| {
        out.extend([0xff, kind]);
        out.extend((content.len() as u16 + 2).to_be_bytes());
        out.extend(content);
    };
    part(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    for (i, table) in (0u8..).zip(&coarse) {
        let mut content = vec![i];
        content.extend(ZIGZAG.map(|at| table[at] as u8));
        part(0xdb, &content);
    }
    let (w, h) = ((width as u16).to_be_bytes(), (height as u16).to_be_bytes());
    part(0xc0, &[8, h[0], h[1], w[0], w[1], 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    for (i, (counts, values)) in [(0x00, DC[0]), (0x10, AC[0]), (0x01, DC[1]), (0x11, AC[1])] {
        let mut content = vec![i];
        content.extend(counts);
        content.extend(values);
        part(0xc4, &content);
    }
    part(0xda, &[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let waves: [[f32; 8]; 8] = std::array::from_fn(|u| {
        std::array::from_fn(|x| {
            let at = std::f32::consts::PI * (2 * x + 1) as f32 * u as f32 / 16.0;
            at.cos() * if u == 0 { 0.125f32.sqrt() } else { 0.5 }
        })
    });
    let (dc, ac) = (DC.map(codes), AC.map(codes));
    let mut bits = Bits { out, waiting: 0, count: 0 };
    let mut before = [0i32; 3];
    let mut write = |samples: &[f32; 64], which: usize| {
        let kind = usize::from(which > 0);
        let mut rows = [0f32; 64];
        for y in 0..8 {
            for u in 0..8 {
                rows[y * 8 + u] = (0..8).map(|x| samples[y * 8 + x] * waves[u][x]).sum();
            }
        }
        let mut parts = [0i32; 64];
        for (at, part) in parts.iter_mut().enumerate() {
            let (v, u) = (at / 8, at % 8);
            let sum: f32 = (0..8).map(|y| rows[y * 8 + u] * waves[v][y]).sum();
            *part = (sum / f32::from(coarse[kind][at])).round() as i32;
        }
        bits.number(&dc[kind], 0, parts[0] - before[which]);
        before[which] = parts[0];
        let mut zeros = 0;
        for at in &ZIGZAG[1..] {
            if parts[*at] == 0 {
                zeros += 1;
                continue;
            }
            while zeros > 15 {
                bits.put(ac[kind][0xf0]);
                zeros -= 16;
            }
            bits.number(&ac[kind], zeros, parts[*at]);
            zeros = 0;
        }
        if zeros > 0 {
            bits.put(ac[kind][0]);
        }
    };

    for top in (0..height).step_by(16) {
        for left in (0..width).step_by(16) {
            let mut bright = [[0f32; 64]; 4];
            let mut colors = [[0f32; 64]; 2];
            for y in 0..16 {
                for x in 0..16 {
                    // Past the edge the last pixel goes on.
                    let at = ((top + y).min(height - 1) * width + (left + x).min(width - 1)) * 3;
                    let [r, g, b] = [rgb[at], rgb[at + 1], rgb[at + 2]].map(f32::from);
                    bright[y / 8 * 2 + x / 8][y % 8 * 8 + x % 8] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    let small = y / 2 * 8 + x / 2;
                    colors[0][small] += (-0.168_736 * r - 0.331_264 * g + 0.5 * b) / 4.0;
                    colors[1][small] += (0.5 * r - 0.418_688 * g - 0.081_312 * b) / 4.0;
                }
            }
            bright.iter().for_each(|block| write(block, 0));
            write(&colors[0], 1);
            write(&colors[1], 2);
        }
    }
    bits.put((0x7f, 7));
    bits.out.extend([0xff, 0xd9]);
    bits.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_its_parts_in_order() {
        let file = encode(&[200; 20 * 10 * 3], 20, 10, 90);
        assert!(file.starts_with(&[0xff, 0xd8, 0xff, 0xe0]) && file.ends_with(&[0xff, 0xd9]));
        let frame = file.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        assert_eq!(file[frame + 5..frame + 9], [0, 10, 0, 20]);
        assert_eq!(file.windows(2).filter(|w| *w == [0xff, 0xc4]).count(), 4);
    }

    #[test]
    fn codes_never_start_with_another() {
        for table in [DC[0], DC[1], AC[0], AC[1]] {
            let used: Vec<_> = codes(table).into_iter().filter(|c| c.1 > 0).collect();
            assert_eq!(used.len(), table.1.len());
            for (i, (a, short)) in used.iter().enumerate() {
                for (j, (b, long)) in used.iter().enumerate() {
                    assert!(i == j || short > long || b >> (long - short) != *a);
                }
            }
        }
    }
}
