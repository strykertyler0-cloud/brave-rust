//! Windows that the program draws itself, without the engine: the installer and the bar
//! with the tabs and the address.

pub mod access;
pub mod glyph;
pub mod image;
pub mod paint;

use windows::Win32::Graphics::Gdi::{
    GetSysColor, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
};
use windows_core::{BOOL, PCSTR, PCWSTR};

/// A function of a system library that not every start needs, or that not every Windows
/// has. `F` has to be its type.
pub fn system_call<F: Copy>(library: PCWSTR, name: PCSTR) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    unsafe {
        let library = LoadLibraryW(library).ok()?;
        let found = GetProcAddress(library, name)?;
        Some(std::mem::transmute_copy(&found))
    }
}

/// Whether the user wants things to move.
pub fn is_animated() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default())
    };
    on.as_bool()
}

/// The colours of Windows while the user has asked it for strong contrast, as `0xRRGGBB`:
/// background, text, links, what is chosen, and text on that.
pub fn strong_contrast() -> Option<[u32; 5]> {
    let mut contrast =
        HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let asked = unsafe {
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.cbSize, Some((&raw mut contrast).cast()), Default::default())
    };
    if asked.is_err() || !contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    let kinds = [COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HOTLIGHT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT];
    // Windows puts blue first.
    Some(kinds.map(|kind| unsafe { GetSysColor(kind) }.swap_bytes() >> 8))
}
