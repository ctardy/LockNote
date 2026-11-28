// Windows high contrast ("contrast themes"): is it on, and with which system
// colours.
//
// Read at startup (`apply_at_startup`, before the first window) and again by
// the editor on WM_SETTINGCHANGE / WM_THEMECHANGED / WM_SYSCOLORCHANGE
// (`theme_switch.rs`). The palette derived from these colours replaces the
// Dark / Light palettes while high contrast is on; nothing is written to the
// note or to the settings.

use crate::theme::{Color, SystemColors};

/// Whether HIGHCONTRASTW.dwFlags says high contrast is on.
pub(crate) fn is_on(flags: u32) -> bool {
    flags & windows::Win32::UI::Accessibility::HCF_HIGHCONTRASTON.0 != 0
}

/// The answer to SPI_GETHIGHCONTRAST: the system colours (read only then)
/// when `flags` says high contrast is on, `None` when it is off.
pub(crate) fn from_query(flags: u32, colours: impl FnOnce() -> SystemColors) -> Option<SystemColors> {
    is_on(flags).then(colours)
}

/// A COLORREF (0x00BBGGRR) as a colour.
pub(crate) fn color_from_colorref(v: u32) -> Color {
    Color::new(v as u8, (v >> 8) as u8, (v >> 16) as u8)
}

/// High contrast as Windows reports it now: `Some(colours)` when it is on,
/// `None` when it is off, `Err` when Windows could not be asked.
pub fn read_system() -> Result<Option<SystemColors>, String> {
    use windows::Win32::UI::Accessibility::HIGHCONTRASTW;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some(&mut hc as *mut HIGHCONTRASTW as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .map_err(|e| format!("SystemParametersInfoW(SPI_GETHIGHCONTRAST) failed: {e}"))?;
    Ok(from_query(hc.dwFlags.0, system_colors))
}

/// The system colours the high contrast palette is derived from.
fn system_colors() -> SystemColors {
    use windows::Win32::Graphics::Gdi::{
        GetSysColor, COLOR_BTNFACE, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW,
        COLOR_WINDOWTEXT, SYS_COLOR_INDEX,
    };
    let get = |i: SYS_COLOR_INDEX| color_from_colorref(unsafe { GetSysColor(i) });
    SystemColors {
        window: get(COLOR_WINDOW),
        window_text: get(COLOR_WINDOWTEXT),
        highlight: get(COLOR_HIGHLIGHT),
        highlight_text: get(COLOR_HIGHLIGHTTEXT),
        button_face: get(COLOR_BTNFACE),
        gray_text: get(COLOR_GRAYTEXT),
        hot_light: get(COLOR_HOTLIGHT),
    }
}

/// Startup: follow high contrast from the first window on. When Windows
/// cannot be asked, the Dark / Light palette stays (logged).
pub fn apply_at_startup() {
    match read_system() {
        Ok(sys) => {
            crate::theme::set_high_contrast(sys);
            eprintln!("INFO high_contrast: startup state={}", if sys.is_some() { "on" } else { "off" });
        }
        Err(e) => eprintln!("WARN high_contrast: startup state unread err={e}; the Dark / Light palette is used"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_on_flag_is_bit_0() {
        assert!(is_on(1));
        assert!(is_on(1 | 2 | 4));
        assert!(!is_on(0));
        assert!(!is_on(2 | 4 | 0x100));
    }

    #[test]
    fn the_system_colours_are_used_only_when_high_contrast_is_on() {
        let sys = crate::theme::contrast_theme_fixtures()[0].1;
        let on = windows::Win32::UI::Accessibility::HCF_HIGHCONTRASTON.0;
        assert_eq!(from_query(on, || sys), Some(sys));
        assert_eq!(from_query(on | 2 | 4, || sys), Some(sys));
        // Off: the colours are not even read.
        assert_eq!(from_query(0, || panic!("colours read while off")), None);
        assert_eq!(from_query(2 | 4 | 0x100, || panic!("colours read while off")), None);
        // read_system answers through it, with the flags Windows returned.
        let src = crate::read_source(concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui/high_contrast.rs"));
        let body = &src[src.find("pub fn read_system()").expect("read_system")..];
        let body = &body[..body.find("
}
").expect("end")];
        assert!(body.contains("Ok(from_query(hc.dwFlags.0, system_colors))"), "{body}");
    }

    #[test]
    fn colorref_is_read_as_blue_green_red() {
        assert_eq!(color_from_colorref(0x00CC_BBAA), Color::new(0xAA, 0xBB, 0xCC));
        let c = Color::new(12, 34, 56);
        assert_eq!(color_from_colorref(c.to_colorref()), c);
    }

    #[test]
    fn windows_answers_the_high_contrast_query() {
        // Read-only system query: on or off, never an error on a desktop.
        let state = read_system();
        assert!(state.is_ok(), "{state:?}");
    }

    #[test]
    fn startup_follows_high_contrast_before_the_first_window() {
        let src = crate::read_source(concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui/mod.rs"));
        let body = &src[src.find("fn run_session(").expect("run_session")..];
        let hc = body.find("high_contrast::apply_at_startup();").expect("startup read");
        let open = body.find("settle_and_open(&exe_path)").expect("first window");
        assert!(hc < open, "high contrast must be read before any window");
    }
}
