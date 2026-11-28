// QR code export (issue 031, v1 scope).
//
// There is no LockNote on mobile, so the encrypted `locknote://` payload of
// the issue would be unreadable on a phone. v1 shows two kinds of QR code,
// both readable by any standard scanner:
//   - a TOTP key as a standard `otpauth://totp/` link (Google Authenticator,
//     Aegis, ...), built by `totp_uri`;
//   - a vault secret as plain text (the editor asks first: the QR code shows
//     the secret to anyone who sees the screen).
//
// This module is pure: the matrix (`encode`), where its modules go in a
// square area (`layout`) and the dark rectangles to paint (`dark_rects`).
// The dialog (ui/dialogs/qr_code.rs) only fills those rectangles with GDI.
//
// Limits: error correction M (15 %), and at most version `MAX_VERSION` (97
// modules) so that a module stays at least 3 pixels wide in the dialog at
// 96 DPI: a larger code is refused (`QrError::TooLong`), never shrunk to an
// unscannable size. No image, no file: nothing is written to disk.

use qrcode::{Color, EcLevel, QrCode, Version};
use zeroize::Zeroizing;

/// Light modules around the code (ISO/IEC 18004: 4 modules).
pub const QUIET_ZONE: usize = 4;

/// Largest QR version shown (97 x 97 modules).
pub const MAX_VERSION: i16 = 20;

/// Bytes any text up to which is guaranteed to fit `MAX_VERSION` at error
/// correction M in byte mode (ISO/IEC 18004 table 7: version 20-M, 666).
/// Texts of digits or capitals can be longer (denser modes).
pub const MAX_BYTES: usize = 666;

/// Why a QR code could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrError {
    /// Nothing to encode.
    Empty,
    /// More than `MAX_VERSION` holds. `bytes` is the length of the text.
    TooLong { bytes: usize },
    /// The stored TOTP key is not Base32 (or decodes to no byte).
    InvalidTotpSecret,
    /// The TOTP entry has no name: no label for the authenticator.
    EmptyTotpLabel,
    /// The encoder refused the text for another reason (a bug).
    Encoder(String),
}

impl QrError {
    /// For the logs: the kind only (never a length, which would say how
    /// long the secret is).
    pub fn code(&self) -> &'static str {
        match self {
            QrError::Empty => "empty",
            QrError::TooLong { .. } => "too_long",
            QrError::InvalidTotpSecret => "invalid_totp_secret",
            QrError::EmptyTotpLabel => "empty_totp_label",
            QrError::Encoder(_) => "encoder",
        }
    }
}

/// The message shown for a refusal, in the current language.
pub fn error_text(e: &QrError) -> String {
    use crate::features::i18n::get;
    match e {
        QrError::Empty => get("qr.err.empty").to_string(),
        QrError::TooLong { .. } => get("qr.err.too_long").replace("{max}", &MAX_BYTES.to_string()),
        QrError::InvalidTotpSecret => get("qr.err.totp_secret").to_string(),
        QrError::EmptyTotpLabel => get("qr.err.label").to_string(),
        QrError::Encoder(_) => get("qr.err.encoder").to_string(),
    }
}

/// The modules of a QR code, row by row. They encode the secret: the buffer
/// is wiped when the matrix is dropped, and `Debug` shows only the size.
pub struct QrMatrix {
    width: usize,
    version: i16,
    /// 1 = dark, 0 = light; `width * width` entries.
    modules: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for QrMatrix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrMatrix").field("width", &self.width).field("version", &self.version).finish()
    }
}

impl QrMatrix {
    /// Modules per side (without the quiet zone).
    pub fn width(&self) -> usize {
        self.width
    }

    /// QR version (1 to `MAX_VERSION`).
    pub fn version(&self) -> i16 {
        self.version
    }

    /// Whether the module at column `x`, row `y` is dark (false outside).
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.width && y < self.width && self.modules.get(y * self.width + x) == Some(&1)
    }
}

/// The QR code of `text` (UTF-8 bytes, error correction M).
pub fn encode(text: &str) -> Result<QrMatrix, QrError> {
    if text.is_empty() {
        return Err(QrError::Empty);
    }
    let bytes = text.len();
    let code = match QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M) {
        Ok(code) => code,
        Err(qrcode::types::QrError::DataTooLong) => return Err(QrError::TooLong { bytes }),
        Err(e) => return Err(QrError::Encoder(e.to_string())),
    };
    let version = match code.version() {
        Version::Normal(v) => v,
        Version::Micro(v) => return Err(QrError::Encoder(format!("unexpected micro version {v}"))),
    };
    let width = code.width();
    // The crate's own buffer, moved out (no copy), wiped once read.
    let mut colors = code.into_colors();
    let modules: Zeroizing<Vec<u8>> = Zeroizing::new(colors.iter().map(|&c| u8::from(c == Color::Dark)).collect());
    wipe_colors(&mut colors);
    if version > MAX_VERSION {
        return Err(QrError::TooLong { bytes });
    }
    if modules.len() != width * width {
        return Err(QrError::Encoder(format!("{} modules for width {}", modules.len(), width)));
    }
    Ok(QrMatrix { width, version, modules })
}

/// Overwrite the encoder's module buffer before it is freed (`Color` has no
/// `Zeroize`): volatile writes, which the optimiser cannot drop.
fn wipe_colors(colors: &mut [Color]) {
    for c in colors.iter_mut() {
        // SAFETY: `c` is a valid, aligned, exclusive reference.
        unsafe { std::ptr::write_volatile(c, Color::Light) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// The `otpauth://totp/` link of a TOTP entry, as authenticator apps scan
/// it. The stored key is checked (Base32 with at least one byte) and
/// written uppercase without spaces or padding. The returned link holds the
/// key: wiped on drop.
pub fn totp_uri(name: &str, secret: &str) -> Result<Zeroizing<String>, QrError> {
    // Never longer than the stored key: the buffer does not move.
    let mut key = Zeroizing::new(String::with_capacity(secret.len()));
    for ch in secret.chars().filter(|c| !c.is_whitespace()) {
        key.push(ch.to_ascii_uppercase());
    }
    while key.ends_with('=') {
        key.pop();
    }
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)) {
        return Err(QrError::InvalidTotpSecret);
    }
    match crate::features::totp::base32_decode(&key).map(Zeroizing::new) {
        Some(raw) if !raw.is_empty() => {}
        _ => return Err(QrError::InvalidTotpSecret),
    }
    if name.trim().is_empty() {
        return Err(QrError::EmptyTotpLabel);
    }
    // No issuer parameter: LockNote stores none (the name is the label).
    Ok(Zeroizing::new(crate::features::totp::build_uri(name, &key, None)))
}

/// Where a matrix goes in an area of `area_w` x `area_h` pixels: whole
/// pixels per module (sharp edges), quiet zone included, centred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QrLayout {
    /// Pixels per module side.
    pub module: i32,
    /// Top-left pixel of module (0, 0), the quiet zone being around it.
    pub x: i32,
    pub y: i32,
}

/// `None` when the area cannot give each module one pixel with the quiet
/// zone around (the caller paints nothing and says so).
pub fn layout(area_w: i32, area_h: i32, width: usize) -> Option<QrLayout> {
    if width == 0 || area_w <= 0 || area_h <= 0 {
        return None;
    }
    let total = i32::try_from(width.checked_add(2 * QUIET_ZONE)?).ok()?;
    let module = area_w.min(area_h) / total;
    if module < 1 {
        return None;
    }
    let code = total * module;
    let quiet = QUIET_ZONE as i32 * module;
    Some(QrLayout { module, x: (area_w - code) / 2 + quiet, y: (area_h - code) / 2 + quiet })
}

/// The dark modules as rectangles `(left, top, right, bottom)` (right and
/// bottom excluded, as GDI's `FillRect`): one per run of dark modules on a
/// row.
pub fn dark_rects(m: &QrMatrix, l: &QrLayout) -> Vec<(i32, i32, i32, i32)> {
    let w = m.width();
    let mut out = Vec::new();
    for y in 0..w {
        let top = l.y + y as i32 * l.module;
        let mut x = 0;
        while x < w {
            if !m.is_dark(x, y) {
                x += 1;
                continue;
            }
            let start = x;
            while x < w && m.is_dark(x, y) {
                x += 1;
            }
            out.push((l.x + start as i32 * l.module, top, l.x + x as i32 * l.module, top + l.module));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Paint the matrix as the dialog does (white area, black rectangles)
    /// into a grey image, and read it back with a real decoder.
    fn decode_painted(m: &QrMatrix, area: i32) -> String {
        let l = layout(area, area, m.width()).expect("the area fits the code");
        let side = area as usize;
        let mut img = vec![255u8; side * side];
        for (left, top, right, bottom) in dark_rects(m, &l) {
            for y in top..bottom {
                for x in left..right {
                    img[y as usize * side + x as usize] = 0;
                }
            }
        }
        let mut prepared = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| img[y * side + x]);
        let grids = prepared.detect_grids();
        assert_eq!(grids.len(), 1, "one QR code found");
        let (_meta, content) = grids[0].decode().expect("decodes");
        content
    }

    #[test]
    fn a_totp_link_round_trips_through_a_decoder() {
        let uri = totp_uri("GitHub", "JBSWY3DPEHPK3PXP").unwrap();
        let m = encode(&uri).unwrap();
        assert_eq!(decode_painted(&m, 320), *uri);
    }

    #[test]
    fn a_secret_with_any_character_round_trips() {
        let secret = "p@ss w\u{f6}rd \u{1F511} \"quoted\" & <tag> \t end";
        let m = encode(secret).unwrap();
        assert_eq!(decode_painted(&m, 320), secret);
    }

    #[test]
    fn the_totp_link_is_the_standard_form() {
        assert_eq!(*totp_uri("GitHub", "JBSWY3DPEHPK3PXP").unwrap(), "otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP");
        // Stored keys from older versions: lowercase, spaces, padding.
        assert_eq!(*totp_uri("AWS", " jbsw y3dp ehpk 3pxp== ").unwrap(), "otpauth://totp/AWS?secret=JBSWY3DPEHPK3PXP");
        // The name is percent-encoded; a colon keeps its issuer meaning.
        assert_eq!(
            *totp_uri("My Bank: \u{e9}t\u{e9}", "JBSWY3DPEHPK3PXP").unwrap(),
            "otpauth://totp/My%20Bank:%20%C3%A9t%C3%A9?secret=JBSWY3DPEHPK3PXP"
        );
    }

    #[test]
    fn a_bad_totp_entry_is_refused() {
        assert_eq!(totp_uri("X", "JBSWY3D1").unwrap_err(), QrError::InvalidTotpSecret);
        assert_eq!(totp_uri("X", "").unwrap_err(), QrError::InvalidTotpSecret);
        assert_eq!(totp_uri("X", "  ==").unwrap_err(), QrError::InvalidTotpSecret);
        assert_eq!(totp_uri("X", "JBSW&Y3DP").unwrap_err(), QrError::InvalidTotpSecret);
        assert_eq!(totp_uri("  ", "JBSWY3DPEHPK3PXP").unwrap_err(), QrError::EmptyTotpLabel);
    }

    #[test]
    fn capacity_is_version_20_at_level_m() {
        let fits = "a".repeat(MAX_BYTES);
        let m = encode(&fits).unwrap();
        assert_eq!((m.version(), m.width()), (MAX_VERSION, 97));
        assert_eq!(encode(&"a".repeat(MAX_BYTES + 1)).unwrap_err(), QrError::TooLong { bytes: MAX_BYTES + 1 });
        // Beyond version 40 too: refused the same way, no panic.
        assert_eq!(encode(&"a".repeat(5000)).unwrap_err(), QrError::TooLong { bytes: 5000 });
        assert_eq!(encode("").unwrap_err(), QrError::Empty);
    }

    #[test]
    fn the_largest_code_still_decodes_at_three_pixels_per_module() {
        let text = "z".repeat(MAX_BYTES);
        let m = encode(&text).unwrap();
        let area = 3 * (97 + 2 * QUIET_ZONE as i32);
        assert_eq!(layout(area, area, m.width()).unwrap().module, 3);
        assert_eq!(decode_painted(&m, area), text);
    }

    #[test]
    fn a_short_text_gives_a_small_version() {
        let m = encode("hello").unwrap();
        assert_eq!((m.version(), m.width()), (1, 21));
        assert!(m.is_dark(0, 0), "finder pattern corner");
        assert!(!m.is_dark(21, 0) && !m.is_dark(0, 21), "outside is light");
    }

    #[test]
    fn layout_uses_whole_pixels_and_keeps_the_quiet_zone() {
        // 21 modules + 8 of quiet zone = 29: 320 / 29 = 11 px, 1 px left over
        // on each axis, split (the code is centred).
        let l = layout(320, 320, 21).unwrap();
        assert_eq!(l.module, 11);
        assert_eq!((l.x, l.y), ((320 - 29 * 11) / 2 + 4 * 11, (320 - 29 * 11) / 2 + 4 * 11));
        // Not square: the smaller side decides, centred on both.
        let l = layout(400, 290, 21).unwrap();
        assert_eq!(l.module, 10);
        assert_eq!((l.x, l.y), ((400 - 290) / 2 + 40, 40));
        // Too small for one pixel per module, or nonsense: nothing.
        assert_eq!(layout(28, 28, 21), None);
        assert_eq!(layout(0, 500, 21), None);
        assert_eq!(layout(-5, -5, 21), None);
        assert_eq!(layout(500, 500, 0), None);
    }

    #[test]
    fn dark_rects_merge_runs_and_stay_inside_the_code() {
        let m = encode("hello").unwrap();
        let l = layout(29 * 2, 29 * 2, m.width()).unwrap();
        let rects = dark_rects(&m, &l);
        // Row 0 starts with the 7 dark modules of the finder pattern: one rectangle.
        assert_eq!(rects[0], (l.x, l.y, l.x + 7 * 2, l.y + 2));
        let dark: usize = (0..21).flat_map(|y| (0..21).map(move |x| (x, y))).filter(|&(x, y)| m.is_dark(x, y)).count();
        let painted: i32 = rects.iter().map(|r| (r.2 - r.0) / 2).sum();
        assert_eq!(painted as usize, dark);
        for r in &rects {
            assert!(r.0 >= l.x && r.1 >= l.y && r.2 <= l.x + 21 * 2 && r.3 <= l.y + 21 * 2, "{:?}", r);
        }
    }

    #[test]
    fn every_refusal_has_a_message_in_every_language() {
        use crate::features::i18n::{set_language, Language};
        let _g = crate::features::i18n::test_support::lang_guard();
        let all = [
            QrError::Empty,
            QrError::TooLong { bytes: 9999 },
            QrError::InvalidTotpSecret,
            QrError::EmptyTotpLabel,
            QrError::Encoder("x".into()),
        ];
        for lang in [Language::English, Language::French, Language::Spanish, Language::German] {
            set_language(lang);
            for e in &all {
                let text = error_text(e);
                assert!(!text.starts_with('[') && !text.contains("{max}"), "{:?} {:?}: {}", lang, e, text);
                assert!(!text.contains("9999"), "the length of the secret is never shown");
            }
            assert!(error_text(&QrError::TooLong { bytes: 9999 }).contains("666"));
        }
        set_language(Language::English);
    }

    #[test]
    fn debug_never_shows_the_modules() {
        let m = encode("secret").unwrap();
        assert_eq!(format!("{:?}", m), "QrMatrix { width: 21, version: 1 }");
    }
}
