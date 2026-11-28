// Compression module — GZip compression with Base64 encoding
//
// Format: "LNGZ:" + Base64(GZip(plaintext_utf8))
//
// Plaintext copies (issue #42): the gzip output and the inflated text grow
// in a `WipingBuf` (each growth wipes the old allocation), the inflater
// reads into a wiped heap chunk, and the compressed text is encoded straight
// into a result allocated at its exact size. Out of reach: the state of
// flate2 itself (the deflate window and the inflate dictionary hold up to
// 32 KiB of plaintext, its internal output buffer some compressed bytes),
// freed unwiped by the crate.

use base64::Engine;
use crate::crypto::wiping::{WipingBuf, WipingString};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::{Read, Write};
use zeroize::{Zeroize, Zeroizing};

const PREFIX: &str = "LNGZ:";

/// Largest plaintext (settings + every block of the note, attachments in
/// base64) LockNote inflates: every note up to 512 MiB opens, including
/// the ones LockNote 2.2.0 and older wrote over 256 MiB (nothing capped
/// their save) and that they could not open themselves.
///
/// It also bounds a decompression bomb: GZip can be crafted so 1 MB expands
/// to tens of GB. HMAC-authenticated data can't be tampered by an external
/// attacker, but a malicious author sharing a vault/note can plant one.
pub const MAX_READ_PLAINTEXT_BYTES: usize = 512 * 1024 * 1024; // 512 MiB

/// Largest plaintext LockNote writes (the save and its `.tmp`, and every
/// `.lnbak` backup: exported, automatic or safety). It is the
/// read cap of LockNote 2.0.0 to 2.2.0 and of LockNote Pro 1.2.13 to 1.2.27
/// (`take(cap + 1)`, refused when `len > cap`: a text of exactly 268 435 456
/// bytes is read), so every note this build writes still opens in those
/// versions; Pro 1.2.12 and older had no cap. Over it the save is refused and
/// nothing is written. Attachments are 4/3 of their size once in base64: an
/// attachment that would take them over this cap is refused when added.
pub const MAX_WRITE_PLAINTEXT_BYTES: usize = 256 * 1024 * 1024; // 256 MiB

/// Granularity of the length-leak padding added after the base64 payload.
/// The ciphertext length ends up quantised to this multiple, so the file
/// size no longer tracks the compressibility of the plaintext byte-for-byte
/// (CRIME/BREACH-class side channel). Must be a power of two ≤ 64 KiB.
const PAD_BLOCK: usize = 4096;

/// The padding byte. Cannot appear in standard base64 output (alphabet is
/// A-Z, a-z, 0-9, +, /, =). Decompress strips any trailing run of this
/// byte before calling the base64 decoder.
const PAD_BYTE: u8 = b'.';

/// Why `compress` wrote nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompressError {
    /// The plaintext is over the cap: written, it could not be read back.
    TooLarge { size: usize, limit: usize },
}

impl std::fmt::Display for CompressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { size, limit } => write!(f, "plaintext of {} bytes is over the {} byte cap", size, limit),
        }
    }
}

/// Why `decompress` returned no text. Never a substitute text: the caller
/// refuses to open what it could not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecompressError {
    /// The inflated text is over the cap (`limit` bytes).
    TooLarge { limit: u64 },
    /// Memory ran out while inflating: the data itself may be sound.
    OutOfMemory,
    /// The compressed text is damaged; the stage that failed: "base64",
    /// "gzip" or "utf8".
    Corrupt(&'static str),
}

impl DecompressError {
    /// Short name for the logs (`reason=`).
    pub fn reason(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "too_large",
            Self::OutOfMemory => "out_of_memory",
            Self::Corrupt(_) => "corrupt",
        }
    }
}

impl std::fmt::Display for DecompressError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { limit } => write!(f, "decompressed text is over the {} byte cap", limit),
            Self::OutOfMemory => write!(f, "out of memory while decompressing"),
            Self::Corrupt(stage) => write!(f, "compressed text is damaged (stage {})", stage),
        }
    }
}

/// Compress input: UTF-8 -> GZip -> Base64 -> "LNGZ:" prefix. Refused,
/// before anything is allocated, over `MAX_WRITE_PLAINTEXT_BYTES`.
pub fn compress(input: &str) -> Result<String, CompressError> {
    compress_bounded(input, MAX_WRITE_PLAINTEXT_BYTES)
}

/// `compress` with the cap as a parameter (tests use a small one, also
/// through the save's `compress_for_save_bounded`).
pub(crate) fn compress_bounded(input: &str, limit: usize) -> Result<String, CompressError> {
    if input.len() > limit {
        eprintln!("WARN compression: refused op=compress reason=too_large size={} limit={}", input.len(), limit);
        return Err(CompressError::TooLarge { size: input.len(), limit });
    }
    if input.is_empty() {
        return Ok(String::new());
    }

    // The gzip output grows in a WipingBuf, wiped on drop.
    let mut encoder = GzEncoder::new(WipingBuf::with_capacity(input.len() / 2 + 64), Compression::default());
    encoder.write_all(input.as_bytes()).expect("GZip compression failed");
    let compressed = encoder.finish().expect("GZip finish failed");

    // "LNGZ:" + base64(gzip(input)) + padding
    //
    // Without padding, the ciphertext length is a near-direct function of
    // the plaintext's compressibility — an attacker observing multiple
    // versions of the file (backup, sync, git) could recover secrets one
    // character at a time by watching the length shift (CRIME/BREACH).
    //
    // Padding rounds the payload up to the next multiple of PAD_BLOCK,
    // quantising the length signal to 4 KiB steps. Reserve one byte for
    // a separator ('.') so the base64 and the pad can never accidentally
    // concatenate into something the decoder tolerates.
    let encoded_len = base64::encoded_len(compressed.len(), true).expect("GZip output too large for base64");
    let header_len = PREFIX.len() + encoded_len;
    let target = header_len.saturating_add(PAD_BLOCK - 1) / PAD_BLOCK * PAD_BLOCK;
    let pad = target.saturating_sub(header_len);

    // Allocated at its exact final size, the base64 encoded straight into it.
    let mut out = WipingString::with_capacity(header_len + pad);
    out.push_str(PREFIX);
    out.push_base64(compressed.as_bytes());
    for _ in 0..pad {
        out.push(PAD_BYTE as char);
    }
    debug_assert_eq!(out.len(), out.capacity(), "the compressed text outgrew its buffer");
    Ok(out.into_string())
}

/// Decompress input: if "LNGZ:" prefix, strip -> Base64 decode -> GZip inflate -> UTF-8.
/// Otherwise, pass through unchanged (legacy uncompressed data: every
/// version writes the settings header first, so a legacy text never starts
/// with the prefix). A compressed text that cannot be read is an error,
/// never an empty or a raw text the caller would take for the note.
///
/// Every text returned holds the plaintext: the caller wraps it. A
/// pass-through is a copy of `input` made at its exact size.
pub fn decompress(input: &str) -> Result<String, DecompressError> {
    inflate_bounded(input, MAX_READ_PLAINTEXT_BYTES as u64)
}

/// First size of the inflated text: the ISIZE of the gzip trailer (the
/// inflated size modulo 2^32, of the last member), so a normal text is
/// inflated into one allocation, without growth. Not trusted: bounded by
/// the cap and by what deflate can expand to (1032:1), so a forged trailer
/// cannot make a small input reserve more than its stream could produce.
fn inflated_size_hint(gzip: &[u8], max_size: u64) -> usize {
    const GZIP_MIN_LEN: usize = 18; // header 10 + empty deflate 0 + trailer 8
    if gzip.len() < GZIP_MIN_LEN {
        return 0;
    }
    let t = gzip.len() - 4;
    let isize_field = u32::from_le_bytes([gzip[t], gzip[t + 1], gzip[t + 2], gzip[t + 3]]) as u64;
    let deflate_bound = (gzip.len() as u64).saturating_mul(1032);
    // +1 like the Take: a text exactly at the cap still fits.
    let hint = isize_field.min(deflate_bound).min(max_size.saturating_add(1));
    usize::try_from(hint).unwrap_or(0)
}

/// Log a refused decompression at the boundary, then hand the error back.
fn refuse(err: DecompressError, input_len: usize) -> Result<String, DecompressError> {
    let stage = match &err {
        DecompressError::Corrupt(stage) => stage,
        _ => "-",
    };
    let limit = match &err {
        DecompressError::TooLarge { limit } => limit.to_string(),
        _ => "-".to_string(),
    };
    eprintln!(
        "ERROR compression: refused op=decompress reason={} stage={} bytes={} limit={}",
        err.reason(),
        stage,
        input_len,
        limit
    );
    Err(err)
}

/// What a read error of the inflate loop means. An allocation failure
/// (`OutOfMemory`, raised by the fallible growth of the buffer) is a memory
/// shortage on sound data, never reported as a damaged note; any other
/// error comes from the gzip stream itself.
fn read_error(e: &std::io::Error) -> DecompressError {
    if e.kind() == std::io::ErrorKind::OutOfMemory {
        DecompressError::OutOfMemory
    } else {
        DecompressError::Corrupt("gzip")
    }
}

/// `decompress` with the cap on the inflated size as a parameter (tests use
/// a small one).
fn inflate_bounded(input: &str, max_size: u64) -> Result<String, DecompressError> {
    if input.is_empty() {
        return Ok(String::new());
    }

    if !input.starts_with(PREFIX) {
        // Legacy pass-through
        return Ok(input.to_string());
    }

    // Strip any trailing PAD_BYTE (length-leak padding added by compress).
    // Older data without padding is still accepted because trim_end_matches
    // is a no-op when there's nothing to strip.
    let b64_data = input[PREFIX.len()..].trim_end_matches(PAD_BYTE as char);
    let compressed: Zeroizing<Vec<u8>> = match base64::engine::general_purpose::STANDARD.decode(b64_data) {
        Ok(data) => Zeroizing::new(data),
        Err(_) => return refuse(DecompressError::Corrupt("base64"), input.len()),
    };

    // Wrap the decoder in a Take so we stop at max_size no matter how long
    // the compressed stream promises to expand. +1 lets us detect "exactly
    // reached the cap" and treat it as overflow.
    let mut bounded = GzDecoder::new(&compressed[..]).take(max_size + 1);
    // The text grows in a WipingBuf; the decoder writes into a heap chunk
    // wiped on drop (`read_to_string` would grow a String, and `io::copy`
    // goes through an unwiped stack buffer). Allocations are fallible: an
    // allocation failure is an I/O error, as `read_to_string` reported it.
    let mut inflated = WipingBuf::new();
    let hint = inflated_size_hint(&compressed, max_size);
    if inflated.try_reserve(hint).is_err() {
        // Only a first size: the growth below reports a real shortage.
        eprintln!("WARN compression: size hint not reserved bytes={}", hint);
    }
    let mut chunk: Zeroizing<Vec<u8>> = Zeroizing::new(vec![0u8; 64 * 1024]);
    let result = loop {
        match bounded.read(&mut chunk[..]) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = inflated.try_extend_from_slice(&chunk[..n]) {
                    break Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, e));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => break Err(e),
        }
    };
    // `inflated` wipes itself on drop on every way out below.
    if let Err(e) = result {
        return refuse(read_error(&e), input.len());
    }

    // The cap first: the Take cuts the stream at max_size + 1 bytes, maybe
    // inside a multi-byte character, so a text over the cap would else be
    // reported as not UTF-8. Refused rather than a silently-truncated note.
    if (inflated.len() as u64) > max_size {
        drop(inflated);
        return refuse(DecompressError::TooLarge { limit: max_size }, input.len());
    }
    match String::from_utf8(inflated.into_vec()) {
        Ok(text) => Ok(text),
        Err(e) => {
            e.into_bytes().zeroize();
            refuse(DecompressError::Corrupt("utf8"), input.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The compressions and decompressions below succeed: unwrapped here.
    /// The refusals are tested on `super::compress` / `super::decompress`.
    fn compress(input: &str) -> String {
        super::compress(input).unwrap()
    }

    fn decompress(input: &str) -> String {
        super::decompress(input).unwrap()
    }

    const MAX_DECOMPRESSED_SIZE: u64 = MAX_READ_PLAINTEXT_BYTES as u64;

    /// Known answer (computed with flate2 on miniz_oxide, its default
    /// backend, before the dependency update of 2026-11-26): the bytes
    /// written before every save and backup must not change with a crate
    /// update (zip's "deflate" feature switched flate2 to zlib-rs).
    #[test]
    fn compressed_output_is_pinned() {
        let mut input = String::new();
        for i in 0..40 {
            input.push_str(&format!("line {} \u{e9}t\u{e9} LockNote vault entry {} password=Xy{}z\n", i, i * 7 % 13, i * i % 97));
        }
        let out = compress(&input);
        assert_eq!(out.len(), PAD_BLOCK, "padded to one block");
        let payload = out.trim_end_matches('.');
        assert_eq!(payload, "LNGZ:H4sIAAAAAAAA/42VTU7DQAyF95wiR4jt+V1wA8SabQVZIKIGtQFUbtRz9GIUaWzNbKy3jj7Zfv48Wd+PyzRPt+t+u05P2+vH87Yv0/fha92n5bifLvePn4fz+Wc7vT2+XObfh/WfII/IPUGNYI+gngiNEI8oPVEbETyCh65SQ6KH1B7h2JDkIdIjolWyO/yQcNBhiseEHkmaWHXLDCEX3Qu5y4/DOIq426chaNbeyBUgDRFkZQQWM7MyAVbTkAi7KRZbgu1MVifDflaVjQosqNh+Kmxo1oPmGVeUdCAm2NGozTHjkla9HxZY0qDCccAtrfZKRdxSmyjBllZrLsOWRltRgTUtilTcUjVOZthS1kMVgi0t2pswbGm0X4LglrJaKgG2tOjjKxG3NKk8kvCn1NLOuKVkhQpsadETkgpbmu7MH7r6pd4YCAAA");
        assert_eq!(decompress(&out), input);
    }

    /// The zip crate must not bring flate2's zlib-rs backend (its "deflate"
    /// feature does since zip 9): only "deflate-flate2", so the gzip above
    /// keeps flate2's default backend (miniz_oxide).
    #[test]
    fn zip_keeps_the_default_gzip_backend() {
        let toml = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
        let zip = toml.lines().find(|l| l.starts_with("zip = ")).expect("zip dependency");
        assert!(zip.contains(r#"features = ["deflate-flate2"]"#) && zip.contains("default-features = false"), "{}", zip);
        let flate2 = toml.lines().find(|l| l.starts_with("flate2 = ")).expect("flate2 dependency");
        assert_eq!(flate2.trim(), r#"flate2 = "1""#, "flate2 with its default (rust) backend");
    }

    #[test]
    fn test_roundtrip() {
        let original = "Hello, world! This is a test of compression.";
        let compressed = compress(original);
        assert!(compressed.starts_with(PREFIX));
        let decompressed = decompress(&compressed);
        assert_eq!(decompressed, original);
    }

    #[test]
    fn test_prefix_detection() {
        let compressed = compress("test");
        assert!(compressed.starts_with("LNGZ:"));
    }

    #[test]
    fn test_output_is_padded_to_pad_block() {
        // Short and long inputs should both produce outputs whose total
        // length is a multiple of PAD_BLOCK — this is what quantises the
        // file-size leak against CRIME/BREACH-style attacks.
        for &input in &["a", "short", &"x".repeat(1000), &"y".repeat(9000)] {
            let out = compress(input);
            assert_eq!(
                out.len() % PAD_BLOCK,
                0,
                "compress output length {} is not a multiple of {}",
                out.len(),
                PAD_BLOCK
            );
        }
    }

    #[test]
    fn test_padded_output_roundtrips() {
        let original = "Roundtrip after padding should match byte-for-byte.";
        let out = compress(original);
        assert!(out.ends_with(PAD_BYTE as char), "padding byte must trail the base64 section");
        let back = decompress(&out);
        assert_eq!(back, original);
    }

    #[test]
    fn test_decompress_accepts_legacy_unpadded() {
        // Data produced before the padding scheme (no trailing '.') must
        // still decode cleanly — backward compatibility guarantee.
        let original = "Legacy LNGZ without padding.";
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(original.as_bytes()).unwrap();
        let compressed = encoder.finish().unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(&compressed);
        let legacy = format!("{}{}", PREFIX, encoded); // no trailing pad
        let back = decompress(&legacy);
        assert_eq!(back, original);
    }

    #[test]
    fn test_legacy_passthrough() {
        let legacy = "This is uncompressed legacy data";
        let result = decompress(legacy);
        assert_eq!(result, legacy);
    }

    #[test]
    fn test_empty_input_compress() {
        let result = compress("");
        assert_eq!(result, "");
    }

    #[test]
    fn test_empty_input_decompress() {
        let result = decompress("");
        assert_eq!(result, "");
    }

    #[test]
    fn test_large_text() {
        let large = "The quick brown fox jumps over the lazy dog.\n".repeat(10_000);
        let compressed = compress(&large);
        // Compressed should be smaller than original
        assert!(compressed.len() < large.len());
        let decompressed = decompress(&compressed);
        assert_eq!(decompressed, large);
    }

    #[test]
    fn test_unicode() {
        let unicode_text = "Bonjour le monde! \u{00e9}\u{00e0}\u{00fc}\u{00f6}\n\u{65e5}\u{672c}\u{8a9e}\u{30c6}\u{30b9}\u{30c8}\n\u{1f512}\u{1f511}\u{1f4dd}";
        let compressed = compress(unicode_text);
        let decompressed = decompress(&compressed);
        assert_eq!(decompressed, unicode_text);
    }

    #[test]
    fn test_invalid_base64() {
        let invalid = "LNGZ:!!!not-valid-base64!!!";
        // An error, never the raw text handed back as the note.
        assert_eq!(super::decompress(invalid), Err(DecompressError::Corrupt("base64")));
    }

    #[test]
    fn test_invalid_gzip() {
        // Valid base64 but not valid gzip
        let invalid = format!("LNGZ:{}", base64::engine::general_purpose::STANDARD.encode(b"not gzip data"));
        assert_eq!(super::decompress(&invalid), Err(DecompressError::Corrupt("gzip")));
    }

    #[test]
    fn test_single_character() {
        let result = compress("x");
        let back = decompress(&result);
        assert_eq!(back, "x");
    }

    #[test]
    fn test_newlines_and_special_chars() {
        let text = "Line 1\r\nLine 2\nLine 3\t\tTabbed\0NullByte";
        let compressed = compress(text);
        let decompressed = decompress(&compressed);
        assert_eq!(decompressed, text);
    }

    #[test]
    fn test_repeated_compress_decompress() {
        let text = "Repeated test";
        for _ in 0..10 {
            let c = compress(text);
            let d = decompress(&c);
            assert_eq!(d, text);
        }
    }

    /// Roundtrip: compress -> encrypt -> decrypt -> decompress
    #[test]
    fn test_crypto_roundtrip_with_compression() {
        let password = "test-password-123";
        let plaintext = "Hello, compressed LockNote!\nLine 2\nUnicode: \u{00e9}\u{00e0}\u{00fc}";

        // Compress before encryption
        let compressed = compress(plaintext);
        let encrypted = crate::crypto::encrypt(&compressed, password, crate::crypto::DEFAULT_M_COST, crate::crypto::DEFAULT_T_COST, crate::crypto::DEFAULT_P_LANES).unwrap();

        // Decrypt then decompress
        let decrypted = crate::crypto::decrypt(&encrypted, password)
            .expect("decryption should succeed");
        let result = decompress(&decrypted);

        assert_eq!(result, plaintext);
    }

    /// Verify that legacy (uncompressed) encrypted data still decrypts correctly
    #[test]
    fn test_crypto_roundtrip_legacy_no_compression() {
        let password = "legacy-pass";
        let plaintext = "Old data without compression prefix";

        // Encrypt without compression (legacy path)
        let encrypted = crate::crypto::encrypt(plaintext, password, crate::crypto::DEFAULT_M_COST, crate::crypto::DEFAULT_T_COST, crate::crypto::DEFAULT_P_LANES).unwrap();

        // Decrypt then decompress — decompress should pass through
        let decrypted = crate::crypto::decrypt(&encrypted, password)
            .expect("decryption should succeed");
        let result = decompress(&decrypted);

        assert_eq!(result, plaintext);
    }

    // ---- Issue #42 characterisation (written and green before the change) ----

    fn sha256_hex(b: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(b).iter().map(|x| format!("{:02x}", x)).collect()
    }

    /// Text that compresses badly (a linear congruential sequence over
    /// letters, digits and accented characters): its gzip is far larger than
    /// the encoder's 32 KiB output chunks, so the output buffer grows many times.
    fn issue42_large_input() -> String {
        let alphabet: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 \n\u{e9}\u{e8}\u{e0}\u{fc}\u{6f22}".chars().collect();
        let mut x: u32 = 12345;
        let mut s = String::new();
        for _ in 0..300_000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            s.push(alphabet[(x >> 16) as usize % alphabet.len()]);
        }
        s
    }

    #[test]
    fn issue42_compress_output_of_a_large_input_is_pinned() {
        let input = issue42_large_input();
        let out = compress(&input);
        assert_eq!(out.len(), 327680);
        assert_eq!(sha256_hex(out.as_bytes()), "75fe4c706f8a396cced15dd5741ca965cd8affd3fbeaf7a6d016ec5c452ba993");
        assert_eq!(decompress(&out), input);
    }

    #[test]
    fn issue42_compress_output_of_short_inputs_is_pinned() {
        assert_eq!(compress(""), "");
        let x = compress("x");
        assert_eq!(x.len(), PAD_BLOCK);
        assert_eq!(x.trim_end_matches('.'), "LNGZ:H4sIAAAAAAAA/6sAAIMW3IwBAAAA");
        let crlf = compress("a\r\n\u{0}\u{1f512}");
        assert_eq!(crlf.trim_end_matches('.'), "LNGZ:H4sIAAAAAAAA/0vk5WL4MH/KJAD2aSrCCAAAAA==");
        // The padding added for sizes around a block boundary.
        let mut pads = Vec::new();
        for n in [3000usize, 3060, 3070, 3080, 6000] {
            let s: String = issue42_large_input().chars().take(n).collect();
            let out = compress(&s);
            pads.push((out.len(), out.len() - out.trim_end_matches('.').len()));
        }
        assert_eq!(format!("{:?}", pads), "[(4096, 739), (4096, 675), (4096, 663), (4096, 655), (8192, 1555)]");
    }

    /// What `decompress` hands back for every kind of input: the legacy
    /// pass-through, invalid base64, invalid gzip, a truncated stream, gzip
    /// of bytes that are not UTF-8, a stream followed by garbage, the bare
    /// prefix and the prefix with only padding. A compressed text that
    /// cannot be read is an error (it was handed back as the note up to
    /// 2.2.0); what is read is unchanged.
    #[test]
    fn issue42_decompress_edge_cases_are_pinned() {
        let gz = |b: &[u8]| {
            let mut e = GzEncoder::new(Vec::new(), Compression::default());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        let lngz = |b: &[u8]| format!("{}{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(b));

        // Legacy text, with what looks like a prefix further on.
        for legacy in ["plain note", "lngz:lower", " LNGZ:space first", "\u{e9}\r\nLNGZ:", "LNG"] {
            assert_eq!(decompress(legacy), legacy);
        }
        let not_utf8 = lngz(&gz(&[0x66, 0xff, 0xfe, 0x67]));
        assert_eq!(super::decompress(&not_utf8), Err(DecompressError::Corrupt("utf8")), "gzip of non-UTF-8 bytes");
        let full = gz("truncated stream text".as_bytes());
        let truncated = lngz(&full[..full.len() - 6]);
        assert_eq!(super::decompress(&truncated), Err(DecompressError::Corrupt("gzip")), "a truncated stream");
        let mut trailing = gz(b"with trailing bytes");
        trailing.extend_from_slice(b"garbage");
        assert_eq!(decompress(&lngz(&trailing)), "with trailing bytes");
        assert_eq!(super::decompress("LNGZ:"), Err(DecompressError::Corrupt("gzip")));
        assert_eq!(super::decompress("LNGZ:...."), Err(DecompressError::Corrupt("gzip")));
        let padded_in_middle = format!("{}..{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(gz(b"m")));
        assert_eq!(super::decompress(&padded_in_middle), Err(DecompressError::Corrupt("base64")));
        // Two gzip members back to back: only the first is read.
        let mut two = gz(b"one");
        two.extend_from_slice(&gz(b"two"));
        assert_eq!(decompress(&lngz(&two)), "one");
        assert_eq!(decompress(&lngz(&gz(b""))), "");
    }

    // ---- Issue #42 ----

    #[test]
    fn issue42_compressed_text_is_allocated_at_its_exact_size() {
        let large = issue42_large_input();
        for input in ["x", "a\r\n\u{0}\u{1f512}", large.as_str(), &large[..3070], &large[..6000]] {
            let out = compress(input);
            assert_eq!(out.capacity(), out.len(), "{}", input.len());
        }
    }

    /// The cap on the inflated size, with a small one: at the cap the text
    /// is kept, over it is an error, and a text that is not UTF-8 is an
    /// error of its own.
    #[test]
    fn issue42_inflate_cap_and_order() {
        let gz = |b: &[u8]| {
            let mut e = GzEncoder::new(Vec::new(), Compression::default());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        let lngz = |b: &[u8]| format!("{}{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(gz(b)));
        assert_eq!(inflate_bounded(&lngz(b"abcdef"), 6).unwrap(), "abcdef");
        assert_eq!(inflate_bounded(&lngz(b"abcdef"), 5), Err(DecompressError::TooLarge { limit: 5 }));
        let not_utf8 = lngz(&[0xffu8; 10]);
        assert_eq!(inflate_bounded(&not_utf8, 5), Err(DecompressError::TooLarge { limit: 5 }), "the cap is checked first");
        assert_eq!(inflate_bounded(&not_utf8, 10), Err(DecompressError::Corrupt("utf8")));
        // Larger than a read chunk and than the first capacity guess.
        let big = "z\u{e9}".repeat(100_000);
        assert_eq!(inflate_bounded(&compress(&big), MAX_DECOMPRESSED_SIZE).unwrap(), big);
    }

    fn issue42_fn_body(src: &str, start: &str) -> String {
        let at = src.find(start).unwrap_or_else(|| panic!("{start}"));
        let len = src[at..].find("\n}\n").unwrap();
        src[at..at + len].to_string()
    }

    /// The wiping tests cannot watch (freed memory), pinned in the source.
    #[test]
    fn issue42_compression_buffers_wipe_themselves() {
        let src = crate::read_source("src/features/compression/mod.rs");
        let compress = issue42_fn_body(&src, "fn compress_bounded(");
        assert!(compress.contains("let mut encoder = GzEncoder::new(WipingBuf::with_capacity(input.len() / 2 + 64), Compression::default());"));
        assert!(compress.contains("let mut out = WipingString::with_capacity(header_len + pad);"));
        assert!(compress.contains("out.push_base64(compressed.as_bytes());"));
        assert!(!compress.contains(".encode("), "a base64 String in between");
        let inflate = issue42_fn_body(&src, "fn inflate_bounded(");
        assert!(inflate.contains("let compressed: Zeroizing<Vec<u8>> = match base64::engine::general_purpose::STANDARD.decode(b64_data) {"));
        assert!(inflate.contains("let mut inflated = WipingBuf::new();"));
        assert!(inflate.contains("let mut chunk: Zeroizing<Vec<u8>> = Zeroizing::new(vec![0u8; 64 * 1024]);"));
        assert!(inflate.contains("if let Err(e) = inflated.try_extend_from_slice(&chunk[..n]) {"));
        assert!(inflate.contains("break Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, e));"));
        assert!(!inflate.contains("inflated.extend_from_slice(") && !inflate.contains("inflated.reserve("), "an allocation that aborts");
        assert!(inflate.contains("match String::from_utf8(inflated.into_vec()) {"));
        assert!(inflate.contains("e.into_bytes().zeroize();"));
        assert!(inflate.contains("drop(inflated);\n        return refuse(DecompressError::TooLarge { limit: max_size }, input.len());"));
        let code: String = inflate.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        assert!(!code.contains("input.to_string()") || code.matches("input.to_string()").count() == 1, "a raw text handed back on an error");
        assert!(!code.contains("String::new()") || code.matches("String::new()").count() == 1, "an empty text handed back on an error");
        assert!(!code.contains("read_to_string") && !code.contains("io::copy"), "a growing String or a stack buffer");
        assert!(src.contains("pub fn decompress(input: &str) -> Result<String, DecompressError> {\n    inflate_bounded(input, MAX_READ_PLAINTEXT_BYTES as u64)\n}"));
        assert!(src.contains("pub fn compress(input: &str) -> Result<String, CompressError> {\n    compress_bounded(input, MAX_WRITE_PLAINTEXT_BYTES)\n}"));
    }

    /// The ISIZE hint sizes a normal text exactly (one allocation, no growth),
    /// and a forged or absent trailer only changes the first size, never the
    /// result: bounded by the cap and by the deflate expansion limit.
    #[test]
    fn issue42_inflate_is_sized_by_the_gzip_trailer() {
        let gz = |b: &[u8]| {
            let mut e = GzEncoder::new(Vec::new(), Compression::default());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        let lngz = |g: &[u8]| format!("{}{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(g));
        let big = issue42_large_input();
        let text = inflate_bounded(&compress(&big), MAX_DECOMPRESSED_SIZE).unwrap();
        assert_eq!((text.len(), text.capacity()), (big.len(), big.len()), "inflated without growth");

        let g = gz(b"hello hint");
        assert_eq!(inflated_size_hint(&g, MAX_DECOMPRESSED_SIZE), 10);
        assert_eq!(inflated_size_hint(&g, 4), 5, "bounded by the cap + 1");
        assert_eq!(inflated_size_hint(&g[..10], MAX_DECOMPRESSED_SIZE), 0, "too short for a trailer");
        let mut forged = g.clone();
        let t = forged.len() - 4;
        forged[t..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(inflated_size_hint(&forged, MAX_DECOMPRESSED_SIZE), forged.len() * 1032, "bounded by deflate's expansion");
        // A forged trailer fails the gzip check: an error.
        assert_eq!(inflate_bounded(&lngz(&forged), MAX_DECOMPRESSED_SIZE), Err(DecompressError::Corrupt("gzip")));
        let small = "x".repeat(3000);
        assert_eq!(inflate_bounded(&lngz(&gz(small.as_bytes())), MAX_DECOMPRESSED_SIZE).unwrap(), small);
    }

    // ---- Every note LockNote writes, LockNote reads; no silent failure ----

    /// The attachments the settings allow at most (50 MiB per file, 200 MiB
    /// in all) are about 267 MiB once in base64, over the write cap: the
    /// attachment that would cross it is refused when added (an attachment
    /// accepted can still be saved), never written then unreadable.
    #[test]
    fn r3_attachments_the_settings_allow_stop_at_the_write_cap() {
        let mut settings = crate::settings::Settings::default();
        settings.max_attachment_size_mb = 50;
        settings.max_total_attachments_mb = 200;
        let file = u64::from(settings.max_attachment_size_mb) * 1024 * 1024;
        let total = u64::from(settings.max_total_attachments_mb) * 1024 * 1024;
        let mut sizes: Vec<u64> = Vec::new();
        for _ in 0..3 {
            crate::features::attachments::check_sizes(&sizes, file, file, total).expect("accepted: the note can still be saved");
            sizes.push(file);
        }
        let encoded = 4 * crate::features::attachments::encoded_len(file);
        assert!(encoded > MAX_WRITE_PLAINTEXT_BYTES as u64);
        assert_eq!(
            crate::features::attachments::check_sizes(&sizes, file, file, total),
            Err(crate::features::attachments::AttachmentError::NoteTooLarge { encoded, max: MAX_WRITE_PLAINTEXT_BYTES as u64 })
        );
    }

    #[test]
    fn r2_over_cap_is_an_error_not_an_empty_note() {
        assert_eq!(inflate_bounded(&compress("abcdef"), 5), Err(DecompressError::TooLarge { limit: 5 }));
        assert_eq!(super::decompress(&compress("abcdef")).unwrap(), "abcdef");
    }

    #[test]
    fn r2_corrupt_compressed_text_is_an_error_not_the_note() {
        let invalid = "LNGZ:!!!not-valid-base64!!!";
        assert_eq!(super::decompress(invalid), Err(DecompressError::Corrupt("base64")));
        assert_eq!(super::decompress("LNGZ:H4sIAAAAAAAA/!!!!"), Err(DecompressError::Corrupt("base64")));
    }

    /// The cap cuts the stream inside a multi-byte character: still "too
    /// large", never "corrupt" nor the raw compressed text.
    #[test]
    fn r2_cap_inside_a_character_is_too_large() {
        let c = compress("a\u{e9}");
        assert_eq!(inflate_bounded(&c, 1), Err(DecompressError::TooLarge { limit: 1 }));
        assert_eq!(inflate_bounded(&c, 2), Err(DecompressError::TooLarge { limit: 2 }));
        assert_eq!(inflate_bounded(&c, 3).unwrap(), "a\u{e9}");
    }

    /// The legacy pass-through (data without the prefix) and the gzip
    /// behaviours kept for compatibility read as before.
    #[test]
    fn r2_legacy_and_valid_inputs_still_decode() {
        for legacy in ["", "plain note", "lngz:lower", " LNGZ:space first"] {
            assert_eq!(super::decompress(legacy).as_deref(), Ok(legacy));
        }
        let gz = |b: &[u8]| {
            let mut e = GzEncoder::new(Vec::new(), Compression::default());
            e.write_all(b).unwrap();
            e.finish().unwrap()
        };
        let lngz = |b: &[u8]| format!("{}{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(b));
        let mut trailing = gz(b"with trailing bytes");
        trailing.extend_from_slice(b"garbage");
        assert_eq!(super::decompress(&lngz(&trailing)).as_deref(), Ok("with trailing bytes"));
        let mut two = gz(b"one");
        two.extend_from_slice(&gz(b"two"));
        assert_eq!(super::decompress(&lngz(&two)).as_deref(), Ok("one"));
    }

    /// A bounded cap, small: over it nothing is compressed (so nothing is
    /// written), at it the text compresses and reads back.
    #[test]
    fn r2_write_cap_at_the_byte() {
        let text = "0123456789\u{e9}";
        let n = text.len();
        assert_eq!(compress_bounded(text, n - 1), Err(CompressError::TooLarge { size: n, limit: n - 1 }));
        let at_cap = compress_bounded(text, n).unwrap();
        assert_eq!(inflate_bounded(&at_cap, n as u64).unwrap(), text);
    }

    // ---- Two caps: read 512 MiB, write 256 MiB (readable by older builds) ----

    /// The read cap of LockNote 2.0.0 to 2.2.0 (`MAX_DECOMPRESSED_SIZE` in
    /// src/features/compression/mod.rs) and of LockNote Pro 1.2.13 to 1.2.27
    /// (src/pro/compression/mod.rs): `take(cap + 1)`, then a text refused
    /// when `len > cap`, so a text of exactly `cap` bytes is read. Pro 1.2.12
    /// and older (before c93534e, 2026-04-22) had no cap. `inflate_bounded` applies the
    /// same comparison, so it stands for those builds below.
    const OLDER_BUILDS_READ_CAP: u64 = 256 * 1024 * 1024;

    /// A gzip stream of `len` bytes of `b'a'`, written by chunks: the text
    /// itself is never held in memory.
    fn lngz_of_a(len: usize) -> String {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        let chunk = vec![b'a'; 1024 * 1024];
        let mut left = len;
        while left > 0 {
            let n = left.min(chunk.len());
            e.write_all(&chunk[..n]).unwrap();
            left -= n;
        }
        format!("{}{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(e.finish().unwrap()))
    }

    /// The caps to the byte: the write cap is the read cap of older builds,
    /// the read cap is twice that.
    #[test]
    fn r3_caps_to_the_byte() {
        assert_eq!(MAX_WRITE_PLAINTEXT_BYTES, 268_435_456);
        assert_eq!(MAX_WRITE_PLAINTEXT_BYTES as u64, OLDER_BUILDS_READ_CAP, "a note written must read back in 2.2.0 and 1.2.24");
        assert_eq!(MAX_READ_PLAINTEXT_BYTES, 536_870_912);
        // The production functions use each its own cap.
        let src = crate::read_source("src/features/compression/mod.rs");
        assert!(src.contains("pub fn compress(input: &str) -> Result<String, CompressError> {\n    compress_bounded(input, MAX_WRITE_PLAINTEXT_BYTES)\n}"));
        assert!(src.contains("pub fn decompress(input: &str) -> Result<String, DecompressError> {\n    inflate_bounded(input, MAX_READ_PLAINTEXT_BYTES as u64)\n}"));
        let code = src.split("#[cfg(test)]").next().unwrap();
        assert_eq!(code.matches("1024 * 1024").count(), 2, "a third cap");
    }

    /// `compress` refuses one byte over the write cap, before compressing
    /// anything (so nothing can be written), and accepts a text of exactly
    /// the write cap, which LockNote and the older builds both read back.
    #[test]
    fn r3_write_refused_one_byte_over_256_mib() {
        let cap = MAX_WRITE_PLAINTEXT_BYTES;
        let mut text = "a".repeat(cap + 1);
        assert_eq!(super::compress(&text), Err(CompressError::TooLarge { size: cap + 1, limit: cap }));
        text.pop();
        let at_cap = super::compress(&text).expect("exactly at the write cap");
        drop(text);
        let read_by_older = inflate_bounded(&at_cap, OLDER_BUILDS_READ_CAP).expect("read back by 2.2.0 and 1.2.24");
        assert_eq!(read_by_older.len(), cap);
        drop(read_by_older);
        assert_eq!(super::decompress(&at_cap).expect("read back by this build").len(), cap);
    }

    /// `decompress` reads every note up to 512 MiB, beyond what this build
    /// writes (notes written before the write cap), and refuses one byte
    /// more. One test, so the two large texts are not held at once.
    #[test]
    fn r3_read_accepted_up_to_512_mib() {
        let cap = MAX_READ_PLAINTEXT_BYTES;
        let over_write_cap = lngz_of_a(MAX_WRITE_PLAINTEXT_BYTES + 1);
        assert_eq!(super::decompress(&over_write_cap).expect("over the write cap, still read").len(), MAX_WRITE_PLAINTEXT_BYTES + 1);
        drop(over_write_cap);
        let at_cap = lngz_of_a(cap);
        assert_eq!(super::decompress(&at_cap).expect("exactly at the read cap").len(), cap);
        drop(at_cap);
        assert_eq!(super::decompress(&lngz_of_a(cap + 1)), Err(DecompressError::TooLarge { limit: cap as u64 }));
    }

    #[test]
    fn r2_errors_name_their_reason() {
        assert_eq!(DecompressError::TooLarge { limit: 1 }.reason(), "too_large");
        assert_eq!(DecompressError::OutOfMemory.reason(), "out_of_memory");
        assert_eq!(DecompressError::Corrupt("gzip").reason(), "corrupt");
        assert!(DecompressError::Corrupt("gzip").to_string().contains("gzip"));
        assert!(CompressError::TooLarge { size: 9, limit: 8 }.to_string().contains("9"));
    }

    /// A memory shortage while inflating is OutOfMemory (its own message:
    /// the data is sound), never Corrupt; the inflate loop maps every read
    /// error through `read_error`.
    #[test]
    fn r2_out_of_memory_is_not_a_damaged_note() {
        use std::io::{Error, ErrorKind};
        // Built as the loop builds it, from a failed fallible reservation.
        let oom = Error::new(ErrorKind::OutOfMemory, Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err());
        assert_eq!(read_error(&oom), DecompressError::OutOfMemory);
        for kind in [ErrorKind::InvalidData, ErrorKind::InvalidInput, ErrorKind::UnexpectedEof, ErrorKind::Other] {
            assert_eq!(read_error(&Error::new(kind, "x")), DecompressError::Corrupt("gzip"), "{kind:?}");
        }
        let src = crate::read_source("src/features/compression/mod.rs");
        let inflate = issue42_fn_body(&src, "fn inflate_bounded(");
        assert!(inflate.contains("    if let Err(e) = result {\n        return refuse(read_error(&e), input.len());\n    }"), "{inflate}");
        assert!(!inflate.contains("Corrupt(\"gzip\")") && !inflate.contains("DecompressError::OutOfMemory"), "a read error mapped outside read_error");
    }
}
