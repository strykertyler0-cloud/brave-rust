//! Pictures from elsewhere: the icons of websites and small views of pages. Windows reads
//! them, in every format it knows.

use std::cell::OnceCell;

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode, IWICBitmapSource,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_core::{Interface, Result};

/// Four bytes for each point, blue first, already multiplied with the last one, which says
/// how much of the point is covered.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

thread_local! {
    /// The part of Windows that reads them, as one is needed again and again.
    static READER: OnceCell<Option<IWICImagingFactory>> = const { OnceCell::new() };
}

fn reader() -> Result<IWICImagingFactory> {
    let found = READER.with(|r| {
        r.get_or_init(|| unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok()).clone()
    });
    found.ok_or_else(|| windows::Win32::Foundation::E_NOTIMPL.into())
}

/// More than this is no picture for the interface.
const MOST: u32 = 8192;

/// The size of what is shown of a picture of `size`.
pub enum Fit {
    /// All of it within a square.
    Within(u32),
    /// As much from its top as fills this, once it is as wide.
    TopOf(u32, u32),
}

pub fn read(file: &[u8], fit: Fit) -> Result<Pixels> {
    let reader = reader()?;
    unsafe {
        let stream = reader.CreateStream()?;
        stream.InitializeFromMemory(file)?;
        let decoder = reader.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        // An icon file holds the same picture in several sizes.
        let wanted = match fit {
            Fit::Within(size) | Fit::TopOf(size, _) => size,
        };
        let mut best: Option<(IWICBitmapFrameDecode, u32, u32)> = None;
        for at in 0..decoder.GetFrameCount()?.min(24) {
            let Ok(frame) = decoder.GetFrame(at) else {
                continue;
            };
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            let is_better = |now: u32| if now < wanted { w > now } else { w >= wanted && w < now };
            if best.as_ref().is_none_or(|(_, now, _)| is_better(*now)) {
                best = Some((frame, w, h));
            }
        }
        let bad = || windows_core::Error::from(windows::Win32::Foundation::E_INVALIDARG);
        let (frame, w, h) = best.filter(|(_, w, h)| (1..=MOST).contains(w) && (1..=MOST).contains(h)).ok_or_else(bad)?;
        let source: IWICBitmapSource = frame.cast()?;
        let converter = reader.CreateFormatConverter()?;
        converter.Initialize(
            &source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let (to_w, to_h) = match fit {
            Fit::Within(size) => {
                let scale = f64::from(size) / f64::from(w.max(h));
                let side = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
                (side(w), side(h))
            }
            Fit::TopOf(width, _) => (width, ((u64::from(h) * u64::from(width)).div_ceil(u64::from(w)) as u32).max(1)),
        };
        let source: IWICBitmapSource = if (to_w, to_h) == (w, h) {
            converter.cast()?
        } else {
            let scaler = reader.CreateBitmapScaler()?;
            scaler.Initialize(&converter, to_w, to_h, WICBitmapInterpolationModeFant)?;
            scaler.cast()?
        };
        let height = match fit {
            Fit::TopOf(_, most) => to_h.min(most),
            Fit::Within(_) => to_h,
        };
        let mut data = vec![0u8; (to_w * height * 4) as usize];
        let part = WICRect { X: 0, Y: 0, Width: to_w as i32, Height: height as i32 };
        source.CopyPixels(&part, to_w * 4, &mut data)?;
        Ok(Pixels { width: to_w, height, data })
    }
}

impl Pixels {
    /// In the middle of a square with round corners. `glow` draws a faint light line around
    /// it, so that black icons can be seen on dark ground; it is as strong as given.
    pub fn in_box(&self, size: u32, radius: f32, glow: f32, blur: f32) -> Self {
        let mut data = vec![0u8; (size * size * 4) as usize];
        let (left, top) = (size.saturating_sub(self.width) / 2, size.saturating_sub(self.height) / 2);
        for y in 0..self.height.min(size) {
            let from = (y * self.width * 4) as usize;
            let to = (((y + top) * size + left) * 4) as usize;
            let wide = (self.width.min(size) * 4) as usize;
            data[to..to + wide].copy_from_slice(&self.data[from..from + wide]);
        }
        let mut made = Self { width: size, height: size, data };
        if glow > 0.0 {
            made.glow(glow, blur);
            made.glow(glow, blur);
        }
        made.round_off(radius);
        made
    }

    /// A white shadow right behind it.
    fn glow(&mut self, strength: f32, blur: f32) {
        let (w, h) = (self.width as i32, self.height as i32);
        let reach = (blur * 3.0).ceil().max(1.0) as i32;
        let weights: Vec<f32> = (-reach..=reach).map(|i| (-((i * i) as f32) / (2.0 * blur * blur)).exp()).collect();
        let sum: f32 = weights.iter().sum();
        let mut cover: Vec<f32> = self.data.chunks_exact(4).map(|p| f32::from(p[3])).collect();
        for is_down in [false, true] {
            let old = cover.clone();
            for y in 0..h {
                for x in 0..w {
                    let part = |i: i32| {
                        let (x, y) = if is_down { (x, y + i) } else { (x + i, y) };
                        let is_in = (0..w).contains(&x) && (0..h).contains(&y);
                        if is_in { old[(y * w + x) as usize] } else { 0.0 }
                    };
                    let all: f32 = (-reach..=reach).zip(&weights).map(|(i, weight)| part(i) * weight).sum();
                    cover[(y * w + x) as usize] = all / sum;
                }
            }
        }
        for (point, behind) in self.data.chunks_exact_mut(4).zip(cover) {
            let light = behind * strength * (1.0 - f32::from(point[3]) / 255.0);
            for part in point {
                *part = (f32::from(*part) + light).round().min(255.0) as u8;
            }
        }
    }

    fn round_off(&mut self, radius: f32) {
        if radius <= 0.0 {
            return;
        }
        let (w, h) = (self.width as f32, self.height as f32);
        for (at, point) in self.data.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((at as u32 % self.width) as f32 + 0.5, (at as u32 / self.width) as f32 + 0.5);
            // How far outside the middle of the nearest corner's circle.
            let (dx, dy) = ((radius - x).max(x - (w - radius)).max(0.0), (radius - y).max(y - (h - radius)).max(0.0));
            let cover = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            if cover < 1.0 {
                point.iter_mut().for_each(|p| *p = (f32::from(*p) * cover).round() as u8);
            }
        }
    }

    /// With less colour, as `grayscale(share)` in CSS.
    pub fn greyer(&self, share: f32) -> Self {
        let mut made = self.clone();
        for point in made.data.chunks_exact_mut(4) {
            let [b, g, r] = [point[0], point[1], point[2]].map(f32::from);
            let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            for (part, old) in point.iter_mut().zip([b, g, r]) {
                *part = (old + (light - old) * share).round() as u8;
            }
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of two points, red and blue, as a BMP file.
    fn file() -> Vec<u8> {
        let mut file = b"BM".to_vec();
        for part in [62u32, 0, 54, 40, 2, 1] {
            file.extend(part.to_le_bytes());
        }
        file.extend([1, 0, 24, 0]);
        file.extend([0; 24]);
        file.extend([0, 0, 255, 255, 0, 0, 0, 0]);
        file
    }

    #[test]
    fn pictures_are_read_and_fitted() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let plain = read(&file(), Fit::Within(2)).unwrap();
        assert_eq!((plain.width, plain.height), (2, 1));
        assert_eq!(plain.data, [0, 0, 255, 255, 255, 0, 0, 255]);
        let wide = read(&file(), Fit::TopOf(8, 3)).unwrap();
        assert_eq!((wide.width, wide.height), (8, 3));
        assert!(read(b"no picture", Fit::Within(16)).is_err());

        let boxed = plain.in_box(4, 0.0, 0.0, 0.5);
        assert_eq!((boxed.width, boxed.height, boxed.data.len()), (4, 4, 64));
        assert_eq!(boxed.data[4 * 5..4 * 6], [0, 0, 255, 255]);
        let lit = plain.in_box(8, 2.0, 0.7, 0.5);
        assert!(lit.data[4 * (8 * 2 + 3)] > 20, "there is light around it");
        assert_eq!(lit.data[..4], [0; 4], "and none in the corner");
        let grey = plain.greyer(1.0);
        assert!(grey.data[0] == grey.data[2] && grey.data[3] == 255);
    }
}
