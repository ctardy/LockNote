// Tests of the two-slot payload (duress password).

use super::*;
use crate::settings::DuressRole;

const FAST: Kdf = (8, 1, 1);
const REAL_PW: &str = "real password 1";
const DECOY_PW: &str = "groceries-2026";
const REAL: &str = "LNGZ:real notes \u{e9}\u{6f22}";
const DECOY: &str = "milk\neggs";

fn enabled() -> (Vec<u8>, SlotContext) {
    enable(REAL, REAL_PW, DECOY, DECOY_PW, None, FAST).unwrap()
}

fn slots_of(payload: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let [a, b] = split(payload).unwrap();
    (a.to_vec(), b.to_vec())
}

// ── (1) A note without a duress password keeps its format ──

#[test]
fn without_slots_the_payload_is_the_single_blob_of_every_version() {
    let payload = seal_payload(REAL, REAL_PW, None, FAST).unwrap();
    assert!(!is_two_slot(&payload));
    // Same size as `crypto::encrypt`: header + PKCS7-padded text, no slot.
    assert_eq!(payload.len(), BLOB_OVERHEAD + (REAL.len() / 16 + 1) * 16);
    // The reader of 2.2.0 is `crypto::decrypt` on these bytes.
    assert_eq!(crypto::decrypt(&payload, REAL_PW).unwrap().as_str(), REAL);
    let opened = open(&payload, REAL_PW).unwrap();
    assert_eq!(opened.text.as_str(), REAL);
    assert!(opened.slots.is_none());
}

#[test]
fn the_save_of_a_single_blob_note_calls_crypto_encrypt_and_nothing_else() {
    let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/features/duress/mod.rs"));
    let start = src.find("pub fn seal_payload(").expect("seal_payload");
    let body = &src[start..start + src[start..].find("\n}\n").expect("end")];
    assert!(body.contains("None => crypto::encrypt(body, password, kdf.0, kdf.1, kdf.2),"), "{body}");
}

/// The frozen payloads of the earlier versions open through `open`, the
/// reader of every unlock path, exactly as `crypto::decrypt` reads them.
#[test]
fn frozen_single_blob_fixtures_open_unchanged() {
    for (image, pw) in [
        (&include_bytes!("../backup/fixtures/v1_2_1_exe_payload.bin")[..], "fixture-1.2.1"),
        (&include_bytes!("../backup/fixtures/v1_2_27_exe_payload.bin")[..], "fixture-1.2.27"),
        (&include_bytes!("../backup/fixtures/v1_2_27_tmp_payload.bin")[..], "fixture-1.2.27"),
    ] {
        let at = crate::storage::find_marker(image).expect("marker") + crate::storage::get_marker_for_update().len();
        let (_hint, encrypted) = crate::storage::split_hint_and_encrypted(&image[at..]);
        assert!(!is_two_slot(&encrypted));
        let opened = open(&encrypted, pw).unwrap();
        assert!(opened.slots.is_none());
        assert_eq!(opened.text.as_str(), crypto::decrypt(&encrypted, pw).unwrap().as_str());
        assert!(matches!(open(&encrypted, "wrong"), Err(CryptoError::HmacMismatch)));
    }
}

// ── Enable, open, wrong password ──

#[test]
fn each_password_opens_its_own_content() {
    let (payload, ctx) = enabled();
    assert!(is_two_slot(&payload));
    let real = open(&payload, REAL_PW).unwrap();
    assert_eq!(real.text.as_str(), REAL);
    assert_eq!(real.slots.as_ref().map(|s| s.own()), Some(ctx.own()));
    let decoy = open(&payload, DECOY_PW).unwrap();
    assert_eq!(decoy.text.as_str(), DECOY);
    assert_eq!(decoy.slots.as_ref().map(|s| s.own()), Some(1 - ctx.own()));
    // Each session holds the other slot verbatim.
    let (a, b) = slots_of(&payload);
    let (mine, theirs) = if ctx.own() == 0 { (a, b) } else { (b, a) };
    assert_eq!(real.slots.unwrap().other(), &theirs[..]);
    assert_eq!(decoy.slots.unwrap().other(), &mine[..]);
}

#[test]
fn a_wrong_password_is_a_wrong_password() {
    let (payload, _) = enabled();
    assert!(matches!(open(&payload, "nope"), Err(CryptoError::HmacMismatch)));
    assert!(matches!(open(&payload, ""), Err(CryptoError::HmacMismatch)));
}

#[test]
fn identical_passwords_are_refused() {
    assert!(matches!(enable(REAL, REAL_PW, DECOY, REAL_PW, None, FAST), Err(CryptoError::InvalidInput(_))));
    assert_eq!(validate(REAL_PW, REAL_PW, REAL_PW, 1), Err(Refusal::SameAsPassword));
}

#[test]
fn the_slot_of_the_real_notes_is_drawn_at_random() {
    let mut seen = [false; 2];
    for _ in 0..64 {
        let (_, ctx) = enabled();
        seen[ctx.own()] = true;
        if seen[0] && seen[1] {
            return;
        }
    }
    panic!("the real notes always land in the same slot: {:?}", seen);
}

#[test]
fn replacing_the_decoy_keeps_the_slot_of_the_real_notes() {
    for own in [0, 1] {
        let (payload, ctx) = enable(REAL, REAL_PW, DECOY, DECOY_PW, Some(own), FAST).unwrap();
        assert_eq!(ctx.own(), own);
        assert_eq!(open(&payload, REAL_PW).unwrap().slots.unwrap().own(), own);
    }
    assert!(enable(REAL, REAL_PW, DECOY, DECOY_PW, Some(2), FAST).is_err());
}

// ── (7) Sizes ──

#[test]
fn both_slots_have_the_same_size_once_enabled() {
    let big = "x".repeat(50_000);
    for (real, decoy) in [(REAL, DECOY), (big.as_str(), DECOY), (REAL, big.as_str())] {
        let (payload, _) = enable(real, REAL_PW, decoy, DECOY_PW, None, FAST).unwrap();
        let (a, b) = slots_of(&payload);
        assert_eq!(a.len(), b.len());
        assert_eq!((a.len() - BLOB_OVERHEAD - SLACK) % BUCKET, 0);
        assert!(a.len() >= slot_len_for(big.len()) || big.len() > real.len().max(decoy.len()));
    }
}

#[test]
fn a_slot_does_not_give_the_exact_size_of_its_text() {
    let a = seal_slot("a", REAL_PW, FAST, 0).unwrap();
    let b = seal_slot(&"b".repeat(3000), REAL_PW, FAST, 0).unwrap();
    assert_eq!(a.len(), b.len());
    assert_eq!(a.len(), BLOB_OVERHEAD + SLACK + BUCKET);
    // A compressed note text is a multiple of 4 KiB: it fits in one bucket
    // and the slack, not two buckets.
    let c = seal_slot(&"c".repeat(4096), REAL_PW, FAST, 0).unwrap();
    assert_eq!(c.len(), BLOB_OVERHEAD + SLACK + BUCKET);
    let d = seal_slot(&"d".repeat(4096 * 3), REAL_PW, FAST, 0).unwrap();
    assert_eq!(d.len(), BLOB_OVERHEAD + SLACK + 3 * BUCKET);
}

#[test]
fn noise_has_the_shape_of_a_slot_and_opens_with_nothing() {
    let (payload, ctx) = enabled();
    let noisy = ctx.with_noise(slot_len_for(REAL.len()));
    assert_eq!(noisy.own(), ctx.own());
    assert_eq!(noisy.other().len(), ctx.other().len());
    assert_ne!(noisy.other(), ctx.other());
    let at = crypto::SALT_SIZE + crypto::IV_SIZE;
    assert_eq!(&noisy.other()[at..at + 12], &kdf_params(FAST)[..]);
    assert!(!other_opens_with(&noisy, DECOY_PW));
    let p = seal_payload(REAL, REAL_PW, Some(&noisy), FAST).unwrap();
    assert_eq!(p.len(), payload.len(), "disabling keeps the size of the file");
    assert_eq!(open(&p, REAL_PW).unwrap().text.as_str(), REAL);
    assert!(matches!(open(&p, DECOY_PW), Err(CryptoError::HmacMismatch)));
    let default_noise = noise_slot(0, kdf_params(DEFAULT_KDF));
    assert_eq!(default_noise.len(), BLOB_OVERHEAD + SLACK + BUCKET);
    assert_eq!(&default_noise[at..at + 12], &kdf_params(DEFAULT_KDF)[..]);
}

/// Reviewer pass 1: a disable after the real notes grew keeps both slots
/// of the same size (the noise takes the size of the own slot when it is
/// the larger one).
#[test]
fn disabling_after_the_notes_grew_leaves_two_slots_of_the_same_size() {
    let (_, ctx) = enabled();
    let grown = "LNGZ:".to_string() + &"r".repeat(3 * BUCKET);
    let noisy = ctx.with_noise(slot_len_for(grown.len()));
    let p = seal_payload(&grown, REAL_PW, Some(&noisy), FAST).unwrap();
    let (a, b) = slots_of(&p);
    assert_eq!(a.len(), b.len());
    assert!(a.len() >= slot_len_for(grown.len()));
    assert_eq!(open(&p, REAL_PW).unwrap().text.as_str(), grown);
    // A smaller own slot keeps the size of the noise it replaces.
    assert_eq!(ctx.with_noise(0).other().len(), ctx.other().len());
}

// ── Both slots under one password ──

/// Refuter pass 1 (M11): a payload whose two slots open with the same
/// password is refused, never opened as slot 0: slot 0 may be the decoy,
/// and the real notes would vanish from view without an error.
#[test]
fn a_payload_whose_two_slots_open_with_one_password_is_refused() {
    let size = slot_len_for(REAL.len()).max(slot_len_for(DECOY.len()));
    let real = seal_slot(REAL, REAL_PW, FAST, size).unwrap();
    let decoy = seal_slot(DECOY, REAL_PW, FAST, size).unwrap();
    for payload in [assemble(0, &real, &decoy), assemble(1, &real, &decoy)] {
        match open(&payload, REAL_PW) {
            Err(CryptoError::InvalidInput(m)) => assert!(m.contains("both slots"), "{m}"),
            Err(e) => panic!("expected InvalidInput, got {e:?}"),
            Ok(o) => panic!("opened slot {:?} instead of refusing", o.slots.map(|s| s.own())),
        }
        for expect in [Expect::Any, Expect::Session(Some(0)), Expect::Session(Some(1))] {
            assert!(matches!(open_expecting(&payload, REAL_PW, expect), Err(CryptoError::InvalidInput(_))), "{expect:?}");
        }
        // Another password is still a wrong password.
        assert!(matches!(open(&payload, DECOY_PW), Err(CryptoError::HmacMismatch)));
    }
}

// ── (4) A save only rewrites the slot of its session ──

#[test]
fn a_save_with_the_duress_password_keeps_the_real_slot_byte_for_byte() {
    let (payload, _) = enabled();
    let decoy = open(&payload, DECOY_PW).unwrap();
    let ctx = decoy.slots.unwrap();
    let real_slot_before = ctx.other().to_vec();
    for text in ["milk\neggs\nbread", "", &"y".repeat(40_000)] {
        let saved = seal_payload(text, DECOY_PW, Some(&ctx), FAST).unwrap();
        let (a, b) = slots_of(&saved);
        let real_slot_after = if ctx.own() == 0 { b } else { a };
        assert_eq!(real_slot_after, real_slot_before);
        assert_eq!(open(&saved, REAL_PW).unwrap().text.as_str(), REAL);
        assert_eq!(open(&saved, DECOY_PW).unwrap().text.as_str(), text);
    }
}

#[test]
fn a_save_with_the_password_keeps_the_decoy_slot_byte_for_byte() {
    let (payload, ctx) = enabled();
    let real = open(&payload, REAL_PW).unwrap().slots.unwrap();
    assert_eq!(real, ctx);
    let saved = seal_payload("LNGZ:edited", REAL_PW, Some(&real), FAST).unwrap();
    let (a, b) = slots_of(&saved);
    assert_eq!(if real.own() == 0 { b } else { a }, ctx.other());
    assert_eq!(open(&saved, DECOY_PW).unwrap().text.as_str(), DECOY);
    assert_eq!(open(&saved, REAL_PW).unwrap().text.as_str(), "LNGZ:edited");
}

#[test]
fn a_session_pads_its_slot_to_the_size_of_the_other_one() {
    let (payload, _) = enabled();
    let decoy_ctx = open(&payload, DECOY_PW).unwrap().slots.unwrap();
    // The decoy grows past the real slot: only the decoy slot grows.
    let grown = seal_payload(&"g".repeat(20_000), DECOY_PW, Some(&decoy_ctx), FAST).unwrap();
    let real_ctx = open(&grown, REAL_PW).unwrap().slots.unwrap();
    assert!(real_ctx.other().len() > decoy_ctx.other().len());
    // The next save of the real notes is padded to the decoy's size.
    let even = seal_payload(REAL, REAL_PW, Some(&real_ctx), FAST).unwrap();
    let (a, b) = slots_of(&even);
    assert_eq!(a.len(), b.len());
}

// ── Unlock of an open session (lock screen) ──

#[test]
fn a_locked_session_only_reopens_with_its_own_password() {
    let (payload, ctx) = enabled();
    assert_eq!(open_as(&payload, REAL_PW, Some(ctx.own())).unwrap().text.as_str(), REAL);
    assert!(matches!(open_as(&payload, DECOY_PW, Some(ctx.own())), Err(CryptoError::HmacMismatch)));
    assert_eq!(open_as(&payload, DECOY_PW, Some(1 - ctx.own())).unwrap().text.as_str(), DECOY);
    assert!(matches!(open_as(&payload, REAL_PW, None), Err(CryptoError::HmacMismatch)));
    let single = seal_payload(REAL, REAL_PW, None, FAST).unwrap();
    assert_eq!(open_as(&single, REAL_PW, None).unwrap().text.as_str(), REAL);
    assert!(matches!(open_as(&single, REAL_PW, Some(0)), Err(CryptoError::HmacMismatch)));
}

// ── (3) Both derivations always run ──

#[test]
fn unlock_always_tries_both_slots_before_deciding() {
    let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/features/duress/mod.rs"));
    let start = src.find("pub fn open(").expect("open");
    let body = &src[start..start + src[start..].find("\n}\n").expect("end")];
    let r0 = body.find("let r0 = crypto::decrypt(slot0, password);").expect("slot 0 tried");
    let r1 = body.find("let r1 = crypto::decrypt(slot1, password);").expect("slot 1 tried");
    let decide = body.find("match (r0, r1)").expect("decision");
    assert!(r0 < r1 && r1 < decide);
    let between = &body[r0..decide];
    assert!(!between.contains('?') && !between.contains("return"), "nothing may return between the two: {between}");
}

// ── Structural errors are not wrong passwords ──

#[test]
fn a_damaged_layout_is_a_structural_error() {
    let (payload, ctx) = enabled();
    // Slot 0 length past the end.
    let mut p = payload.clone();
    p[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(open(&p, REAL_PW), Err(CryptoError::InvalidInput(_))));
    // Slot 1 too short.
    let mut p = payload.clone();
    let len0 = (p.len() - 16 - 10) as u64;
    p[8..16].copy_from_slice(&len0.to_le_bytes());
    assert!(matches!(open(&p, REAL_PW), Err(CryptoError::InvalidInput(_))));
    // Truncated: the last slot fails its HMAC; the first one still opens.
    let cut = &payload[..payload.len() - 1];
    let (first_pw, last_pw) = if ctx.own() == 0 { (REAL_PW, DECOY_PW) } else { (DECOY_PW, REAL_PW) };
    assert!(matches!(open(cut, last_pw), Err(CryptoError::HmacMismatch)));
    assert!(open(cut, first_pw).is_ok());
    assert!(matches!(split(b"LNSLOTS1"), Err(CryptoError::InvalidInput(_))));
}

#[test]
fn the_framing_of_a_slot_is_read_strictly() {
    let ok = |s: &str| unframe(Zeroizing::new(s.to_string()));
    assert_eq!(ok("LNSLOT1:3\nabc   ").unwrap().as_str(), "abc");
    assert_eq!(ok("LNSLOT1:0\n").unwrap().as_str(), "");
    for bad in ["LNSLOT2:3\nabc", "LNSLOT1:\nabc", "LNSLOT1:x\nabc", "LNSLOT1:5\nabc", "LNSLOT1:3\nabcd", "LNSLOT1:3", "LNSLOT1:+3\nabc"] {
        assert!(matches!(ok(bad), Err(CryptoError::InvalidInput(_))), "{bad:?}");
    }
    // A length that cuts a character is refused, never sliced.
    assert!(ok("LNSLOT1:1\n\u{e9}").is_err());
}

// ── Password changes ──

#[test]
fn a_new_password_that_opens_the_other_slot_is_detected() {
    let (payload, _) = enabled();
    let real = open(&payload, REAL_PW).unwrap().slots.unwrap();
    assert!(other_opens_with(&real, DECOY_PW));
    assert!(!other_opens_with(&real, "something else"));
    let decoy = open(&payload, DECOY_PW).unwrap().slots.unwrap();
    assert!(other_opens_with(&decoy, REAL_PW));
}

/// Reviewer and refuter pass 1 (M4/M6): the rule both password changes
/// apply. A password that opens the other slot does not fit, in either
/// session; any other password does, and a single blob takes any password.
/// Applied anyway, it would give a payload that no unlock opens.
#[test]
fn a_new_password_fits_unless_it_opens_the_other_slot() {
    let (payload, _) = enabled();
    let real = open(&payload, REAL_PW).unwrap();
    let real_ctx = real.slots.clone().unwrap();
    let decoy_ctx = open(&payload, DECOY_PW).unwrap().slots.unwrap();
    assert!(!password_fits(Some(&real_ctx), DECOY_PW));
    assert!(!password_fits(Some(&decoy_ctx), REAL_PW));
    assert!(password_fits(Some(&real_ctx), "a brand new one"));
    assert!(password_fits(Some(&real_ctx), REAL_PW), "keeping the same password fits");
    assert!(password_fits(Some(&decoy_ctx), "a brand new one"));
    assert!(password_fits(None, DECOY_PW));
    assert!(password_fits(None, REAL_PW));
    // Why: the real session saved under the duress password locks both out.
    let locked_out = seal_payload(&real.text, DECOY_PW, Some(&real_ctx), FAST).unwrap();
    assert!(matches!(open(&locked_out, DECOY_PW), Err(CryptoError::InvalidInput(_))));
    assert!(matches!(open(&locked_out, REAL_PW), Err(CryptoError::HmacMismatch)));
}

// ── The slot a locked session expects ──

/// Refuter pass 1 (M19): the lock screen and the unlock window after a lock
/// expect the slot of the session. Each session reopens with its own
/// password, never with the other one; a single blob expects no slot.
#[test]
fn a_locked_session_expects_its_own_slot() {
    let (payload, _) = enabled();
    for (pw, other_pw) in [(REAL_PW, DECOY_PW), (DECOY_PW, REAL_PW)] {
        let session = open(&payload, pw).unwrap();
        let own = session_slot(session.slots.as_ref());
        assert_eq!(own, session.slots.as_ref().map(|s| s.own()));
        assert!(own.is_some());
        let reopened = open_expecting(&payload, pw, Expect::Session(own)).expect("its own password reopens it");
        assert_eq!(reopened.text.as_str(), session.text.as_str());
        assert!(matches!(open_expecting(&payload, other_pw, Expect::Session(own)), Err(CryptoError::HmacMismatch)));
    }
    let single = seal_payload(REAL, REAL_PW, None, FAST).unwrap();
    let session = open(&single, REAL_PW).unwrap();
    assert_eq!(session_slot(session.slots.as_ref()), None);
    assert!(open_expecting(&single, REAL_PW, Expect::Session(session_slot(None))).is_ok());
}

// ── Validation of the duress password ──

#[test]
fn the_duress_password_is_validated() {
    assert_eq!(validate("", "", REAL_PW, 4), Err(Refusal::Empty));
    assert_eq!(validate("abc", "abc", REAL_PW, 4), Err(Refusal::TooShort));
    assert_eq!(validate("abcdef", "abcdeg", REAL_PW, 4), Err(Refusal::Mismatch));
    assert_eq!(validate("real password 2", "real password 2", REAL_PW, 4), Err(Refusal::TooClose));
    assert_eq!(validate("real password", "real password", REAL_PW, 4), Err(Refusal::TooClose));
    assert_eq!(validate("real passwor", "real passwor", REAL_PW, 4), Ok(()), "distance 3 is enough");
    assert_eq!(validate(DECOY_PW, DECOY_PW, REAL_PW, 4), Ok(()));
    assert_eq!(distance("kitten", "sitting"), 3);
    assert_eq!(distance("", "abc"), 3);
    assert_eq!(distance("\u{e9}t\u{e9}", "ete"), 2);
    for r in [Refusal::Empty, Refusal::TooShort, Refusal::Mismatch, Refusal::SameAsPassword, Refusal::TooClose] {
        assert!(r.key().starts_with("duress.err."));
    }
}

// ── What the Security dialog offers ──

#[test]
fn the_entry_is_hidden_in_the_session_that_does_not_own_the_other_slot() {
    let (_, ctx) = enabled();
    assert_eq!(entry(None, DuressRole::None), Entry::Offer);
    assert_eq!(entry(Some(&ctx), DuressRole::Enabled), Entry::Owner { enabled: true });
    assert_eq!(entry(Some(&ctx), DuressRole::Disabled), Entry::Owner { enabled: false });
    assert_eq!(entry(Some(&ctx), DuressRole::None), Entry::Hidden);
    assert_eq!(reconcile(None, DuressRole::Enabled), DuressRole::None);
    assert_eq!(reconcile(Some(&ctx), DuressRole::Enabled), DuressRole::Enabled);
    assert_eq!(reconcile(Some(&ctx), DuressRole::None), DuressRole::None);
}

#[test]
fn the_debug_output_holds_no_slot_bytes() {
    let (_, ctx) = enabled();
    let s = format!("{:?}", ctx);
    assert!(s.contains("other_len"), "{s}");
    assert!(s.len() < 80, "{s}");
}

#[test]
fn open_expecting_follows_its_expectation() {
    let (payload, ctx) = enabled();
    assert!(open_expecting(&payload, DECOY_PW, Expect::Any).is_ok());
    assert!(open_expecting(&payload, REAL_PW, Expect::Any).is_ok());
    assert!(open_expecting(&payload, REAL_PW, Expect::Session(Some(ctx.own()))).is_ok());
    assert!(matches!(open_expecting(&payload, DECOY_PW, Expect::Session(Some(ctx.own()))), Err(CryptoError::HmacMismatch)));
}

/// The decoy keeps what an observer sees first and nothing secret.
#[test]
fn a_new_decoy_carries_no_secret_of_the_real_notes() {
    use crate::settings::{Language, Settings, ThemeChoice, TotpEntry};
    let mut base = Settings::default();
    base.language = Language::Fr;
    base.theme = ThemeChoice::Light;
    base.auto_lock = 3;
    base.totp_2fa = true;
    base.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
    base.totp_entries = vec![TotpEntry { name: "bank".into(), secret: "GEZDGNBVGY3TQOJQ".into() }];
    base.vault_categories = vec!["Banque".into()];
    base.duress = DuressRole::Enabled;
    base.active_tab = 2;
    let s = decoy_settings(&base);
    assert_eq!((s.language, s.theme, s.auto_lock), (Language::Fr, ThemeChoice::Light, 3));
    assert!(!s.totp_2fa && s.totp_2fa_secret.is_empty() && s.totp_entries.is_empty());
    assert!(s.vault_categories.is_empty());
    assert_eq!(s.duress, DuressRole::None);
    assert_eq!(s.active_tab, 0);

    let body = decoy_body(&base, "milk\r\neggs", crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES).unwrap();
    let text = crate::features::compression::decompress(&body).unwrap();
    assert!(!text.contains("JBSWY3DPEHPK3PXP") && !text.contains("GEZDGNBVGY3TQOJQ") && !text.contains("Banque"));
    let (parsed_settings, note) = Settings::parse(&text);
    assert_eq!(parsed_settings.duress, DuressRole::None);
    assert_eq!(parsed_settings.language, Language::Fr);
    let parsed = crate::features::payload::parse_payload(&note, &crate::features::vault::categories::effective(&[]));
    assert_eq!(parsed.tabs.len(), 1);
    assert_eq!(parsed.tabs[0].content, "milk\r\neggs");
}

// ── Which slots each unlock may open (pass 3, refuter) ──

/// At startup either password opens its own content; after a lock only the
/// session's own password reopens it, the other one is refused as a wrong
/// password (counted, so a lock never switches content nor skips the 2FA).
#[test]
fn the_unlock_at_startup_opens_either_slot_and_after_a_lock_only_its_own() {
    let (payload, ctx) = enabled();
    let startup = expect_at(UnlockAt::Startup);
    assert_eq!(open_expecting(&payload, REAL_PW, startup).unwrap().text.as_str(), REAL);
    assert_eq!(open_expecting(&payload, DECOY_PW, startup).unwrap().text.as_str(), DECOY);
    assert!(matches!(open_expecting(&payload, "wrong", startup), Err(CryptoError::HmacMismatch)));
    let single = seal_payload(REAL, REAL_PW, None, FAST).unwrap();
    assert_eq!(open_expecting(&single, REAL_PW, startup).unwrap().text.as_str(), REAL);

    for (own, pw, other_pw, text) in [(ctx.own(), REAL_PW, DECOY_PW, REAL), (1 - ctx.own(), DECOY_PW, REAL_PW, DECOY)] {
        let locked = expect_at(UnlockAt::Locked(Some(own)));
        assert_eq!(open_expecting(&payload, pw, locked).unwrap().text.as_str(), text);
        assert!(matches!(open_expecting(&payload, other_pw, locked), Err(CryptoError::HmacMismatch)));
    }
    let locked_single = expect_at(UnlockAt::Locked(None));
    assert_eq!(open_expecting(&single, REAL_PW, locked_single).unwrap().text.as_str(), REAL);
    assert!(matches!(open_expecting(&payload, REAL_PW, locked_single), Err(CryptoError::HmacMismatch)));
}

/// Every unlock path reads the opened text through `parse_opened`: a
/// single blob whose settings claim a second slot loses the claim, a
/// two-slot payload keeps it, and the note text is untouched.
#[test]
fn an_opened_text_keeps_the_claim_only_with_two_slots() {
    let (_, ctx) = enabled();
    let mut settings = crate::settings::Settings::default();
    settings.duress = DuressRole::Enabled;
    let text = settings.serialize("milk\neggs");
    let (single, note) = parse_opened(&text, None);
    assert_eq!(single.duress, DuressRole::None);
    assert_eq!(note, "milk\neggs");
    let (two, note) = parse_opened(&text, Some(&ctx));
    assert_eq!(two.duress, DuressRole::Enabled);
    assert_eq!(note, "milk\neggs");
    settings.duress = DuressRole::Disabled;
    assert_eq!(parse_opened(&settings.serialize(""), None).0.duress, DuressRole::None);
    assert_eq!(parse_opened(&settings.serialize(""), Some(&ctx)).0.duress, DuressRole::Disabled);
}

/// Either slot of a two-slot file goes through the strict decompression:
/// a slot that cannot be decompressed (over the cap, damaged) is an error
/// for its password, never an empty note with default settings that a save
/// would write over that slot; a sound slot reads with its claim
/// reconciled with the slots of the file.
#[test]
fn decode_opened_refuses_a_slot_that_cannot_be_decompressed() {
    use crate::features::compression::{compress, DecompressError};
    let mut real = crate::settings::Settings::default();
    real.duress = DuressRole::Enabled;
    real.totp_2fa = true;
    real.totp_2fa_secret = "JBSWY3DPEHPK3PXP".into();
    let body = compress(&real.serialize("the real notes")).unwrap();
    let (payload, _) = enable(&body, REAL_PW, "LNGZ:!!!not-valid-base64!!!", DECOY_PW, None, FAST).unwrap();

    let opened = open(&payload, DECOY_PW).unwrap();
    assert!(opened.slots.is_some());
    assert_eq!(decode_opened(&opened.text, opened.slots.as_ref()).map(|_| ()), Err(DecompressError::Corrupt("base64")));

    let opened = open(&payload, REAL_PW).unwrap();
    let (settings, note) = decode_opened(&opened.text, opened.slots.as_ref()).unwrap();
    assert_eq!(note.as_str(), "the real notes");
    assert_eq!(settings.duress, DuressRole::Enabled, "the claim holds in a two-slot file");
    assert!(settings.totp_2fa, "the 2FA check is kept");

    // The same claim in a single blob is reset, as `parse_opened` does.
    let (settings, _) = decode_opened(&body, None).unwrap();
    assert_eq!(settings.duress, DuressRole::None);
}

/// The unlock dialog and the three places that read an opened payload are
/// wired to the rules above, and to nothing else. Each reads it through
/// `decode_opened`: the strict decompression (a note that cannot be read
/// is refused, never opened empty), then `parse_opened`.
#[test]
fn the_unlock_paths_are_wired_to_expect_at_and_parse_opened() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let unlock = crate::read_source(root.join("ui/dialogs/unlock.rs"));
    let code = &unlock[..unlock.find("#[cfg(test)]").expect("tests")];
    assert_eq!(code.matches("Self::show_with_parent(encrypted_data, None, expect_at(UnlockAt::Startup))").count(), 1);
    assert_eq!(code.matches("UnlockDialog::show_with_parent(encrypted_data, Some(parent_hwnd), expect_at(UnlockAt::Locked(own)))").count(), 1);
    // The click handler hands the dialog's `expect` on, unchanged.
    assert_eq!(code.matches("crate::features::duress::open_expecting(&data, pw.as_str(), expect)").count(), 1);
    assert_eq!(code.matches("open_expecting(").count(), 1);
    assert!(!code.contains("Expect::Any") && !code.contains("Expect::Session"), "only expect_at builds an Expect");

    let lock_ops = crate::read_source(root.join("ui/editor/lock_ops.rs"));
    assert!(lock_ops.contains("crate::features::duress::open_expecting(&encrypted, pw.as_str(), crate::features::duress::expect_at(crate::features::duress::UnlockAt::Locked(own)))"));
    assert!(!lock_ops.contains("Expect::"));
    const DECODE: &str = "crate::features::duress::decode_opened(&opened.text, slots.as_ref())";
    // unlock_from_disk (the unlock window after a lock), the lock screen
    // (unlock_flow) and the startup (startup_flow).
    for file in ["ui/editor/lock_ops.rs", "ui/editor/unlock_flow.rs", "ui/startup_flow.rs"] {
        let src = crate::read_source(root.join(file));
        let code = &src[..src.find("#[cfg(test)]").unwrap_or(src.len())];
        assert_eq!(code.matches(DECODE).count(), 1, "{file}: {DECODE}");
        assert!(!code.contains("duress::reconcile("), "{file} reconciles through parse_opened only");
        assert!(!code.contains("parse_opened("), "{file} reads through decode_opened only");
        assert!(!code.contains("Settings::parse(") && !code.contains("compression::decompress("), "{file} decodes through decode_opened only");
    }
    let lock_ops_code = &lock_ops[..lock_ops.find("#[cfg(test)]").unwrap_or(lock_ops.len())];
    assert!(lock_ops_code.contains("unlock_flow::apply_decrypted(&mut unlock_flow::FormUnlock { form: self }, pw, opened, &self.exe_path);"));
    let ui = crate::read_source(root.join("ui/mod.rs"));
    let session = &ui[ui.find("fn run_session(").expect("run_session")..];
    let session = &session[..session.find("\n}\n").or_else(|| session.find("\r\n}\r\n")).expect("end of run_session")];
    assert!(session.contains("startup_flow::open_decrypted("), "the startup decodes through the flow");
    assert!(!session.contains("parse_opened(") && !session.contains("decode_opened(") && !session.contains("compression::decompress("));
    let decode = crate::read_source(root.join("features/duress/mod.rs"));
    let decode = &decode[decode.find("pub fn decode_opened(").expect("decode_opened")..];
    let decode = &decode[..decode.find("\n}\n").expect("end of decode_opened")];
    assert!(decode.contains("crate::features::compression::decompress(decrypted)?"), "{decode}");
    assert!(decode.contains("parse_opened(&text, slots)"), "{decode}");
}

/// Refuter pass 2 (minor): resized side panels of the real notes are a
/// hint in a decoy that has no vault nor TOTP: the decoy starts with the
/// default widths.
#[test]
fn a_new_decoy_starts_with_the_default_panel_widths() {
    use crate::settings::Settings;
    use crate::ui::side_panel::{default_width, SidePanel};
    let mut base = Settings::default();
    base.vault_panel_width = default_width(SidePanel::Vault) + 120;
    base.totp_panel_width = default_width(SidePanel::Totp) + 90;
    base.attach_panel_width = default_width(SidePanel::Attach) + 60;
    base.prompts_panel_width = default_width(SidePanel::Prompts) + 30;
    let s = decoy_settings(&base);
    assert_eq!(s.vault_panel_width, default_width(SidePanel::Vault));
    assert_eq!(s.totp_panel_width, default_width(SidePanel::Totp));
    assert_eq!(s.attach_panel_width, default_width(SidePanel::Attach));
    assert_eq!(s.prompts_panel_width, default_width(SidePanel::Prompts));
}

/// Integration with the OpenBao sync: the decoy must not carry the real
/// notes' vault credential (whoever has the duress password could read it,
/// or sync the real secrets into the decoy), nor the server address, mount
/// or path (a hint at a vault the decoy does not have).
/// The cloud backup names do not depend on the password: a decoy writing
/// into the folder would overwrite the real notes' backups (§10g).
#[test]
fn a_decoy_never_writes_into_the_cloud_backup_folder() {
    let mut base = crate::settings::Settings::default();
    base.cloud_backup_dir = r"C:\Sync\LockNote".into();
    assert_eq!(decoy_settings(&base).cloud_backup_dir, "");
    base.cloud_backup = crate::features::cloud_backup::Prefs { interval_min: 0, keep: 40, daily_days: 30 };
    assert_eq!(decoy_settings(&base).cloud_backup, Default::default(), "nothing hints at the real notes' use");
    let body = decoy_body(&base, "milk", crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES).unwrap();
    let text = crate::features::compression::decompress(&body).unwrap();
    assert!(!text.contains("cloud_backup_dir") && !text.contains("Sync"), "{text}");
}

#[test]
fn a_new_decoy_carries_no_openbao_setting_of_the_real_notes() {
    use crate::settings::Settings;
    let mut base = Settings::default();
    base.openbao_url = "https://bao.example:8200".into();
    base.openbao_mount = "kv-team".into();
    base.openbao_path = "apps/prod".into();
    base.openbao_token = "hvs.REAL-TEAM-TOKEN".into();
    let s = decoy_settings(&base);
    assert_eq!(
        (s.openbao_url.as_str(), s.openbao_mount.as_str(), s.openbao_path.as_str(), s.openbao_token.as_str()),
        ("", "", "", "")
    );

    let body = decoy_body(&base, "milk", crate::features::compression::MAX_WRITE_PLAINTEXT_BYTES).unwrap();
    let text = crate::features::compression::decompress(&body).unwrap();
    for needle in ["hvs.REAL-TEAM-TOKEN", "bao.example", "kv-team", "apps/prod", "openbao_"] {
        assert!(!text.contains(needle), "the decoy body holds {needle}");
    }
    let (parsed, _) = Settings::parse(&text);
    assert!(parsed.openbao_token.is_empty() && parsed.openbao_url.is_empty());
}

/// Every `Settings` field is listed below, on purpose and without `..`.
/// Adding a field to `Settings` stops this test from compiling until
/// someone decides whether a new decoy keeps it (what an observer sees
/// first) or `decoy_settings` resets it (secret, or belongs to the real
/// notes), with a test for the reset.
#[test]
fn every_settings_field_has_a_decoy_decision() {
    let crate::settings::Settings {
        // kept: what an observer sees first, nothing secret
        save_on_close: _,
        theme: _,
        word_wrap: _,
        minimize_to_tray: _,
        min_password_length: _,
        font_family: _,
        font_size: _,
        save_key: _,
        save_modifiers: _,
        language: _,
        auto_lock: _,
        lock_on_system_lock: _,
        clipboard_clear: _,
        auto_save: _,
        show_line_numbers: _,
        hotkey_modifiers: _,
        hotkey_key: _,
        max_attachment_size_mb: _,
        max_total_attachments_mb: _,
        passgen: _,
        exclude_from_capture: _,
        window_width: _,
        window_height: _,
        window_x: _,
        window_y: _,
        window_maximized: _,
        // reset (`a_new_decoy_carries_no_secret_of_the_real_notes`)
        totp_2fa: _,
        totp_2fa_secret: _,
        totp_entries: _,
        vault_categories: _,
        active_tab: _,
        duress: _,
        // reset (`a_new_decoy_starts_with_the_default_panel_widths`)
        vault_panel_width: _,
        totp_panel_width: _,
        attach_panel_width: _,
        prompts_panel_width: _,
        // reset (`a_new_decoy_carries_no_openbao_setting_of_the_real_notes`)
        openbao_url: _,
        openbao_mount: _,
        openbao_path: _,
        openbao_token: _,
        // emptied (`a_decoy_never_writes_into_the_cloud_backup_folder`)
        cloud_backup_dir: _,
        cloud_backup: _,
    } = crate::settings::Settings::default();
}
