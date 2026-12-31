//! The last picture of a fresh window. The engine needs a third of a second and more
//! before the browser can draw itself; until then the window shows how it will look.
//! What changes from one start to the next, like the time, is left out of the picture.

use std::path::Path;

use crate::png::{line_length, Picture};

const FILE: &str = "start.picture";
const MARK: &[u8; 8] = b"BRSTART1";
const HEAD: usize = 32;
/// A screen larger than this starts without a picture: reading it would take too long.
const MOST_BYTES: usize = 48 * 1024 * 1024;

/// What the picture shows, as two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// The size and the look of the window. With another one the picture is of no use.
    pub look: u64,
    /// The bookmarks in the bar. With others the bar is left empty.
    pub bookmarks: u64,
}

/// The kept picture and what it shows, if it fits a window like this.
pub fn load(data_dir: &Path, look: u64, size: (u32, u32)) -> Option<(Key, Picture)> {
    let mut file = std::fs::File::open(data_dir.join(FILE)).ok()?;
    let mut head = [0u8; HEAD];
    std::io::Read::read_exact(&mut file, &mut head).ok()?;
    let number = |at: usize| Some(u64::from_le_bytes(head[at..at + 8].try_into().ok()?));
    let key = Key { look: number(8)?, bookmarks: number(16)? };
    let kept = number(24)?;
    let (width, height) = ((kept >> 32) as u32, kept as u32);
    if !head.starts_with(MARK) || key.look != look || (width, height) != size {
        return None;
    }
    let length = line_length(width) * height as usize;
    let mut pixels = vec![0u8; length.min(MOST_BYTES)];
    std::io::Read::read_exact(&mut file, &mut pixels).ok()?;
    (pixels.len() == length).then_some((key, Picture { width, height, pixels }))
}

pub fn save(data_dir: &Path, key: Key, picture: &Picture) -> std::io::Result<()> {
    if picture.pixels.len() > MOST_BYTES {
        return Ok(());
    }
    let mut file = Vec::with_capacity(HEAD + picture.pixels.len());
    file.extend(MARK);
    file.extend(key.look.to_le_bytes());
    file.extend(key.bookmarks.to_le_bytes());
    file.extend(((u64::from(picture.width) << 32) | u64::from(picture.height)).to_le_bytes());
    file.extend(&picture.pixels);
    // In one go, so that a crash leaves the old one and never half of a new one.
    let new = data_dir.join("start.picture.new");
    std::fs::write(&new, file)?;
    std::fs::rename(new, data_dir.join(FILE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fitting_picture_comes_back() {
        let dir = std::env::temp_dir().join(format!("brave-rust-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let picture = Picture { width: 3, height: 2, pixels: (0..24).collect() };
        let key = Key { look: 7, bookmarks: 9 };
        save(&dir, key, &picture).unwrap();
        assert_eq!(load(&dir, 7, (3, 2)), Some((key, picture)));
        assert_eq!(load(&dir, 8, (3, 2)), None);
        assert_eq!(load(&dir, 7, (2, 3)), None);
        std::fs::write(dir.join(FILE), &std::fs::read(dir.join(FILE)).unwrap()[..40]).unwrap();
        assert_eq!(load(&dir, 7, (3, 2)), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
