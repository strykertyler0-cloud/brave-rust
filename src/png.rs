//! Reads the pictures that the engine takes of the browser's own window: eight bits per
//! colour, not interlaced. Anything else is refused.

use std::io::Read;

/// A picture as Windows draws it: three bytes for each pixel, blue first, from the top
/// down, with every line filled up to a multiple of four bytes.
#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub fn line_length(width: u32) -> usize {
    (width as usize * 3).next_multiple_of(4)
}

/// More than any screen has.
const MOST_PIXELS: u64 = 8192 * 8192;

pub fn read(file: &[u8]) -> Option<Picture> {
    let mut rest = file.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let (mut width, mut height, mut channels) = (0, 0, 0);
    let mut packed = Vec::new();
    while let Some((head, after)) = rest.split_first_chunk::<8>() {
        let [a, b, c, d, kind @ ..] = *head;
        let length = u32::from_be_bytes([a, b, c, d]) as usize;
        let content = after.get(..length)?;
        match &kind {
            b"IHDR" => {
                width = u32::from_be_bytes(content.get(..4)?.try_into().ok()?);
                height = u32::from_be_bytes(content.get(4..8)?.try_into().ok()?);
                channels = match content.get(8..13)? {
                    [8, 2, 0, 0, 0] => 3,
                    [8, 6, 0, 0, 0] => 4,
                    _ => return None,
                };
            }
            b"IDAT" => packed.extend_from_slice(content),
            b"IEND" => break,
            _ => {}
        }
        rest = after.get(length + 4..)?;
    }
    if width == 0 || height == 0 || channels == 0 || u64::from(width) * u64::from(height) > MOST_PIXELS {
        return None;
    }
    let wide = width as usize * channels;
    let mut unpacked = flate2::read::ZlibDecoder::new(packed.as_slice());
    let (mut above, mut line) = (vec![0u8; wide], vec![0u8; wide]);
    let mut pixels = vec![0u8; line_length(width) * height as usize];
    for out in pixels.chunks_exact_mut(line_length(width)) {
        let mut filter = [0u8];
        unpacked.read_exact(&mut filter).ok()?;
        unpacked.read_exact(&mut line).ok()?;
        undo(filter[0], &mut line, &above, channels)?;
        for (to, from) in out.chunks_exact_mut(3).zip(line.chunks_exact(channels)) {
            to.copy_from_slice(&[from[2], from[1], from[0]]);
        }
        std::mem::swap(&mut above, &mut line);
    }
    Some(Picture { width, height, pixels })
}

/// Each line is written as the difference to what is left of it or above it.
fn undo(filter: u8, line: &mut [u8], above: &[u8], step: usize) -> Option<()> {
    for at in 0..line.len() {
        let left = if at >= step { line[at - step] } else { 0 };
        let corner = if at >= step { above[at - step] } else { 0 };
        let guess = match filter {
            0 => return Some(()),
            1 => left,
            2 => above[at],
            3 => ((u16::from(left) + u16::from(above[at])) / 2) as u8,
            4 => nearest(left, above[at], corner),
            _ => return None,
        };
        line[at] = line[at].wrapping_add(guess);
    }
    Some(())
}

fn nearest(left: u8, up: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, up, corner].map(i16::from);
    let (to_left, to_up, to_corner) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    if to_left <= to_up && to_left <= to_corner {
        left
    } else if to_up <= to_corner {
        up
    } else {
        corner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn file(kind: u8, lines: &[u8]) -> Vec<u8> {
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        packed.write_all(lines).unwrap();
        let packed = packed.finish().unwrap();
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        let head = [0, 0, 0, 2, 0, 0, 0, 2, 8, kind, 0, 0, 0];
        for (name, content) in [(b"IHDR", head.as_slice()), (b"IDAT", &packed), (b"IEND", &[])] {
            file.extend((content.len() as u32).to_be_bytes());
            file.extend(name);
            file.extend(content);
            file.extend([0; 4]);
        }
        file
    }

    #[test]
    fn lines_are_put_together_again() {
        // The first line against what is left of it, the second against the one above.
        let picture = read(&file(2, &[1, 10, 20, 30, 1, 1, 1, 2, 5, 5, 5, 0, 0, 0])).unwrap();
        assert_eq!((picture.width, picture.height), (2, 2));
        assert_eq!(picture.pixels, [30, 20, 10, 31, 21, 11, 0, 0, 35, 25, 15, 31, 21, 11, 0, 0]);
        let with_alpha = read(&file(6, &[0, 1, 2, 3, 255, 4, 5, 6, 255, 4, 1, 1, 1, 0, 0, 0, 0, 0])).unwrap();
        assert_eq!(with_alpha.pixels[..6], [3, 2, 1, 6, 5, 4]);
        assert_eq!(with_alpha.pixels[8..14], [4, 3, 2, 6, 5, 4]);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        let good = file(2, &[0; 14]);
        assert!(read(&good).is_some());
        for bad in [&b""[..], b"GIF89a", &good[..30], &file(3, &[0; 14]), &file(2, &[9; 14]), &file(2, &[0; 9])] {
            assert_eq!(read(bad), None);
        }
    }
}
