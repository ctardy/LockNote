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
// Every text is one byte-mode segment (see `encode`).
// Limits: error correction M (15 %), and at most version `MAX_VERSION` (97
// modules) so that a module stays at least 3 pixels wide in the dialog at
// 96 DPI: a larger code is refused (`QrError::TooLong`), never shrunk to an
// unscannable size. No image, no file: nothing is written to disk.

use qrcode::bits::Bits;
use qrcode::{Color, EcLevel, QrCode, Version};
use zeroize::Zeroizing;

/// Light modules around the code (ISO/IEC 18004: 4 modules).
pub const QUIET_ZONE: usize = 4;

/// Largest QR version shown (97 x 97 modules).
pub const MAX_VERSION: i16 = 20;

/// Longest text, in UTF-8 bytes, that fits `MAX_VERSION` at error
/// correction M in byte mode (ISO/IEC 18004 table 7: version 20-M, 666).
/// Every text is encoded in byte mode, so this is the limit for all.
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

/// The QR code of `text`: its UTF-8 bytes in ONE byte-mode segment, error
/// correction M, smallest version that holds it.
///
/// Never the crate's automatic mode choice (`encode_auto`): it would put
/// some UTF-8 sequences (hiragana, Cyrillic, ...) in Kanji segments, which a
/// phone reads as Shift-JIS, so it would show other characters than the
/// secret; and numeric / alphanumeric segments would make the capacity
/// depend on the content. In byte mode, `MAX_BYTES` is the limit for every
/// text.
pub fn encode(text: &str) -> Result<QrMatrix, QrError> {
    if text.is_empty() {
        return Err(QrError::Empty);
    }
    let bytes = text.len();
    let version = byte_mode_version(bytes)?;
    // Built once, at the right version: one copy of the text in `Bits`,
    // consumed by the crate (its intermediate buffers cannot be wiped).
    let mut bits = Bits::new(Version::Normal(version));
    bits.push_byte_data(text.as_bytes()).map_err(|e| QrError::Encoder(e.to_string()))?;
    bits.push_terminator(EcLevel::M).map_err(|e| QrError::Encoder(e.to_string()))?;
    let code = QrCode::with_bits(bits, EcLevel::M).map_err(|e| QrError::Encoder(e.to_string()))?;
    let width = code.width();
    // The crate's own buffer, moved out (no copy), wiped once read.
    let mut colors = code.into_colors();
    let modules: Zeroizing<Vec<u8>> = Zeroizing::new(colors.iter().map(|&c| u8::from(c == Color::Dark)).collect());
    wipe_colors(&mut colors);
    if modules.len() != width * width {
        return Err(QrError::Encoder(format!("{} modules for width {}", modules.len(), width)));
    }
    Ok(QrMatrix { width, version, modules })
}

/// The smallest version (1 to `MAX_VERSION`) whose level-M data capacity
/// holds `bytes` bytes in one byte-mode segment: mode indicator (4 bits),
/// character count (8 bits up to version 9, 16 bits from 10) and 8 bits per
/// byte (ISO/IEC 18004 7.4.5). Computed from the length only: the text is
/// not copied for each version tried.
fn byte_mode_version(bytes: usize) -> Result<i16, QrError> {
    for v in 1..=MAX_VERSION {
        let count_bits = if v <= 9 { 8 } else { 16 };
        if bytes >= 1usize << count_bits {
            continue;
        }
        let capacity = Bits::new(Version::Normal(v)).max_len(EcLevel::M).map_err(|e| QrError::Encoder(e.to_string()))?;
        if 4 + count_bits + 8 * bytes <= capacity {
            return Ok(v);
        }
    }
    Err(QrError::TooLong { bytes })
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
/// it. Only for a key LockNote itself generates codes for
/// (`totp::generate_code` reads it: Base32, no space, at least one byte)
/// and with no `=` other than trailing padding. The key is written
/// uppercase without padding. The returned link holds the key: wiped on
/// drop.
pub fn totp_uri(name: &str, secret: &str) -> Result<Zeroizing<String>, QrError> {
    match crate::features::totp::base32_decode(secret).map(Zeroizing::new) {
        Some(raw) if !raw.is_empty() => {}
        _ => return Err(QrError::InvalidTotpSecret),
    }
    // Never longer than the stored key: the buffer does not move.
    let mut key = Zeroizing::new(String::with_capacity(secret.len()));
    key.extend(secret.trim_end_matches('=').chars().map(|c| c.to_ascii_uppercase()));
    if !key.bytes().all(|b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b)) {
        return Err(QrError::InvalidTotpSecret);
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
    /// into a grey image, and read it back with a real decoder. Limit:
    /// rqrr is more lenient than a phone (it gives a Kanji segment back as
    /// raw bytes and ignores ECI and charsets), so this proves the modules
    /// decode, not that a scanner shows the same characters: that is
    /// `every_text_is_encoded_in_byte_mode_only`.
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
        // Stored keys from older versions: lowercase, trailing padding.
        assert_eq!(*totp_uri("AWS", "jbswy3dpehpk3pxp==").unwrap(), "otpauth://totp/AWS?secret=JBSWY3DPEHPK3PXP");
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

    /// A QR code is made exactly for the keys LockNote itself generates a
    /// code for: a key `totp::generate_code` refuses (a space) gets no QR
    /// code, and a key it reads although malformed (an `=` inside) neither.
    #[test]
    fn the_totp_key_rules_match_the_code_generator() {
        for key in ["JBSWY3DPEHPK3PXP", "jbswy3dpehpk3pxp", "JBSWY3DPEHPK3PXP====", "JBSW Y3DP EHPK 3PXP", " JBSWY3DPEHPK3PXP", "JBSWY3DP	EHPK3PXP", "JBSWY3DP==EHPK3PXP", "=JBSWY3DPEHPK3PXP", "JBSWY3D1", "===="] {
            let generates = crate::features::totp::generate_code(key, 59).is_some();
            let strict = !key.trim_end_matches('=').contains('=');
            assert_eq!(totp_uri("X", key).is_ok(), generates && strict, "{:?}", key);
        }
        assert_eq!(totp_uri("X", "JBSW Y3DP EHPK 3PXP").unwrap_err(), QrError::InvalidTotpSecret);
        assert_eq!(totp_uri("X", "JBSWY3DP==EHPK3PXP").unwrap_err(), QrError::InvalidTotpSecret);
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

    /// The reference symbol: the whole text in ONE byte-mode segment (mode
    /// indicator 0100), smallest version at level M. Built here with the
    /// crate's low-level API, independently of `encode`.
    fn byte_mode_reference(text: &str) -> Vec<u8> {
        for v in 1..=MAX_VERSION {
            let mut bits = Bits::new(Version::Normal(v));
            if bits.push_byte_data(text.as_bytes()).is_err() || bits.push_terminator(EcLevel::M).is_err() {
                continue;
            }
            let mut probe = Bits::new(Version::Normal(v));
            probe.push_byte_data(text.as_bytes()).unwrap();
            assert_eq!(probe.into_bytes()[0] >> 4, 0b0100, "byte mode indicator");
            let code = QrCode::with_bits(bits, EcLevel::M).unwrap();
            return code.into_colors().iter().map(|&c| u8::from(c == Color::Dark)).collect();
        }
        panic!("reference does not fit version {MAX_VERSION}");
    }

    fn modules_of(m: &QrMatrix) -> Vec<u8> {
        (0..m.width()).flat_map(|y| (0..m.width()).map(move |x| (x, y))).map(|(x, y)| u8::from(m.is_dark(x, y))).collect()
    }

    /// A phone reads a Kanji segment as Shift-JIS: a UTF-8 secret must never
    /// be split into Kanji (or numeric / alphanumeric) segments. rqrr cannot
    /// see the difference (it gives the raw bytes back), so the symbol is
    /// compared with the byte-mode reference module by module.
    #[test]
    fn every_text_is_encoded_in_byte_mode_only() {
        for text in [
            "\u{3042}".repeat(20),                             // hiragana: picked as Kanji by encode_auto
            "\u{401}\u{436}\u{438}\u{43a} \u{401}".repeat(6), // Cyrillic: UTF-8 bytes that look like Shift-JIS
            "\u{8040}\u{8040}\u{8040}".to_string(),
            "123456789012345678901234567890".to_string(), // digits: numeric mode for encode_auto
            "HELLO WORLD 1234".to_string(),               // alphanumeric mode for encode_auto
            "otpauth://totp/GitHub?secret=JBSWY3DPEHPK3PXP".to_string(),
        ] {
            let m = encode(&text).unwrap();
            assert_eq!(modules_of(&m), byte_mode_reference(&text), "not byte mode: {:?}", text);
        }
    }

    /// Byte-mode capacities at level M, ISO/IEC 18004 table 7.
    #[test]
    fn byte_mode_versions_match_the_iso_table() {
        for (bytes, version) in [(1, 1), (14, 1), (15, 2), (26, 2), (27, 3), (180, 9), (181, 10), (213, 10), (214, 11), (666, 20)] {
            assert_eq!(byte_mode_version(bytes), Ok(version), "{} bytes", bytes);
        }
        assert_eq!(byte_mode_version(667), Err(QrError::TooLong { bytes: 667 }));
        assert_eq!(byte_mode_version(usize::MAX / 16), Err(QrError::TooLong { bytes: usize::MAX / 16 }));
    }

    #[test]
    fn digits_beyond_the_byte_capacity_are_refused_too() {
        // In byte mode only, MAX_BYTES is the limit for every text, digits
        // included (numeric mode would have let 1 600 digits in).
        assert!(encode(&"7".repeat(MAX_BYTES)).is_ok());
        assert_eq!(encode(&"7".repeat(MAX_BYTES + 1)).unwrap_err(), QrError::TooLong { bytes: MAX_BYTES + 1 });
    }

    #[test]
    fn the_encoder_module_buffer_is_wiped() {
        let mut colors = vec![Color::Dark; 441];
        colors[7] = Color::Light;
        wipe_colors(&mut colors);
        assert!(colors.iter().all(|&c| c == Color::Light));
        // And `encode` wipes the crate's buffer once copied, on every path.
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/features/qr_export/mod.rs"));
        let body = &src[src.find("pub fn encode(").unwrap()..src.find("fn wipe_colors(").unwrap()];
        let into = body.find("let mut colors = code.into_colors();").expect("buffer moved out");
        let wipe = body.find("wipe_colors(&mut colors);").expect("buffer wiped");
        assert!(into < wipe, "wiped after it is read");
        assert!(!body[into..wipe].contains("return"), "no return between the copy and the wipe");
    }

    #[test]
    fn debug_never_shows_the_modules() {
        let m = encode("secret").unwrap();
        assert_eq!(format!("{:?}", m), "QrMatrix { width: 21, version: 1 }");
    }
}
