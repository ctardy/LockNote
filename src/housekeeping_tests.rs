//! Housekeeping checks (lane l07): dead code that must stay gone, project
//! metadata, and documentation that must match the code.
//!
//! These tests read the repository as text (`crate::read_source`); they do
//! not build any window.

use std::path::PathBuf;

fn repo(rel: &str) -> PathBuf {
    rel.split('/').fold(PathBuf::from(env!("CARGO_MANIFEST_DIR")), |p, part| p.join(part))
}

fn text(rel: &str) -> String {
    crate::read_source(repo(rel))
}

/// The part of `doc` from the heading `start` to the next heading of the
/// same level (or the end).
fn section<'a>(doc: &'a str, start: &str) -> &'a str {
    let at = doc.find(start).unwrap_or_else(|| panic!("heading {start:?} not found"));
    let level = start.chars().take_while(|&c| c == '#').count();
    let marker = format!("\n{} ", "#".repeat(level));
    let rest = &doc[at + start.len()..];
    let end = rest.find(&marker).map_or(rest.len(), |e| e);
    &doc[at..at + start.len() + end]
}

/// SettingsDialog was only opened by the snapshot tool (the menu opens the
/// Preferences and Security dialogs): it is deleted, with its capture.
#[test]
fn the_unused_settings_dialog_is_gone() {
    assert!(!repo("src/ui/dialogs/settings_dialog.rs").exists(), "settings_dialog.rs still exists");
    let mods = text("src/ui/dialogs/mod.rs");
    assert!(!mods.contains("mod settings_dialog"), "still declared in dialogs/mod.rs");
    let snap = text("src/ui/dialogs/snapshot.rs");
    assert!(!snap.contains("SettingsDialog"), "the snapshot tool still captures SettingsDialog");
}

/// The other two dialogs named by the housekeeping task are not dead and stay:
/// CloseConfirmDialog is the close prompt (setting Ask), and about.rs only
/// holds the crypto line of the About box (AboutDialog was already deleted).
#[test]
fn the_dialogs_still_used_are_kept() {
    let close_flow = text("src/ui/editor/close_flow.rs");
    assert!(close_flow.contains("close_confirm::CloseConfirmDialog::show(Some(self.form.window.handle))"), "close prompt");
    assert!(repo("src/ui/dialogs/close_confirm.rs").exists());
    let about = text("src/ui/dialogs/about.rs");
    assert!(about.contains("pub(crate) fn crypto_summary()"));
    assert!(!about.contains("struct AboutDialog"), "AboutDialog came back");
    assert!(text("src/ui/editor/help_ops.rs").contains("crate::ui::dialogs::about::crypto_summary()"));
}

/// Decision of the orchestrator (lane l07): the crate's homepage is the public
/// repository.
#[test]
fn the_crate_homepage_is_the_public_repository() {
    let toml = text("Cargo.toml");
    assert!(toml.contains("\nhomepage = \"https://github.com/ctardy/LockNote\"\n"), "homepage");
    assert!(!toml.contains("uitguard.com"), "old homepage still present");
}

/// Appendix A lists what is really open: the window size (#10) is done and
/// the key is derived with Argon2id, not PBKDF2.
#[test]
fn spec_appendix_a_matches_the_code() {
    let spec = text("docs/SPEC.md");
    let a = section(&spec, "## Appendix A");
    assert!(!a.contains("| To-do | Persist window bounds"), "#10 is done (settings window_width / window_x / window_maximized)");
    assert!(a.contains("| 10 | Remember window size | Done"), "#10 row");
    assert!(!a.contains("Configurable PBKDF2 iterations"), "the KDF is Argon2id");
    assert!(a.contains("Argon2id"), "#16 row must name Argon2id");
}

/// Appendix B is the graph of the C# files: it is marked as historical.
#[test]
fn spec_appendix_b_is_marked_historical() {
    let spec = text("docs/SPEC.md");
    let b = section(&spec, "## Appendix B");
    assert!(b.contains("Historical"), "Appendix B must say it describes the C# codebase");
}

/// The SettingsDialog section of the SPEC says what the Rust code has instead.
#[test]
fn spec_settings_dialog_section_says_it_is_not_in_the_rust_code() {
    let spec = text("docs/SPEC.md");
    let s = section(&spec, "#### SettingsDialog");
    assert!(s.contains("preferences_dialog.rs") && s.contains("security_dialog.rs"), "{s}");
}

/// The SignPath study is a document only: it exists, is linked from the
/// release guide, and the release workflow still signs with Azure.
#[test]
fn the_signpath_study_is_documented_and_the_release_is_unchanged() {
    let study = repo("docs/signpath-study.md");
    assert!(study.exists(), "docs/signpath-study.md");
    let s = crate::read_source(&study);
    for part in ["SignPath Foundation", "release.yml", "Azure Artifact Signing", "Recommendation", "To verify"] {
        assert!(s.contains(part), "study lacks {part:?}");
    }
    assert!(text("docs/releasing.md").contains("(signpath-study.md)"), "not linked from releasing.md");
    let wf = text(".github/workflows/release.yml");
    assert!(wf.contains("uses: azure/artifact-signing-action@"), "the signing chain must not change");
    assert!(!wf.to_lowercase().contains("signpath"), "release.yml must not change in this study");
}

#[test]
fn section_stops_at_the_next_heading_of_the_same_level() {
    let doc = "# T\n## A\na\n### A1\nx\n## B\nb\n";
    assert_eq!(section(doc, "## A"), "## A\na\n### A1\nx");
    assert_eq!(section(doc, "## B"), "## B\nb\n");
}
