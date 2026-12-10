# LockNote — Complete Specification

> **Purpose**: Exhaustive specification for a ground-up rewrite of LockNote (Public + Pro) in Rust.
> **Generated**: 2026-04-11 — from audit of the C#/.NET 4.8 codebase.
> **Goal**: Single native binary, no runtime dependencies, same feature set.
>
> **Since 2.0 (issue 059)**: one edition, free and open source (GPL-3.0-or-later), every feature always built; there is no Cargo feature any more. What this document says of the Public / Free edition describes LockNote up to 1.2.x, kept because 2.0 reads its files. The C#/.NET parts describe the original codebase.

---

## Table of Contents

1. [Product Overview](#1-product-overview)
2. [Architecture](#2-architecture)
3. [Binary Format](#3-binary-format)
4. [Cryptography](#4-cryptography)
5. [Data Serialization Pipeline](#5-data-serialization-pipeline)
6. [Settings System](#6-settings-system)
7. [Tab System](#7-tab-system)
8. [Vault System](#8-vault-system)
9. [TOTP / 2FA](#9-totp--2fa)
9a. [Show as QR code](#9a-show-as-qr-code)
10. [Compression](#10-compression)
10b. [Steganography](#10b-steganography)
10c. [SSH Keys](#10c-ssh-keys)
10e. [OpenBao sync](#10e-openbao-sync)
10f. [Command line (`locknote-cli`)](#10f-command-line-locknote-cli)
10g. [Cloud backup folder](#10g-cloud-backup-folder)
11. [UI Specification](#11-ui-specification)
12. [Internationalization](#12-internationalization)
13. [Auto-Lock, Clipboard Guard, Auto-Save](#13-auto-lock-clipboard-guard-auto-save)
14. [Updater](#14-updater)
15. [Lifecycle & File Swap](#15-lifecycle--file-swap)
16. [Keyboard Shortcuts](#16-keyboard-shortcuts)
17. [Feature Matrix](#17-feature-matrix)
18. [Constants & Magic Values](#18-constants--magic-values)
19. [Security Properties](#19-security-properties)
20. [Backward Compatibility](#20-backward-compatibility)
21. [Test Coverage](#21-test-coverage)
22. [Rust Rewrite Considerations](#22-rust-rewrite-considerations)

---

## 1. Product Overview

**LockNote** is a self-contained encrypted notepad for Windows. A single `.exe` serves as both the text editor and the encrypted vault. Notes are stored inside the executable itself after a binary marker. No installation, no dependencies, no plaintext on disk. A save goes first to an encrypted staging file (`%LOCALAPPDATA%\LockNote\{hash}.tmp`), which is moved over the executable when LockNote exits (§15).

### Editions

One edition since 2.0, distributed as `LockNote.exe` in the releases of github.com/ctardy/LockNote. Up to 1.2.x there were two: Public (LockNote, free) and Pro (LockNote Pro, paid, with the features marked Pro then).

### Core Promise

- **Single file** = program + encrypted data
- **Zero install** — runs from USB, desktop, anywhere (the save reaches the .exe on another volume than `%LOCALAPPDATA%` too: USB key, second disk, network share, §15)
- **No plaintext on disk** — the payload is only ever written encrypted (the staging `.tmp` holds the same encrypted image as the .exe)
- **Portable** — copy the .exe, your notes travel with it. Copy it after LockNote has exited and the swap is done: until then the latest save is in the staging `.tmp` of that computer, not in the .exe (§15)

---

## 2. Architecture

### Current Stack (C#)

| Component | Technology |
|-----------|-----------|
| Language | C# 5 / .NET Framework 4.8 |
| UI | WinForms |
| Crypto | AES-256-CBC + HMAC-SHA256 (System.Security.Cryptography) |
| KDF | PBKDF2-SHA256, 100,000 iterations |
| Build | csc.exe (built into Windows, no SDK) |
| Platform | Windows x64 only |

### Build-Time Model (C#, Pro up to 1.x)

Pro uses **build-time file replacement**: `src-pro/EditorForm.cs` replaces the public `src/EditorForm.cs` at compile time. Additional Pro files (`TabBar.cs`, `Lang.cs`, `VaultPanel.cs`, etc.) are only compiled in the Pro build. The public and Pro builds share the same core files:

**Shared files**: Program.cs, Storage.cs, Crypto.cs, Theme.cs, LineNumberTextBox.cs, SearchBar.cs, CreatePasswordDialog.cs, UnlockDialog.cs, CloseConfirmDialog.cs, GoToLineDialog.cs, AboutDialog.cs, Updater.cs

**Pro-replaced**: EditorForm.cs, Settings.cs, SettingsDialog.cs

**Pro-only**: TabBar.cs, TabStore.cs, NoteTab.cs, RenameTabDialog.cs, Lang.cs, Compression.cs, VaultPanel.cs, SecretEntry.cs, SecretStore.cs, SecretEditDialog.cs, Totp.cs, TotpEntry.cs, TotpSetupDialog.cs, ProFeatures.cs

---

## 3. Binary Format

### Executable Structure

```
┌──────────────────────────────┐
│  Original .exe binary        │  (PE executable)
├──────────────────────────────┤
│  Marker (16 bytes)           │  XOR-obfuscated sentinel
├──────────────────────────────┤
│  Encrypted payload (N bytes) │  AES-256-CBC ciphertext
└──────────────────────────────┘
```

### Marker

16-byte sentinel, stored XORed with `0xAA` to avoid literal string in the binary:

```
Raw marker:   4C 4E 5F 44 41 54 41 5F DE AD BE EF CA FE F0 0D
              L  N  _  D  A  T  A  _  (magic bytes)
XOR key:      0xAA (repeated)
Stored as:    E6 E4 F5 EE EB FE EB F5 74 07 14 45 60 54 5A A7
```

The marker is reconstructed at runtime via `byte[i] ^ 0xAA`.

### Marker Search

- **Direction**: backward linear scan from EOF
- **Returns**: byte offset of marker start, or -1 if not found
- **Rationale**: marker is always near EOF; backward scan is fastest

### Minimum Sizes

| Component | Size |
|-----------|------|
| Marker | 16 bytes |
| Salt | 16 bytes |
| IV | 16 bytes |
| HMAC | 32 bytes |
| Min ciphertext | 16 bytes (one AES block) |
| **Min payload** | **80 bytes** |
| **Min appended data** | **96 bytes** (marker + payload) |

---

## 4. Cryptography

### Algorithm Suite

| Function | Algorithm | Parameters |
|----------|-----------|-----------|
| Encryption | AES-256-CBC | PKCS7 padding |
| Authentication | HMAC-SHA256 | Encrypt-then-MAC |
| Key Derivation | PBKDF2-SHA256 | 100,000 iterations |
| Salt | Random | 16 bytes |
| IV | Random | 16 bytes |

The table and the wire format below describe the C# format. The Rust code (`src/crypto`) derives the key with **Argon2id** (`DEFAULT_M_COST` 65,536 KiB = 64 MiB, `DEFAULT_T_COST` 3, `DEFAULT_P_LANES` 4), stored in the 12-byte Argon2 params field of the payload (`MIN_PAYLOAD_SIZE` 92). The About box states these constants (`about::crypto_summary`).

### Key Derivation

```
Input:  password (UTF-8 string), salt (16 random bytes)
Output: 64 bytes of key material

PBKDF2-SHA256(password, salt, iterations=100000, outputLen=64)
  → encKey = bytes[0..31]   (32 bytes — AES-256 key)
  → macKey = bytes[32..63]  (32 bytes — HMAC-SHA256 key)
```

### Encryption (Encrypt)

```
1. Generate salt[16] — cryptographic random
2. Generate iv[16]   — cryptographic random
3. Derive (encKey, macKey) from (password, salt)
4. ciphertext = AES-256-CBC(encKey, iv, plaintext_utf8, PKCS7)
5. hmac = HMAC-SHA256(macKey, salt || iv || ciphertext)
6. output = salt || iv || hmac || ciphertext
7. Clear: encKey, macKey, salt, iv, plaintext bytes
```

### Decryption (Decrypt)

```
1. Validate: len(data) ≥ 80
2. Extract: salt = data[0..15], iv = data[16..31], stored_hmac = data[32..63], ciphertext = data[64..]
3. Derive (encKey, macKey) from (password, salt)
4. computed_hmac = HMAC-SHA256(macKey, salt || iv || ciphertext)
5. If NOT constant_time_equals(stored_hmac, computed_hmac) → return null
6. plaintext = AES-256-CBC-Decrypt(encKey, iv, ciphertext, PKCS7)
7. Clear: encKey, macKey, all intermediate buffers
8. Return plaintext as UTF-8 string
```

### Wire Format

```
Offset  Size     Field
0       16       Salt (random)
16      16       IV (random)
32      32       HMAC-SHA256 (over salt + iv + ciphertext)
64      variable Ciphertext (AES-256-CBC, PKCS7 padded)
```

### Two-slot payload (duress password)

Module: `src/features/duress/mod.rs`; flow in `src/ui/editor/duress_ops.rs`, dialog `src/ui/dialogs/duress_dialog.rs`. Menu: File > Settings > Security... > **Duress password...** (not shown in the session of the decoy).

A note **without** a duress password keeps the wire format above byte for byte: `duress::seal_payload` with no slots is the same `crypto::encrypt` call as before (`the_save_of_a_single_blob_note_calls_crypto_encrypt_and_nothing_else`), and LockNote 2.2.0 reads such a note unchanged. Once the duress password is enabled, the encrypted payload (after the legacy hint, if any) becomes:

```
Offset    Size     Field
0         8        MAGIC "LNSLOTS1"
8         8        length of slot 0 (u64 LE)
16        L0       slot 0: a complete wire blob (salt, iv, Argon2 params, HMAC, ciphertext)
16+L0     rest     slot 1: a complete wire blob
```

- **Slot plaintext.** `LNSLOT1:<n>\n` + the n bytes of the note text (what the single blob held: settings header + blocks, compressed) + spaces up to the slot size. Read strictly (`unframe`): wrong tag, length, cut character or a non-space filler is an error, never a guess.
- **Slot size.** Ciphertext = `SLACK` (64) + a multiple of `BUCKET` (4096); the compressed text is itself a multiple of 4 KiB, so one bucket plus the slack holds it. A session pads its slot to at least the size of the other one. Enabling writes both slots at the same size.
- **Noise.** A slot that holds no decoy (duress password disabled) is random bytes shaped like a blob: random salt, iv, HMAC and ciphertext, and a valid Argon2 params field copied from the slot it replaces (`noise_slot`). Its size is the larger of the decoy it replaces and the session's own slot (`SlotContext::with_noise(slot_len_for(body))`), so both slots have the same size after a disable and the file never shrinks (`disabling_after_the_notes_grew_leaves_two_slots_of_the_same_size`).
- **Which slot.** The slot of the real notes is drawn at random when the duress password is first enabled and kept afterwards. Nothing in clear says which slot is used or whether the other one holds anything.
- **Unlock** (`duress::open`): a payload starting with `MAGIC` is split (a slot length past the end or a slot shorter than `MIN_PAYLOAD_SIZE` is an error that names it), then **both** slots are always decrypted, in order, before deciding (`unlock_always_tries_both_slots_before_deciding`): the time does not tell which slot opened. One opens: its text and the session's `SlotContext` (own index + the other slot's bytes). None opens: wrong password (`HmacMismatch`), unless a slot is structurally invalid. Both open: `InvalidInput("both slots open with this password")`, never a silent choice of slot 0 (`a_payload_whose_two_slots_open_with_one_password_is_refused`; the passwords are kept different, see below). Unlock therefore costs two key derivations once the feature is set. A single blob starts with its random salt; the chance that it starts with the 8 magic bytes is 2^-64.
- **Session.** The session keeps the other slot as read and writes it back verbatim at each save (`seal_payload`): saving with the duress password never changes the real notes, and saving the real notes never changes the decoy (`a_save_with_the_duress_password_keeps_the_real_slot_byte_for_byte`, `..._decoy_slot_byte_for_byte`). The lock screen and the unlock dialog after a lock accept only the session's own slot (`open_as` with `duress::session_slot(slots)`, the only way both compute it: `a_locked_session_expects_its_own_slot`). Which slots an unlock may open comes from `duress::expect_at` only: `UnlockAt::Startup` (either slot) for the startup unlock, `UnlockAt::Locked(own)` for the lock screen and the unlock window after a lock (`the_unlock_at_startup_opens_either_slot_and_after_a_lock_only_its_own`; the call sites are pinned by `the_unlock_paths_are_wired_to_expect_at_and_parse_opened`): the other password is a wrong one there, after the same work, so a lock never switches content and never skips the two-factor check of the real notes.
- **Ownership** (`Settings::duress`, key `duress_slot`, written only when set: `on` = this note owns the second slot and it holds the decoy, `off` = it owns it and it holds noise). Only the real notes have it, inside their encrypted settings. `duress::entry`: a single blob offers the feature; the owner can replace the decoy, disable or enable it again; a session of a two-slot file without the key (the decoy) is offered nothing, so nothing done there can overwrite the real notes. A single blob whose settings claim a slot is reset (`reconcile`, logged `WARN slots: setting reset`); every unlock path (startup through `ui::startup_flow`, unlock from disk, unlock on the lock screen through `editor::unlock_flow`) reads the opened text through `duress::decode_opened`: the strict decompression (§ compression: a slot that cannot be decompressed is refused like any note, for either password, never opened empty; `decode_opened_refuses_a_slot_that_cannot_be_decompressed`), then `duress::parse_opened`, which applies it (`an_opened_text_keeps_the_claim_only_with_two_slots`). Each of the three hands the editor the slots of the content that opened, its own slot and the other one as read, installed before the note is loaded: a session left without them would save a single blob under its password over the whole file (`the_slots_of_the_slot_that_opened_reach_the_editor_at_startup`, `the_slots_of_the_slot_that_opened_reach_the_restored_editor`, `every_unlock_installs_the_slots_that_opened`). A decoy text over the write cap is refused before anything is staged, with the message of a save refused for its size, the claim back to its previous value and nothing pending (`a_decoy_that_cannot_be_compressed_is_refused_before_the_save`; the real `stage_request` with a small cap through `stage_request_bounded`: `a_decoy_over_the_cap_is_refused_and_nothing_is_staged`).
- **Enable / replace** (`run_duress`, sequence tests with a fake): the note's password again (`ConfirmPasswordDialog`), the dialog (duress password twice, decoy text; refused when empty, shorter than the minimum length, mismatched, equal to the password or at a Levenshtein distance under 3 from it, `duress::validate`), for **Replace** (a decoy exists) a `confirm()` that the current decoy is lost for good (`duress.confirm_discard`; the safety backup holds the real notes only; No changes nothing, `losing_the_current_decoy_is_confirmed_first`), lock re-check (`still_valid`) after that last dialog, a **safety backup** of the note as it is (`write_auto_backup(Kind::Manual)`: its name says nothing of the feature; no backup, no change), then one ordinary save that writes both slots. `stage_request` sets `duress_slot=on` in the real notes' settings (saved with them: their next session owns the decoy, `enabling_saves_the_claim_on_the_other_slot_in_the_real_notes`) and stages the `SlotChange`; `seal_for_save` / `seal_with_change` consume it; the new `SlotContext` is installed only once written; a failed save is undone by `unstage_request` (previous setting back, nothing pending: a failed first enable leaves the 2.2.0 single blob without a `duress_slot` line, `unstaging_restores_the_setting_and_drops_the_change`). The decoy is one tab; its settings are the note's (language, theme, font, locks) without the 2FA check, TOTP entries, vault categories, OpenBao settings (token wiped, server, mount and path emptied: `a_new_decoy_carries_no_openbao_setting_of_the_real_notes`) or `duress_slot`, and with the default side panel widths (`decoy_settings`, `a_new_decoy_starts_with_the_default_panel_widths`); every `Settings` field has a decision there (`every_settings_field_has_a_decoy_decision`). Replace and enable-again keep both slots at least the size of the slot they replace (`enable_at_least` with the other slot's length): the file never shrinks there either (`enabling_again_or_replacing_never_shrinks_the_file`).
- **Disable**: same flow (with the same confirmation), the other slot replaced by noise (see Noise), `duress_slot=off` (`disabling_saves_a_disabled_claim_and_noise`).
- **Password change** (both sessions, Security and File > Change password): `apply_new_password` over `PasswordSteps` (sequence tests with a fake running the real rule on real slots). A new password that opens the other slot (`duress::password_fits`, one key derivation) is refused ("This password cannot be used for this note."): the session password, the modified flag and the purge offer stay untouched (`a_password_that_opens_the_other_slot_changes_nothing`). Otherwise: assign, mark modified, offer the purge. In the Security window the other changes are marked modified before any message. The Levenshtein rule is not re-checked here: a session never knows the other password.
- **Logs**: no log line names the duress password or tells which slot opened (a log is written in clear); only structural errors are logged (`WARN slots: invalid layout reason=...`).
- **Downgrade**: LockNote 2.2.0 and older read the Argon2 params of a two-slot payload at offset 32, inside slot 0's random iv: out of range in almost every case, so their unlock window shows `unlock.cryptoerror` (`InvalidParameters`), not counted as an attempt; in the rare case the random bytes are in range, the HMAC fails and it is a wrong password. Disabling keeps the two slots (so a disabled file looks like an enabled one); there is no way back to a single blob except a full backup restored into a new exe.
- **Frozen fixture**: `src/features/backup/fixtures/v2_3_duress_exe_payload.bin` (fake program + marker + two-slot payload at the default Argon2 cost, written once by `write_frozen_duress_fixture`): password `fixture-duress-real` opens two tabs and a secret with `duress_slot=on`, `fixture-duress-decoy` opens one tab without it (`frozen_duress_exe_opens_each_content_with_its_password`). Never regenerated.
- **Known limits** (user guide, section 12a "What it does not protect"): the two-slot layout shows that the feature was set at least once; a slot the session did not open can be larger than its own if the real notes grew after the decoy was last saved; the safety backups made with the real password stay in the backups folder, and both contents share its retention (decoy backups can push the real notes' automatic ones out of the newest kept; a password change in the decoy offers to purge them all); `import.log` (clear) records a manual backup at setup; Change password in the decoy answers whether a guess opens the real notes (online oracle, one derivation per try, no attempt limit; no worse than an offline copy of the exe); the missing button in the decoy, and the shorter Security window, can be noticed; enabling grows the file by about the size of the real notes (the decoy is padded to it); no resistance to forensic analysis of the machine.

### Constant-Time Comparison

```
function constant_time_equals(a, b):
    if len(a) != len(b): return false
    result = 0
    for i in 0..len(a):
        result |= a[i] ^ b[i]
    return result == 0
```

---

## 5. Data Serialization Pipeline

### Full Pipeline

```
                    ┌─────────────────────────────────┐
                    │  Settings header                 │
                    │  [LOCKNOTE_SETTINGS]             │
                    │  key=value...                    │
                    │  [/LOCKNOTE_SETTINGS]            │
                    ├─────────────────────────────────┤
                    │  Tab data                        │
Plaintext           │  [LOCKNOTE_TABS]                 │
(UTF-8)             │  [TAB:Name:color]content...      │
                    │  [/LOCKNOTE_TABS]                │
                    ├─────────────────────────────────┤
                    │  Prompts (optional)              │
                    │  [LOCKNOTE_PROMPTS]              │
                    │  [PROMPT:name:cat]text[/PROMPT]  │
                    │  [/LOCKNOTE_PROMPTS]             │
                    ├─────────────────────────────────┤
                    │  Vault data (optional)           │
                    │  [LOCKNOTE_VAULT]                │
                    │  [SECRET:name:cat]value[/SECRET] │
                    │  [/LOCKNOTE_VAULT]               │
                    ├─────────────────────────────────┤
                    │  Attachments (optional)           │
                    │  [LOCKNOTE_ATTACHMENTS]           │
                    │  [FILE:name|size:N|sha256:hex]   │
                    │  <base64 content>                 │
                    │  [/FILE]                          │
                    │  [/LOCKNOTE_ATTACHMENTS]          │
                    └────────────┬────────────────────┘
                                 │
                    ┌────────────▼────────────────────┐
                    │  GZip + Base64                    │
        Compressed  │  "LNGZ:" prefix                  │
                    └────────────┬────────────────────┘
                                 │
                    ┌────────────▼────────────────────┐
                    │  AES-256-CBC + HMAC-SHA256        │
        Encrypted   │  [salt][iv][hmac][ciphertext]    │
                    └────────────┬────────────────────┘
                                 │
                    ┌────────────▼────────────────────┐
                    │  [exe binary][marker][payload]    │
        On disk     │  Single .exe file                │
                    └─────────────────────────────────┘
```

### Serialization Order (encrypt)

Steps 1 to 4b are `features::payload::compose(tabs, prompts, secrets, attachments, state)`, a pure function called by `on_save`:

1. Tab text: `tabs::serialize(tabs)` → tab block. Exception: the default single tab (one tab, named `Note 1`, no color) is written as its plain text, without the block, unless the reading chain could take that text for a block (see *Default single tab* under *Reserved markers, escaping and block recognition* below)
2. (No longer written.) Versions with snapshots wrote the history block here: `snapshots::combine(tabData, snapshots)` → tabs + history block. Old files still hold it and it is still read
2b. `prompts::combine(tabData, prompts)` → tabs + `[LOCKNOTE_PROMPTS]` block (issue 058; omitted when there is no prompt, so a note without prompts is written as before)
3. `vault::combine(tabData, secrets)` → tabs + vault block
4. `attachments::combine(data, attachments)` → + attachments block
4b. `session_state::combine(data, state)` → + `[LOCKNOTE_STATE]` block (active tab + caret line + one `agent_key=` line per SSH key loaded into ssh-agent + one `vault_collapsed=<category>` line per vault category folded in the tree, existing categories only, in list order; omitted when all are empty/0. LockNote 2.3.0 and older ignore the `vault_collapsed=` lines and drop them when they save; a category not listed is open)
5. `Settings.PrependTo(combined)` → settings header + all blocks
6. `Compression.Compress(payload)` → `"LNGZ:"` + Base64(GZip(payload))
7. `Crypto.Encrypt(compressed, password)` → `[salt][iv][hmac][ciphertext]`
8. `Storage.WriteData(exePath, encrypted)` → write to .tmp staging file

### Deserialization Order (decrypt)

1. `Storage.ReadData(filePath)` → encrypted bytes (from .tmp or .exe)
2. `Crypto.Decrypt(data, password)` → compressed string (or null if wrong password)
3. `Compression.Decompress(text)` → plaintext (passes through if no `"LNGZ:"` prefix; an `"LNGZ:"` text that cannot be read is an error and nothing is opened, see §10). Steps 3 and 4 are `settings::parse_decrypted`, the one path of the startup, both unlocks and Import from another LockNote
4. `Settings.ParseFrom(text, out noteText)` → settings + remaining text
5. `features::payload::parse_payload(noteText)` — the single pipeline used at startup and by both unlock paths:
   1. `session_state::parse` → `[LOCKNOTE_STATE]` (outermost block, parsed first)
   2. `attachments::parse` → attachments list + remaining data
   3. `vault::parse` → secrets list + remaining data (vault sits after the history block and the prompts block)
   4. `snapshots::parse` → snapshots list + remaining data
   5. `prompts::parse` → prompts list + remaining data. The history block (old files) and the prompts block both sit between the tabs and the vault and never coexist (no version writes both). History first: an old snapshot was written before `[LOCKNOTE_PROMPTS]` was reserved and may hold that line unescaped, while prompt texts and names never hold a history header line
   6. `tabs::parse` → list of NoteTab objects (always at least one)
6. `payload::build_view` → active tab + caret line: the state captured in memory at lock time wins over the disk one, index clamped to the tab count

### Reserved markers, escaping and block recognition

The payload mixes structure (the blocks) and user text (a tab, a prompt, a vault value, the content of an old snapshot). Two rules keep them apart; both live in `src/features/markers.rs`, shared by every block (issue 050).

**Reserved markers** (one list, `markers::RESERVED`):

| Block | Header | Footer | Inner markers |
|---|---|---|---|
| Tabs | `[LOCKNOTE_TABS]` | `[/LOCKNOTE_TABS]` | `[TAB:` |
| History (read only) | `[LOCKNOTE_HISTORY]` | `[/LOCKNOTE_HISTORY]` | `[SNAP:`, `[/SNAP]` |
| Prompts (issue 058) | `[LOCKNOTE_PROMPTS]` | `[/LOCKNOTE_PROMPTS]` | `[PROMPT:`, `[/PROMPT]` |
| Vault | `[LOCKNOTE_VAULT]` | `[/LOCKNOTE_VAULT]` | `[SECRET:`, `[/SECRET]`, `[SECRET_MODIFIED:`, `[SECRET_PREVIOUS]`, `[/SECRET_PREVIOUS]` (value history, 2.3) |
| Attachments | `[LOCKNOTE_ATTACHMENTS]` | `[/LOCKNOTE_ATTACHMENTS]` | `[FILE:`, `[/FILE]` |
| Session state | `[LOCKNOTE_STATE]` | `[/LOCKNOTE_STATE]` | — |

A line is what `\n` separates; a `\r` before the `\n` (the editor produces `\r\n`) belongs to the line.

**Writing (escaping).** Every line of user text written inside a block that starts with *any* reserved marker (leading whitespace ignored, anything may follow the marker) is prefixed with a null byte `\x00`: `[LOCKNOTE_VAULT]` → `\x00[LOCKNOTE_VAULT]`, `  [TAB:x]` → `\x00  [TAB:x]`. This applies to the text of a tab, the text of a prompt and the value of a vault secret, with the same list (`markers::escape_content`). A line that already starts with `\x00` is escaped the same way (`\x00b` → `\x00\x00b`; byte 0 only, a `\x00` behind a space or a `\r` is left alone), so reading, which removes one `\x00`, gives it back; a reader of an earlier version removes one `\x00` per line too and reads it right, but a save by such a version writes the line unescaped again, so the next reading loses that byte. Before issue 058 such a line was written unescaped and lost that byte on reload: a `\x00` lost in a file written by 2.2.0 or earlier cannot be recovered. A marker inside a line (`see [LOCKNOTE_VAULT] here`) is not escaped. Reading removes the `\x00` that starts a line (`markers::unescape_content`).

**Reading (recognition).** The header or footer of a block is recognized only when it is a whole line of its own: at the start of a line, followed by the end of the line (an optional `\r` is accepted). Inside a line, behind `\x00`, indented or followed by other characters, it is text (`markers::find_marker_line`). This is how the history, prompts, vault, attachments and session state blocks are found: the first such header line (`[LOCKNOTE_STATE]` and `[LOCKNOTE_PROMPTS]`: the last one, and the block must end the text its reader is given: only whitespace after its footer line). The tabs block is what is left once they are removed: its header must start that text, otherwise the text is the plain single tab. Inside a block, the inner markers and the footer are matched line by line as before (leading whitespace ignored, never on a line starting with `\x00`).

**Default single tab.** One tab named `Note 1` without a color is the note of someone who does not use tabs. It is written as plain text (no `[LOCKNOTE_TABS]` block, no escaping), which is what the Free edition and the older versions read. The text is written byte for byte. It is read back byte for byte when no block follows it and it does not open with a line break: `Settings::parse` drops the `\r` / `\n` opening the note text, and the reader of a block that follows the text trims the line breaks ending it (both older than this rule). The tabs block is less faithful at both ends of a text (line breaks ending it, an empty first line), which is why it is not used for every note.

Plain text cannot carry the `\x00` escape, so the tab is written in the tabs block like any other, escaped, when the reading chain could take a part of the plain text for a block. The decision is `payload::plain_text_may_be_misread`. It asks the block modules, with the markers and the search of their readers, but it is deliberately wider than what the readers recognize in the text as written, because they do not see it as written: the line breaks dropped by `Settings::parse` at the start and by a block reader at the end can turn a header next to a lone `\r` into a whole line. So for this decision, and only for it, a lone `\r` bounds a line like `\n` does (`markers::find_loose_marker_line`). The readers are unchanged.

| The text holds | Asked to | Compared with the reader |
|---|---|---|
| `[LOCKNOTE_ATTACHMENTS]`, `[LOCKNOTE_VAULT]` or `[LOCKNOTE_HISTORY]` between the start of the text, `\n` or `\r`, and the end of the text, `\n` or `\r` | `attachments::loose_header_line`, `vault::loose_header_line`, `snapshots::loose_header_line` | The reader (`header_line`) wants `\n` on both sides (`\r\n` accepted after). Same search, `\r` added as a bound |
| a `[/LOCKNOTE_STATE]` line with only whitespace after it, and before it a `[LOCKNOTE_STATE]` between the start of the text, `\n` or `\r`, and `\n` or `\r`, with no other `[/LOCKNOTE_STATE]` line in between | `session_state::may_end_with_block` | The reader (`block_span`) wants the header on a line of its own. Same footer, header search with `\r` added as a bound |
| a `[/LOCKNOTE_PROMPTS]` with only whitespace after it, and before it a `[LOCKNOTE_PROMPTS]`, both between the start of the text, `\n` or `\r`, and `\n` or `\r`, with no other `[/LOCKNOTE_PROMPTS]` line in between | `prompts::may_end_with_block` | The reader (`block_span`) wants both on a line of their own. The footer too gets `\r` as a bound: the reader of the block that follows trims the `\n` then the `\r` ending the text |
| `[LOCKNOTE_TABS]` at its very start (leading whitespace, line breaks included, ignored; anything may follow) | `tabs::starts_with_block` | The very test of `tabs::parse` |

Without a lone `\r` in the text the decision is exactly what the readers recognize (`switch_decision_against_what_the_readers_recognize`). Any other line starting with a reserved marker (`[TAB:`, `[FILE: x]`, `[/SECRET]`, a footer, an indented or continued header, `[LOCKNOTE_STATE]` or `[LOCKNOTE_PROMPTS]` without a whole block of its kind ending the text) is plain text for every reader and leaves the tab in plain text, lone `\r` or not. The wider decision only catches texts that hold one of the headers above next to a lone `\r`; versions up to 1.2.23 searched those headers anywhere in the text and cut such a text. Once in the tabs block, every line starting with any reserved marker is escaped (a line starting with `\r` then a marker too: `\r` is leading whitespace), as for any tab. It is read back as the same single `Note 1` tab.

**Compatibility.**

- Reading: a payload written by a previous version that it read back correctly is read the same. Before this rule each block only escaped its own markers and the parsers searched their header anywhere in the text; the headers they wrote were always whole lines.
- A file written *before* this rule whose text holds a line that is exactly a block header (unescaped: single tab, or a marker of another block) is still cut there: that line cannot be told from a real header. Saved by this version, the same text is escaped and comes back whole. A marker inside a line, which older versions cut too, is now read as text.
- Leaked `[LOCKNOTE_STATE]` blocks (issue 046): unchanged when read (a leaked block ending the payload is still taken as the session state; one followed by the real block stays in the text). No automatic cleaning. When this version saves a text that holds such a block, it is escaped and stays text.
- Downgrade: a version before this rule reads the new files, but cuts a tab or a value at a block header of another layer even though it is escaped (it searches the header anywhere). The full backup (`.lnbak`) is not concerned: it carries tabs and values as JSON strings, never this escaping.
- Prompts block (issue 058): versions up to 1.2.24 did not reserve `[LOCKNOTE_PROMPTS]`, so an existing note may hold that line, or a whole pasted prompts block, unescaped in a tab. Every payload this version writes has the prompts block at the very end of what is left once the vault is removed, so only a block there is read (the last header line, its footer followed by whitespace only); anywhere else the lines are text and the note is read whole, tabs block or plain tab (`old_*_prompts_*` tests in `features::payload`). Accepted limit, same as the leaked session block: an old plain tab whose text ends with a whole prompts block is read as that block. Downgrade to 1.2.24 once prompts are saved: see §8a.

### Public Edition up to 1.2.1 (simplified)

The public edition (up to 1.2.1, whose files 2.0 reads) skipped compression, tabs (single note), vault, and TOTP:

1. `Settings.PrependTo(noteText)` → settings + note
2. `Crypto.Encrypt(payload, password)` → encrypted bytes
3. `Storage.WriteData(exePath, encrypted)` → .tmp file

---

## 6. Settings System

### Serialization Format

```
[LOCKNOTE_SETTINGS]
key=value
key=value
...
[/LOCKNOTE_SETTINGS]
<note content follows>
```

### All Settings Keys

| Key | Type | Default up to 1.2.1 (Public) | Default | Values |
|-----|------|----------|---------|--------|
| `save_on_close` | enum | ask | ask | ask, always, never |
| `theme` | enum | dark | dark | dark, light |
| `word_wrap` | bool | on | on | on, off |
| `minimize_to_tray` | bool | on | on | on, off |
| `min_password_length` | int | 4 | 6 (a file without the key reads 4) | 1–64 |
| `font_family` | string | Consolas | Consolas | any font name |
| `font_size` | float | 11 | 11 | 6.0–72.0 |
| `language` | enum | — | en (a new note is created with the startup language, §12) | en, fr, es, de |
| `active_tab` | int | — | 0 | 0+ |
| `auto_lock` | int | — | 15 | 0=disabled, minutes |
| `lock_on_system_lock` | bool | — | on | on, off; written only when off (a note without the key reads on). Lock when Windows locks or sleeps (§13) |
| `clipboard_clear` | int | — | 30 | 0=disabled, seconds |
| `auto_save` | int | — | 30 | 0=disabled, seconds |
| `show_line_numbers` | bool | — | on | on, off |
| `totp_2fa` | bool | — | off | on, off |
| `totp_2fa_secret` | string | — | "" | Base32 string |
| `totp_entry` | repeated | — | (none) | name\|BASE32SECRET |
| `hotkey_modifiers` | int | — | 6 | bitmask (1=Alt, 2=Ctrl, 4=Shift) |
| `hotkey_key` | int | — | 76 | virtual key code (76 = L) |
| `max_attachment_size_mb` | int | — | 10 | 1–50 (MB per file) |
| `max_total_attachments_mb` | int | — | 50 | 10–200 (MB total) |
| `window_x`, `window_y` | int | (unset) | (unset) | written only once saved (`window_x != i32::MIN`) |
| `window_width`, `window_height` | int | 900 / 650 | 900 / 650 | 200–8000 / 150–8000 |
| `window_maximized` | bool | off | off | on, off |
| `vault_panel_width`, `totp_panel_width`, `attach_panel_width`, `prompts_panel_width` | int | — | 300 / 280 / 280 / 320 | 220–8000 (clamped when read); written only when different from the default |
| `vault_category` | repeated | — | (none = 7 defaults) | category name, one key per category (issue 052) |
| `passgen_length` | int | — | 16 | 8–64 (clamped when read) |
| `passgen_upper`, `passgen_lower`, `passgen_digits`, `passgen_symbols` | bool | — | on | on, off |
| `passgen_exclude_ambiguous` | bool | — | off | on, off |
| `passgen_symbol_set` | string | — | ``!@#$%^&*()-_=+[]{};:,.?`` | distinct ASCII punctuation, may be empty; a value holding anything else is ignored |
| `exclude_from_capture` | bool | — | off | on, off; written only when on (after the panel widths, before the OpenBao keys), so a note that never turned it on keeps the header of earlier versions; hides every window from capture (§19 "Screen capture") |
| `openbao_url`, `openbao_mount`, `openbao_path` | string | — | "" | OpenBao sync (§10e); written only once set; a value holding a line break or `[/LOCKNOTE_SETTINGS]` is never written (it would inject a key or end the block early) |
| `openbao_token` | string | — | "" | OpenBao token, only when the user asks to remember it; tied to `openbao_url` (only sent to that server, kept by an import only for the same server); written only when not empty; redacted in Debug, wiped on drop and at lock; never in a full backup (§10d) |
| `duress_slot` | enum | — | (unset) | `on`, `off`; written only once the duress password was enabled, in the real notes only (§4 *Two-slot payload*); file state, never in a backup |
| `cloud_backup_dir` | string | — | "" | Cloud backup folder (§10g), absolute path; empty = off; written only when set; a value holding a line break, NUL, `[` or `]` is neither written nor read (WARN); a path of this machine: never in a full backup, kept by an import, emptied in a decoy |
| `cloud_backup_interval_min` | u32 | 0–1440 | 10 | Cloud backup (§10g): minutes between two automatic backups, 0 = after every save; written only when not the default; this note's own like the folder |
| `cloud_backup_keep` | u32 | 1–100 | 15 | Cloud backup: the newest backups kept; same rules |
| `cloud_backup_daily_days` | u32 | 0–365 | 7 | Cloud backup: also the newest backup of each of the last N days, 0 = no; same rules |

**Window geometry.** The `window_*` keys hold `WINDOWPLACEMENT.rcNormalPosition`: the *window* rect (frame included) in *workspace* coordinates, captured at close (`GetWindowPlacement`; closing while minimized keeps the maximized state via `WPF_RESTORETOMAXIMIZED`). At startup the window is created hidden and the rect is re-applied with `SetWindowPlacement` (same rect and coordinate space, so no drift), then shown normal or maximized. Rules (`src/ui/window_geometry.rs`): the saved position is ignored when at least 64 px of the title bar would not be on a current monitor (default 900×650 at 300,200, still maximized if it was — e.g. an unplugged second screen); the size is clamped to the chosen monitor's work area (portable exe on a smaller screen); corrupted values that overflow fall back to the default. Not saved when closing while locked or after answering *No* to the save prompt (settings live in the encrypted payload). Moving between monitors of different DPI does not rescale the window: `WM_DPICHANGED` only lays the controls out again (the tab strip and its buttons follow the new DPI, see §7), the suggested rect is not applied.

### Parsing Rules

- Missing header → all defaults, entire input is note text
- Null/empty input → all defaults, empty note
- Unknown keys → silently ignored (forward compatibility)
- Invalid numeric values → use default
- Font size clamped to [6, 72]
- Password length clamped to [1, 64]
- `totp_entry` can appear multiple times (one per TOTP entry)
- Leading CR/LF after `[/LOCKNOTE_SETTINGS]` is stripped

---

## 7. Tab System

### Data Model: NoteTab

| Field | Type | Description |
|-------|------|-------------|
| Name | string | Tab display name |
| Content | string | Current editor text |
| SavedContent | string | Last saved text (for dirty detection) |
| Color | string? | Color name or null |

**Modified** = `Content != SavedContent`
**MarkClean()** = sets `SavedContent = Content`

### Serialization Format

```
[LOCKNOTE_TABS]
[TAB:Tab Name]
Content of first tab
[TAB:Second Tab:blue]
Content of second tab
[/LOCKNOTE_TABS]
```

### Tab Colors

8 predefined colors:

| Name | RGB |
|------|-----|
| blue | (66, 133, 244) |
| green | (52, 168, 83) |
| red | (234, 67, 53) |
| orange | (251, 188, 4) |
| purple | (171, 71, 188) |
| yellow | (255, 235, 59) |
| pink | (236, 64, 122) |
| gray | (158, 158, 158) |

Color format in serialization: `[TAB:Name:color]` — color is optional.

### Escaping

A line of a tab's text that starts with a reserved marker is escaped with a null-byte prefix. The list is the one of the whole payload, not only the tab markers (§5, *Reserved markers, escaping and block recognition*):

| Line of the text starts with | Written as |
|---|---|
| `[TAB:` | `\x00[TAB:` |
| `[LOCKNOTE_TABS]`, `[/LOCKNOTE_TABS]` | `\x00[LOCKNOTE_TABS]`, `\x00[/LOCKNOTE_TABS]` |
| `[LOCKNOTE_HISTORY]`, `[/LOCKNOTE_HISTORY]`, `[SNAP:`, `[/SNAP]` | `\x00` + the line |
| `[LOCKNOTE_VAULT]`, `[/LOCKNOTE_VAULT]`, `[SECRET:`, `[/SECRET]` | `\x00` + the line |
| `[LOCKNOTE_ATTACHMENTS]`, `[/LOCKNOTE_ATTACHMENTS]`, `[FILE:`, `[/FILE]` | `\x00` + the line |
| `[LOCKNOTE_STATE]`, `[/LOCKNOTE_STATE]` | `\x00` + the line |
| `\x00` | `\x00` + the line |

Unescape: remove the `\x00` that starts a line during parse. Versions up to 1.2.23 only escaped the first two rows; versions up to 2.2.0 did not escape the last one.

### Tab Numbering

A new tab (Tabs > New Tab) is named `tabs::default_name(current language, N)` where N = number of tabs + 1: `tab.default_name` = "Note N" (English, French), "Nota N" (Spanish), "Notiz N" (German) (issue #34). The name is stored with the tab and never changes afterwards, whatever the language. A tab extracted from an image is named after the image file, `stego.extracted_tab` ("Extracted") when that name cannot be read. A new note starts with `payload::new_note_text(startup language)`: empty when its first tab is `Note 1` (English, French: the same bytes as before), otherwise a tabs block holding one empty tab "Nota 1" / "Notiz 1", so that the name is stored (`DEFAULT_TAB_NAME` stays `Note 1`: only that name is written as plain text).

### Reopen Closed Tab (session only)

Tab > Reopen Closed Tab (`menu.tab.reopen`, Ctrl+Shift+T, command `ReopenClosedTab` of the palette table) brings back the last tab closed in this session (`features::tabs::closed`, `tab_ops::close_and_remember` / `reopen_closed_tab`).

- Every tab closed by `close_tab_at` (close box, Tab > Close Tab, Ctrl+W, right click > Close Tab), empty or not, is pushed with its name, colour, text and index. The stack holds `CLOSED_TABS_MAX` = 10 entries; past that the oldest is dropped. The text is moved, not copied, into a `Zeroizing<String>` (`tab_ops::take_closed_tab`, which also wipes what stays in the removed `Tab`, its last-saved text included, since `Tab` is not wiped on drop); an entry (`ClosedTab`, `ZeroizeOnDrop`) is wiped when it leaves the stack. Its `Debug` shows neither the name nor the text.
- Reopening takes the most recent entry: the editor text is first stored in the active tab (strict read, `switch_editor_tab`); a text that cannot be read (lone surrogate) changes nothing and keeps the entry (`tell_unreadable`). The tab is inserted at `min(index, number of tabs)` (its former place, or the end), becomes active and its text is loaded with an empty undo history: reopening is not an undoable edit. The note is marked modified. `saved_content` of the reopened tab is empty (Compare with Last Save shows every line as added, as for an imported tab).
- No entry: `inform(tab.reopen.title, tab.reopen.none)`; the menu item is greyed while the stack is empty (built disabled; after every push, reopen, refused reopen and wipe, `refresh_reopen_menu` gives the item the value of `tab_ops::reopen_menu_enabled`). `MAX_TABS` (20) tabs open: `inform(tab.limit.title, tab.limit.msg)`, the entry stays.
- Memory only, no format change: the stack is never part of the payload, of the session state nor of a `.lnbak`. It is wiped (`wipe_closed_tabs` through `tab_ops::wipe_closed`, `try_borrow_mut`, deferred to the next tick when borrowed) at a lock and at the end of the Windows session (`wipe_plaintext_stores`), when a backup or another exe is imported (`apply_backup`) and when LockNote closes (close flow `wipe`). An unlock does not bring it back.
- Logs: `INFO tabs: closed tab kept for reopening index= closed_tabs=`, `INFO tabs: closed tab reopened index= closed_tabs=`, `INFO tabs: reopen refused reason=nothing_closed|max_tabs`, `INFO tabs: closed tabs wiped count=`; never a name or a text.
- Ctrl+Shift+T was free. The configurable save shortcut is tested first in `handle_shortcut`, as for every other shortcut: set to Ctrl+Shift+T, it saves. The global hotkey (`RegisterHotKey`, Ctrl+Shift+L by default) is taken by Windows before the window sees the key: set to Ctrl+Shift+T, it wins too. Neither setting is refused.

### Legacy / Backward Compatibility

- Input with no `[LOCKNOTE_TABS]` header → single tab named "Note 1"
- Null input → single empty tab named "Note 1"
- Writing: the default single tab (`Note 1`, no color) is saved as plain text without the block, unless the reading chain could take that text for a block (a lone `\r` counts as a line boundary in that decision); it is then saved in the block, escaped (§5, *Default single tab*)
- Public edition extracts first tab only when reading Pro-formatted data

---

## 8. Vault System

### Data Model: SecretEntry

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| Name | string | — | Secret identifier (e.g., "Gmail") |
| Value | string | — | Secret value (password, API key, etc.) |
| Category | string | "General" | Organization category |
| Previous | string, optional | none | The value before the last change of value (one kept). A secret: wiped on drop (`ZeroizeOnDrop`), never logged, shown or copied only on an explicit action (2.3) |
| Modified | Unix seconds UTC, optional | none ("unknown") | When the value last changed: creation, edit of the value, generated SSH key, restore (2.3) |

### Predefined Categories

General, Email, Cloud, Finance, API Keys, Passwords, Crypto

### Serialization Format

```
[LOCKNOTE_VAULT]
[SECRET:Gmail:Email]
mypassword123
[/SECRET]
[SECRET:AWS Key:Cloud]
AKIA1234567890EXAMPLE
[/SECRET]
[/LOCKNOTE_VAULT]
```

- Category is optional: `[SECRET:Token]` → category = "General"
- The header ends at the **last** `]` of its line and the category follows the last `:` (when it is a known category), so a name may hold `]`, `[` and `:` (2.5; before, the first `]` ended the header: `a]b` in `Work` was read back as `a` in General, and a downgrade still reads it so). A name never holds a line break or NUL, a category is never empty (`[SECRET:n:]` reads back as the name `n:` in General) and never holds a character of `categories::FORBIDDEN_CHARS` (`vault::check_entry`, applied to a `.lnbak` import; the dialogs check more).
- Multi-line values are supported (SSH keys, PEM certs, JSON)
- A value is read back byte for byte: the lines between the header and `[/SECRET]`, each unescaped on its own, joined by `\n` (`unescape_lines`). The writer ends every non-empty value with exactly one line break before `[/SECRET]` (the escaped text ends with one more when the value ends with `\n`), which is not part of the value; an empty value has no line. The format written is the one of 2.0.0. Before 2.5 the reader dropped the empty lines opening a value and one line break ending it (`a\n` was read back `a`, `\na` as `a`); a downgrade still does (test `reader_2_2_0_keeps_every_secret_and_ignores_the_history`), and a value that already lost them is not recovered.
- Reading bounds a value at 1 MiB (`MAX_SECRET_VALUE`), measured on the value as read, not on its escaped form (each line starting with `\x00` counts one byte less). Over that bound, the secret is dropped, reading stops there and the secrets after it are not read (`WARN vault: an unterminated secret over ... dropped kept=<n>`); this is the guard for a `[SECRET:…]` without its `[/SECRET]`. Nothing bounds a value when it is written. 2.2.0 measured the escaped form: a value of up to 1 MiB made mostly of lines starting with `\x00` can take up to half as much again on disk, and 2.2.0 then drops that secret and the ones after it.

**Value history (2.3).** Right after the `[/SECRET]` line of a secret, two optional parts, in this order, written only when known (a secret without history is written exactly as by 2.2.0):

```
[SECRET:Gmail:Email]
new password
[/SECRET]
[SECRET_MODIFIED:1764328000]
[SECRET_PREVIOUS]
old password
[/SECRET_PREVIOUS]
```

- `[SECRET_MODIFIED:<n>]`: `n` = Unix seconds UTC of the last change of value. Not a number (or out of `u64`): the date is unknown (`WARN vault: modified date unreadable`), the secret is kept.
- `[SECRET_PREVIOUS]` … `[/SECRET_PREVIOUS]`: the previous value, escaped like a value (§5) and read like one (byte for byte). Empty block = an empty previous value (not "none").
- Reading: these lines count only between secrets, and belong to the secret closed by the `[/SECRET]` just before (until the next `[SECRET:`). Inside a secret they are value text: 2.2.0 did not reserve them, so a value it wrote may hold them. Stray history lines (no secret before) are ignored. A previous-value block without its end line keeps what was read (as an unclosed secret); over 1 MiB (measured on the text as read, like a value: each line starting with `\x00` counts one byte less), reading stops like for a value (`WARN vault: previous value over the bound`): the secrets before it are kept, without that previous value, and the secrets after it are not read (test `previous_over_the_bound_stops_reading`).
- What changes it (`SecretEntry::edited`, `restored`, `without_previous`): a new value (Edit, the generator's **Use** in the Edit dialog) moves the current value to the previous one and dates the change; Add and SSH key generation date the new secret (no previous value); a rename or a category change alone (Edit, drag & drop, category rename or delete) keeps both; Restore swaps value and previous value and dates the change; Clear drops the previous value and keeps the date. An unreadable clock (before 1970) leaves the date unknown (`WARN vault: system clock before 1970`), never the old date.

### Escaping

Same rule and same list as tabs (§5, *Reserved markers, escaping and block recognition*): a line of a secret's value that starts with any reserved marker of the payload gets a null-byte prefix.

| Line of the value starts with | Written as |
|---------|---------|
| `[SECRET:` | `\x00[SECRET:` |
| `[/SECRET]` | `\x00[/SECRET]` |
| `[LOCKNOTE_VAULT]`, `[/LOCKNOTE_VAULT]` | `\x00[LOCKNOTE_VAULT]`, `\x00[/LOCKNOTE_VAULT]` |
| any other reserved marker (tabs, history, attachments, session state) | `\x00` + the line |
| `\x00` | `\x00` + the line |

Versions up to 1.2.23 only escaped the vault's own markers: a value holding a `[LOCKNOTE_ATTACHMENTS]` line lost what followed, and the secrets after it.

The `[LOCKNOTE_VAULT]` header is recognized only as a whole line of its own (§5).

### Downgrade to 2.2.0 (value history)

The history parts sit between secrets, where the vault reader of 2.2.0 (and older) reads nothing, and every line of a previous value that could be taken for a marker by that reader is escaped. So 2.2.0 reads every secret (name, value, category) exactly and ignores the dates and previous values (`reader_2_2_0_keeps_every_secret_and_ignores_the_history`, a frozen copy of the 2.2.0 reader). Saved again by 2.2.0, the note no longer holds them. The full backup behaves the same: 2.2.0 ignores the `modified_unix` and `previous` fields of a vault entry (contract point 3 of §10d) and imports the secrets whole (`reader_2_2_0_of_a_backup_keeps_every_secret`, and on the frozen file `v1_vault_history.lnbak`). Nothing else of the note is touched. To keep the history across a downgrade, export a full backup first and import it again into 2.3 or later.

### Combination with Tabs

`SecretStore.Combine(tabData, secrets)` appends the vault block after the tab block:

```
[LOCKNOTE_TABS]...[/LOCKNOTE_TABS]
[LOCKNOTE_VAULT]...[/LOCKNOTE_VAULT]
```

If no secrets, only tab data is returned.

### UI Behavior (VaultPanel)

(Rewritten for issue 048; the former card layout described the C# edition.)

- **Tree, one level** (`nwg::TreeView`, `src/ui/vault_panel.rs`): every category of the user's list is always listed, even empty, sorted by name (`CompareStringEx`); each secret is a leaf under its category
- **Search field** above the tree (`vault_panel::filter_groups`): filters as you type on the secret **name** only, anywhere in it, ignoring case and accents (`FindNLSStringEx`). Never the value (typing a password must not show which entry holds it), nor the category name. Empty (or spaces only): the whole tree, empty categories included; otherwise only the matching secrets and their categories. The selected secret stays selected when it still matches, without being copied again. A secret just added or edited that the search would hide clears the search (`search_hides`), so it shows selected. Also cleared when the category list changes (a new or renamed category holds no match and would not show), on backup import (the imported vault shows whole) and on lock. A failed comparison shows the tree error line, never a silently empty tree
- **Categories are editable** (issue 052, right click in the tree): *New category…* everywhere, *Rename…* / *Delete* on a category node. Names: 1–40 characters, no `: [ ]` or line break, unique ignoring case and accents, 50 categories max. **General** is the fallback: it always exists and can be neither renamed nor deleted; deleting a category moves its secrets to General after confirmation; renaming moves them to the new name. The 7 defaults (General, Email, Cloud, Finance, API Keys, Passwords, Crypto, in English) are only the starting list. An empty saved list means these English defaults, in every language: an existing note that never changed its list keeps them (its secrets are stored under these names). A failed locale comparison of two names shows `vault.cat.err.compare` (in words, nothing changed); the Windows call and its code stay in the `ERROR vault: category refused` log. A new note created in French, Spanish or German stores the translated list instead (`categories::new_note_list`, keys `vault.default_cat.*`, issue #34): General stays "General" in every language (fixed fallback name of the data format: secrets without a category, imports), then e.g. E-mail, Cloud, Finances, Clés API, Mots de passe, Crypto; a new note in English stores no list (as before). The "SSH Keys" category added by an SSH key import stays in English (found again by that name at the next import)
- **Storage**: the list is saved in the settings block as repeated `vault_category=<name>` keys (absent = the 7 defaults). A secret keeps `[SECRET:Name:Category]`; on load a category is accepted only if it is in the list. Downgrade note: v1.2.14 and older only know the 7 defaults and read `[SECRET:Gmail:Perso]` as name `Gmail:Perso` in General (values are not lost); since #34 this also applies to a new note created in French, Spanish or German, which stores its translated list
- **Leaf label = secret name only.** A value never goes into the tree (no tooltip, UI Automation or control-heap exposure)
- **Sort**: names compared with `CompareStringEx` (user locale, case- and accent-insensitive), ties kept in storage order. Display only: the stored order and the saved payload are unchanged (compatible with v1.2.14)
- **Always expanded**: the tree is rebuilt fully expanded after load, unlock, Add, Edit and Delete; the expanded state is not saved
- **Buttons** (below the tree): Add always enabled; Edit, Delete, Copy, Reveal enabled only when a secret (leaf) is selected
- **Show as QR code…** (issue 031): in the right-click menu, after a separator, only on a secret (leaf): its value as a plain-text QR code, see 9a
- **Selecting a secret copies its value** (clipboard guard applies); selecting a category copies nothing. The Copy button does the same on demand. Double-click and F2 do nothing (`TVS_EDITLABELS` removed). Reverses decision (t) of issue 048 (user request, 2026-10-02)
- **"Copied" indicator**: after a copy, a line under the tree reads "Copied: <name>" (i18n `vault.copied.named`, name only, never the value) for 2 seconds, then clears
- **Open at launch**: the panel is opened when the app starts (not remembered; close with Ctrl+B or the toolbar button)
- **Edit/New dialog**: the value is masked on one line; "Show" switches to a multi-line field (the whole value, all lines) and a Copy button copies the value from either view (clipboard guard applies, kept out of Win+V history)
- **Drag & drop** (issue 053): drag a secret onto a category, or onto another secret, to move it to that category; the target is highlighted while dragging. Categories are not draggable. Dropping on nothing or on the same category, Escape, or losing the mouse capture changes nothing
- **Reveal**: the value is shown for 5 seconds in a read-only field under the tree, then cleared and hidden (also on Add/Edit/Delete, panel close and lock)
- **History line** (2.3): under the tree, for the selected secret, "Value changed: <date>" in local time (`SystemTimeToTzSpecificLocalTime`, daylight saving rule of that date; if the conversion fails, the UTC date followed by "UTC", logged `WARN vault: local date unavailable`) or "Value changed: unknown", followed by "· previous value kept" when there is one (`vault_panel::history_text`). Never a value. Emptied on lock
- **Previous value** (2.3), right click on a secret, greyed when it has none: *Reveal previous value* (5 seconds in the reveal field, like Reveal), *Copy previous value* (clipboard guard armed, kept out of Win+V history, "Previous value copied: <name>"), *Restore previous value…* and *Clear previous value…* (Yes/No confirmation naming the secret, then applied only if no lock happened meanwhile and the secret is still the one asked about, otherwise `vault.edit.gone`; `previous_flow`, sequence tests with a fake). Logs: `INFO vault: previous value revealed|copied index=`, `INFO vault: previous value action=Restore|Clear outcome= index=`; never a value or a name
- **Lock**: the reveal field is cleared, secrets are dropped (zeroized) and the tree emptied; unlock reloads them
- **Error**: if the tree cannot be built (unknown category, comparison failure) a single translated node `vault.tree.error` is shown, never an empty tree
- Leaf lParam = storage index + 1; categories carry 0. No tree item handle is kept across rebuilds

### Vault audit (Unreleased)

Tools > Vault Audit... (and its command palette row): a read-only window listing the secrets that share a value, the weak ones and the passwords unchanged for more than a year. Pure checks in `features/vault/audit.rs`, window `ui/dialogs/vault_audit.rs`, flow `ui/editor/vault_audit_ops.rs` (`AuditSteps`, sequence tests with a fake).

- **Offline**: everything runs on this computer, nothing is sent, no dependency added. No breach list is consulted
- **No value leaves the vault**: the report is made by `VaultPanel::audit` on the panel's own borrow and holds the index, name and category of each secret flagged and the rules broken, never a value. Duplicates are found by sorting the indexes on the borrowed values and comparing them in place (no copy, no digest); the working copies the weak rules make of a value (its characters, its lower-case form, character by character) are held in `Zeroizing` and allocated once at their final size (`working_chars`, `working_lower`: no grown and freed copy of a secret; `working_copies_are_allocated_once_at_their_final_size`). The window never reads a secret. Logs: counts only (`vault_audit: report total= duplicate_groups= duplicates= weak= skipped= old=`)
- **Duplicates**: the same value, exactly (case and spaces count, no Unicode normalisation), as at least one other secret; empty values excepted. Groups ordered by their first secret, members in storage order. Values not checked for strength (below) are still compared: the same key stored twice is reported
- **Not checked for strength** ("not a password", listed apart with the reason): an empty value; a value on several lines (`\n` or `\r`); an SSH key (a single line starting with `-----BEGIN ` and holding `PRIVATE KEY-----`, or an OpenSSH public key line `ssh-ed25519 `, `ssh-rsa `, `ssh-dss `, `ecdsa-sha2-`, `sk-...`); an `otpauth://` link (ASCII case ignored); any value of the category `SSH Keys` (`ssh_keys::VAULT_CATEGORY`, where Tools > SSH Keys stores keys). Decided on the content, not on the category name alone, because categories are the user's own and translated. TOTP seeds of the TOTP manager live in their own block and are not audited
- **Weak** (every rule broken is listed, in this order): fewer than 12 characters (`MIN_LENGTH`, Unicode characters, not bytes); one kind of character only (lower case, upper case, digits, other; Unicode classes `char::is_lowercase` / `is_uppercase` / `is_numeric`); the whole value a sequence of 3+ characters going up or down by one code point (case ignored: `abcdef`, `987654`); the whole value one shorter unit repeated (`aaaa`, `abab`); a password of the built-in `COMMON` list (35 entries, lower case: password, azerty, qwerty, 123456, motdepasse, passwort, contraseña...), alone, followed by characters that are not letters (`Password123!`), or followed by characters that are neither letters nor digits (`123456!!`, `abc123!`); something in front (`!password`) is not looked for
- **Old** (needs the date of change kept with each secret, `[SECRET_MODIFIED:]` in "Serialization Format" above): a value checked for strength (not one of the "not a password" above) whose date of change is more than `OLD_AFTER_SECS` (365 days) before now (`audit_at(secrets, now)`, `is_old`; now from `vault_now`, which logs an unreadable clock). No date (a secret saved before dates were kept), no clock, or a date in the future: not old, no age is guessed. Listed with its age in whole days (`audit.old.age`), never its date. A weak password can be listed both as weak and as old
- **Window**: summary line (`audit.summary.empty` / `.clean` / `.found`, followed by `audit.summary.old` when some passwords are old), then sections `audit.section.duplicates` (one `audit.group` heading per group), `audit.section.weak`, `audit.section.old`, `audit.section.skipped`; a row is `audit.row` ("name (category)", filled in one pass: a name holding `{category}` is shown as it is) followed by its reasons. Open in vault, Enter or a double click on a secret's row opens the vault panel with it selected (search cleared if it would hide it), or with its name searched if the vault changed meanwhile (`open_vault_on_secret`, shared with Search All Tabs). A heading row opens nothing. Modal (main window disabled), refused while locked or under the curtain; a lock closes the window like Close (WM_CLOSE, no choice) and a choice made before a lock is dropped (`still_valid(epoch)`, and the input blocked: the curtain up before the epoch moves)
- **No data format change**: nothing is stored; the report is rebuilt each time the window opens

---

## 8a. Prompts

Issue 058. Feature flag: `prompts` (in `pro`). Modules: `src/features/prompts/mod.rs` (block), `src/ui/prompts_panel.rs` (state, pure helpers), `src/ui/editor/prompts_ops.rs` (panel actions), `src/ui/dialogs/prompt_edit.rs` (Add / Edit dialog).

### Data Model: PromptEntry

| Field | Type | Description |
|-------|------|-------------|
| name | string | Shown in the list; no line break or NUL |
| text | string | The prompt (several lines); wiped on drop (`ZeroizeOnDrop`), at most 1 MiB (`MAX_PROMPT_TEXT`) |
| category | string | Free text (no list, unlike the vault); no `:`, line break or NUL |

### Serialization Format

```
[LOCKNOTE_PROMPTS]
[PROMPT:Summarize:Writing]
Summarize this text
in three points
[/PROMPT]
[/LOCKNOTE_PROMPTS]
```

- Written right after the tabs, before the vault (§5); no block when there is no prompt.
- The category is what follows the **last** `:` of the header line, the name what precedes it (the vault reads `[SECRET:Name:Category]` the same way). So a name may hold `:` (`host:port review`) and `]`; a category with `:` is refused before it is written (dialog, and `Corrupt` at import). A header without `:` (never written) is a name in `General`.
- Escaping: same rule and same list as tabs and vault values (§5). The text is read back byte for byte, leading empty lines and final line breaks included (like the vault since 2.5).
- Recognition: the block is read only when it ends the text left once the vault is removed: last `[LOCKNOTE_PROMPTS]` line, first `[/LOCKNOTE_PROMPTS]` line after it, only whitespace after that (§5, the rule of the session block). A header without its footer, or a block followed by other text, is no block: those lines stay tab text, nothing is dropped.
- Reader bound: inside a block, a prompt without `[/PROMPT]` ends at the footer; one over 2 MiB of escaped text is dropped and reading stops (`WARN prompts:` log); the prompts read before are kept.

### Downgrade to 1.2.24 (decision of issue 058)

1.2.24 does not know the block. Its tabs, vault, attachments and session state stay intact in every case (`downgrade_*` tests in `features::payload`); **the prompts are not reliably kept in any case**:
- **Single default tab** (plain text): its reader hands the prompts block to the tab as text, but 1.2.24 puts that text in the edit control as it is, and the `\x00` of the first escaped line (a prompt line starting with a marker or with `\x00`) ends the text there (`WM_SETTEXT`). What 1.2.24 shows, and saves, is cut at that point.
- **Tabs block** (several tabs, a renamed or coloured tab): 1.2.24 stops reading at `[/LOCKNOTE_TABS]`, so it does not show the prompts, and a save by 1.2.24 drops them.

Rule: once prompts are saved, do not go back to 1.2.24. If a downgrade is needed anyway, export a full backup first: the `.lnbak` keeps the prompts for a later import by this version (1.2.24 itself ignores the `prompts` field when it imports the file, contract point 9 below).

### UI Behavior (PromptsPanel)

- **Toolbar button** "Prompts" (left-most, 60 px), badge = number of prompts, accent when the panel is open; **Tools > Prompts** menu item (access key R in English, French and German, P in Spanish: free in each Tools menu), checked while open. One side panel at a time (`close_other_panels("prompts")`); default width 320 px, resizable (`prompts_panel_width`, see **Side panel width**)
- **Search** field on top: filters on the name and the text, ignoring case and accents for the user's locale (`FindNLSStringEx`, `LINGUISTIC_IGNORECASE | LINGUISTIC_IGNOREDIACRITIC`, the flags of the vault sort); empty = every prompt. The status line shows "N prompt(s)" or "shown of total"; when the locale comparison fails it shows `prompts.list.error` with the cause in words (`PromptsListError::status_text`), the Windows detail stays in the `WARN prompts:` log
- **List**: one row per prompt, "Category · Name", sorted by category then name (`CompareStringEx`, same flags), storage order for ties. Display only: the stored order is unchanged
- **Preview**: read-only multi-line field with the text of the selected prompt
- **Buttons**: Add always; Edit, Delete, Copy when a prompt is selected. **A click** on a row = Copy (also on the row already selected; a click below the last row copies nothing). Moving the selection with the keyboard only updates the preview
- **Copy**: the text goes to the clipboard with `\r\n` line ends (`CF_UNICODETEXT`); "Copied: <name>" in the status line. A prompt is not a secret: the clipboard guard is not armed (no automatic clearing) and the copy is not hidden from the clipboard history
- **Add / Edit dialog**: Name (required), Category (text field, with a list of the categories in use, translated "General" first; choosing one fills the field), Text (multi-line: Enter adds a line, Tab adds a tab, Ctrl+Tab leaves the field). A typed or changed text is stored with `\n` line ends; Edit then OK on an untouched text keeps it byte for byte. Explicit errors: empty name, category or text, `:` in the category, text over 1 MiB; nothing is filled in silently
- **Delete** asks for confirmation (name shown)
- **After a modal** (Edit dialog, Delete confirmation): the change applies only if the prompt is still the one the modal was opened on (an import may have replaced the list meanwhile); otherwise nothing changes, a message says so, `INFO prompts: edit|delete dropped`. The vault's Edit follows the same rule (`vault.edit.gone`)
- **Lock**: prompts dropped (zeroized), list, preview and search emptied; unlock reloads them from disk. A dialog left open across a lock changes nothing (issue 049 rule)
- **Theme**: frame handler for `WM_CTLCOLOREDIT/LISTBOX/STATIC` and `WM_ERASEBKGND`, palette read on every message (live theme switch included)
- **Logs**: `INFO prompts: add|edit|delete|copy count=N`; never a prompt text

---

## 8b. Attachments System

### Data Model: Attachment

| Field | Type | Description |
|-------|------|-------------|
| name | String | Original file name (e.g., "rapport.pdf") |
| data | Vec\<u8\> | Raw binary content |
| sha256 | String | SHA-256 hash of data, hex-encoded (64 chars) |

### Serialization Format

```
[LOCKNOTE_ATTACHMENTS]
[FILE:rapport.pdf|size:245760|sha256:abc123...]
<base64 content, split into 76-char lines>
[/FILE]
[FILE:photo.jpg|size:102400|sha256:def456...]
<base64 content>
[/FILE]
[/LOCKNOTE_ATTACHMENTS]
```

### Escaping

The block holds no user text: the content is base64, which cannot form a marker. The shared escaping of §5 is still applied to it. What matters here is the other direction: the `[LOCKNOTE_ATTACHMENTS]` header is recognized only as a whole line of its own, and the text of a tab or of a vault value that holds such a line is written escaped (`\x00[LOCKNOTE_ATTACHMENTS]`), so it is never taken for this block.

### Size Limits

| Limit | Default | Range |
|-------|---------|-------|
| Per file | 10 MB | 1–50 MB |
| Total | 50 MB | 10–200 MB |

Configurable via settings keys `max_attachment_size_mb` and `max_total_attachments_mb`.

Base64 encoding adds ~33% overhead, partially compensated by GZip compression.

**Write cap.** `check_limits` (the attach flow, before the file is read) also refuses an attachment when the attachments, once in base64 (`encoded_len`: 4 characters per started group of 3 bytes, summed over the attachments and the new one), would exceed `compression::MAX_WRITE_PLAINTEXT_BYTES` (256 MiB): `AttachmentError::NoteTooLarge { encoded, max }`, message `attach.error.notetoolarge`, log `WARN attach: refused reason=note_too_large`, nothing added. That sum is a lower bound of what the attachments take in the note, so an attachment refused could never be saved; one accepted can still make the save refused when the text, the vault and the rest take the note over the cap (the save then says so). The total setting (up to 200 MB) cannot be reached in full: about 192 MiB of files fill the write cap.

### SHA-256 Verification

- Hash is computed at attachment creation (`Attachment::new`)
- Hash is verified at deserialization — corrupted files are silently skipped
- Hash is verified before extraction — user is warned if mismatch

### UI Behavior (AttachmentsPanel)

- Toggle: `Tools > Attachments`, `Ctrl+J`, or **📎 button in the menu bar**
- Right-side panel (280 px wide by default, resizable: see **Side panel width**), can coexist with Vault panel
- Positioned below the tab bar to avoid overlap
- ListBox showing "filename (size)" for each attachment
- Buttons: Add, Open, Save, Del
- Status label: "N file(s), total size"
- **Add**: file dialog, check limits, add to list
- **Open**: save dialog (pre-filled filename + extension filter via `GetSaveFileNameW`), write to chosen path, open with ShellExecuteW
- **Save**: save dialog (pre-filled filename + extension filter), write to chosen path
- **Del**: confirmation dialog, remove from list
- **Double-click** on list item: same as Open
- Panel follows dark/light theme (via `WM_ERASEBKGND` + `WM_CTLCOLORLISTBOX` handlers)

### Source Files

| File | Purpose |
|------|---------|
| `src/features/attachments/mod.rs` | Parse, serialize, combine, check_limits, Attachment struct |
| `src/ui/attachments_panel.rs` | AttachmentsPanel state, format_entry, status_text |
| `src/ui/editor/` | UI controls, event handlers, pipeline integration (see "Editor module layout") |
| `src/settings/mod.rs` | max_attachment_size_mb, max_total_attachments_mb |

### Editor module layout

`src/ui/editor/` is one Rust module: `mod.rs` holds the `EditorForm` struct and `run`, and every other file adds an `impl EditorForm` block for one feature. Private fields stay reachable (a child module sees its parent's private items); a method used from another file is `pub(super)`. New behavior goes in the file of its feature, not in `mod.rs`.

| File | Holds |
|---|---|
| `mod.rs` | `EditorForm` struct, `run`, the module list |
| `build.rs`, `events.rs` | control construction (`build`), event wiring (`bind_events`) |
| `content.rs` | content get/set (strict and display readers, `tell_unreadable`), modified flag, status bar, line-number gutter |
| `../editor_text.rs` | reading the editor text without nwg's decoding: `read_strict`, `read_display`, `EditorTextError` (also used by `dialogs/find_replace.rs`) |
| `surface.rs` | editor surface: line spacing, current-line band, dark scrollbars (subclass of the RichEdit) |
| `toolbar.rs` | tab-strip buttons (Lock, Attach, TOTP, Vault, Prompts): state colours, padlock glyph, hover tracking, tooltips |
| `panel_grip.rs` | resize grip of the side panels: grip window, mouse drag (geometry in `ui/side_panel.rs`) |
| `tab_paint.rs`, `layout.rs` | tab bar painting, control layout |
| `file_ops.rs` | save, plain-text export |
| `backup_ops.rs` | full backups, import, restore, safety backups and their window |
| `stego_ops.rs`, `print_ops.rs`, `prefs_ops.rs` | steganography, printing, password / preferences / security |
| `edit_ops.rs` | view, edit, search/replace, go to line |
| `help_ops.rs` | updates, about, tray |
| `vault_ops.rs`, `ssh_ops.rs`, `attach_ops.rs`, `prompts_ops.rs` | vault, SSH keys, attachments and TOTP panels, prompts panel |
| `highlight.rs`, `close_flow.rs`, `tab_ops.rs` | occurrence highlighting, window state and close, tab operations |
| `lock_ops.rs`, `lock_overlay.rs` | auto-lock, lock overlay methods and its window procedure (the look is `ui/lock_card.rs`, shared with `dialogs/unlock.rs`) |
| `system_lock.rs` | lock when Windows locks or sleeps: session notification registration, the events handed to `lock_flow::on_system_lock` (§13) |
| `runtime_ops.rs` | auto-save, clipboard guard, global hotkey |
| `helpers.rs` | free helpers: fonts, dates, placement, UTF-16 offsets, search, file sniffing |
| `indent.rs`, `lists.rs` | block indent / outdent (Tab, Shift+Tab), numbered lists and checkboxes (Enter, Ctrl+Enter) |
| `line_ops.rs`, `case_ops.rs` | Alt+Up/Down and Edit > Lines, Edit > Convert Case |
| `palette_ops.rs`, `search_all_ops.rs` | command palette, Search All Tabs |
| `vault_audit_ops.rs` | Tools > Vault Audit (`AuditSteps`, report from the vault panel) |
| `heading_flow.rs`, `compare_flow.rs` | Go to Heading, Compare with Last Save |
| `markdown_preview.rs` | View > Markdown Preview: toggle flow (`PreviewSteps`), the read-only preview RichEdit and its formatting (renderer in `features/markdown.rs`) |
| `zoom.rs` | zoom and live editor font |
| `tom.rs` | RichEdit Text Object Model (`EM_GETOLEINTERFACE` -> `ITextDocument`): `without_undo`, `resume_undo`, `selection_ends` |
| `undo_watch.rs` | Undo history left suspended by a presentation change: `UndoError`, the `UndoHistory` state, one `editor.undo_stuck` alert from the highlight tick |
| `tests.rs` | unit tests; `all_source()` (test only) joins the module's files for tests that check the code as text |
| `live_rich_edit.rs` | test only: `guard()`, held by every test that keeps a live RichEdit, so that one test thread at a time uses RichEdit (observed, undocumented: several at once crashed the test binary in `gdi32full`); a test reads the sources and checks that every RichEdit a test creates, test-only files included, is guarded |

### Feature Flag

`attachments` in `Cargo.toml`, included in `pro` feature set.

---

## 9. TOTP / 2FA

### Algorithm (RFC 6238 / RFC 4226)

| Parameter | Value |
|-----------|-------|
| Hash | HMAC-SHA1 |
| Period | 30 seconds |
| Digits | 6 |
| Secret length | 20 bytes (160 bits) |
| Encoding | Base32 (RFC 4648) |

### Code Generation

```
1. counter = floor(unix_timestamp / 30)
2. counter_bytes = counter as big-endian 8-byte integer
3. hash = HMAC-SHA1(secret, counter_bytes)
4. offset = hash[19] & 0x0F
5. code = ((hash[offset] & 0x7F) << 24
         | hash[offset+1] << 16
         | hash[offset+2] << 8
         | hash[offset+3]) % 1_000_000
6. return zero-padded 6-digit string
```

### Verification

- Tolerance: ±1 counter step (checks current, previous, and next period)
- Returns true if any of the 3 codes match

### Base32

- Alphabet: `ABCDEFGHIJKLMNOPQRSTUVWXYZ234567`
- Decoding accepts lowercase and padding (`=`)
- Empty input → empty output

### OtpAuth URI

```
otpauth://totp/{label}?secret={BASE32}&issuer={issuer}
```

- Label may include issuer prefix: `Issuer:user@example.com`
- Only `totp` type supported (not `hotp`)

### TotpEntry Serialization

Stored in settings as `totp_entry=Name|BASE32SECRET` (one line per entry).

### TOTP UI

- **Toolbar** in editor: lock icon 🔑 + dropdown (entries) + progress bar (30s countdown) + seconds label
- Dropdown displays: `"Name — ABC DEF"` (code split into two 3-digit groups)
- Progress bar: red text when ≤5 seconds remaining
- Selecting entry auto-copies code to clipboard (triggers clipboard guard)
- Buttons: + (add entry), − (remove selected entry)
- Side panel (`ui/totp_panel.rs`): Copy Code, Add Key, Remove, **QR** (issue 031, `totp.qr`): the selected key as an `otpauth://` QR code, see 9a; no selection shows `totp.select_first`. The QR button sits on the row of the other three when the panel is wide enough, else alone on a second row below them (`qr_flow::totp_qr_button`, the list is 30 px shorter): a panel shrunk to `MIN_PANEL_W` (220) would clip it

### TOTP Setup Dialog

- Generates random 20-byte secret if none provided
- Displays: Base32 secret, otpauth URI, test code input
- Copy button for Base32 secret
- **Verify before confirm**: user must enter a valid code before the Confirm button enables
- Tolerance ±1 for verification
- **Add Key of the TOTP panel** (`TotpSetupDialog::show_add_key`, issue #23): the secret field is editable and starts empty (pass 2: a pre-filled secret turned a paste without select-all into a longer valid secret, and a forgotten paste stored a random one), label `totp.add.secret`, placeholder `totp.add.secret_hint`; **Generate** (`totp.add.generate`) fills it with `generate_secret()`. `totp::parse_secret_input` accepts Base32 (whitespace, lowercase, trailing `=` accepted; stored uppercase without them) or an `otpauth://totp/` link (scheme case-insensitive, `secret` percent-decoded on bytes and refused when the result is not UTF-8; label and issuer decoded the same way, never by `str` offsets); it refuses, with `SecretInputError`: `Empty`, `InvalidBase32` (outside the RFC 4648 alphabet, or no byte), `InvalidLength` (unpadded length of 8k+1, 8k+3 or 8k+6 characters, which no byte count gives: a cut or doubled paste), `TooShort` (under `MIN_SECRET_BYTES` = 10 bytes, 80 bits), `DoubledPaste` (an `otpauth://` link pasted twice; Base32 alone is not checked, since a real secret can have two equal halves, RFC 6238's own does), `DuplicateParameter` (the same parameter twice, two `secret=` included: never last-wins; parameters are compared once percent-decoded), `NotTotpUri` (`otpauth://hotp/`...), `UriWithoutSecret`, `UnsupportedParameters` (`algorithm` other than SHA1, `digits` other than 6, `period` other than 30: `generate_code` would produce codes the site never accepts). The URI field follows the typed secret (empty while invalid). Confirm is enabled from the start (an empty field is refused with `totp.secret.err.empty`) and stores the parsed secret; a refused secret shows its reason (`totp.secret.err.*`, logged `WARN totp: pasted secret refused`) and nothing is stored. Verify is optional in this mode (the site waits for LockNote's code, there is no other authenticator to compare with). The label typed in the URI is not used: the entry keeps the name typed before. The unlock 2FA setup (`show`) is unchanged

### 2FA for App Unlock

When `totp_2fa` is enabled:
- After correct master password, a TOTP code prompt appears
- Uses `totp_2fa_secret` as the shared secret
- Must verify before access is granted

---

## 9a. Show as QR code

Issue 031, v1 scope. There is no LockNote on mobile, so the encrypted `locknote://` payload of the issue (and its password, multi-part codes, PNG export) is not built: a phone could not read it. v1 shows a code any standard scanner reads.

**What is encoded.**

| Source | Entry point | Text encoded |
|--------|-------------|--------------|
| TOTP entry | TOTP panel, **QR** button (selected entry) | `otpauth://totp/{name}?secret={KEY}` (`qr_export::totp_uri`, built by `totp::build_uri`, no `issuer`: LockNote stores none). The stored key gets a QR code exactly when LockNote itself generates codes for it: `totp::base32_decode` reads it (no whitespace, at least one decoded byte) and it has no `=` other than trailing padding; it is then written uppercased, trailing `=` removed. Otherwise `InvalidTotpSecret` (keys entered through the Add dialog are already normalised this way). A name that is empty or spaces gives `EmptyTotpLabel`. The name is percent-encoded as `build_uri` does (`:` kept: `Issuer:account` keeps its meaning) |
| Vault secret | Vault tree, right click on a secret > **Show as QR code…** (`vault.menu.qr`) | The value, as it is: its UTF-8 bytes in a single byte-mode segment, no ECI header (most scanners read UTF-8; an old one may show a non-ASCII character as Latin-1) |

**Matrix** (`features/qr_export`, crate `qrcode` 0.15 without default features: no image crate). Every text is one byte-mode segment (`qrcode::bits::Bits::push_byte_data` + `QrCode::with_bits`), never the crate's automatic mode choice: it puts some UTF-8 sequences (hiragana, Cyrillic) in Kanji segments, which a phone reads as Shift-JIS. Error correction M; smallest version that holds the text (`byte_mode_version`, from the length: 4 + 8 or 16 + 8 × bytes bits); refused above `MAX_VERSION` = 20 (97 × 97 modules) with `TooLong`: `MAX_BYTES` = 666 bytes is the limit for every text, digits included. A larger code is refused, never shrunk below 3 pixels per module. Empty text: `Empty`. The modules are kept in a `Zeroizing<Vec<u8>>` (`QrMatrix`, `Debug` shows only width and version); the encoder's own module buffer is overwritten (volatile writes) once copied. Best effort: the crate's intermediate buffers (`Bits`, codewords) are freed without being wiped.

**Sequence** (`ui/editor/qr_flow.rs`, trait `QrSteps`, sequence tests with a fake): copy the entry (name + `Zeroizing` copy of the secret, no borrow kept) → build the text and the matrix; a refusal shows `inform(qr.err.title, qr.err.*)` before any question → `confirm()` with a warning (`qr.confirm.totp` / `qr.confirm.secret`: anyone who sees the screen can scan it; Yes only, no lock meanwhile) → the dialog. The text and the copy of the secret are wiped before the question; the matrix when the dialog closes. Log, one line, never the name, the value or its length: `INFO qr: shown kind=totp version=N` (`kind=secret` without the version, which tells roughly how long the secret is; `qr_flow::outcome_line`), `INFO qr: declined kind=...`, `WARN qr: refused kind=... reason=empty|too_long|invalid_totp_secret|empty_totp_label|encoder`, `ERROR qr: entry not found kind=...`, `ERROR qr: dialog failed kind=... err=...` (then `qr.err.dialog`).

**Dialog** (`ui/dialogs/qr_code.rs`). Title `qr.title` (`{name}`), a caption (`qr.caption.totp` / `qr.caption.secret`), a 320 × 320 frame (scaled with the DPI by the shared dialog pass), **Close** (`qr.close`; Enter and Esc close too). Painting: the whole frame white (quiet zone included, whatever the theme: a scanner needs dark on light), then one black `FillRect` per run of dark modules on a row (`qr_export::dark_rects`); the module size is `min(w, h) / (modules + 8)` whole pixels, the code centred (`qr_export::layout`, recomputed at every paint from the real frame size). An area too small for one pixel per module paints white and logs `ERROR qr_code: area too small`. The window is excluded from screen captures and sharing whatever the option `exclude_from_capture` (§19 "Screen capture"): `capture_exclusion::exclude_always`, `WDA_EXCLUDEFROMCAPTURE` = 0x11, read back like every window of the hook; refused on Windows before 10 2004: `WARN capture: display affinity not applied when=qr code ...` then `WARN qr_code: capture exclusion refused`, the window still shows. Registered by `apply_dialog_theme`: closed by the lock like every LockNote dialog (lock rule, section 13): the lock posts `WM_CLOSE`, and a `WM_CLOSE` or **Close** ends the dialog loop (`ends_the_loop`), which drops the matrix. The owner is disabled while it is open (no second QR window, no edit behind it). No copy of the image and no file in v1 (the code holds a secret in plain text).

**Tests.** `features::qr_export::tests`: round trip through a real decoder (`rqrr`, dev-dependency only) of a TOTP link, of a secret with any character and of the largest code painted at 3 px per module; byte mode only (hiragana, Cyrillic, digits, capitals compared module by module with a byte-mode reference built with `Bits`); byte-mode versions against ISO table 7; exact `otpauth://` link; TOTP key rules equal to `generate_code`'s; refusals; capacity (666 bytes → version 20, 667 and 5000 refused, 667 digits too); layout and rectangles; the module buffer wiped; `Debug` redacted; messages in the 4 languages. `rqrr` is more lenient than a phone (it gives Kanji segments back as raw bytes and ignores ECI and charsets): the round trip proves the modules decode, not that every scanner shows the same characters; the byte-mode test covers that. `ui::editor::qr_flow::tests`: the sequence (refusal before any question, No shows nothing, missing entry asks nothing), the warning and caption of each source, the log line, and the wiring. `ui::dialogs::qr_code::tests`: registration, capture affinity 0x11, owner disabled during the loop, matrix taken after the loop, `WM_CLOSE` and Close end the loop, frame painted white under the dark modules. `qr_flow` also tests that the entry gives the secret (not the name), the vault menu item only on a secret, and that the TOTP QR button fits every panel width.

---

## 10. Compression

### Format

```
"LNGZ:" + Base64(GZip(plaintext_utf8))
```

### Behavior

- **Compress**: UTF-8 encode → GZip → Base64 → prepend `"LNGZ:"`
- **Decompress**: if starts with `"LNGZ:"` → strip prefix → Base64 decode → GZip inflate → UTF-8 string
- **No prefix**: pass through unchanged (backward compatibility with uncompressed data, written up to 1.2.1; every version writes the settings header first, so such data never starts with the prefix)
- **Null input**: returns null
- **Empty input**: returns empty string
- Byte buffers cleared after compression
- **Two caps, read and write**: `compression::MAX_READ_PLAINTEXT_BYTES` = 512 MiB, `compression::MAX_WRITE_PLAINTEXT_BYTES` = 256 MiB (268 435 456 bytes). `decompress` stops inflating at the read cap (decompression bomb guard): every note up to 512 MiB opens, including one LockNote ≤ 2.2.0 wrote over 256 MiB (nothing capped their save). `compress` refuses a plaintext over the write cap (`CompressError::TooLarge`) before allocating anything, so nothing is written, not even in part. The write cap is the read cap of LockNote 2.0.0 to 2.2.0 and of LockNote Pro 1.2.13 to 1.2.27 (`take(cap + 1)`, then refused when `len > cap`: a text of exactly 268 435 456 bytes is read; Pro 1.2.12 and older had no cap), so every note this version writes still opens in those versions: going back stays possible. The free LockNote 1.x builds have no compression and never read a compressed note (unchanged). It applies to every compressed write: the save (the `.tmp` staged by `storage::write_data` holds the same encrypted bytes) and every `.lnbak` backup, exported, automatic or safety (`backup::encode`, whose body is capped lower, `MAX_JSON_BYTES` = 200 MiB). The steganography export encrypts without compressing (its own 100 MiB payload cap). Attachments are refused when added past the write cap (§ Attachments, Size Limits).
- **Errors, never a substitute text**: `decompress` returns `Result<String, DecompressError>`: `TooLarge { limit }` (checked before UTF-8, since the cap may cut a character), `OutOfMemory` (a failed allocation, the data may be sound), `Corrupt(stage)` with stage `base64`, `gzip` or `utf8`. Up to 2.2.0 it returned an empty text over the cap and the raw `"LNGZ:..."` text on any other failure, which opened as an empty note with default settings (no 2FA check) or as the raw text, then got saved over the real note. Kept as before for compatibility: bytes after a valid gzip member are ignored, and only the first of several members is read.
- **Callers**: startup → `pending.failed` message with the reason, `log_swap_event`, then the same exit as a cancel (nothing written); unlock after auto-lock → message, stays locked, password not restored; lock-screen unlock → error line on the lock card, attempt counter, password and curtain unchanged; Import from another LockNote / `.lnbak` → `BackupError::Corrupt("compressed content: <stage>")`, `ContentTooLarge` or `OutOfMemory`, nothing applied; save → `save.error.too_large` (size and the 256 MiB write cap in MiB), nothing encrypted or written, the note stays modified (a lock with that save refused follows the rule of any failed save: curtain, new attempt). Each logs `ERROR`/`WARN` with `reason=too_large|corrupt|out_of_memory`.

### Typical Ratio

60–80% compression for typical note text (repetitive prose, code).

---

## 10b. Steganography

### Overview

Hide encrypted LockNote payloads inside image files (JPEG, PNG, BMP). The encrypted payload is appended after the image's logical end marker. No magic bytes or identifiable markers are written — detection relies solely on HMAC-SHA256 verification from the existing crypto module, providing plausible deniability.

### Supported Formats

| Format | Magic bytes | Extensions (case-insensitive) | End marker | Detection method |
|--------|-----------|-------------------------------|-----------|-----------------|
| JPEG | `FF D8 FF` | .jpg, .jpeg, .jpe, .jfif | `FF D9` (EOI) | Forward scan through markers, byte-by-byte in SOS segments |
| PNG | `89 50 4E 47 0D 0A 1A 0A` | .png | `IEND` chunk + CRC | Sequential chunk traversal |
| BMP | `42 4D` ("BM") | .bmp, .dib | File size in header (bytes 2-5, u32 LE) | Direct read from header |

Format detection uses magic bytes first, with case-insensitive file extension as fallback.

### Binary Layout

```
┌──────────────────────────────┐
│  Original image (unchanged)  │  ← image viewers see this
├──────────────────────────────┤
│  Salt         16 bytes       │  ← random (indistinguishable from noise)
│  IV           16 bytes       │  ← random
│  Argon2 params 12 bytes      │  ← m_cost + t_cost + p_lanes (LE)
│  HMAC-SHA256  32 bytes       │  ← authentication
│  Ciphertext    N bytes       │  ← AES-256-CBC (PKCS7)
└──────────────────────────────┘
```

No marker is written. The appended data is the standard crypto wire format, indistinguishable from random noise without the password.

### Detection Algorithm

```
1. Detect image format (magic bytes, fallback to extension)
2. Find logical end of image (format-specific)
3. If no data after end → "No hidden data" (certain)
4. If data after end ≥ MIN_PAYLOAD_SIZE (92 bytes):
   → Attempt crypto::decrypt(payload, password)
   → HMAC match = valid LockNote data
   → HMAC mismatch = wrong password OR not LockNote data (ambiguous by design)
```

### Security Properties

1. **No detectable signature** — grep, strings, hex analysis reveal nothing identifiable
2. **Plausible deniability** — extra bytes after image end could be padding, corruption, or metadata
3. **Reuses existing crypto** — same Argon2id + AES-256-CBC + HMAC-SHA256 pipeline, no new attack surface
4. **Ambiguous failure** — cannot distinguish "wrong password" from "not LockNote data" without the correct password

### Constraints

- **Payload ratio warning**: embed rejected if encrypted payload > 50% of carrier image size
- **Maximum payload**: 100 MiB
- **Image recompression destroys data**: WhatsApp, Instagram, Discord etc. recompress images — a warning is shown at export
- **Image integrity**: the original image bytes up to the logical end are preserved unchanged

### UI Integration

- Submenu: **Tools → Steganography → Hide in Image...** (export)
- Submenu: **Tools → Steganography → Extract from Image...** (import)
- Password confirmation required before export
- Export hides the current tab's content only
- Extract opens the notes in a new tab named after the image (`stego_flow.rs`); it never writes into an existing tab. With `MAX_TABS` (20) tabs open it is refused before the file dialog (nothing read, no password asked: `stego.error.tab_limit`, title `tab.limit.title`), and the tab count is read again after the password dialog, before decrypting
- All messages translated (EN, FR, ES, DE)
- Feature flag up to 1.2.x: `steganography` (Pro only); always built since 2.0

### Module

```
src/features/stego/mod.rs
```

Functions:
- `detect_format(data) → Option<ImageFormat>` — identify JPEG/PNG/BMP from magic bytes
- `detect_format_by_extension(path) → Option<ImageFormat>` — case-insensitive extension fallback
- `find_image_end(data) → Result<(ImageFormat, usize)>` — locate logical end
- `find_image_end_with_path(data, path) → Result<(ImageFormat, usize)>` — with extension fallback
- `embed(image_data, encrypted) → Result<Vec<u8>>` — append payload
- `embed_with_path(image_data, encrypted, path) → Result<Vec<u8>>` — with extension fallback
- `extract(file_data, password) → Result<String>` — find end, decrypt
- `has_hidden_data(file_data) → bool` — quick check without decryption

---

## 10c. SSH Keys

Issue 054. Feature flag up to 1.2.x: `ssh-keys` (Pro only); always built since 2.0. Dependencies: `ssh-key 0.6.7` (OpenSSH formats, generation, passphrase encryption) and `ssh-encoding 0.2` (agent message layout).

### Generation

- Menu: **Tools → SSH Keys → Generate SSH Key...**
- Types: Ed25519 (default), ECDSA P-256, ECDSA P-384, RSA 3072, RSA 4096. Generated on a worker thread (RSA 4096 takes seconds).
- Comment: one line; line breaks, tabs and other control characters are refused (they would break the public line and the `agent_key=` line).
- Optional passphrase (+ confirmation, strength label): the private key is then encrypted in the standard OpenSSH format (`aes256-ctr` + `bcrypt-pbkdf`), readable by `ssh`, `ssh-keygen -y` and Git for Windows.
- Shows the `SHA256:` fingerprint (as `ssh-keygen -l`) and the public line.
- **Save to vault**: two secrets in category `SSH Keys` (created if missing; an existing category with the same name for the user's locale is reused): `<name>` = private key without its final newline (as when the vault dropped it on reload, before 2.5), `<name>.pub` = public line. The name is trimmed; empty or already used (`<name>` or `<name>.pub`, exact match) is refused.
- **Export...**: writes `<file>` and `<file>.pub`, never overwriting. The private file is created with no sharing (`share_mode(0)`) and gets, through that handle and while still empty, a protected DACL granting the current user only — Windows OpenSSH refuses a private key other accounts can read. Without a passphrase, a warning asks for confirmation first.
- Closing the dialog without saving drops the key (private part zeroized).

### ssh-agent

- Menu: **Tools → SSH Keys → Load into ssh-agent...**: pick any vault secret holding an OpenSSH private key (any category: keys can be moved by drag & drop), type its passphrase, read the warning, Load.
- Transport: named pipe `\\.\pipe\openssh-ssh-agent` (Windows OpenSSH agent service), one connection per request, 5 s timeout (worker thread). Protocol: draft-miller-ssh-agent — `ADD_IDENTITY` (17), `REMOVE_IDENTITY` (18), `REQUEST_IDENTITIES` (11). No lifetime constraint: the Windows agent refuses it (`agent refused operation`, verified 2026-10-05).
- The Windows agent may keep keys outside LockNote (Microsoft: keys stored in the user's Windows security context). LockNote therefore tracks the keys it loaded: after an add, the key joins the session state (`agent_key=<type> <base64>` line in `[LOCKNOTE_STATE]`, comment dropped so free text cannot break the block) and the file is **saved at once**; if that save fails, the key is removed from the agent again. An add whose outcome is unknown (timeout, I/O, unreadable answer) is tracked as loaded too, as *unconfirmed* for the session: while absent from the agent it stays tracked (the request may still land), and it is removed once it shows up; only a refusal, a stopped service, a missing/wrong passphrase or an invalid key are definitive.
- Removal (only listed keys, never "remove all"): at lock (no modal; failures logged), at close, at unlock and at startup (keys left by an abnormal end). The identities are listed first, since the agent answers FAILURE both for "absent" and for a refusal: an absent key is dropped without a remove request; a key that could not be removed stays listed for the next attempt. A shorter list is saved at once, silently when nothing else is pending.
- A key added by hand with `ssh-add` that is the same key is removed too (identical keys cannot be told apart) — stated in the warning.
- Errors are explicit: service not running (with the PowerShell commands to enable it), refusal, timeout, wrong / missing passphrase.

### Module

```
src/features/ssh_keys/mod.rs      pure: generate, public_line_from_private, fingerprint, same_key,
                             vault_entries, agent message encode/decode, read_frame,
                             Agent trait + remove_loaded_keys (removal policy)
src/features/ssh_keys/win.rs      PipeAgent (named pipe + timeout), export_key_pair, restrict_to_current_user
src/ui/dialogs/ssh_keygen.rs SshKeygenDialog, SshAgentDialog, ssh_error_message
```

Interop tests (manual, `cargo test -- --ignored`): `ssh-keygen -y` / `-l` read exported keys (with and without passphrase), and a throwaway key goes through the real agent (add, list, remove, absent).

---

## 10d. Full backup

Feature flag: `pro`. Menu: **File > Export full backup... / Import full backup...**. Module: `src/features/backup/mod.rs`; dialogs in `src/ui/editor/backup_ops.rs` (`on_export_backup`, `on_import_backup`, `apply_backup`) and `src/ui/dialogs/backup_password.rs`.

The plain-text **Export...** only writes the active tab, unencrypted. The full backup carries everything the note holds and is always encrypted.

Verified by tests on every path: export (`to_json`), import (`parse_v1`), import from another exe (`decode_exe_payload`, through `parse_payload`), automatic safety backups (through `encode`), post-export check (prompt count compared).

### What it contains

| Block | Included | Notes |
|---|---|---|
| Tabs | yes | name, content, colour |
| Snapshots | no | removed feature: not created, not exported (written as an empty list); an old file that has some is read and the snapshots are ignored |
| Prompts | yes | name, text, category (issue 058, added inside format 1: absent from older files = no prompt) |
| Vault | yes | name, value, category (custom categories kept); value history (2.3, added inside format 1): `modified_unix` (Unix seconds, written when known) and `previous` (string, written when there is one); absent or null = none, another type = `Corrupt` |
| Attachments | yes | name + raw bytes |
| Settings | yes | including TOTP seeds, the user's vault categories and the capture exclusion (`exclude_from_capture`; absent from older files = off) |
| Window geometry, side panel widths, active tab | no | machine / session state (reset in `portable_settings`; an import keeps this machine's values) |
| `duress_slot` (duress password) | no | file state: whether this note owns the second slot of ITS exe (reset in `portable_settings`; an import keeps the current value) |
| Caret line, keys loaded in ssh-agent | no | session state; never part of a backup |
| Cloud backup folder and settings (`cloud_backup_dir`, `cloud_backup_interval_min`, `cloud_backup_keep`, `cloud_backup_daily_days`) | no | a path of this machine (§10g): emptied by `portable_settings` (export, import from an exe) and dropped when read from a file; an import keeps the current note's value (`keep_local_secrets`), so it never switches the cloud backup off nor points it elsewhere |
| OpenBao token (`openbao_token`) | no | emptied by `portable_settings` (export, import from an exe) and dropped when read from a file; an import keeps the token of the current note only when the imported `openbao_url` names the same server (`keep_local_secrets`, `openbao::same_server`: same scheme, host and port); otherwise the token is dropped (`INFO openbao: stored token dropped reason=server_changed`), so a crafted backup cannot redirect it. The OpenBao URL, mount and path travel. |

### File format

```
[MAGIC "LNBACKUP" 8][format u16 LE][crypto wire bytes]
crypto plaintext = compression::compress(JSON)
```

The crypto layer is the one used for the note itself (Argon2id + AES-256-CBC + HMAC-SHA256, see section 4), keyed with the **note password**. The file name extension is `.lnbak`.

JSON object (format 1):

```
{ "format": 1, "kind": "locknote-full-backup", "created_unix": N, "app_version": "x.y.z",
  "settings": "<[LOCKNOTE_SETTINGS] header text>",
  "tabs":        [ { "name", "content", "color"? } ],
  "snapshots":   [ { "timestamp", "name"?, "content" } ],
  "prompts":     [ { "name", "text", "category" } ],
  "vault":       [ { "name", "value", "category"?, "modified_unix"?, "previous"? } ],
  "attachments": [ { "name", "data_b64" } ] }
```

JSON is used instead of the marker text of the exe payload: markers are fragile in free text (issue 050) and a block added by a later version would be glued into the tabs by an older reader.

### Compatibility contract (do not break)

1. `format` is the major version. A build reads every format up to `FORMAT` and writes `FORMAT`.
2. A file with a higher format is refused **before the password is asked** (`peek_format`), with a message asking to update LockNote.
3. Inside a format, additions are compatible: readers ignore unknown JSON fields; absent optional fields take their default (no tab at all gives one empty "Note 1", as `tabs::parse`).
4. Changing the meaning of an existing field, or removing one, bumps `FORMAT` and adds a reader for the old format next to the new one.
5. The format is repeated inside the authenticated JSON and must equal the clear header, so the header cannot be edited to downgrade.
6. Wrong types and structurally invalid content are errors (`BackupError::Corrupt`), never silently defaulted (`created_unix`, `app_version`, tabs, prompts, vault, snapshots, attachments). A prompt the note cannot hold (line break or NUL in its name or category, `:` in its category, text over 1 MiB) is `Corrupt` too, and so is a secret the note cannot hold (line break or NUL in its name, an empty category or a character of `categories::FORBIDDEN_CHARS` in it: `vault::check_entry`). `kind` is informational and not checked. A wrong password and an altered file are the same error on purpose.
7. `src/features/backup/fixtures/v1_basic.lnbak` (password `fixture-v1`), `v1_all_settings.lnbak` (password `fixture-v1-settings`, every setting set, TOTP included), `v1_prompts.lnbak` (password `fixture-v1-prompts`, issue 058: three prompts, `:` in a name, markers and CRLF in a text; written once by `json_tool` pack) and `v1_vault_history.lnbak` (password `fixture-v1-vault-history`, 2.3: vault dates and previous values, NUL, Unicode, CRLF and every vault marker in a previous value, an empty previous value, a secret without history; written once by `json_tool` pack, test `frozen_v1_vault_history_fixture_still_decodes`) are frozen format-1 files. `frozen_v1_fixture_still_decodes`, `frozen_v1_all_settings_fixture_still_decodes`, `frozen_v1_prompts_fixture_still_decodes` and `frozen_v1_vault_history_fixture_still_decodes` must pass forever (the first two also check they hold no prompt). Never regenerate them; a new format gets its own fixtures.
8. The `settings` string is the text of `Settings::serialize` and is read by `Settings::parse` (section 6: unknown keys ignored, invalid values fall back to defaults). That text is part of the format: a renamed key, a changed default or a narrower range must keep reading old backups the same way, or bump `FORMAT`. `Settings::parse` is the one tolerant reader; every other field of the backup is strict.
9. Known limit: a reader ignores fields a newer writer added inside the same format, so import followed by export drops them.
10. The escaping of the exe payload (`\x00` before a line starting with a reserved marker or with `\x00`, section 5) is not part of this format: tabs, snapshots and vault values are JSON strings and carry such lines as they are (`reserved_markers_travel_as_plain_json_text`, `hostile_content_survives`). Issue 050 changed the exe payload only; `FORMAT` stayed 1.

Adding a field to `Settings` stops `every_settings_field_has_a_decision` from compiling until the field is classified: it travels (add it to `settings_roundtrip_every_field`) or it is machine state (reset it in `portable_settings`).

### Export flow

1. The note password is asked again (`ConfirmPasswordDialog`).
2. A name typed without extension gets `.lnbak`; if that file already exists, a confirmation is asked (the save dialog only checked the name as typed).
3. **Lock re-check.** Dialogs are modal while the auto-lock timer keeps ticking; if it fired, password and contents are already wiped. The export stops (`backup: export refused reason=locked`) instead of writing an empty backup encrypted with `""`. `backup::encode` also refuses an empty password.
4. The active tab is synced from the editor, the backup is built and encrypted. A body over `MAX_JSON_BYTES` (200 MiB) is refused: it could not be read back.
5. The bytes are written to `<file>.<pid>.tmp` (`create_new`, never an existing file), **read back and decoded** with the password, counts compared, then renamed to the final name. A failed check removes the temporary file; nothing half-written keeps the final name.
6. The password borrow ends before any message box (the auto-lock handler needs `borrow_mut` while one is open). The in-memory `Backup` copy is wiped (`Backup::wipe`) once the file is written.
7. Log lines (no content): `backup: export ok format= tabs= snapshots= secrets= attachments= prompts= bytes=`, `backup: export failed stage=`, `backup: export refused reason=locked`.

### Import flow

1. File picked, size capped (`MAX_FILE_SIZE`, 512 MiB), header checked (`NotABackup`, `NewerFormat`). Before any key derivation, the Argon2id cost announced by the (unauthenticated) header is checked against `MAX_KDF_*` (512 MiB, 20 iterations, 16 lanes), so a forged file cannot freeze the app.
2. The password **of the backup** is asked (it is the password of the note the backup was made from); a wrong one allows another try.
3. A confirmation shows the date and the counts (tabs, prompts, vault secrets, attachments), and says everything current is replaced, settings and two-factor authentication included (a backup made before 2FA was enabled turns it off).
4. **Lock re-check** after the last dialog: if auto-lock fired meanwhile, the import stops (`reason=locked`) rather than put plaintext back under the lock overlay. Then `apply_backup` replaces settings (window geometry stays this machine's), attachments, vault, prompts and tabs **in memory** (snapshots of an old backup are ignored). Nothing is written to disk until the usual save, so closing without saving (when the setting allows) keeps the old note.
5. Keys already loaded in ssh-agent are left alone (they are tracked per session).
6. The imported theme applies at once (`apply_theme_live`, no restart); the language setting applies after saving and restarting, like a language change.

Log lines: `backup: import ok tabs= snapshots= secrets= attachments= prompts=`, `backup: import refused reason=`, `backup: import cancelled reason=user`.

**Duress password** (§4 *Two-slot payload*). An export (or a safety backup) carries what the open session holds: from the decoy's session, the decoy only. An import replaces the content of the open session only, in memory; the other slot is written back unchanged at the next save, and `duress_slot` keeps the current session's value (decision: an import never touches the slot it did not open, and a backup never claims a slot of another exe).

Memory hygiene: the export copy is wiped and the JSON buffer is allocated once (a growing `String` would leave unwiped copies). On import the parsed JSON tree (`serde_json::Value`) cannot be wiped; the decoded stores take ownership of the strings and `Backup::wipe` clears the rest on the abort paths. Accepted limit.

### Tests

`cargo test features::backup`: round trips of every block and every setting, hostile content (markers, NUL, quotes, multi-line secrets, Unicode), machine state not exported, file really encrypted, wrong password, tampering, bad magic, truncation, newer format refused before the password, header downgrade refused, unknown fields ignored, defaults for absent fields, wrong types refused, JSON escaping against `serde_json`, empty password refused, oversized body refused, forged Argon2 cost refused before any derivation, wipe of the export copy, no reallocation of the JSON buffer, prompts (round trip, hostile text, absent field, wrong types, a prompt the note cannot hold) and the three frozen format-1 fixtures. `every_settings_field_has_a_decision` stops compiling when a `Settings` field is added without deciding whether it travels.

### Import from another LockNote file

File > Import from another LockNote... moves the data of an older LockNote exe into the running one, without any external tool. Replacing the exe by a release one loses the notes (they live inside the exe, after the marker), so this is the supported way to move to a new build.

A source exe with a duress password: the cost of each slot is checked before any derivation, and the slot the given password opens is imported (`exe_payload_with_two_slots_imports_the_slot_of_the_password`).

Flow: file dialog (`*.exe`) -> refuse the running file itself -> `storage::read_data` on the chosen file (same rule as at startup, §15: its pending staging file is read when it is the latest state, the exe otherwise, in particular while the two are in an unresolved conflict; when that staging file or its companion cannot be read, nothing is imported and the message "Cannot read the file: …" names it, since it may hold notes more recent than the exe; the source is only read, never modified) -> password of THAT data -> `backup::decode_exe_payload` (Argon2 cost ceilings first, then `crypto::decrypt`, `compression::decompress`, `Settings::parse`, `payload::parse_payload`) -> the same confirmation, lock re-check and `apply_backup` as a backup import. Window geometry, active tab, caret and ssh-agent keys are not carried over. After saving, the data is protected by the password of the running file, not the imported one.

Every step is also appended to `%LOCALAPPDATA%\LockNote\import.log` (`features::import_log`: step names, counts, sizes, never a password, path or content; 64 KiB cap). The password box refuses an empty password in place instead of closing.

Log lines: `import_exe: import ok tabs= snapshots= secrets= attachments=`, `import_exe: refused reason=same_file|too_large|read|no_data|pending_unreadable|wrong_password|invalid|locked`, `import_exe: import cancelled reason=user`.

Tests: `exe_payload_migrates_every_block` (with and without hint prefix, compressed or not), `exe_payload_drops_machine_and_session_state`, `exe_payload_wrong_password_and_garbage`, `exe_payload_refuses_forged_kdf_cost`, `exe_file_layout_roundtrip`, `exe_payload_with_reserved_markers_migrates_whole` (text holding every reserved marker, payload built by `payload::compose`). The payload is built with the same functions as `on_save`, so a change to the save pipeline that this import does not follow fails here.

### Automatic safety backups

Module: `src/features/auto_backup/mod.rs`; glue in `src/ui/editor/backup_ops.rs` (`write_auto_backup`, `build_current_backup`, `offer_purge_auto_backups`).

Importing (a `.lnbak` or another exe) replaces the whole note in memory, and the Save that follows overwrites the payload inside the exe. An update swaps that exe. Both are preceded by a backup that needs no dialog.

**When.**

| Action | Kind | Where in the flow |
|---|---|---|
| Import full backup / Import from another LockNote | `pre-import` | after the confirmation and the lock re-check, before `apply_backup` |
| Help > Check for updates, after "Yes" | `pre-update` | before `download_and_update` |
| File > Safety backups... > Create backup now | `manual` | immediately |

**What.** The file is the one "Export full backup" writes (`write_backup_file`: encrypted with the **current** note password, temporary file, read back and decoded, counts compared, then renamed). The current editor text is synced first (`build_current_backup`, shared with the export). It restores through the normal "Import full backup".

**Where.** `%LOCALAPPDATA%\LockNote\auto-backups\` (OS temp dir when the variable is missing). Names: `pre-import-<unix>.lnbak`, `pre-update-<unix>.lnbak`, `manual-<unix>.lnbak`. Two backups in the same second get consecutive stamps; a name is never reused. The name is the whole contract of what may be purged: any other file in the directory is never touched.

**Fail-fast.** If the backup cannot be written or verified, the action does not happen: the import is refused (`reason=auto_backup`), the update is not downloaded. There is no "continue without backup". A locked note is refused too.

**Retention** (constants in `auto_backup`, not settings: a setting would add a `Settings` field and so a backup field):

1. The `KEEP_NEWEST` = 3 newest files **of each automatic kind** (`pre-import`, `pre-update`) are never purged. Kinds are counted apart, so a burst of imports cannot push out the last pre-update backup. `manual` backups are never purged by the policy: the user made them on purpose and deletes them from the window. They still count in the total size.
2. Beyond those, a file older than `MAX_AGE_SECS` = 30 days is purged. A file dated in the future counts as age 0.
3. Beyond those, the oldest are purged, across both kinds, until the total is at most `MAX_TOTAL_BYTES` = 1 GiB. The protected files (the floor and every `manual` file) are never purged for size: the cap can stay exceeded, and the log says so (`over_cap=true`).
4. A `<name>.<pid>.tmp` left by a crashed write is removed once older than `STALE_TMP_SECS` = 1 hour (a younger one may be a write in progress).

The purge runs **only after** a new backup was written and verified, never at startup or in the background. A write that fails costs no older backup. A purge that cannot delete a file, or cannot list the directory, does not undo the backup: it is counted in the report and logged `WARN`.

**Password change.** The backups stay encrypted with the password of their time, so they still open with the previous one. After a password change (Security dialog), if any exist, a confirmation offers to delete them all (`purge_all`). Answering No keeps them (logged `reason=user`). Files that cannot be deleted are listed to the user with the directory.

**Window (File > Safety backups...).** `src/ui/dialogs/backups_dialog.rs`. Lists the files newest first (date in UTC, kind, size), read from the folder: no password and no decryption to list. Details on the right. Buttons:

- **Restore**: the normal "Import full backup" flow (`import_backup_file`): size cap, header check, the password the backup had (it may be a previous one), decode, confirmation with the counts, lock re-check, a new `pre-import` safety backup of the current note, then `apply_backup`. Nothing is written until the usual save.
- **Create backup now**: `write_auto_backup(Kind::Manual)`. Same fail-fast rules; the result is reported.
- **Delete**: confirmation, then `auto_backup::delete`, which refuses any name that is not an automatic backup name (no path separators, no other extension). Logged `auto_backup: deleted 1 by user`.
- **Open folder**: opens the directory in Explorer (created if missing).

A restore replaces the whole note. Restoring one tab only is not offered.

**Snapshots.** The per-tab snapshots (created at each Ctrl+S or by hand, 20 kept) were removed: File > Snapshots and the history window are gone, Ctrl+S only saves. `features::snapshots` keeps the reader: a file written by an older LockNote still holds the `[LOCKNOTE_HISTORY]` block, which `payload::parse_payload` strips so it is not glued into the last tab. The data is dropped at the next save. The backup format keeps the `snapshots` field (always written empty) to stay inside the compatibility contract. The reader bounds one snapshot at 16 MiB (`MAX_SNAPSHOT_CONTENT`), measured on the content as read, like a vault value (each line starting with `\x00` counts one byte less): over it, that snapshot and the ones after it are dropped (`WARN snapshots: a snapshot over ... dropped kept=<n>`), which changes nothing visible since snapshots are ignored anyway.

Log lines in `import.log` (no path, no content): `auto_backup: pre_import|pre_update|manual ok bytes= purged= purge_failed= over_cap=`, `auto_backup: <kind> failed stage=locked|dir|encode|write|verify|rename`, `WARN auto_backup: ...`, `auto_backup: purge_all removed= failed=`, `auto_backup: kept <n> after password change reason=user`.

Tests: `cargo test features::auto_backup`: exact name matching (foreign names, suffixes, case, path separators, overflowing stamps), the floor, the 30-day limit at its boundary, kinds counted apart, the size cap (oldest first, stops as soon as it fits, never touches protected files, spans both kinds, reports `over_cap`), future-dated files, a directory with foreign files, stale versus fresh `.tmp`, `purge_all`, `store` (name, purge after success, **no purge when the write fails**, no name reuse, unusable directory) and a stored file restored through `backup::decode`, `manual` files never purged but counted in the size, `list` (newest first, foreign files ignored), `delete` (refuses foreign and path-like names) and `format_size`. The editor glue (refusal of the import or update when the backup fails, the password-change prompt) is not unit-tested: it lives in native-windows-gui handlers.

---

## 10e. OpenBao sync

Issue 027, phase 1 (pull only). Menu: **Tools > Sync with OpenBao...**. Modules: `src/features/openbao/mod.rs` (client, import plan), `src/ui/dialogs/openbao_sync.rs` (dialog, worker thread), `src/ui/editor/openbao_flow.rs` (sequence after the dialog, `OpenBaoSteps`), `src/ui/editor/openbao_ops.rs` (window side). No new dependency: `ureq` (platform verifier) and `serde_json`, as the updater.

### Requests (KV v2, read only)

| Step | Request | Answer |
|---|---|---|
| List | `GET {url}/v1/{mount}/metadata/{path}?list=true` | 200: `data.keys` (strings); every key not ending in `/` is read, sub-folders are counted and not walked. 404: `{path}` is read as one secret (an empty path gives "not found"). |
| Read | `GET {url}/v1/{mount}/data/{path}/{key}` | 200: `data.data` object, one vault entry per field; `data.data` null (deleted / destroyed version) or 404 for a listed key: skipped and counted. |

- Token in the `X-Vault-Token` header only (never in a URL, a log line or an error text). 401 / 403: "access denied (401/403)".
- URL: `https://host[:port]` with nothing after the authority but one `/` (no path, query, fragment or user info). Plain `http://` only to the loopback (`127.0.0.1`, `localhost`, `[::1]`), refused otherwise. Mount and path: `/`-separated segments, none empty, `.` or `..`, none holding a control character, `?`, `#`, `[` or `]` (stored in the settings block, they could carry its footer); each segment is percent-encoded (RFC 3986 unreserved kept). Token: 1 to 4096 printable ASCII characters, no space, no `[` nor `]`.
- Certificates against the Windows store (`RootCerts::PlatformVerifier`, as `updater::http_agent`); environment proxy as the updater, none to the loopback. Redirects are not followed (a 3xx is an error: the token header must not reach another host). Every other status is an error.
- Limits: 20 s per request (connection included) and 2 min for the whole fetch (no request starts, nor runs, past it: "did not answer in time"), 1 MiB per body (read into a buffer allocated once and wiped), 500 keys per folder (more: refused, choose a narrower path), 256 KiB per value once converted (`MAX_FIELD_BYTES`: escaped for the vault block it stays under the vault reader's 1 MiB cap, so it always reads back; a larger value is skipped and counted), 8 MiB per fetch counted as it would grow the vault block (`MAX_TOTAL_BYTES`: per kept field, name + value + one byte per line of the value + `ENTRY_OVERHEAD` = 64 bytes for the markers and category; more is refused, choose a narrower path), and 5,000 fields per fetch (`MAX_FIELDS`, same refusal). A listed key that is empty, `.`, `..` or holds a `/` is skipped and counted, never requested. The request runs on a worker thread; **Cancel**, **Close**, the window's X and a lock abandon it: no further request is sent, the work on a secret already received stops at the next field (cancel and the deadline are checked before each request and for each field), and the answer, when it comes, is dropped. A request already sent is not interrupted: it ends within its own timeout (20 s at most) and holds its token copy (wiped) until then.
- JSON that is not a KV v2 answer: error naming the problem (never quoting the body). The parsed tree is wiped when dropped.

### Mapping into the vault

- Entry name `{key}/{field}` (`{key}` = last segment of the path when it names one secret); value: a JSON string as it is, any other JSON value as its compact JSON text. A name that would be empty, hold `[`, `]` or a control character (it would break `[SECRET:name:category]`), hold an invisible format character (bidirectional controls, zero-width characters, BOM: it could mislead the preview), be longer than 200 characters, or appear twice (found with a set of the names kept), is skipped and counted. A value holding a NUL (the vault's escape byte: it would not read back as fetched) is skipped and counted with the invalid names.
- Category: the user's category matching `OpenBao` (case- and accent-insensitive, same rule as the SSH keys), created on the first import only.
- `plan_import` compares with that category only: **add** (name absent), **replace** (name present once, other value), unchanged, **left alone** (name present several times: which one to replace cannot be told). Secrets of other categories with the same name are never touched; a secret gone from the server stays (never deleted).
- Preview (`confirm()`): counts, names to add and to replace (15 per group, the rest counted), left-alone names, unchanged and skipped counts; never a value. No: nothing changes, configuration included. Nothing to change: no question, the configuration is stored and the user told.
- Yes: category created if missing, plan applied to the vault **as it is after the question** (`apply_plan` checks again: an update whose entry is gone or became ambiguous, or an add whose name appeared meanwhile, is dropped), configuration stored, note marked modified (saved with the next save). A replaced value follows the vault's rule for a new value (`SecretEntry::edited`): it becomes the previous value (the one before it is wiped) and the change is dated with `vault_now` (`OpenBaoSteps::now`); an added secret is dated too.
- A result returned after a lock or the curtain (`still_valid(epoch)`) is dropped.

### Help

The dialog's **Help** button (`openbao.help`) opens the user guide's section in the default browser (`ui::open_web_link`, http(s) only, URL never logged; `INFO openbao: help opened`) and leaves the dialog and the fetch in flight as they are. URL: `openbao::help_url(current_language())` = `https://github.com/{updater::github_repo()}/blob/v{CARGO_PKG_VERSION}/docs/...`, the guide of this version's tag: `fr/guide-utilisateur.md#synchroniser-avec-openbao` in French, `en/user-guide.md#sync-with-openbao` in every other language (no Spanish or German guide).

### Configuration and token

- `openbao_url`, `openbao_mount`, `openbao_path` (settings, §6) are stored at a successful import, or a fetch with nothing to change. The mount field proposes `secret` when empty.
- The token field is masked and never filled with the stored token: empty means "use the stored token" (a line says one is stored), and only when the URL typed names the server stored in `openbao_url` (`openbao::token_for`); for another server the fetch is refused ("the stored token belongs to another server") until a token is typed. **Remember the token in this note** (checked each time the dialog opens) stores the token used in `openbao_token`; unchecked, a stored token is forgotten at the same moment. The stored token is replaced in place (`openbao::store_in_settings`: wiped, then written). The token lives in the encrypted note only: never in a backup, never logged, wiped at lock (`zeroize_settings_secrets`) and on drop.
- Answers of the worker threads go through a queue tagged with the fetch number: an abandoned fetch finishing late is dropped and never hides the answer of the current one.
- Going back to 2.2.0: the `openbao_*` keys are unknown there, ignored, and dropped at the next save (the token included: the safe direction).

### Logs

`INFO openbao: list host= status=`, `INFO openbao: fetched host= fields= bytes= skipped_folders= skipped_deleted= skipped_invalid= skipped_too_large= ms=`, `WARN openbao: fetch deadline reached host= ms=`, `WARN openbao: fetch refused reason=too_much_data limit=`, `WARN openbao: fetch refused reason=too_many_fields limit=`, `INFO openbao: stored token dropped reason=server_changed`, `INFO openbao: plan adds= updates= unchanged= ambiguous=`, `INFO openbao: imported added= updated= token_remembered=`, `WARN openbao: fetch failed id= err=`, `INFO openbao: answer of an abandoned fetch dropped id=`, `INFO openbao: sync ended outcome=`. Never a token, a value or a secret name: a network error keeps only its category (host not found, connection failed, I/O kind, TLS reason, proxy, protocol), never the HTTP library's text, which can quote the requested URL.

### Tests

`cargo test openbao`: configuration (URLs, loopback, mount/path segments, percent-encoding, tokens), a local fake HTTP server on 127.0.0.1 (folder listing and reads with the token header, single secret, 404, 401/403, 503, redirect not followed, invalid JSON, timeout, body over the cap, too many keys, deleted versions and invalid names, cancellation, unreachable port), the agent configuration, the import plan and its application, the sequence after the dialog with a fake (`openbao_flow`), the settings round trip and the backup decisions (`the_openbao_token_never_travels`, `an_import_keeps_this_notes_openbao_token_for_the_same_server`, `an_import_naming_another_server_drops_the_openbao_token`), the settings footer guard (`an_openbao_value_holding_the_settings_footer_is_not_written`), a repeated token line replacing the earlier one (`a_later_openbao_token_line_replaces_the_earlier_one`), value expansion past the field cap with a vault round trip, the total cap (names and entry markers counted: `names_and_entry_markers_count_against_the_fetch_cap`), the field cap (`the_fields_of_one_fetch_are_capped_in_number`), a cancel during a received secret (`a_cancel_stops_the_work_on_a_received_secret`), the fetch deadline, NUL values, misleading names (every listed invisible format range: `every_listed_invisible_format_character_is_refused`), dot keys, network error categories, the token binding (`the_stored_token_only_goes_to_its_own_server`), the token replacement (`storing_replaces_or_forgets_the_token`), the answer queue, the help link (`the_help_link_opens_the_guide_section_of_this_version`, `the_help_anchors_exist_once_in_the_guides`: each anchor names exactly one heading of the guide in the repository, `the_help_button_opens_the_guide_and_keeps_the_dialog`), and the wiring of `keep_local_secrets` in `apply_backup` and of `store_in_settings` in the window. No test sends a real network request.

### Not in this version

Push to the server, automatic sync, KV v1 engines, other authentication methods than a token, walking sub-folders, a URL with a path prefix (reverse proxy).

---

## 10f. Command line (`locknote-cli`)

Adds a secret to the vault from a terminal, a script or an AI agent, without the agent ever knowing the master password or, with `--generate`, the value. Modules: `src/features/cli/` (arguments, help, request/answer format, name and value syntax; `win.rs`: pipe, file identity, process checks; `client.rs`: the client), `src/features/vault_add/` (category and duplicate rules, the change of a decrypted note), `src/bin/locknote_cli.rs` (console program), `src/ui/command_server.rs` (both servers inside `LockNote.exe`, the command mode), `src/ui/editor/command_flow.rs` (the sequence of a request in a session, tested with a fake) and `command_ops.rs` (its window steps). No new dependency.

### Two programs

- `locknote-cli.exe`: console program shipped next to `LockNote.exe` (release assets, signed and listed in `SHA256SUMS.txt` like the exe). It never reads, decrypts or writes a note itself: it always asks a `LockNote.exe` process, the only writer of the notes.
- `LockNote.exe` (windows subsystem) reads its arguments **before** the single-instance mutex:

| Arguments | Behaviour |
|---|---|
| none, or one argument not starting with `-` or `/` (a file dropped on the exe, "Open with") | normal start, the argument ignored (as up to 2.4.0) |
| `/?`, `-?`, `-h`, `--help`, `help` | message box: version and "commands are run with `locknote-cli.exe /?`"; exit 0, nothing read or written |
| `--version` | the same box as the help, which holds the version; exit 0 |
| `--command-server` | command mode (below); internal, started by `locknote-cli` only |
| anything else starting with `-` or `/` | message box naming the option and the help command; exit 2, the application is not opened |

### Commands

```
locknote-cli [--exe <path>] vault add --name <name> --category <category> (--generate | --stdin)
locknote-cli /? | -? | -h | --help | help        locknote-cli vault add --help
locknote-cli --version
```

- `--exe`: the `LockNote.exe` whose notes are changed, made absolute (`std::path::absolute`: the file checked, identified and started is the same); default `LockNote.exe` in the folder of `locknote-cli.exe`. Missing file: usage error. Give the path LockNote is usually started from: the pipe follows the file, but the pending `.tmp` and the swap lock follow the path (`exe_hash`), so `\\server\share\…` for an exe usually started as `Y:\…` works on a staging file of its own (a conflict question at the next normal start, never a silent loss).
- `--generate`: the value is drawn by LockNote with the note's generator options (`settings.passgen`, `passgen::generate`). It is **never** printed, sent back or logged: the user copies it from LockNote.
- `--stdin`: the value is read from standard input as UTF-8, exactly one trailing line break (`\n` or `\r\n`) removed; any other line break ending it is part of the value (the vault reads it back since 2.5; the first delivery refused it). Refused: standard input that is a console (nothing piped: the value would be typed in clear), invalid UTF-8, an empty value, a value holding NUL (the vault's escape byte), more than `MAX_SECRET_VALUE` (1 MiB). The help shows the PowerShell 5.1 line that keeps accents (`$OutputEncoding = [Text.UTF8Encoding]::new($false)`) and names `--generate` as the advised way.
- The value is never accepted as an argument (process list, shell history). Exactly one of `--generate`, `--stdin`.
- Unknown command or option, missing or repeated option: usage error naming it, plus "Help: locknote-cli /?".
- Help and messages in the Windows display language (`i18n::language_for_langid(GetUserDefaultUILanguage())`, set without the log line of `apply_startup_language`, which would reach the caller's stderr; the note's language is unknown before decryption). Arguments are read with `args_os`; one that is not Unicode is refused as an unknown option (code 2), never read with replacement characters nor a panic. The help lists every command and option of `cli::OPTIONS` / `cli::COMMANDS` (test), the exit codes and an example (`vault add --name vm_example_pwd --category General --generate`).

### Name and category

- Category: trimmed; empty, longer than 200 characters or holding a control character: refused by the client (`cli::check_category`, message without the text). Then one of the note's categories (`vault::categories::effective(settings.vault_categories)`), matched ignoring case and accents (`vault_panel::same_category_name`); the secret takes the note's spelling. Absent: refused (`unknown_category`), never created.
- Name: trimmed; refused when empty, longer than 200 characters, or holding `[`, `]`, a control character (line breaks included) or a character that shows nothing (`cli::is_hidden_in_name`: the OpenBao list `is_invisible_format` of §10e, plus the line and paragraph separators, U+034F, the Hangul fillers, Khmer and Mongolian invisible vowels and selectors, variation selectors, musical and other format controls, and the tag characters U+E0000-E007F, which can carry text hidden from the reader but read by an AI agent). Checked by the client before LockNote is asked, and again by the server.
- Duplicate: a secret of the same category with the same name ignoring case and accents (`same_category_name`): refused (`duplicate`), nothing changed.

### Exit codes

`0` added and saved · `2` usage error · `3` refused by a rule (name, category, duplicate, value) · `4` cancelled by the user (confirmation declined, unlock or 2FA cancelled) · `5` LockNote not available (locked, busy, another copy open, starting, closing or serving another command past the wait, a pending save to settle, no note yet, a legacy history block) · `6` failure (save, I/O, protocol, generator options or name comparison, unexpected answer, a channel that is not this exe's). One line on stdout for success, one on stderr otherwise; never a value. The command server is started with no console handles (`Stdio::null()`), so its log lines, and those of the swap helper it starts at exit, never reach the caller.

### Channel

- Named pipe `\\.\pipe\LockNote_Cmd_{id}`, `{id}` = first 8 bytes in hex of SHA-256 of the exe's file identity (volume serial number and 128-bit file id, `GetFileInformationByHandleEx(FileIdInfo)`; where the volume does not give it, the volume serial and 64-bit file index of `GetFileInformationByHandle`, tagged apart; `cli::win::file_identity`, the one function both programs use), so `Y:\…` and `\\server\share\…` name the same pipe. Identity unreadable: the server is not started (`WARN cli: server not started reason=`), the client fails with code 6.
- Created by `LockNote.exe` only: `FILE_FLAG_FIRST_PIPE_INSTANCE` (a pipe already there is never joined), `PIPE_REJECT_REMOTE_CLIENTS`, message mode, one instance, a DACL granting access to the current user's SID only.
- The client checks the server before sending anything: the file identity of the server process image (`GetNamedPipeServerProcessId`, `QueryFullProcessImageNameW`) must equal the target exe's. Otherwise nothing is sent (code 6, "the channel does not belong to this LockNote.exe").
- The client calls `AllowSetForegroundWindow(server pid)` before sending, so LockNote's window can come to the front.

### Format (protocol 1)

UTF-8. Request: `LNCMD 1\n`, then `op=vault.add\n`, `name=…\n`, `category=…\n`, `source=generate|stdin\n`, `client=<cli version>\n`, `value-bytes=<n>\n`, an empty line, then exactly `n` bytes of value (`n = 0` with `generate`). Answer: `LNCMD 1\n`, `status=…\n`, `message=…\n` (one line, in the server's language, never a value). Statuses: `ok`, `usage`, `invalid_name`, `invalid_value`, `unknown_category`, `duplicate`, `cancelled`, `locked`, `busy`, `pending_save`, `no_note`, `legacy_snapshots`, `failed`, `protocol`. A request over 1 MiB + 4 KiB, a line or key not expected, a missing key, another protocol number or a value whose length differs from `value-bytes`: `protocol`, nothing changed. The protocol number, not the program version, must match: a client and an application of different versions work together as long as both speak protocol 1. The value is held in a wiping buffer on both sides. One request per connection: once the answer is written, the server waits (at most 5 s, `PipeServer::end`) for the client to read it and close its end before it ends the connection, because ending it at once throws away an answer not read yet (the client's read then fails with "no process is on the other end of the pipe"); a client that keeps the pipe open past that is dropped (`WARN cli: client did not close`), a client that sends more is dropped too (`WARN cli: connection end failed`).

### Choice of the server (client)

1. Connect to the pipe. Found and checked: send to it (application open, below).
2. Busy (the one instance serves another command), or not found and the swap lock of the exe (`Local\LockNote_Swap_{hash}`, `swap_common::swap_lock_name`) exists: that exe is starting, closing, being swapped or busy. Wait for the pipe up to 60 s (`SWAP_LOCK_WAIT`), saying so on stderr once; then code 5, whose message also says that an open LockNote older than 2.5 has no command channel.
3. Not found, no swap lock, and `LockNote_SingleInstance_Mutex` exists: another copy of LockNote (or this one under another path) is open: code 5, "close the other LockNote first".
4. Otherwise start `"<exe>" --command-server` (no console handles) and connect to its pipe, with 60 s of its own whatever was waited before (the process ending first gives code 6 with its exit code).
- After sending: wait for the answer without a time limit while the server process lives (the user may be typing the password); its end without an answer: code 6.

### Application open (server in the session)

Started by the editor once the session is open, stopped at exit; requests are handled one at a time on the UI thread (posted message `WM_APP+8`, answer through a channel to the pipe thread).

1. Locked, under the curtain, or exiting: `locked`. A modal or a message box open (`modal_open`), a lock or a close pending, a close box shown, or the thread in a menu or move/size loop (`GetGUIThreadInfo`: those loops dispatch the posted request but are not counted by `modal_open`; unreadable: busy): `busy` ("LockNote is busy, try again"). Nothing is queued.
2. Name, category and duplicate checked (rules above).
3. Confirmation (`modal()`, Yes / No, window brought to the front): the name, the category, the calling program (image name and PID of `GetNamedPipeClientProcessId`, indicative only), and "LockNote will then save the note (every tab)". Never the value. No: `cancelled`.
4. After the answer, state checked again before anything: a lock, a close or a modal that appeared during the question gives `locked` / `busy` whatever was answered; then No gives `cancelled`. After Yes: name and duplicate checked again on the vault as it is then. The value is generated now (`--generate`), the secret added as by **Add** (`SecretEntry::in_category(..).with_history(None, vault_now())`), the tree shows it, and the note is saved at once (`save_note`, as Ctrl+S). Saved: `ok`. Save failed: `failed`, message "the secret was added in LockNote but the save failed: {reason}" (the note stays modified). Sequence: `command_flow::run_command`, tested step by step with a fake.
- A duress (decoy) session handles requests the same way, on its own vault: nothing tells the two apart.
- A caller that ends while the question is shown does not cancel it: Yes still adds and saves, the answer is lost. The end of the session (message loop over) refuses a request not yet taken and ends the pipe thread's wait (`wait_for_ui`), so the exit never waits for it. A failed accept (a client gone before the connection) is logged and the server goes on.

### Application closed (command mode)

`LockNote.exe --command-server` runs the start of `main` (single-instance mutex: if taken, exit 5 without serving; swap lock; leftovers cleanup), never the updater, then:

1. Creates the pipe and waits 30 s for one client; reads and checks the request (`protocol`/`usage` answers close the mode). No client, or nothing read: logged, the swap lock released, exit 6, nothing read or written.
2. Pending save (`settle_pending_at_startup`): `Conflict`, `TmpUnreadable`, `ExeUnreadable` or an error: `pending_save` ("open LockNote to settle the pending save"), nothing changed, no question asked. The other outcomes go on as at a normal start.
3. No note in the exe: `no_note` ("open LockNote once to create your note").
4. Unlock dialog (`unlock::show_for_command`, any slot) with its description line naming the request ("Command: add «name» to «category»"); cancelled: `cancelled`. The caller is not shown there (typing the password is the consent). Note decoded by `startup_flow::open_decrypted` (an undecodable note: `failed` with the startup's own message), the note's language applied, 2FA verified when enabled (failed or cancelled: `cancelled`).
5. `vault_add::add_to_note(settings, note_text, name, category, value, now, same)` (the value asked for only once every rule passed; it returns the text, and the name and category as stored): `parse_payload` with the note's categories; a note still holding a legacy history block (`snapshots`, written before the safety backups): `legacy_snapshots` ("open LockNote once and save"), nothing changed; rules above; the secret appended; `compose` of the tabs, prompts, secrets, attachments and session state as read; `settings.serialize`. Everything else is kept as it was (test: parsing the result gives the original blocks plus the secret).
6. `command_server::seal_added`: compressed under the write cap (over it: the save's own message, `save.error.too_large`), sealed with `duress::seal_payload` (the slots of the slot that opened, `DEFAULT_KDF`: the other slot is written back byte for byte, test), written with `storage::write_data`. Answer `ok` once written; the pipe is closed, then `finish_exit_once` (the swap helper promotes the save, the swap lock is released). Any failure: `failed` with its reason, logged, nothing promoted that was not written.
- Password, note text and value are in wiping buffers, wiped before exit.

### Logs

`%LOCALAPPDATA%\LockNote\cli.log` (`storage::log_cli_event`, apart from the swap log: a swap log modified in the last 5 minutes makes the next start write a note in `LockNote-crash.log` next to the exe, which an ordinary command must not do; the refusal of the command mode on a held swap lock still goes to the swap log) and stderr, in both modes: `INFO cli: request op=vault.add source= client_pid= mode=session|command`, `INFO cli: answered status= ms=`, `WARN cli: refused reason= [detail=] mode=`, `WARN cli: refused reason=no_request|no_client|invalid_value|pending_save|no_note`, `WARN cli: failed stage=open|compress|encrypt|write`, `WARN cli: added but not saved mode=session`, `WARN cli: accept failed err=`, `WARN cli: server not started reason=`. The detail of a refusal is the Windows or generator error (`Refusal::log_detail`). Never a name of secret, a category, a value, a password or a path of the user's files beyond the exe.

### Tests

- Unit and sequence tests: arguments and help (`features/cli/tests.rs`), protocol, pipe, route, note change (`features/vault_add`), command mode sealing (`ui/command_server.rs`), the open session's sequence with a fake (`ui/editor/command_flow.rs`).
- End to end (`ui/editor/command_e2e.rs`): the real `locknote-cli.exe` started as a process with LOCALAPPDATA/TEMP redirected, against the real session server of the test binary (a message-only window, `start_session_server`, `WM_COMMAND_REQUEST`, `run_command`), with `--exe` naming the test binary so the server check holds (every `vault add` of the tests names its `--exe`). Only the window's steps are a fake: a scripted user (Yes, No, locked, busy, lock during the question, a duplicate typed during the question, failed save) on an in-memory vault, with the real rules (`check_new` on `categories::effective`, the UI comparison), the note's generator options and the window's program label (`command_ops::program_label`). The window wiring it stands for (`events.rs`, `editor/mod.rs`) is pinned by a source test. Exit codes, the 1 MiB value cap and the 200-character name cap are asserted as numbers of this section, not as the product's constants; a success prints on stdout only, a failure on stderr only. Covered: help, version, usage errors, missing exe, generated values (never shown, the note's options, a generator refusal), stdin values (exact bytes, one trailing break removed, 1 MiB bound, bad values), duplicates ignoring case, categories ignoring case and accents, bad names and the 200-character bound, No, locked, busy, lock and duplicate during the question, failed save (secret kept, note left modified), requests in a row, and a pipe held by another program (nothing sent).
- The CLI tested is the one `cargo test` builds; `cargo test --bin locknote` does not build it, and a missing CLI or one older than its sources fails the test (`cargo build --bin locknote-cli` first). A CLI process gets 180 s (above `SERVER_WAIT`): its start can stall for seconds while the antivirus checks the children of a freshly built binary. Under `cfg(test)`, `log_cli_event` writes to `%TEMP%\locknote-test-cli-log`, never the real `%LOCALAPPDATA%\LockNote\cli.log`.
- Not automated (manual, on a copy of the exe, never the production exe): the real windows (question, unlock dialog, 2FA) and the command mode (`--command-server`), since tests never start LockNote.exe.

### Not in this version

Tokens for a program or an AI to read or use secrets (second delivery), other operations (list, read, edit, delete), creating a category, choosing a slot, showing the caller in the command mode's unlock dialog, cancelling a question when its caller ends. The automatic update replaces `LockNote.exe` only: a `locknote-cli.exe` of another version works with it while both speak protocol 1.

---

## 10g. Cloud backup folder

Status: built in 2.6.0 (2026-12-09) with 23 rotating names; **revised on 2026-12-09 for 2.7.0** (decisions of the owner, same day): backups named after their date and time, written after a save at most once per interval, the oldest deleted per three settings, the encryption moved to a worker thread, a clearer window with a button opening the folder. Module `src/features/cloud_backup`, glue `src/ui/editor/cloud_backup_ops.rs`, window `src/ui/dialogs/cloud_backup_dialog.rs`. Still: a local folder that a cloud sync client sends (Mon Écrin in the first place, any folder-sync client works), no network code in LockNote.

### Goal

Keep encrypted copies of the whole note outside the machine, without an account or a token in LockNote. LockNote writes full backups (§10d) into a folder the user picked; the user's sync client sends that folder. LockNote never talks to the cloud and never knows whether a file was sent.

### What a file holds

Exactly the export of §10d, through the same code (`build_current_backup`, then `backup::write_file`, which the export's `write_backup_file` calls too): every tab with the editor text synced first, the vault, the TOTP entries and `totp_2fa_secret`, the attachments, the prompts and the note's settings, minus what `portable_settings` strips (window and panel geometry, `active_tab`, `openbao_token`, `cloud_backup_dir`, `cloud_backup`, `duress`); `snapshots` is always empty (snapshots were removed, see §10d "Automatic safety backups"). Encrypted with the current note password and `DEFAULT_KDF` (Argon2id 64 MiB, 3 iterations, 1 lane), then read back, decoded and compared by counts (tabs, snapshots, secrets, attachments, prompts) before the rename; a mismatch is the `verify` failure.

### Cost in the service (facts of the target service, 2026-12-08)

Mon Écrin keeps no version of a file (`monecrin-core` `UploadService`, branch `UPDATE_BY_PATH`). Its Windows client sends a synced file deleted from the PC to the cloud trash by default (`monecrin-desktop-commun` `config.rs`, `DeletionMode::PushDeletions`), and the trash is kept 365 days by default (`trashRetentionDays`, a server setting) and counts in the user's quota. Each backup the retention deletes therefore stays in the trash until it expires or is emptied. Chosen knowingly on 2026-12-09 (dated names are easier to pick from on the service); the window and the user guide say it. Order of size: one backup of about 4 MB every 10 minutes of work, 8 an hour-day, gives about 12 GB in the trash after a year if it is never emptied.

### Settings

- `cloud_backup_dir` (string, default empty): absolute path of the folder. Empty = the feature is off (nothing is ever written, nothing is checked).
  - Refused when set (explicit message, nothing stored): not absolute, holding a line break, NUL, `[` or `]` (stored in the settings block, whose footer they could carry, same rule as the OpenBao fields), or not an existing directory at the moment it is chosen.
- `cloud_backup_interval_min` (0–1440, default 10): minutes between two automatic backups; 0 = after every save.
- `cloud_backup_keep` (1–100, default 15): the newest backups kept.
- `cloud_backup_daily_days` (0–365, default 7): also keep the newest backup of each of the last N days, today included; 0 = no.
- The three numbers are written only when not the default (the header of a note that never changed them stays the one earlier versions wrote); a value out of range read from a note is brought back into it, one that is not a number is ignored (WARN). Typed in the window, a value out of range or not a whole number is refused with its range and nothing is changed (the window opens again with the stored values).
- **This note's own**, all four: reset by `portable_settings` (never in an exported backup nor taken from another exe) and kept by an import (`keep_local_secrets` copies them from the current note), so an import never switches the backup off, points it elsewhere, or — with an old backup holding `keep=1` — deletes this note's backups at the next save.
- **Decoy** (§4 duress): reset by `decoy_settings`, and enforced, not only by that empty setting: in a decoy session (`duress::entry` = `Hidden`, `is_decoy_session`) the automatic backup, **Back up now** and the purge offer do nothing, and **File > Cloud backup...** is disabled (at startup and after each unlock) and returns at once if reached otherwise. A decoy session could otherwise choose the real folder and overwrite, or delete, the real notes' backups, whose names do not depend on the password. Nothing is logged about it (`import.log` is in clear). Known limit, like the missing button of the Security window: the disabled menu item can be noticed.
- The folder should be on a local disk, not under the share that holds the exe. Not enforced: documented in the user guide.

### File names (the whole contract of what LockNote may write or delete)

`<stem>` is the file name of the running exe without `.exe`, as it is (for `Y:\notes\LockNote-perso.exe`, `LockNote-perso`).

- A backup: `<stem>-YYYY-MM-DD_HH-MM-SS.lnbak`, the local wall clock of the write (`GetLocalTime`), fixed widths, ASCII digits: names sort like times. Only a name of exactly this form for this `<stem>` is read as a backup (`parse_name`: impossible dates or times, other stems, a stem that only starts like this one, extra extensions are not).
- The 23 names of the 2.6.0 format (`<stem>-daily-1-mon` … `-daily-7-sun`, `-weekly-1` … `-weekly-4`, `-monthly-01` … `-monthly-12`, `.lnbak`): never written again, never deleted by the rotation; deleted only on request (*Window*, *Password change*).
- A leftover `<name>.<pid>.tmp` of a crashed write of one of these names, older than one hour, is removed before a write; one whose write time is in the future or cannot be read is kept (warning). The Mon Écrin client never sends a `*.tmp` (`monecrin-desktop-commun` `crates/core/src/exclusions.rs`).
- Any other file in the folder is never touched. Two notes in one folder are told apart by their exe names; two exes with the same name in one folder would share one series (documented limit).
- Two backups in the same second get the same name: the second replaces the first (only possible with an interval of 0 and Back up now in the same second).

### When a backup is written

- **Due rule**: a backup is due when no backup of this note dated up to now exists in the folder, or the newest one is at least `interval_min` minutes old (wall clock, `Stamp::secs`). A backup dated in the future (clock change) does not hold the next one and is counted for a warning. A daylight saving change moves the wall clock by an hour: at worst one backup early or late.
- **Automatic**: after a successful save made by `on_save` (Ctrl+S, the command palette, auto-save) when due. On the UI thread only the session memory is consulted; the folder is read (due check, `store(.., only_if_due = true, ..)`) on the worker thread, so a slow or lost folder never blocks the window on a save. The snapshot (`build_current_backup`) and a copy of the password are taken on the UI thread; the encryption, verification, write and rotation run on a worker thread (`cloud-backup`): measured on 2026-12-09, release build, empty note, 160 ms to encrypt and 168 ms to verify (two Argon2id derivations, 64 MiB, 3 iterations), plus the folder's disk or share, above the quarter second a save may cost. One backup at a time: a save while one runs starts none (`Busy`). The thread's result is reported by the 200 ms tick (`poll_cloud_backup`, once no dialog is open and the note is not locked) or by the next flow that needs it. The password copy and the snapshot are wiped when the thread ends, also when it cannot start or panics (a guard wipes on drop); the copy decoded for the verification is wiped as soon as compared (`backup::write_file`). A backup of the real session that ends after a lock and an unlock with the duress password is dropped unseen: neither shown nor logged (its failure box would name the real folder), by the tick, a flow or the exit. A backup ended but not reported yet still counts as running, so a new one never replaces its result.
- **Close**: the close flow's save backs up when due, in place (the program ends next), after waiting for a running backup. After the message loop, a backup still running is waited for and logged (`finish_cloud_backup`, no box: the window is gone).
- Not after the save of the lock (auto-lock, Lock: `save_note`), never at the end of the Windows session (`end_session_save`), never while locked, never in a decoy session.
- **Session memory** (`Gate`, never saved): the newest backup known; while it is more recent than the interval a save does not read the folder. Another folder starts afresh; a purge clears it. After an automatic failure the next automatic try waits `RETRY_SECS` (1 hour; a remaining delay longer than that means the clock went back and does not hold the try), the memory being stored before the failure box so a run nested in its message loop sees it.
- **Manual**: **Back up now** writes a backup at once, in place, whatever the interval and the delay, after waiting for a running one.
- Accepted limits (decided 2026-12-09): the close and **Back up now** wait for a running backup without pumping messages, and run in place, so a folder on a lost share makes the window "Not responding" until the share times out; the window lists the folder on the UI thread when it opens (an explicit action). A close forced past stuck dialogs (`process::exit`) or the end of the Windows session can cut a running backup: its temporary file is removed an hour later at the next backup, no backup is lost.
- **How**: `backup::write_file`, as an export: encrypted with the current note password, temporary file, read back, decoded, counts compared, renamed into place.

### Retention

After each backup written: every backup of this note dated up to now is deleted unless it is among the `keep` newest or is the newest of one of the last `daily_days` days (today is the first). A backup dated in the future is neither deleted nor counted. The backup just written is the newest dated up to now and is always kept (`keep` ≥ 1). A failed write deletes nothing. A backup that cannot be deleted (held open by another program) is counted (`remove_failed`, WARN) and the new backup stays written: the result is a success.

### Failures (fail-fast, never a silent success)

- Folder missing or not a directory, unreadable folder, write, verify or rename failure, impossible local time, a worker thread that stops: the save itself already succeeded and stays so. No backup; a later save tries again (after `RETRY_SECS` for an automatic try).
- Automatic and close: the first failure of a session shows a message (`cloud_backup.failed`, with the stage and the folder) and the next ones of that session only log. Manual: every failure is shown. The warnings found before a failure are logged too.
- Log lines in `import.log` (no path, no content): `cloud_backup: ok trigger=auto|close|manual bytes= kept= removed=`, `cloud_backup: failed trigger= stage=locked|dir|clock|read_editor|thread|encode|write|verify|rename|list`, `WARN cloud_backup: backup dated in the future count=`, `WARN cloud_backup: old backups not deleted count=`, `WARN cloud_backup: stale temporary files left count=`, `WARN cloud_backup: temporary file write time unreadable count=`, `cloud_backup: folder set`, `cloud_backup: folder cleared by user`, `cloud_backup: settings interval_min= keep= daily_days=`, `cloud_backup: legacy cleanup removed= failed=`, `cloud_backup: purge removed= failed=`, `WARN cloud_backup: purge failed stage=list`, `WARN cloud_backup: purge not offered reason=no_program_name|list`, `cloud_backup: kept <n> after password change reason=user`.

### Window (File > Cloud backup...)

- **Folder sent to the cloud**: read-only field with the path, **Open the folder** (Explorer; a missing folder is said, never created), **Choose...** (folder picker, then the checks of *Settings*), **Turn off** (empties the folder setting after a confirmation; the files stay).
- **Settings**: the three numbers, one line each (label, field, unit and range).
- **State**: the last backup (local date and time read from its name, no decryption), the number of this note's backups and their total size, or "off", "none yet", "the folder cannot be read: …"; a running backup; the number of 2.6.0 files left, with **Delete the previous format's files** (shown only then).
- **How it works**: after a save at most once per interval, a full backup encrypted with the note password, named after its date and time (an example with this note's name); the oldest deleted per the settings; deleted files go to the service's trash and may count in the storage until it is emptied; LockNote cannot tell whether a file was sent; how to restore.
- **Back up now** (disabled when off), **Close**. The settings typed are taken with whichever button closes the window; refused with their range when invalid, and then the button's own action is not done either (said in the message). Blocked while locked; a window left open across a lock does nothing (issue 049 rule).
- Every text longer than a line is in a read-only text box: an nwg `Label` only shows as many lines as its text has line breaks (the 2.6.0 window cut its explanation after its first line, reported on 2026-12-09). Pinned by `no_text_longer_than_a_line_is_put_in_a_label`, which also bounds the one-line texts in the four languages.
- Settings and folder are changed in memory and the note marked modified: written with the next save, like any setting.

### Password change

The files stay encrypted with the password of their time. After a password change (Security dialog), a running backup is waited for (it may be writing a file with the previous password), then, when the folder holds files of this note (backups and 2.6.0 files), a confirmation offers to delete them with their temporary files. Yes: deleted (the sync client sends them to the cloud trash: said in the confirmation). No: kept (logged). Files that cannot be deleted are counted and shown with the folder. Not offered in a decoy session.

### Restore

Download a `.lnbak` from the service (Mon Écrin: website or app), then **File > Import full backup...** with the password the note had when that file was written (§10d import flow, unchanged).

### What the service sees

The file names (the exe name, the date and time of each backup), their sizes and when they appear or are deleted; never the content, encrypted by LockNote before it leaves the machine (§10d). Whoever gets a file can try passwords offline, slowed by Argon2id (64 MiB, 3 iterations): the password of the note is the only protection.

### Acceptance tests (written red first)

1. Names: label and file name of a time, exact parsing (other stems, a stem that only starts like this one, the 2.6.0 names, extra extensions, temporary files, wrong widths or separators, impossible dates and times), names sort like times, the 23 names of the 2.6.0 format.
2. Settings: defaults 10 / 15 / 7, range clamping; round trip, written only when changed, values out of range or invalid when read; never in a backup, not read from one, kept by an import; reset in a decoy (`every_settings_field_has_a_decision`, `every_settings_field_has_a_decoy_decision`).
3. Due rule: no backup, newer than the interval, exactly the interval, interval 0, a backup dated in the future.
4. Retention: the `keep` newest only; the daily history (today counts as the first day); a backup dated in the future neither deleted nor counted; fewer than `keep`.
5. Store with an injected writer: the file under its time, the oldest beyond the settings deleted; foreign files, 2.6.0 files and other notes never deleted; a failed write deletes nothing; a writer leaving no file; a missing folder (never created); a directory under a backup name; a backup held open counted and the new one kept; a backup dated in the future counted; stale temporary files of both formats removed, fresh and future ones kept.
6. Listing (backups, sizes, 2.6.0 files), purge after a password change (every file of this note only), cleanup of the 2.6.0 files only, folder checks.
7. A backup written through the real writer (`backup::write_file`) restores through `backup::decode` with the note password, and not with another.
8. Sequence tests with a fake: off, decoy (nothing, nothing logged, for the three triggers), first save starts the worker thread, its end reported by the tick once, a save while it runs (`Busy`), saves within the interval read nothing, a recent backup in the folder holds the next one, interval 0, a backup dated in the future, another folder, locked, automatic failure shown once and retried after the delay, a worker thread failure shown once and delaying, clock moved back, memory stored before the box, success clearing the delay, Back up now (in place, ignores interval and delay, every failure shown, waits for and reports a running backup first), the close (waits, then in place when due; waits even when turned off), the end of the program (waits, logs only), impossible local time, warnings logged on failure, settings typed (ranges), password change (waits for a running backup first; Yes / No / partial / decoy). A source test pins the hooks: after `on_save`, the close flow's save, the tick; never in `save_note`, the lock or the end of the session; purge offered by the Security dialog.
9. Window: state texts (off, none, unreadable, newest/count/size, running, 2.6.0 files), the explanation with the example name, no long text in a label, one-line texts bounded in the four languages.
10. i18n: every key in en, fr, es, de.

### Documentation to update with the code

README (en, fr), user guides (en, fr, section 20a), `CHANGELOG.md`, §6 settings table, §10d table. Done with the code on 2026-12-09.

### Tests

`cargo test cloud_backup` (module, glue, window as listed above). Settings: `cloud_backup_dir_roundtrip_and_written_only_once_set`, `a_cloud_backup_dir_that_cannot_be_stored_is_neither_written_nor_read`, `cloud_backup_settings_roundtrip_and_are_written_only_when_changed`, `cloud_backup_settings_out_of_range_or_invalid_are_not_taken_as_they_are`. Backup: `the_cloud_backup_folder_never_travels`, `the_cloud_backup_settings_never_travel`, `an_import_keeps_this_notes_cloud_backup_folder`, and the compile-time decision lists; decoy: `a_decoy_never_writes_into_the_cloud_backup_folder`. Not automated (manual, on a copy of the exe, never the production exe): the window, the folder picker, Open the folder and a real sync client.

---

## 11. UI Specification

### 11.1 Main Window (EditorForm)

**Layout** (top to bottom):
1. **MenuStrip** — File, View, Tab, Edit, Tools, Help, 📎 (attachments toggle)
2. **TOTP Toolbar** (optional) — lock icon, dropdown, progress bar
3. **TabBar** — horizontal tab strip with + and Vault buttons
   - DPI: every size below is the 96-DPI design; `tab_layout::StripMetrics::for_dpi` scales it to the DPI of the main window (`GetDpiForWindow` via `lock_card::window_dpi`, rounding of `dialogs::metrics::scale`; the tab gap stays even, lines stay >= 1 px). `layout_controls`, the painting, the text measurement and the click handlers all take the same metrics; `WM_DPICHANGED` runs `layout_controls` and repaints the toolbar buttons (the window keeps its size). The manifest (`build.rs`, `dpiAware true/pm`) is unchanged.
   - Look (`ui/editor/tab_paint.rs`, geometry in `ui/tab_layout.rs`): 36 px strip in `palette.chrome`, double-buffered; tabs sit on the bottom edge with a 4 px gap and 18 px horizontal padding. The active tab uses `palette.editor_background` (joins the editor), 8 px rounded top corners, 2 px `palette.accent` line on top, `text_primary` text; inactive tabs are transparent with `text_secondary` text (no hover state). A tab with a color shows an 8 px dot of that color before its name. Click hit-testing of the close box shares the painting geometry: `tab_layout::click_closes` tests the box at the height and DPI the strip was laid out with (`TabLayout::metrics`), as painted. Tab names are measured (`TabTextMeasurer`) and drawn in Segoe UI 15 px (`StripMetrics::font_height`, scaled).
   - Buttons (`ui/editor/toolbar.rs`): Lock, Attach, TOTP, Vault are owner-drawn rounded buttons (radius 6) in the slots of `tab_layout::toolbar_slots`. Idle = `chrome` fill, `chrome_border` edge, `text_secondary`; hot (pointer over, tracked with `TME_LEAVE`) = `surface_light`, `text_primary`; pressed = `border`; open panel = `accent` (`accent_hover` when hot) with the most readable of `text_primary`/`chrome`/white/black; keyboard focus = 1 px inner ring (`accent`, or the label colour on an open panel), drawn only when the focus came from the keyboard: a click marks the button as mouse-focused (`WM_LBUTTONDOWN` in the hover subclass), a navigation or activation key on the button (Tab, Enter, Space, arrows, without Ctrl or Alt: `toolbar::key_shows_focus`) or the loss of focus clears the mark (`toolbar::is_mouse_focused`); modifiers and shortcuts such as Ctrl+S keep it, so a clicked button never shows the ring even after the keyboard has been used elsewhere (Windows then stops sending `ODS_NOFOCUSRECT`). The count badge inverts the button (accent badge, or the label colour when the accent is under 3:1 against the button). The padlock glyph is 10 x 14 px, centred (`toolbar::lock_glyph`). At other DPIs the button height (24 px), corner radius, padlock, label font (Segoe UI 17 px, the global nwg font, not scaled by nwg: the label is drawn with a scaled copy), badge (`toolbar::badge_rect`, 7 px per digit + 6, 13 px tall) and badge font (10 px) are scaled. Each button has a tooltip (`menu.toggle.*` strings), dark in the Dark theme. Labels and glyphs >= 4.5:1 and badges >= 3:1 in every state, both palettes (pure tests)
   - Accessibility (`ui/accessibility.rs`): the tab strip and the panel grip answer `WM_GETOBJECT` (`OBJID_CLIENT` only, other ids go to `DefWindowProc`) with a minimal MSAA `IAccessible` (`#[implement]`, the `windows-core` crate already built by `windows`, features `Win32_UI_Accessibility` and `Win32_System_Variant`) that answers from a snapshot (`accessibility::Tree`) kept in a mutex-guarded registry keyed by window. The strip publishes it after each paint (`tab_paint.rs`, `accessibility::tab_strip_tree`, from the layout that was painted): role `ROLE_SYSTEM_PAGETABLIST` named `a11y.tab_strip`; one `ROLE_SYSTEM_PAGETAB` child per tab in tab order, named with the tab name (no modified bullet), state `SELECTABLE` (+ `SELECTED` for the active tab, `OFFSCREEN` and no location for a tab listed under "..."), description `a11y.tab_modified` and `a11y.tab_color` ("color {color}", only when the colour draws a dot), default action `a11y.action_switch`; then "+" (`ROLE_SYSTEM_PUSHBUTTON`, `a11y.new_tab`) and "..." when shown (`ROLE_SYSTEM_BUTTONDROPDOWN`, `a11y.more_tabs`), default action `a11y.action_press`. A new snapshot sends `EVENT_OBJECT_SELECTION` (active tab changed or renamed), `EVENT_OBJECT_NAMECHANGE` (rename) or `EVENT_OBJECT_REORDER` (tab added, closed, moved, "..." shown or hidden) with `NotifyWinEvent` on the client object (`OBJID_CLIENT`, the one that holds the children; `accessibility::notifications`), after the registry lock is released; none for the first snapshot; only `WM_NCDESTROY` drops the snapshot, never a paint. No focus event: the strip never takes the keyboard focus. The grip (`ROLE_SYSTEM_GRIP`, `a11y.panel_grip`) is published when asked, in the UI language of the moment. The parent, own location and own state come from `CreateStdAccessibleObject`; `accNavigate`, `accHitTest`, `accLocation`, `accSelection` are answered from the snapshot (`accHitTest` gives `VT_EMPTY` for a point outside the window). The window calls go through `accessibility::WindowHost` (`LiveHost` for the real window, a fake in the tests). While the window is hidden (lock screen) no child is exposed (`accessibility::exposed`). `accDoDefaultAction` / `accSelect` post the same messages as a click (`WM_APP+1`, then `WM_APP+6` for a tab) and are refused with `E_ACCESSDENIED` while the main window is disabled (a dialog is open, `accessibility::may_act`). `WM_NCDESTROY` drops the window's snapshot (`accessibility::forget`). The snapshot holds names and colours only, never note text. The lock button's window text is `a11y.lock_button` (the owner-drawn padlock does not paint it), the other toolbar buttons are named by their label.
   - Pop-up menus (editor context menu, tab context menu, "..." overflow menu, menu bar drop-downs) are native menus; `dark_chrome::apply_popup_menu_theme` (SetPreferredAppMode ForceDark in Dark, Default in Light) themes all of them
4. **SearchBar** (hidden by default) — find/replace panel
5. **LineNumberTextBox** — main editor with gutter
6. **VaultPanel** (open at launch, closable) — secrets management, right side
7. **AttachmentsPanel** (hidden by default) — file attachments, right side (left of Vault)
   - **Side panel width** (Vault / TOTP / Attach / Prompts): one panel is open at a time. A 5 px grip (`chrome` colour, `IDC_SIZEWE` cursor, `ui/editor/panel_grip.rs`) sits between the editor and the open panel; dragging it with the left button resizes the panel live, and the width is written to the panel's setting (`vault_panel_width`, `totp_panel_width`, `attach_panel_width`, `prompts_panel_width`) in memory on release, only when the width shown changed (a click, or a window too narrow to let the panel move, keeps the setting). Persistence: the width is kept for the session, lock/unlock and imports included (`side_panel::keep_machine_panel_widths`, used by both unlock paths and `apply_backup`); it reaches the disk with the next save of the note (Ctrl+S, auto-save, save on close). Resizing alone does not mark the note modified, and closing without saving (Ask → No, or `save_on_close=never`) does not write it: the next launch shows the last saved width. Defaults 300 / 280 / 280 / 320 px. Bounds (`ui/side_panel.rs`, pure tests): at least 220 px, and the editor always keeps 200 px (gutter and grip not counted), so a small window shrinks the panel below 220 px, down to 0, and it regrows with the window; the stored value stays in 220–8000. The tree, lists, reveal field and status labels follow the width (20 px of margins); buttons stay anchored on the left. A click without a move stores nothing. A drag is ignored while the note is locked, dropped if the note locks during it, the mouse capture is lost (Alt+Tab, a dialog) or another panel is opened meanwhile (shortcut): the panel goes back to its stored width. The grip is hidden while locked. Widths are machine state: not in a full backup, not taken from an imported one
8. **StatusStrip** — word count, character count, line count, caret position (§11.3a)

**Window Title**: `"LockNote"` or `"LockNote *"` (if modified)

**System Tray**:
- Icon in notification area when minimized (if `minimize_to_tray` enabled)
- Double-click restores window
- Context menu: Restore, Quit

### 11.2 LineNumberTextBox (Editor Control)

**Components**:
- Left gutter panel (BufferedPanel) with right-aligned line numbers
- RichTextBox as main editor

**Gutter**:
- Width: `gutter_width` = `max(40, digit_count * 10 + padding + 4)` pixels (`content.rs`, shared by `layout_controls` and `paint_gutter`)
- Shown or hidden (issue #26): View > Line Numbers (checkable, `menu.view.linenumbers`) toggles `show_line_numbers`; `shown_gutter_width` is 0 when hidden, `layout_controls` hides the gutter window (`SWP_HIDEWINDOW`) and `editor_columns` gives its width to the editor; `paint_gutter` draws nothing. Like word wrap, the toggle does not mark the note modified: the next save writes it (the final save at close included). The menu checks (word wrap and line numbers, `sync_view_menu`, tested through `view_menu_checks`) follow a backup import and an unlock, both of which replace the settings
- Padding: 14px right; numbers right-aligned in `gutter_text`, the caret line's number in `text_primary`; no separator line
- The caret line is refreshed on the 200 ms highlight timer tick (no selection-change hook), plus every normal repaint
- Redraws on scroll, resize, text change
- The RichEdit has a 20px left inner margin (`EM_SETMARGINS`, `EDITOR_LEFT_MARGIN`)
- **Line spacing** (`surface.rs`): every paragraph has `PARAFORMAT2.dyLineSpacing` = 30 (1.5 lines) with `bLineSpacingRule` = 5 (multiple of a line, in 20ths). `line_pitch(natural)` = `(natural * 30 + 10) / 20` is the distance between two line tops (24 px font line -> 36 px). With rule 5 RichEdit adds the extra space below the glyphs, so a glyph keeps its offset from the `EM_POSFROMCHAR` line top and the gutter, which draws each number at that top, stays aligned; rules 3 and 4 push the glyphs down and are not used. The gutter's fallback position for a line RichEdit cannot place and its row height use the same `line_pitch`. `WM_SETTEXT` resets the paragraph format, so the editor subclass re-applies it after every text replacement; applying it restores the selection, the modified flag, the undo state and masks `EN_CHANGE` (presentation only: the saved text is unchanged, nothing is written to the document)
- Proven by live RichEdit tests (`surface.rs`, `live_*`): pitch for 18/24/33/41 px fonts, glyph rows identical with and without spacing, gutter glyph rows equal the editor's rows line by line; like every live RichEdit test, they hold `live_rich_edit::guard()` and so never run at the same time as another one
- **Current-line band**: while the selection is empty, the caret line (its whole spaced height) is tinted. RichEdit paints its own background, so after each `WM_PAINT` the band is alpha-blended (`CURRENT_LINE_ALPHA` = 15/255, about 6 %) in `editor_text` colour over the update rectangle only, with the caret hidden meanwhile. Text pixels already have that colour and do not change; the background moves 6 % towards it; occurrence highlights are tinted by the same 6 %. No selection: no band, so selection colours are untouched. The band is not a character or paragraph attribute: it does not change the text or the saved data, and it follows the caret without an `EN_CHANGE`. The gutter paints the same band behind the caret line's number (`surface::current_line_rect` serves both)
- Contrast (pure tests, both palettes): editor text and gutter text >= 4.5:1 on their background, editor text and the caret-line number >= 4.5:1 on the band, a highlighted match under the band stays >= 4.5:1 with the text
- **Scrollbars**: `SetWindowTheme(DarkMode_Explorer)` on the RichEdit in the Dark theme, `SetWindowTheme(NULL, NULL)` (the control's default theme) in Light; a failure is reported once on stderr (`WARN editor_surface: ...`) and the previous bars stay
- **Colours**: `EM_SETBKGNDCOLOR` = `editor_background` and `EM_SETCHARFORMAT(SCF_DEFAULT, CFM_COLOR)` = `editor_text` (no `CFE_AUTOCOLOR`), at build and on a live switch; the text, modified flag, undo stack and selection are untouched. A refusal logs `WARN theme: ...`. The selection colour is the system's (RichEdit has no per-theme selection colour)

**Status bar** (`content.rs`):
- 28px high (`STATUS_BAR_HEIGHT`), positioned by `layout_controls` (the control has CCS_NORESIZE | CCS_NOPARENTALIGN); fully custom-painted by a subclass handler (`bind_status_bar_paint`): `chrome` background, 1px `chrome_border` top line, `text_secondary` text; the "saved" dot is `theme::status_saved_color` (green tab colour, darkened to 3:1 on the chrome)
- Left: words / characters / lines (the part texts set by `update_status_bar`). Right, in order: caret position (`status.caret`, §11.3a; hidden when it does not fit), save indicator (7px dot, green = saved, `accent` = modified, text `status.saved` / `status.modified`), padlock in `accent` + `status.encrypted`, then the detected encoding (Pro)
- Middle (issue 057): the full path of the LockNote file of the session (`EditorForm::exe_path`), from one gap after the counters to one gap before the save dot (`PathSlot`); `DT_PATH_ELLIPSIS` shortens it in the middle, keeping the file name, when it does not fit; not drawn when that room is under `STATUS_PATH_MIN_WIDTH` (60 px). Nothing else moves for it. The slot is always sized on the path, also while the click feedback is shown in it. Hand cursor over it (client area only); a left click (button pressed and released on it, mouse captured meanwhile; a drag that only ends there does nothing) copies the full path to the clipboard (Unicode text; the clipboard guard is not armed: a path is not a secret) and shows `status.path_copied` (or `status.path_copy_failed`, with `WARN status_bar: clipboard ...` on stderr) in its place for 2 s (timer on the status bar window)
- Pure layout in `status_layout`, covered by unit tests (`status_path_*` for the path)

**Double-click**:
- Selects the whole whitespace-delimited word (`char::is_whitespace`; U+00A0 splits, U+200B does not; CJK without spaces is one word)
- Nothing is stripped: the selection is exactly the text between whitespace (`Pass@word1!`, `(mot),`, `fin.`, `user@x.com.` are selected as is). The editor mostly holds secrets, and any punctuation rule would truncate some password
- Nothing is copied to the clipboard (copy is an explicit Ctrl+C). There is no "slow double-click" fallback: only the system double-click selects a word

**Occurrence Highlighting**:
- Triggers on selection change with 200ms debounce
- Requirements: selection ≥ 2 bytes and ≤ 256 characters, on one line as the editor shows it (no CR, LF nor form feed, `features/text_lines`), no leading/trailing whitespace (the search is O(n·m))
- Known issue: re-applying the selection loses its direction (issue 051)
- Highlights all occurrences (case-insensitive) except the selection itself
- Highlight color: `Theme.MatchHighlight`
- Clears previous highlights before applying new ones
- Caches `lastHighlightedWord` to skip redundant work

**Context Menu**: Cut, Copy, Paste, Paste plain text, Select all

**Drag & Drop**:
- File drop: reads file as text, inserts at cursor (up to 1.2.x the Public edition refused it)
- Text drop: inserts directly

**URL Handling**: clicks on detected links open in default browser.

**Reading the text** (`src/ui/editor_text.rs`):
- RichEdit keeps an unpaired surrogate (measured on Windows 10.0.26200: `WM_SETTEXT`, `EM_REPLACESEL` and `WM_CHAR` store one; an emoji typed as two `WM_CHAR` passes through that state). nwg 1.0.13's `RichTextBox::text()` turns such a text into the literal `"Decoding error"`; no code reads the editor through it (structural test `no_code_reads_the_editor_through_nwg_text`).
- Both readers call `GetWindowTextLengthW` + `GetWindowTextW` ("\r\n" breaks) into a buffer wiped on drop. Copying nothing from a non-empty control, or more units than announced, is `EditorTextError::ReadFailed`; no window is `NoWindow`.
- **Strict** (`EditorForm::get_content`, `read_strict`): for every path that stores, exports, encrypts or moves the text, or writes part of it back: save (all callers), tab switch / new tab / close tab / tab drop / Search All tab change, safety backups (automatic, manual, pre-import, pre-update), backup export, text export, steganography, regex Find and Replace, line commands, Convert Case, Tab / Shift+Tab on a selection. Invalid UTF-16 is `EditorTextError::InvalidUtf16 { unit, line, count }` (`unit`: index in the WM_GETTEXT text, not a RichEdit position). The action is refused before anything changes and the user gets `editor.text.title` / `editor.text.invalid` (the line and the count; no content is logged or shown). A save returns `SaveFailure::Failed` with that text, so Ctrl+S and autosave show it, the close question and the lock retry carry it, and the end of the session is blocked. A refused tab switch leaves the tab bar, the editor text and its undo history as they were.
- **Display** (`EditorForm::display_content`, `read_display`): for what only shows something or computes positions (status counts and caret, gutter, occurrence highlights, double-click, Select All, bullet toggle, list Enter / Ctrl+Enter, Go to Line / Heading, EN_LINK, Find prefill, Search All, Compare with Last Save, print). Each lone surrogate becomes one U+FFFD, also one UTF-16 unit, so positions still match the RichEdit's. This text is never stored nor written back. The readers run from `EN_CHANGE`, typing and the timers only log a failure (never a dialog: a modal loop between the two halves of an emoji would split it).
- No repair is offered: the user deletes the character (a lossless policy would need a format change). After the message of a refused user action, `tell_unreadable` selects the first lone surrogate (`select_first_lone_surrogate`: its WM_GETTEXT index minus the "
" pairs before it, then `EM_SETSEL` + `EM_SCROLLCARET`), if no lock happened meanwhile (`still_valid(epoch)`), so Delete removes it. A refused save does not select: autosave runs it, and selecting the first half of an emoji being typed would let its second half replace it.

**Reading an input field** (`src/ui/field_text.rs`):
- An EDIT control (nwg `TextInput` / `TextBox`: single-line, `ES_PASSWORD`, `ES_NUMBER`, multiline) keeps an unpaired surrogate too (measured on Windows 10.0.26200 with `WM_SETTEXT`, `EM_REPLACESEL`, `WM_CHAR`). nwg 1.0.13's `text()` returns the literal `"Decoding error"` for it, and `""` when `GetWindowTextW` fails, in an unwiped buffer. No production code in `src/ui` calls `.text()` on a field (structural test `no_production_code_reads_a_field_through_nwg_text`; the only `.text()` left are the strict RichEdit readers, which return a `Result`).
- `read` (strict): `read_units` (wiped buffer) then `decode_exact`, which computes the exact UTF-8 length first and allocates a `Zeroizing<String>` once (no grown and freed copy of a secret). Errors: `FieldTextError::NoWindow`, `ReadFailed`, `InvalidUtf16 { unit, count }` (an EDIT position, a line break counted as two units; never shown).
- `read_masked` (passwords and passphrases the user types again, a generated password): on an error, logs `WARN field: masked field refused field=<id> reason=<kind>` (no content), empties the field, focuses it, shows `field.text.invalid.masked` (or `field.text.unreadable`) in the dialog's error line (a message box in the SSH key load dialog), and the action stops: nothing is compared, decrypted or stored, and no attempt is counted (unlock dialog, lock screen and curtain with their backoff, password confirmation, backup import, SSH key load). A password set through LockNote is always valid text, so the refusal gives no oracle. The backoff refusal stays first.
- `read_visible` (names, prompt fields, a shown secret value, TOTP secret and codes, 2FA code, SSH key comment and vault name, Go to Line, the Find & Replace term of Next / Previous / Replace / Replace All and the replacement): on an error, logs `WARN field: visible field refused ...`, keeps the text, selects the first invalid unit (`EM_SETSEL` in EDIT positions), focuses the field, shows `field.text.invalid`. A 2FA code refused this way is not counted as an attempt.
- Fields read as they are typed (`EN_CHANGE`) never refuse with a dialog nor select (that would split an emoji typed as two `WM_CHAR`): the strength meters keep their last value, the TOTP link empties, the generator's length and symbols fields show `field.text.invalid.typing` with an empty password. The strength meters and the TOTP link read through `read_typing`: an invalid character is waited out quietly, a missing window or a failed read is logged `WARN field: typed field unreadable field=<id> reason=<kind>` (no content), never dropped silently.
- `read_kept` (the hidden value of a vault secret, which may exist nowhere else): on an error, logs `WARN field: hidden field refused, kept ...` (no content), leaves the field as it is, focuses it and shows `field.text.invalid.hidden` (Show reveals it selected); Copy and OK copy or save nothing, and a second OK is refused the same way (never an emptied value).
- Order: create password, SSH key generation and the steganography password read both fields strictly before the length check and the comparison. The secret dialog's Hide reads the shown value strictly: a refusal selects the invalid unit and leaves the view, both fields and the button unchanged. The button's label follows the language (`vault.show` / `vault.hide`), so it matches the label `field.text.invalid.hidden` names. Its Show moves the hidden value's raw UTF-16 units (`read_raw`, `write_units`, wiped buffers; `\n` becomes `\r\n` unit by unit) into the multi-line view without decoding them, empties the hidden field, switches, then selects the first invalid unit with `field.text.invalid`: nothing of the secret is lost (live sequence tests in `secret_edit.rs`).
- The dialog style pass (`dialogs/style.rs`) never reads the text of an Edit control (a pre-filled secret would be copied into an unwiped `String`). A structural test bans `.text()` on fields (the editor's strict readers are allowed by file and receiver) and direct `GetWindowTextW` outside caption and title readers, in production code of `src/ui` (only `#[cfg(test)]` items are skipped).
- `read_display` (lossy, U+FFFD): only for filters that store nothing: Search All, the vault and prompts searches, the command palette, Go to Heading, the live Find count. A read failure there is logged as `WARN` and shown in the list status where there is one.
- A password set before this fix with half an emoji in it is the literal `Decoding error`. No silent retry with that string is made: the user types it (CHANGELOG, user guides).

### 11.3 SearchBar

**Modes**:
- **Find only** (Ctrl+F): height=32px, search field + Find Next button
- **Find & Replace** (Ctrl+H): height=62px, adds replace field + Replace/Replace All buttons

**Find Next**:
- Case-insensitive `IndexOf` from `lastIndex + 1`
- Wraps to beginning when reaching end
- Selects and scrolls to match
- Shows "Text not found" if no match

**Replace**:
- If current selection matches search term (case-insensitive): replaces selection
- Adjusts `lastIndex` by length difference
- Then calls Find Next

**Replace All**:
- Builds new string with all replacements (case-insensitive)
- Shows count: "N replacement(s) made"
- Resets `lastIndex`

**Keyboard**: Enter = Find Next / Replace, Escape = hide and refocus editor

**Regular expression** (Rust Find / Find & Replace windows, `ui/dialogs/find_replace.rs`, `ui/dialogs/regex_search.rs`): a `search.regex` check box, not saved, unchecked at each opening; no shortcut. Crate `regex` 1.x without default features (`std`, `unicode-case`, `unicode-perl`): `\w`, `\d`, `\s`, `\b` and case folding are Unicode-aware, `\p{..}` classes are not available and count as invalid. Multi-line mode (`^`/`$` at each line; the text is searched with its `\r\n` / `\r` breaks as `\n`, but a form feed stays a form feed: although the editor shows it as a line break, `^`/`$`/`\n` do not see it as one, `\f` and `.` match it); Match case off = case-insensitive (accented letters included); Whole word = `\b(?:pattern)\b`; `\n` matches a line break. Counter `n / total`; an invalid pattern, or one over `REGEX_SIZE_LIMIT` (1 MiB of compiled program), shows `search.regex.invalid` and matches nothing; an empty pattern does nothing. Replacement: `$1`, `${2}`, `${name}`, `$$` (write `${1}x` before a letter). Replace acts only when the selection is exactly a match, else moves to the next; Replace All is one undo step per match. Zero-length matches always advance (Next, Previous, Replace All terminate).

### 11.3a Editor commands (Unreleased)

None of these commands adds a setting or changes the note, settings or `.lnbak` format: lists, headings, diffs, zoom and caret position are computed from the text or kept in memory. Every command that edits the text is refused while the note is locked or under the lock curtain, and is one undo step.

**Undo across tabs** (`tab_ops.rs`): all tabs share one RichEdit, so its undo/redo history is emptied (`EM_EMPTYUNDOBUFFER`) every time the editor shows another tab: tab click, overflow menu, Ctrl+Tab / Ctrl+Shift+Tab, new tab, closed tab, reopened closed tab, steganography extraction opened in a new tab, and the tab rows of the command palette and Search All Tabs (`tab_ops::switch_editor_tab` loads the tab's text, then empties the history). Undo can never bring one tab's text into another; the history of the tab left is not kept (known limit, not per-tab history). Presentation-only format passes (occurrence highlights) run inside `tom::without_undo` (TOM `ITextDocument::Undo(tomSuspend/tomResume)`, `src/ui/editor/tom.rs`), since in rich-text mode `EM_SETCHARFORMAT` is an undo action: they never become an undo step. `tom::selection_ends` returns (anchor, active end), as `EM_GETSEL` always gives start <= end.

**Undo history left suspended** (`undo_watch.rs`, `tom.rs`): the font (`surface::set_font`: zoom, Preferences, imported backup, startup), the colours (`surface::apply_palette`: startup, live theme switch) and the occurrence highlights (`tom::without_undo`) suspend the history with `tomSuspend` and resume it with `tom::resume_undo` (`tomResume`, one retry). Each returns the outcome as a typed error: `UndoError::NotSuspended` (history untouched; `without_undo` then does not run its pass; the colours are applied and may be an undo step) or `UndoError::NotResumed(UndoStuck)` (the history may stay suspended). `set_font` keeps its contract: `Err` = the editor did not take the font; `Ok(FontApplied { undo })` = it took it, `undo` tells whether the history came back. The window notes every outcome in `undo_history: Cell<UndoHistory>` (`Live` / `Stuck` / `StuckTold`; `NotSuspended` leaves it unchanged, a resume that works returns it to `Live`, `NotResumed` gives `Stuck` unless already `StuckTold`) and shows nothing there. The highlight timer tick (200 ms) is the only place that tells: when the state is `Stuck`, the window is not locked or under the curtain and no modal is open, it sets `StuckTold` then shows `inform(editor.undo_stuck)`. So Ctrl+wheel steps, highlight passes at every tick and the ticks inside the box's own loop give one box, never in the middle of a flow; a new failure is told again only after the history came back. The tick takes `lock_epoch()` before the box: when a lock ran in the box's loop (`lock_flow` cancels open dialogs, so the box closed unread) and the state is still `StuckTold`, it goes back to `Stuck` and the alert is shown again after unlocking. `tomSuspend` / `tomResume` is an on/off switch, not a nesting counter (two suspends then one resume bring the history back; an extra resume does not cancel the next suspend): checked by the live test `tom::tests::live`, which is what makes `NotResumed` followed by a working resume -> `Live` right. Known limits: the alert is held while any modal is open, Find & Replace included, so replacements made in that window after the failure are told only when it closes; the box opens on a timer tick, so a key typed at that moment (Enter, Space) can close it. Every outcome is logged (`ERROR undo: ...`, `INFO undo: ... resumed`, `WARN undo: telling the user ...`). No setting or format change. The `windows` crate gains the features `Win32_UI_Controls_RichEdit` and `Win32_System_Com` (no new crate).

**Block indent / outdent** (`indent.rs`, keyboard only):
- Tab with a selection over 2 lines or more inserts one `\t` at the start of every touched line (empty lines included); Shift+Tab removes one leading `\t` per line, else up to 4 leading spaces. A line where the selection ends at column 0 is not touched, so a whole line selected with its break (Home, Shift+Down) is indented, not replaced. Afterwards the selection covers the touched lines; when it ended at column 0 it still ends at column 0 of the next line, so Tab again acts on the same lines.
- Tab with no selection or a one-line selection inserts `\t` in place of the selection (unchanged). Shift+Tab with no selection or a one-line selection removes one level from the current line, the caret moving left with the text; nothing to remove = no change, selection kept.
- Ctrl+Tab / Ctrl+Shift+Tab still switch tabs. Known limits: an indented bullet (`\t• a`) is no longer a bullet for Enter and Ctrl+.; after an outdent a backward selection becomes forward.

**Lists** (`lists.rs`): Enter on a line starting with `N. ` or `N) ` (N = 1 to 9 digits, optional leading spaces/tabs) inserts a line break plus the same indentation, N+1 (no leading zeros: `007. ` -> `8. `) and the same punctuation. Checkboxes: `[ ] `, `[x] `, `[X] ` at line start, optionally after indentation and/or a `• ` or `- ` bullet; Enter continues with `[ ] ` and the same indentation and bullet. Enter on an empty numbered or checkbox item clears the line and adds none. Ctrl+Enter toggles `[ ]` <-> `[x]` on the current line, or inserts `[ ] ` after the indentation and bullet (`1. task` -> `[ ] 1. task`). With a selection, Enter is the plain RichEdit Enter. Bullets unchanged: Ctrl+. toggles `• `; Enter continues a `• ` list only when the bullet starts the line.

**Line operations** (`line_ops.rs`, pure part `features/line_ops`):
- **What a line is** (`features/text_lines.rs`, the one definition shared by the line commands, Go to Line, the caret position and line count of the status bar, the gutter width, Tab indent, lists, Ctrl+., Go to Heading, Search All Tabs and Print): the lines RichEdit shows. A line ends at `\r\n`, a lone `\r` or `\n`, or a form feed U+000C, which RichEdit keeps in the text (`WM_GETTEXT`) and shows as a line break; `\f\r\n` is two breaks; each break is one RichEdit position. Vertical tab, U+2028 and U+2029 are read back as `\r\n`; NEL (U+0085) ends no line (live oracle `live_line_ranges_match_richedit_lines`). A form feed comes in with a loaded or imported text, a paste (an RTF `\page`) or Paste as Plain Text. Pure text work: word wrap never changes what a line is.
- Breaks keep their place: Alt+Up/Down, Sort and Remove Duplicates put the lines back between the breaks of the block in their order (a form feed stays a form feed, any other break is written as a paragraph break; fewer lines keep the first breaks), so `a\fb\r\nc` sorted descending gives `c\fb\r\na`. Trim never removes a form feed (it is a break, not trailing white space); Join joins across it. Ctrl+D inserts its copy after a paragraph break. A move of identical lines changes nothing in the text (no undo step, not modified) and only moves the selection, scrolled into view. A replacement that is a lone form feed (Trim on ` \f `, Shift+Tab on `\t\f\t` all selected) goes through TOM `ITextSelection::SetText`, one undo step: `EM_REPLACESEL` and `EM_SETTEXTEX` turn a lone `\f` into a CRLF (`edit_ops::replace_selection_on`, live tests in `line_ops.rs`); should TOM fail, the error is logged and `EM_REPLACESEL` applies the edit with a paragraph break instead.
- Alt+Up / Alt+Down move the current line or every line touched by the selection by one line; the selection keeps its direction (anchor and active end both move), the caret its column. Nothing at the first/last line. One undo step per move (auto-repeat included). No menu entry.
- Edit > Lines (after Delete Line): Sort Lines Ascending / Descending (`LCMapStringEx` sort keys of the user locale, `vault_panel::sort_key_user_locale`, `LINGUISTIC_IGNORECASE | LINGUISTIC_IGNOREDIACRITIC` as the vault tree; stable merge sort, ties kept in their order; empty lines first ascending; a comparison failure leaves the text unchanged and shows `lines.error.title` / `lines.error.sort` with the cause in words (`VaultTreeError::user_message`, the one wording place of the locale errors; the Windows call and its code stay in the `ERROR lines:` log)), Remove Duplicate Lines (exact, first kept), Join Lines (one space, leading whitespace of joined lines removed, first line keeps its indentation), Trim Trailing Whitespace (`char::is_whitespace`).
- Scope: lines touched by a selection spanning 2 lines or more (a selection ending at column 0 excludes that line), else the whole tab minus the empty line after a final break (as Ctrl+A). The result lines are selected. A no-op adds no undo step and does not mark the note modified.
- Duplicate Line (Ctrl+D) inserts a copy of the line holding the selection start under it, caret at the end of the copy; Delete Line (Ctrl+Shift+K) removes that line with its break (the break before it for the last line), caret at the start of the removed range; nothing on an empty tab. Insert Timestamp (F5) replaces the selection (`insert_at_selection`, no position computed). Each is one undoable `EM_REPLACESEL` after `EM_STOPGROUPTYPING` (one undo step, scroll kept), never `set_text` (`WM_SETTEXT` empties the undo history). Positions are RichEdit positions (UTF-16 units, a break = 1; Select All's final mark = the end); a selection start that does not fall on the text leaves it unchanged and shows `lines.error.title` / `lines.error.mapping` (the cause in words, see below). Go to Line (Ctrl+G) shows the caret line as the status bar counts it (`current_line`), accepts up to the number of lines shown (`shown_line_count`, as the gutter) and moves with `go_to_shown_line` (`line_start_position`), as Go to Heading does. The session caret line stays a count of `\n` (`capture_session_state`, restored by `apply_cursor_line` / `session_line_position`): the saved number keeps its meaning when the text holds a form feed.

**Convert case** (`case_ops.rs`, pure part `features/case_convert`): Edit > Convert Case > UPPERCASE (Ctrl+Shift+U), lowercase (Ctrl+U), Title Case (menu only). Target: the selection, else the whitespace-delimited word under the caret (the double-click rule); on whitespace or an empty tab nothing happens. Full Unicode mappings (length may change: `straße` -> `STRASSE`); Title Case splits on whitespace only and uses the title forms of Dž/Lj/Nj/Dz. The converted text is selected; already in that case = no undo step. A selection that cannot be mapped onto the text shows an information box (`case.error.title` / `case.error.mapping`). In both boxes the cause is `Utf16RangeError::user_message` (helpers.rs, the one place that words it; `range.error.*` keys, the position inside an emoji or symbol counted from 1, e.g. "position 3 is inside an emoji or symbol" (the text was read strictly first, so a lone surrogate never gets here: it is refused with `editor.text.invalid`); a selection past the end shows no number, its bounds being UTF-16 units), never the Debug form, which stays in the ERROR log; the text says the note was not changed and to place the caret or select again. The save shortcut is checked first (Ctrl+U as save shortcut saves). Select All (`EM_SETSEL(0,-1)`) now covers text with characters outside the BMP.

**Command palette** (`ui/command_palette.rs` pure, `ui/dialogs/command_palette.rs`, `ui/editor/palette_ops.rs`): Ctrl+Shift+P, no menu item, refused while locked or under the curtain. Rows: every menu command (File, Edit, View, Tab, Tools, Help; label without `&`, shortcut in a right column; Save shows `save_shortcut_text` of the settings, the same text as the File menu and Preferences), then `palette.tab`, `palette.vault` (category added in parentheses when two secrets share a name), `palette.prompt` rows. Fuzzy subsequence filter, case-insensitive, spaces ignored, prefix matches first, then word starts and consecutive runs; no accent folding. Up/Down move the selection one row, Page Up/Page Down one visible page (whole rows of the list's client height / `LB_GETITEMHEIGHT`, at least one), clamped to the first/last row, nothing on an empty list (`moved_selection`, `paged_selection`, `page_rows`, pure); Enter runs the selected row; a double click runs the row under the pointer (`WM_LBUTTONDBLCLK` + `LB_ITEMFROMPOINT`, `prompts_panel::clicked_row`; below the last row nothing) through the same path as Enter; Esc closes and refocuses the editor. A command row runs its menu handler; a tab row switches tab; a vault row runs the vault panel's copy (panel shown, secret selected, "Copied: <name>" 2 s, clipboard guard armed; the value is never shown); a prompt row inserts the prompt (below). The choice is dropped if the note locked (`still_valid(epoch)`) or the tab/secret/prompt list changed while open; commands still run.

**Prompt variables and Insert** (`ui/prompts_panel.rs`, `prompts_ops.rs`): `{date}` (YYYY-MM-DD), `{time}` (HH:MM:SS), `{datetime}` (YYYY-MM-DD HH:MM:SS), local time of the machine (`GetLocalTime`, `windows` crate feature `Win32_System_SystemInformation`; clock read once per expansion; `editor::helpers::local_now`, the same function as Insert Timestamp, F5); `{clipboard}` (current text, empty if none); `{tab}` (active tab name); `{{` / `}}` literal braces; unknown names, other case and lone braces stay as written. Expanded on copy (Copy button, row click) and insert; the stored text keeps the variables. Fifth panel button **Insert** (`prompts.btn.insert`): replaces the selection or inserts at the caret, one undo step, status `prompts.inserted.named`; nothing while locked. The five buttons share the row width (56 px each at the default width, at most 58, at least 30).

**Search All Tabs** (`ui/search_all.rs` pure, `ui/dialogs/search_all.rs`, `search_all_ops.rs`): Edit > Search All Tabs... (Ctrl+Shift+F), refused while locked or under the curtain; modal (main window disabled). Query pre-filled with a one-line selection (searched at once). Case-insensitive unless Match case (no accent folding); non-overlapping matches. Results in order: one row per match per tab (`<tab> : <line> : <excerpt>`, the active tab read from the editor with unsaved changes, excerpt cut around the match), vault secrets whose name or category matches (`searchall.vault`, values never searched), prompts whose name or text matches (`searchall.prompt`). Refresh on Enter, Match case toggle, or 300 ms after the last key. `MAX_RESULTS` = 1000, the search stops there and adds `searchall.more`. Go to / Enter / double-click: tab -> switch, select and scroll to the match; vault -> panel with the secret selected, or its name in the panel search if the vault changed; prompt -> panel with the prompt selected (its search kept unless it hides the prompt). A lock closes the dialog and opens nothing.

**Go to Heading** (`features/outline.rs`, `ui/dialogs/goto_heading.rs`, `heading_flow.rs`): Edit > Go to Heading... (Ctrl+Shift+O). ATX `#`..`######` + space, up to 3 leading spaces, closing `#` run dropped, empty title skipped; setext: a non-empty line followed by 3+ `=` (level 1) or `-` (level 2); lines inside ``` fences ignored (an unclosed fence runs to the end). List indented by level; filter (case-insensitive substring), first match preselected; Enter, OK or double-click moves the caret to the heading's line start, scrolls it into view and closes; Esc/Cancel closes. `heading.none` / `heading.no_match` hints. Modal; a lock drops the choice. A save shortcut set to Ctrl+Shift+O wins.

**Markdown Preview** (`features/markdown.rs` pure, `markdown_preview.rs`): View > Markdown Preview (Ctrl+Shift+M, palette row). Toggles the active tab between editing and a read-only preview. The preview is a second RichEdit (`ES_READONLY`, no undo history, word-wrapped, built hidden) laid over the gutter and the editor, which are hidden meanwhile; the editor keeps the tab's text, its modified flag, undo history and selection untouched (the preview never writes it). Source: the display text (`read_display`). Rendering (`markdown::render`): one tab line = one paragraph (lines are not joined; a form feed ends a line, `features/text_lines`); ATX and setext headings with `features/outline` rules (sizes 200/160/135/120/110/100 % of the body, bold); `**`/`__` bold, `*`/`_` italic (an `_` after a letter is part of the word), `` ` `` code spans (same-length backtick runs, verbatim), backslash escapes; ``` fences (verbatim, an unclosed fence runs to the end; the fence lines are not shown); `>` quotes (nested, indented, muted colour); `- * + •` bullets shown as `• `, `N.`/`N)` numbered items shown as `N. `, `[ ]`/`[x]`/`[X]` shown as ☐/☑, 2 spaces of indentation per level; `[text](url)`, `<url>` and bare `http(s)://` URLs (trailing sentence punctuation excluded) are links only for http/https (underlined, accent colour, `CFE_LINK`; a click opens them with `ShellExecuteW`, as the editor's links); any other target, images (`![...](...)`) and anything else stay as written. `---`/`***`/`___` rules are 32 × U+2500, muted. Control characters other than tab show as U+FFFD (a NUL would cut `WM_SETTEXT`). Body: Segoe UI at the editor's current size; code: Consolas on `surface_light`; colours from the current theme. The control is filled with one ASCII RTF document (`markdown::to_rtf`, `EM_SETTEXTEX`; every character is one RichEdit position, non-ASCII as `\uN?` per UTF-16 unit; the shown length is checked against the rendered text), then each link gets `CFE_LINK` (one `EM_SETCHARFORMAT` per run grows faster than the number of runs: 18 s for 49000 runs, measured; RTF + 990 links: 0.2 s on the debug test build). Bounds: `MAX_SOURCE_BYTES` = 512 KiB, `MAX_RUNS` = 50000 formatting runs (spans + paragraphs), `MAX_LINKS` = 1000, `MAX_DEPTH` = 8 nesting levels; the inline scan remembers the closing marks it searched (linear on hostile input). Over a bound -> `markdown.too_large`, the tab stays in edit mode; a text refused by the control or shown at another length -> `markdown.failed`, the control emptied, the editor kept. Opening and closing are step sequences over the `PreviewWindow` trait (`show_steps`, `close_steps`; a fake in the sequence tests). Back to editing (`close_markdown_preview`, which empties the control and drops its links, wiped): Ctrl+Shift+M, Esc, any other shortcut (`preview_closing_key`: Ctrl, Alt, F-keys) or menu-bar / palette command (every menu-bar item goes through `run_command` and the `COMMANDS` table; only the tray menu's Restore and Quit do not, and the editor's context menu cannot be opened while it is hidden), any text change of the editor (WM_SETTEXT, EM_REPLACESEL, WM_CUT/PASTE/CLEAR, EM_SETTEXTEX: tab switch, import, unlock, prompt insertion), a key reaching the hidden editor, a theme switch or Windows high contrast turned on or off (`WindowColourSteps::refresh`, before the repaint), and the lock screen or curtain (closed before the siblings are hidden). In the preview (`preview_key`), Ctrl+C / Ctrl+A / Ctrl+Insert copy and select its text (the control's native copy, as the editor's: no clipboard guard), plain keys scroll. Locked or under the curtain, the toggle does nothing (`toggle_preview` checks `PreviewSteps::blocked` first: nothing read, shown or closed) and every key of the preview is swallowed. A link click looks the URL up without consuming the link list (`link_in`). The only TOM text change (`ITextSelection::SetText`, a lone form feed in `replace_selection_on`) comes from line commands, Tab/indent, bullets and prompt insertion, all reached through a shortcut or command that closes the preview first; the Find/Replace dialog replaces with EM_REPLACESEL, which closes it. Session only, nothing saved. A save shortcut set to Ctrl+Shift+M wins.

**Compare with Last Save** (`features/line_diff.rs`, `compare_flow.rs`, `ui/dialogs/compare_dialog.rs`): Tab > Compare with Last Save... (no shortcut). Each tab's text as of the last save (or load / unlock) is kept in memory only (wiped at lock); a new or imported tab has none (all lines added). Unified line diff: `@@ -a,b +c,d @@` (an empty side names the line before it, e.g. `-0,0`), `- ` / `+ ` / two-space lines, `CONTEXT` = 3, hunks closer than 6 lines merged. Line endings (CRLF/CR/LF) and a final break are ignored; a form feed is not a line break here (unlike the editor, which shows it as one: `a\fb` is one diff line), so replacing it by a CRLF is shown as a change; identical -> `compare.identical` box. More than `MAX_LINES` = 20000 on a side -> `compare.too_large`, no diff. Read-only window, editor font, no wrap, both scroll bars; Close, Enter, Esc close it; a lock closes it like any dialog.

**Caret position** (`content.rs`, `status_layout`): status bar text `status.caret` ("Ln {line}, Col {col}") plus `status.selected.*` when the selection is not empty. Hard lines (as the gutter, a form feed ending one, `features/text_lines`), 1-based; a column is one character (tab = 1, surrogate pair = 1); a line break in the selection counts 1. Shows the active end (the start for a backward selection); while another window has the focus, the end. Refreshed on the 200 ms tick (typing, caret move, selection change, tab switch). Right-aligned left of the save dot; hidden when it does not fit after the counters; the path slot shrinks first and never overlaps it.

**Zoom and live font** (`zoom.rs`): Ctrl+wheel over the editor or the gutter, Ctrl+= / Ctrl+Numpad+ in, Ctrl+- / Ctrl+Numpad- out, Ctrl+0 (main row) back to `font_size`. Keys are found by the character they type (layout-aware: Ctrl+- is the 6 key on AZERTY); AltGr combinations are not taken (AltGr+0 = @, AltGr+= = }). 1 pt per `WHEEL_DELTA` (fine wheels accumulate), clamped to `ZOOM_MIN_PT` 6 / `ZOOM_MAX_PT` 48; a settings size above 48 (up to 72) is kept by zoom-in, brought to 48 by zoom-out. Gutter, 1.5 line spacing and current-line band follow; the gutter measures its font's digit width. The top line, horizontal scroll (no wrap), selection and direction, theme colour, undo and redo are kept; not an edit, not saved, refused while locked. RichEdit's own Ctrl+wheel zoom and its Ctrl+= subscript are disabled. A font family/size from Preferences or an imported backup applies at once and ends the zoom; a failure shows `settings.font.failed` and keeps the current font. An undo history left suspended by a font change is told once by the highlight tick (`editor.undo_stuck`, see "Undo history left suspended").

### 11.3b Printing (`print_ops.rs`)

File > Print (Ctrl+P): password confirmation (`confirmpwd.print`), then the Windows print dialog (`PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION`: no range choice). The epoch is re-checked after each dialog: a lock meanwhile prints nothing, silently.
- Text: the selection when there is one, else the whole active tab; held in `Zeroizing` buffers.
- Font: the editor `font_family` / `font_size` (not the zoom). Margins about 1 inch (printer DPI); tab stops every half inch (RichEdit default). Lines as the editor shows them (`features/text_lines`): a form feed ends a line, it does not start a new page. Lines wrap to the printable width at a space or tab; a word wider than the line is cut; spaces at a wrap point are dropped, leading indentation kept.
- Each page: the tab name at the top (ellipsis when too long), `print.footer` ("Page {n} / {m}") centred at the bottom. An empty text prints one page.
- Errors in a box titled `print.error.title`: `print.error.failed` (print dialog or driver failure), `print.error.too_small` (not one body line fits with the editor font).

### 11.4 Dialogs

#### CreatePasswordDialog

- **Fields**: password input (masked `*`), strength bar, strength label, confirm input
- **Strength scoring** (0–7):
  - Length ≥ 8: +1, ≥ 12: +1, ≥ 16: +1
  - Has lowercase: +1, uppercase: +1, digit: +1, symbol: +1
- **Strength display**:
  - 0–1: "Weak" (red, 25%)
  - 2–3: "Fair" (orange, 50%)
  - 4–5: "Strong" (green, 75%)
  - 6–7: "Very strong" (bright green, 100%)
- **Validation**: meets minimum length, matches confirmation
- **Security**: TextBox contents cleared on Dispose

#### UnlockDialog

- **Fields**: password input (masked `*`), attempts label, Unlock button
- **Max attempts**: 5
- **Feedback**: "Wrong password (N/5)" after each failure
- **Max reached**: dialog "Maximum number of attempts reached", then close
- **Async decryption**: BackgroundWorker to avoid UI freeze during PBKDF2
- **Status**: "Decrypting..." while working, input disabled
- **Security**: TextBox cleared on Dispose
- **Look (Rust port, shared with the lock screen, `ui/lock_card.rs`)**: one card: padlock (drawn with GDI, no icon font), title, prompt (`unlock.desc`), a rounded password field (masked with `●`) holding a show/hide eye button, one status line, then the buttons: Cancel (secondary: card fill, 3:1 border) left of Unlock (primary: theme accent). Palette colours come from `ThemePalette` in both themes and are corrected by `ensure_contrast` where the palette alone is too weak: every text >= 4.5:1 on its background (primary button text is near-black on the light dark-theme accent and white on the light-theme accent, so it never falls to the former ~2.7:1), field border, focus ring, padlock and secondary border >= 3:1. Pressed state uses `accent_hover` / `surface_light`; no hover state
- **Sizing**: every length is a 96-DPI value scaled by `GetDpiForWindow` (`scale(px, dpi)`, rounded, 1 px hairlines stay >= 1 px); fonts (Segoe UI: 30 title, 17 prompt/buttons, 22 field, 16 status, cell heights at 96 DPI) are rebuilt for the DPI. Client size 440 x ~340 at 100 %. The window is created hidden, measured, then centred on the parent (or the work area of the primary monitor when there is no usable parent, e.g. minimised) and clamped into that monitor's work area
- **Status line**: one label, three tones (neutral, error, warning), colour by tone. An explicit message (`Wrong password (N/5)`, `Retry in Ns...`, crypto error, `Decrypting...`) wins over the hint; with no message, `Caps Lock is on` (`unlock.capslock`) is shown while Caps Lock is on **and** the field has the focus (`caps_hint_visible`). Refreshed on field focus/blur and on the Caps Lock key
- **Eye button**: toggles the edit's password character; accessible name `unlock.show` / `unlock.hide` (the action a click will do). The text is hidden again whenever the lock screen is shown or the session is unlocked. Nothing in this module reads or logs the password
- **Keyboard**: Enter = Unlock, Esc = Cancel, Tab order field -> eye -> Unlock -> Cancel. The caret is in the field as soon as the window has the focus: `lock_card::keep_focus_on` re-focuses the field on WM_ACTIVATE and again on the WM_SETFOCUS that `DefWindowProc` sends right after; it is bound by this popup and by the create-password, confirm-password, 2FA code and backup-password dialogs
- **Tests**: `cargo test lock_card` (scaling, geometry at 96..288 DPI, popup placement/clamping, WCAG contrast of every text/graphic pair in both palettes, status-line decision) and `features::i18n::tests::unlock_card_keys_exist_in_every_language`

#### SettingsDialog

**Base settings**:
- On close behavior (Ask/Always/Never)
- Theme (Dark/Light)
- Min password length (1, 4, 6, 8, 12, 16)
- Minimize to tray (checkbox)
- Hide LockNote from screenshots and screen sharing (checkbox `settings.capture_exclusion`, Preferences > Behavior; §19 "Screen capture")
- Font family (Consolas, Courier New, Lucida Console, Cascadia Mono, Segoe UI)
- Font size (8, 9, 10, 11, 12, 14, 16, 18, 20, 24)
- A new font family or size applies on OK, without restart, and ends the zoom (§11.3a); a font that cannot be applied shows `settings.font.failed` (after the other changes are applied) and the editor keeps its font

**Also** (~380×720px; up to 1.2.x, the Pro edition only):
- Language (English, Français, Español, Deutsch)
- Auto-lock (Disabled, 5, 10, 15, 30 min)
- Clipboard auto-clear (Disabled, 10, 30, 60 sec)
- Auto-save interval (Disabled, 15, 30, 60, 120 sec)
- Show line numbers (checkbox)
- Global hotkey (read-only field + Clear button, captures key combos)
- 2FA section: enable checkbox, Setup button, status label

**Rust**: there is no SettingsDialog. The File > Settings submenu opens two dialogs (and Temporary files..., below): Preferences (`ui/dialogs/preferences_dialog.rs`: appearance, language, font, close behaviour, save key, tray, auto-save, hotkey) and Security (`ui/dialogs/security_dialog.rs`: minimum password length, auto-lock, clipboard clearing, 2FA). The former `settings_dialog.rs`, opened only by the snapshot tool, was deleted (lane l07, with its capture and the keys `settings.title` and `settings.section.security` that nothing else used).

#### TempFilesDialog (File > Settings > Temporary files...)

`src/ui/dialogs/temp_files_dialog.rs`, issue 057. What the staging directory of §15 is, how to reach it, and what can be done with it:

- **Explanation** (`tempfiles.dlg.intro`): why saves go to a temporary file first, that it is the only copy of the latest save until LockNote closes, what else the folder holds (`{hash}.base`, `conflicts\`, `swap-error.log`, `import.log`, `auto-backups\`), and how to reach it (Open folder, or `%LOCALAPPDATA%\LockNote` in the Explorer address bar). The folder path is shown.
- **Open folder** (Explorer; a folder that does not exist yet is not created, a message says nothing was written there) and **Copy path** (the folder path to the clipboard).
- **List** of the pending `.tmp` files, classified by `storage::inventory::list_staging_in` (date UTC, size, status; details on the right: `.tmp` path, LockNote file named by its companion, what the status means). Statuses (`inventory::Owner`): `Current` (the open file), `ExePresent`, `Orphan` (the companion names a LockNote file that does not exist, in a folder that does, **on the volume the companion recorded**), `FolderMissing` (neither the file nor its folder: drive or share disconnected, folder removed), `OtherVolume` (the folder exists but on another volume: the drive letter or share now names another disk, e.g. a USB key replaced by another), `Unreachable` (existence or volume cannot be checked, or the companion recorded no volume), `NoCompanion` (left by ≤ 1.2.23), `CompanionUnusable` (unreadable, malformed, or names a file that cannot be trusted: a hash other than the one of the `.tmp` name, a relative path such as `C:x.exe`, a name holding U+FFFD because Windows allowed what UTF-8 cannot hold), `TmpUnreadable` (the `.tmp` itself cannot be examined). Only `{16 lowercase hex}.tmp` regular files are listed; a file gone while the folder is read is skipped, an error on one file only concerns that file, an error reading the folder is shown, a missing folder is an empty list.
- **Reading off the UI thread**: the list, the deletion and the decision run on a worker thread (`nwg::Notice` brings the result back); the dialog shows "Reading..." meanwhile. Measured by the refuter: `metadata` of an exe on a server that does not answer takes about 21 s the first time. The editor window is disabled while the dialog is open (modal), so File > Quit or a second dialog cannot run under it; the tray menu still reaches the editor, so `EditorForm::on_close` refuses (logged `INFO close: refused while a modal dialog is open`) while a modal is open (`modal_open`, issue #30). The dialog does not close (Close button, title bar) while a reading or a deletion is in progress, so the outcome of a deletion is always shown.
- Volume serial number 0 (some virtual file systems give it to every volume) counts as unknown, at writing and at reading: such a `.tmp` is never an orphan. Known limit: two volumes with the same non-zero serial number (disks cloned from one image) would pass for one; so would, with Windows Offline Files, a cached folder whose exe is not cached.
- **Delete orphan...** (enabled on an `Orphan` only): Yes/No confirmation naming the `.tmp` and the missing file, then `inventory::delete_orphan_in`: refused for the open file (compared by hash, whatever thread runs the deletion: the swap lock would refuse it from another thread, but a Win32 mutex can be taken again by the thread that owns it), refused when the swap lock `Local\LockNote_Swap_{hash}` of that file cannot be taken at once (`SwapLock::try_acquire`: a session or a helper of it is at work; a lock left abandoned is logged and the deletion goes on), refused when the file is no longer an orphan once the lock is held; then the `.tmp`, then its companion (§15 order). Logged in `swap-error.log`: `orphan staging file deleted by the user: tmp=... exe=...` or `WARN orphan staging file not deleted: <reason> tmp=...`. The list is read again afterwards.
- **This LockNote file** (`storage::pending_decision_in` on the open file): `Promote` says the size and that the save goes into the file at exit, and enables **Close LockNote now** (the dialog closes, then the normal close flow runs: save question per the preferences, Cancel keeps LockNote open); `None` / `Stale` say nothing is waiting; `Conflict`, `TmpUnreadable`, `ExeUnreadable`, `Ignored` say closing will not write it and the next start decides.
- **Swap log** / **Import log**: opened with the program associated with `.log` (`ShellExecuteW`); a missing file says no event was recorded; a failure shows the error.
- Nothing else is ever deleted from the folder by this dialog.

#### CloseConfirmDialog

- Message: "Unsaved changes. Save before closing?" (`close.msg`, translated)
- Buttons: Save (DialogResult.Yes), Don't save (DialogResult.No), Cancel
- Checkbox: "Remember my choice" → sets `SaveOnClose` to Always/Never
- Rust (issue #27): `ui/dialogs/close_confirm.rs` is the prompt of `on_close` (setting Ask), shown under a `modal()` guard and owned by the main window (`show(Some(owner))`: never behind an always-on-top main window; the shared dialog pass centers it on that window and sizes labels and buttons from their measured text). `close_flow::remembered_close_action`: Save + remember → `save_on_close = always`, set before the save that writes it; Cancel never stores anything; Don't save + remember → nothing is written, not even in memory (decision of 2026-11-26), since the settings are inside the encrypted note and storing them would save the declined changes: LockNote says so and names the setting (`close_remember_notice`: `close.remember_not_saved` filled with `settings.onclose`, `settings.never` and the File > Settings > Preferences labels without `&`; shown under a `modal()` guard; logged `WARN close: remember=never not stored`)

#### GoToLineDialog

- Input: line number (pre-filled with current line)
- Validation: integer between 1 and total line count
- Label: "Line number (1 – N):"

#### RenameTabDialog

- Input: new tab name (pre-filled with current name)
- Validation: non-empty
- Buttons: OK, Cancel

#### SecretEditDialog

- Fields: Name (TextBox), Category (ComboBox), Value (masked single-line field)
- Show/Hide toggle: "Show" replaces the masked field with a multi-line text box holding the whole value (a secret can span several lines; CRLF in the control, LF stored); "Hide" masks it again
- Copy button: copies the current value (either view) to the clipboard, outside Win+V history; the clipboard guard is armed by the caller, also when the dialog is cancelled
- Generate... button: opens the PasswordGeneratorDialog (this dialog is disabled meanwhile); its "Use" button puts the password in the value, in whichever view is active
- Categories: the user's category list (issue 052; the 7 defaults General, Email, Cloud, Finance, API Keys, Passwords, Crypto until customized)
- Validation: name cannot be empty

#### PasswordGeneratorDialog

Opened from Tools > Password Generator... and from the SecretEditDialog. Logic in `src/features/passgen/mod.rs`.

- Password field: masked, Show/Hide toggle; a password is drawn when the dialog opens, on "Generate", and whenever an option below changes
- Copy: copies the password, outside Win+V history; the caller arms the clipboard guard (auto-clear)
- Length: 8–64, default 16
- Character types (check boxes, all on by default): Uppercase (A-Z), Lowercase (a-z), Digits (0-9), Symbols
- Allowed symbols: editable list, ASCII punctuation only, duplicates dropped; default ``!@#$%^&*()-_=+[]{};:,.?``
- Exclude look-alike characters (off by default): removes `0 O o 1 l I |` from every type
- Guarantee: the password always holds at least one character of every ticked type; every position is drawn uniformly with the process CSPRNG (`rand::rng()`), then the whole is shuffled
- Impossible options (length out of range, no type ticked, a non-symbol in the list, no symbol left): the field is emptied and the reason is shown; nothing is generated
- Use (only when opened from the SecretEditDialog): closes and hands the password back
- The options last used successfully are kept in the settings (`passgen_*`), so they are saved with the note and travel in a full backup; changing them marks the note modified

#### TotpSetupDialog

- See [Section 9 — TOTP Setup Dialog](#totp-setup-dialog)

#### AboutDialog

- C#: shield icon, product name, version, description, "PBKDF2 100k iterations", GitHub link.
- Rust: there is no About dialog (the unused `AboutDialog`, opened only by the snapshot tool, was deleted in pass 3, like the unused `TotpManagerDialog`). Help > About LockNote... is a message box (`help_ops::on_about`, title `about.title`): "LockNote", `about.version`, `about.desc`, the crypto line `about::crypto_summary()` (built from `crypto::DEFAULT_M_COST` / `DEFAULT_T_COST` / `DEFAULT_P_LANES`, e.g. "AES-256-CBC + HMAC-SHA256 | Argon2id m=64 MiB, t=3, p=4", issue #28) and the two web addresses.

### 11.5 TabBar

- Height: 36px at 96 DPI (`TAB_STRIP_H`, scaled: `StripMetrics::strip_h`, 45 / 54 / 72 px at 125 / 150 / 200 %), docked at top (below menu/TOTP toolbar)
- Tab width: the measured width of the full name plus padding (no minimum, no maximum)
- Close button: 16×16px, drawn on every tab when there is more than one
- Add button (+): 28px wide, right after the last drawn tab
- Toolbar buttons (Lock, Attachments, TOTP, Vault, Prompts) sit right-aligned, see below
- Modified indicator: bullet (•) in accent color appended to tab name
- Color tinting: tab color blended into editor background at 5–25% opacity
- Accent line: 2px on top of the active tab (see **Active tab** below)
- Context menu (right-click): Rename, Color submenu (8 colors + None), Close
- **Active tab**: editor background (joins the editor), bold name, 2 px accent line on top
- **Drag & drop**: press on a tab and release on another drawn tab to move it to that position (`TabBar::move_tab`, `tab_layout::drag_target`). Below 4 px of travel (scaled with the DPI) it is a plain click. The mouse is captured during the press (resize-arrow cursor); while over a valid target the dragged tab is framed in the accent colour and a 4 px insertion mark is drawn on the landing edge of the target (`tab_layout::drop_edge_x`: right edge when moving right, left edge when moving left); releasing on "…", "+", outside the tabs or on the same tab changes nothing. The moved tab stays active; the document is marked modified (the order is saved in the payload)
- Toolbar buttons (right to left): Lock 32px (step 36), Attachments / TOTP / Vault 50px (step 55), Prompts 60px (step 65, longest label). Tabs, "…" and "+" stop 4px left of the left-most button (`src/ui/tab_layout.rs`, single source for layout_controls, painting and hit-tests). Sizes at 96 DPI, each step and width scaled on its own (`toolbar_slots(.., &StripMetrics)`)

**Overflow** (`compute_tab_layout`, sizes at 96 DPI, scaled by `StripMetrics`; the rules hold at 100 / 125 / 150 / 200 %, `layout_rules_hold_at_100_125_150_and_200_percent`):
- Names are never cut to make room: a tab is as wide as its full name (measured with the strip font, bold; plus padding, color dot and close box)
- When the tabs + "+" do not fit, a drop-down button (32px, triangle) appears at the right end of the strip, 8px left of the toolbar side; "+" stays right after the last drawn tab. Clicking the button lists every tab (active one checked) and switches to the chosen tab
- No drawn tab crosses the room left for "…" and "+"; tabs are never drawn under the toolbar
- The active tab is always drawn: when it would be hidden it takes the last visible position; when it is wider than the room it is narrowed and its name ends with an ellipsis
- A single tab wider than the room is narrowed without a "…" button
- With less than 36px of room no tab is drawn, only "…" and "+"
- Right click resolves only drawn tabs (never a hidden one behind "…")
- Only a tab wider than the room left for it (alone in the strip, or the active tab next to the drop-down) is narrowed, and its name then ends with an ellipsis. Measured widths get 2px of slack so a name that fits is never clipped. Below about 68px of room the "+" and drop-down buttons stay inside the room but may overlap

### 11.6 Theme System

**Two modes**: Dark, Light

**Dark Palette**:

| Token | RGB |
|-------|-----|
| Background | (30, 30, 30) |
| Surface | (37, 37, 38) |
| SurfaceLight | (45, 45, 48) |
| Border | (60, 60, 60) |
| TextPrimary | (220, 220, 220) |
| TextSecondary | (150, 150, 150) |
| TextMuted | (140, 140, 140) |
| Accent | (86, 156, 214) |
| AccentHover | (120, 180, 230) |
| EditorBackground | (30, 30, 30) |
| EditorText | (220, 220, 220) |
| GutterBackground | (30, 30, 30) |
| GutterText | (140, 140, 140) |
| StatusBackground | (0, 122, 204) |
| StatusText | (255, 255, 255) |
| MenuBackground | (37, 37, 38) |
| MenuText | (220, 220, 220) |
| MenuHover | (62, 62, 64) |
| InputBackground | (45, 45, 48) |
| InputBorder | (60, 60, 60) |
| ButtonBackground | (60, 60, 60) |
| ButtonText | (220, 220, 220) |
| ButtonSecondary | (80, 80, 80) |
| ErrorText | (244, 71, 71) |
| MatchHighlight | (80, 80, 0) |

**Light Palette**:

| Token | RGB |
|-------|-----|
| Background | (247, 250, 255) |
| Surface | (238, 244, 253) |
| SurfaceLight | (222, 234, 251) |
| Border | (160, 184, 224) |
| Chrome (title bar, menu bar, tab strip, status bar, lock-screen backdrop) | (219, 232, 252) |
| ChromeBorder (1 px lines under the bar / around the strip) | (170, 196, 238) |
| ChromeHover (menu bar item pill) | (190, 212, 246) |
| TextPrimary | (20, 32, 56) |
| TextSecondary | (64, 80, 110) |
| TextMuted | (88, 100, 124) |
| Accent | (0, 102, 204) |
| AccentHover | (0, 78, 160) |
| EditorBackground | (255, 255, 255) |
| EditorText | (30, 30, 30) |
| GutterBackground | (240, 245, 253) |
| GutterText | (84, 96, 120) |
| StatusBackground | (0, 102, 204) |
| StatusText | (255, 255, 255) |
| MenuBackground | (219, 232, 252) |
| MenuText | (20, 32, 56) |
| MenuHover | (190, 212, 246) |
| InputBackground | (255, 255, 255) |
| InputBorder | (120, 142, 184) |
| ButtonBackground | (214, 228, 250) |
| ButtonText | (20, 32, 56) |
| ButtonSecondary | (190, 210, 240) |
| ErrorText | (178, 30, 30) |
| MatchHighlight | (255, 255, 0) |

The Light theme is coloured, not flat grey: the chrome is a soft tint of the accent blue with dark navy text, the active tab and the editor stay white (the active tab keeps its 2 px accent line), the status bar and the lock-screen backdrop use the chrome tint, the "saved" dot is the green tab colour darkened to 3:1 on the chrome (`theme::status_saved_color`). Every text / background pair is >= 4.5:1 and every glyph / border >= 3:1 in both palettes (tests in `theme`, `dark_chrome`, `toolbar`, `surface`, `lock_card`, `dialogs/metrics`). The Dark palette is the authoritative `src/theme/mod.rs` table (the Dark rows above predate the Rust port); it gained only `ChromeHover` = SurfaceLight (53, 57, 66), so Dark looks as before.

**Live switching**: the theme chosen in Preferences (and the theme of an imported backup) applies at once, no restart: `EditorForm::apply_theme_live` runs `theme_switch::on_theme_choice`: `theme::set_mode`, then `theme_switch::appearance_refresh_plan` (pure, tested; also run when Windows high contrast changes, see below): title bar, popup-menu mode, menu bar redraw, editor colours + scrollbar theme, tooltips, vault tree, a repaint of every window, then the gutter, tab strip, status bar and toolbar buttons. Text, modified flag, undo stack and selection are not touched. Brushes handed to `WM_CTLCOLOR*` are cached by colour (`lock_card::cached_brush`) and the panel handlers read the palette per message, so nothing keeps the previous theme. Only the language still needs a restart.

**Windows high contrast** (`ui/high_contrast.rs`, `theme`): `SystemParametersInfoW(SPI_GETHIGHCONTRAST)` is read at startup (`ui::run_session`, before the first window, `high_contrast::apply_at_startup`) and by the main window on `WM_SETTINGCHANGE` (0x001A), `WM_SYSCOLORCHANGE` (0x0015) and `WM_THEMECHANGED` (0x031A), observed without being consumed (`theme_switch::is_system_colour_message`, `EditorForm::on_system_colours_changed`, sequence `theme_switch::on_system_colours` tested with a fake: read, record, repaint only when the appearance changed). While `HCF_HIGHCONTRASTON` is set (`high_contrast::from_query`), `theme::current()` / `theme::palette_for()` (through the pure `theme::palette_in_force`) return `theme::high_contrast_palette(SystemColors)` built from `GetSysColor` `COLOR_WINDOW` (W), `COLOR_WINDOWTEXT` (T), `COLOR_HIGHLIGHT` (H), `COLOR_HIGHLIGHTTEXT` (HT), `COLOR_BTNFACE` (BF), `COLOR_GRAYTEXT` (G), `COLOR_HOTLIGHT` (HL): every background (window, surfaces, editor, gutter, inputs) = W; every text = T; chrome (strip, status bar, buttons) = BF if T reaches 4.5:1 on it, else W; borders = T; `accent` = H, `accent_hover` = HL, `text_muted` = G, each only where it keeps its threshold (3:1, 3:1, 4.5:1) on W and on the chrome, else T; `error_text` = T; the occurrence highlight is the strongest tint of H over W (40, 25 or 15 %) that keeps T at 4.5:1, also under the current-line band of the caret line (`theme::CURRENT_LINE_ALPHA`), else W; the selection pair is (H, HT), with near-black or white instead of HT when the theme pairs them under 4.5:1 (`theme::selection_pair`). `ThemePalette::high_contrast` carries the system colours (None for Dark and Light). `theme::current_mode()` then follows the window colour (Dark when white text reads better on W: dark title bar, scrollbars and popup menus), the user's choice stays in `theme::chosen_mode()` and comes back when high contrast is turned off; nothing is written to the note or the settings. Under high contrast the menu bar is not owner-painted and the title bar colours are the system's (`dark_chrome`), toolbar buttons are T on the chrome with a T outline, an HL outline when hot and (H, HT) when pressed or open (`toolbar::button_paint`), the lock card uses W fills and the selection pair for its primary button (`CardColors::from_palette`). A change of high contrast, or of its colours, repaints everything (`theme_switch::appearance_refresh_plan` on `theme::Appearance` = mode in force + system colours); a Dark / Light choice made while high contrast is on is recorded without a repaint (`theme_switch::on_theme_choice`, sequence tested with the same fake) and shown when high contrast is turned off. The global state changes through `theme::apply_high_contrast` (off stays off, the same colours keep their palette, new colours get a new one, `None` turns it off), tested on a local state. The lock card (`CardColors::for_mode`) and the dialog bands (`dialogs::style::nc_colors`) take their palette from `theme::palette_for`. Each new set of system colours leaks one palette (`&'static`, a few hundred bytes per change of contrast theme). Tests: thresholds for the four Windows 11 contrast themes, the classic High Contrast Black / White and a customised theme whose colours do not read (`theme::contrast_theme_fixtures`). Logs: `INFO high_contrast: startup state=on|off`, `INFO theme: system colours msg=... high_contrast=a->b mode=...`, `WARN ... unread` (the current look is kept).

**Fonts**:

| Token | Family | Size | Style |
|-------|--------|------|-------|
| UIFont | Segoe UI | 9pt | Regular |
| UIFontBold | Segoe UI | 9pt | Bold |
| EditorFont | Consolas | 11pt | Regular (customizable) |
| StatusFont | Segoe UI | 8.5pt | Regular |

**Theme application**: recursive traversal of all controls, applying colors based on control type (Button, TextBox, Label, CheckBox, ComboBox). Custom renderers for MenuStrip and StatusStrip.

#### Dark window chrome (`src/ui/dark_chrome.rs`)

The native title bar, menu bar and popup menus follow the theme in both modes, with the palette (`chrome`, `chrome_border`, `chrome_hover`, `menu_text`). `theme::set_mode` is called at startup (`ui::run`) and on every live switch (see "Live switching" above); the attributes are applied when the main window and each dialog are built and re-applied on a switch.

| Part | Mechanism |
|------|-----------|
| Title bar (main window + every dialog via `apply_dialog_theme`) | `DwmSetWindowAttribute(DWMWA_USE_IMMERSIVE_DARK_MODE)`, attribute 20, then 19 (early Windows 10), value 1 Dark / 0 Light. Light also sets, on Windows 11 (build 22000+), `DWMWA_CAPTION_COLOR` (35) = `chrome`, `DWMWA_TEXT_COLOR` (36) = `text_primary` (>= 4.5:1 on the caption, tested), `DWMWA_BORDER_COLOR` (34) = `chrome_border`; going back to Dark resets the three to `DWMWA_COLOR_DEFAULT` (0xFFFFFFFF), only if they were set. On Windows 10 the three attributes are refused: one `WARN dark_chrome: title bar colour attribute ...` line, the system caption stays. Needs the `Win32_Graphics_Dwm` feature of the `windows` crate. |
| Menu bar background and items | Undocumented `WM_UAHDRAWMENU` (0x91) and `WM_UAHDRAWMENUITEM` (0x92) handled in the main window's raw handler (`UAHMENU` / `UAHDRAWMENUITEM` layouts checked by unit tests). Both themes: bar `chrome`, label `menu_text` (`text_muted` when disabled); hot or selected item: rounded `chrome_hover` pill (= `surface_light` in Dark). |
| 1 px line under the bar | Repainted with `chrome_border` after `WM_NCPAINT` / `WM_NCACTIVATE` (default processing runs first), both themes. |
| Popup menus | `uxtheme.dll` ordinal 135 (`SetPreferredAppMode`: ForceDark = 2 in Dark so the app theme does not depend on the OS mode, Default = 0 in Light) then ordinal 136 (`FlushMenuThemes`), resolved with `GetProcAddress`. |
| Redraw on a live switch | `DrawMenuBar` then `RedrawWindow(RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW)` on the main window. |

**Degradation**: if an API is unavailable (older Windows, missing ordinal) the native look is kept and one line `WARN dark_chrome: ...` is written to stderr. No silent fallback: errors are explicit (`DarkChromeError`).

#### Dialog look (`src/ui/dialogs/metrics.rs`, `style.rs`)

Every dialog that calls `apply_dialog_theme` gets the same look from `apply_dialog_theme`, called right after the window is built. It registers the window and posts a message; a single pass runs from the first message of the dialog's loop (before the first paint, when every control exists). Pure decisions (scaling, fonts, reflow, colors) are in `metrics.rs` and unit-tested; `style.rs` measures real controls and applies them.

| Aspect | Rule |
|--------|------|
| DPI | Dialogs are authored in 96-DPI pixels. The pass scales window and controls to the monitor DPI (`GetDpiForWindow`, per-monitor aware; edges are scaled, not sizes, so neighbours stay adjacent), 1 px separators stay at least 1 px. |
| Fonts | One Segoe UI family, role chosen from the authored font: Title 13 pt semibold (authored height >= 22), Section 10 pt semibold (bold), Body 9 pt (16), Caption 8 pt in `text_secondary` (<= 15). Other faces (Consolas) only scale. |
| Spacing | The dialog's own left margin is the right margin of the footer; gap between buttons 8 dp; buttons 30 dp high, at least 88 dp wide, caption + 2 x 16 dp. |
| Footer | The bottom row of push buttons, when no input shares the row, becomes one right-aligned row of equal-width buttons; the window widens if it does not fit. Other buttons only grow to fit their caption (the input on their left gives up the space). |
| Long translations | Labels and check boxes whose caption does not fit first take the free width of their row, then wrap; controls below move down and the window grows. Measured with the real font (`DrawText`). Dynamic texts set after build (error messages) are not re-measured. |
| Buttons | Default (Enter) button = the one given to `bind_enter_to_button` = primary: accent fill, caption white or near-black whichever is more legible (>= 4.5:1, tested for normal / hover / pressed in both palettes). Dark: all buttons are owner-drawn (secondary = `button_background`, visible border, accent border on hover). Light: only the primary is drawn; the others keep the native look. |
| Esc | `WM_COMMAND(IDCANCEL)` from `IsDialogMessage` closes the dialog like the title-bar button. |
| Native controls (Dark) | Edit `DarkMode_CFD` (multi-line `DarkMode_Explorer`), combo box `DarkMode_CFD` and its list `DarkMode_Explorer`, list box `DarkMode_Explorer`; check boxes are painted from the palette (visual styles have no dark check box; focus, hover, disabled handled). Light: unchanged. |
| Colors | `WM_CTLCOLOR*`: labels `text_primary` (captions `text_secondary`, error labels `error_text` via `mark_error`), edits and lists `input_background`. Hairlines and bars are per-control frames (`set_frame_color`), not a window-class brush (all nwg frames share one class). |
| Placement | Centered on the application's main window (largest visible top-level window of the thread), kept inside its monitor's work area; on the primary monitor when there is none. |

Contrast: `metrics::contrast_pairs` lists every text / background pair drawn by the dialogs; a test checks them in both palettes (4.5:1 text, 3:1 borders and disabled text). The Dark `error_text` was lightened to (248, 92, 92) for this (4.47:1 before).

Visual check: `cargo test dialog_snapshots -- --ignored --test-threads=1` with `LOCKNOTE_DIALOG_SNAPSHOTS=<dir>` (and optionally `SNAP_LANG`, `SNAP_THEME`, `SNAP_DPI`, `SNAP_ONLY`) opens each dialog, captures only its own window with `PrintWindow` to a PNG and closes it (`src/ui/dialogs/snapshot.rs`).

---

## 12. Internationalization

### Supported Languages

| Code | Language | Enum value |
|------|----------|------------|
| en | English | English |
| fr | Français | French |
| es | Español | Spanish |
| de | Deutsch | German |

### API

```
Lang.SetLanguage(AppLanguage.French)
Lang.Get("menu.file.save")  // → "Enregistrer"
```

### Fallback Chain

1. Current language dictionary
2. English dictionary
3. `"[key]"` placeholder (key not found in any language)

### Translation Key Categories

| Category | Example Keys |
|----------|-------------|
| App | `app.title`, `app.title.modified` |
| File menu | `menu.file`, `menu.file.save`, `menu.file.changepass`, `menu.file.settings`, `menu.file.quit`, `menu.file.print`, `menu.file.export` |
| View menu | `menu.view`, `menu.view.ontop`, `menu.view.vault` |
| Tab menu | `menu.tab`, `menu.tab.new`, `menu.tab.close`, `menu.tab.rename`, `menu.tab.next`, `menu.tab.prev` |
| Edit menu | `menu.edit`, `menu.edit.cut`, `menu.edit.copy`, `menu.edit.paste`, `menu.edit.pasteplain`, `menu.edit.find`, `menu.edit.replace`, `menu.edit.goto`, `menu.edit.dupline`, `menu.edit.delline`, `menu.edit.selectall`, `menu.edit.timestamp` |
| Help menu | `menu.help`, `menu.help.update`, `menu.help.about` |
| Context menu | `ctx.cut`, `ctx.copy`, `ctx.paste`, `ctx.pasteplain`, `ctx.selectall`, `ctx.rename`, `ctx.close` |
| Colors | `ctx.color`, `color.none`, `color.blue`, `color.green`, `color.red`, `color.orange`, `color.purple`, `color.yellow`, `color.pink`, `color.gray` |
| Status bar | `status.stats` (format string with word/char/line counts), `status.saved`, `status.modified`, `status.encrypted`, `status.path_copied`, `status.path_copy_failed` |
| Temporary files | `menu.settings.tempfiles`, `tempfiles.*` (dialog, statuses, "apply now", logs, deletion); the English dictionary equals the fallbacks (`temp_files_dialog::tests::english_dictionary_matches_the_fallbacks`) |
| Create password | `createpwd.title`, `.password`, `.confirm`, `.create`, `.cancel`, `.empty`, `.tooshort`, `.mismatch`, `.weak`, `.fair`, `.strong`, `.verystrong` |
| Unlock | `unlock.title`, `.password`, `.btn`, `.cancel`, `.empty`, `.decrypting`, `.maxattempts`, `.wrong` |
| Close confirm | `close.unsaved`, `.remember`, `.save`, `.dontsave`, `.cancel` |
| Search | `search.find`, `.replace`, `.next`, `.btn.replace`, `.btn.replaceall`, `.close`, `.notfound`, `.title`, `.replaceall.title`, `.replaceall.msg` |
| Go to line | `goto.title`, `.label`, `.ok`, `.cancel`, `.invalid` |
| Rename | `rename.title`, `.label`, `.ok`, `.cancel`, `.empty` |
| Settings | (dialog titles `preferences.title`, `security.title`; `settings.title` and `settings.section.security`, used only by the deleted SettingsDialog, were removed) `settings.onclose`, `.ask`, `.always`, `.never`, `.theme`, `.dark`, `.light`, `.language`, `.minpwdlen`, `.font`, `.ok`, `.cancel`, `.hotkey`, `.2fa`, `.2fa.enable`, `.2fa.setup`, `.2fa.status.*` |
| Update | `update.fail`, `.norelease`, `.uptodate`, `.available`, `.success`, `.error` |
| TOTP | `totp.empty`, `.add`, `.add.title`, `.add.name`, `.add.secret`, `.add.invalid`, `.remove`, `.remove.confirm`, `.copied` |
| Export | `export.prompt`, `.btn`, `.warning`, `.dlg.title`, `.dlg.filter`, `.fail`, `.success.encoding` |
| Former hard-coded texts (issue #25) | `confirmpwd.title` / `.export` / `.print`, `about.version`, `status.word(s)` / `.char(s)` / `.line(s)` (`{n}`; singular per `helpers::is_singular`: 0 and 1 in French, 1 only in EN/ES/DE), `save.error.encrypt`, `filter.text` / `.all` / `.images` / `.image` / `.ext` (file dialog labels; the `(*.ext)` part stays, nwg reads the pattern from it), `update.available.*`, `update.downloaded.*`, `update.error.title`, `update.uptodate.*`, `update.checkfailed.*`, `vault.delete.title` / `.msg`, `attach.error.title`, `attach.limit.title`, `attach.error.toolarge` / `.totaltoolarge`, `totp.setup.for`, `2fa.invalid.left`, `close.remember_not_saved` |
| Before decryption, names of a new note (issue #34) | `startup.swap_locked` (`{exe}`, `{detail}`), `tab.default_name` (`{n}`), `stego.extracted_tab`, `vault.default_cat.email` / `.cloud` / `.finance` / `.api_keys` / `.passwords` / `.crypto` (read with `i18n::get_for(lang, key)`, listed in `KEYS_PASSED_BY_VARIABLE`) |

**No hard-coded UI text** (issue #25): `features::i18n::tests::the_ui_hands_no_hard_coded_text_to_its_controls` scans `src/ui` (test items and test-only files left out) for a string literal, or the format string of a `format!`, passed to `.text(`, `.title(`, `set_text(`, `.filters(`, `modal_*_message(`, `*input_dialog(`, or as the `title:` / `content:` of a message box, that contains letters once `{...}` placeholders, escapes and URLs are left out. `UNTRANSLATED_UI_TEXT` lists the names allowed as they are ("LockNote"). It also scans the items of `const X: &[&str] = &[...]` lists (combo boxes), except `UNTRANSLATED_UI_LISTS` (language names, fonts, sizes, file extensions); duration items come from `dialogs::seconds_options` / `minutes_options` (`option.off`, `option.seconds`, `option.minutes`). Menus built with `AppendMenuW` take their label from a variable, which the scan cannot follow: the tab colour submenu uses `tab_color_label` (`color.<stored name>`, tested), the other labels are `t("...")` literals checked by the key tests. `every_translation_keeps_the_english_placeholders` checks that every `{placeholder}` of the English text exists in FR/ES/DE. Texts built elsewhere and handed over in a variable are not seen by the scan. Still English by design: font names, names already stored in a note (tabs, vault categories: see *Language before decryption and names of a new note*), and the details appended to translated messages (see there).

### Language before decryption and names of a new note

Issue #34. The language setting is inside the encrypted note, so it is unknown until the note is decrypted.

- **Startup language**: first thing in `main`, `i18n::apply_startup_language()` reads `GetUserDefaultUILanguage()` (the Windows display language) and sets the language with `i18n::language_for_langid` (pure, decision table in `startup_language_decision_table`): the primary language of the LANGID (low 10 bits), any region, `0x0C` French, `0x0A` Spanish, `0x07` German, anything else English. Logged `INFO i18n: startup language langid=0x.... lang=..`. Every window up to the decryption uses it: the startup error of `main` (`startup.swap_locked`), the pending-save question (`conflict.*`), the startup errors (`pending.failed`, `conflict.failed`), Create password, Unlock.
- **After decryption** the note's own `language` setting wins, as before (`ui::run_session`, then `EditorForm::run`).
- **New note** (first run, `ui::run_session`): it is created in the startup language. `new_note_settings(lang)`: `language` = that language, `vault_categories` = `categories::new_note_list(lang)`; in English this is exactly `Settings::default()`. Its text is `payload::new_note_text(lang)` (first tab name, see *Tab Numbering*). Logged `INFO startup: new note lang=..`.
- **Existing notes are never changed**: no name is translated or recreated on load. A note without a tabs block still reads as `Note 1`, an empty saved category list still means the English defaults, in every language (`an_existing_note_keeps_its_english_default_names_in_every_language`, `stored_default_names_do_not_follow_the_language`, `saved_empty_list_stays_english_in_every_language`; the frozen backup fixtures are untouched).
- **Details appended to translated messages** stay as they are: LockNote's own storage / crypto details (`Display` of their errors, file names, stages) are in English and are also what the logs record; the Windows error text inside them (`io::Error`) is produced by Windows through Rust's standard library (`FormatMessageW`), in a language Windows picks, not in the note's language. Translating them would mean replacing every error type of storage and crypto; not done.

---

## 13. Auto-Lock, Clipboard Guard, Auto-Save

### Auto-Lock

- **Setting**: `auto_lock` (minutes, 0 = disabled, default: 15)
- **Timer**: interval = `auto_lock * 60 * 1000` ms
- **Trigger**: timer tick (no user input for N minutes)
- **Action**: auto-save if dirty → capture session (active tab + caret line, in memory) → clear editor text → zeroize password and in-memory plaintext → show the inline lock overlay (the same card as the unlock popup, see UnlockDialog > Look: padlock, title `lock.overlay.title`, prompt, password field with eye button, status line with Caps Lock hint, one full-width Unlock button, no Cancel; exponential backoff after failures). The card is centred on a backdrop (`chrome` in both themes) that covers the client area, 440 px at 100 % DPI, narrowed with the window (16 px margins, 280 px minimum), re-laid out at the window's DPI on every resize. Enter unlocks; the caret is in the field when the window is activated (WM_ACTIVATE + WM_SETFOCUS)
- **While locked**: keyboard shortcuts are ignored and the hidden editor receives no keystrokes; `on_save` refuses an empty password (fail-fast)
- **Unlock**: decrypt → `parse_payload` → restore the tab and caret line captured at lock time (falls back to the `[LOCKNOTE_STATE]` block on disk, index clamped). If the save at lock time failed, the disk is stale and the in-memory state wins
- **Close while locked**: exits without saving (nothing can be encrypted without the password)
- **Reset on**: mouse move / left click on the main window, key press, text change (clicks and scrolling inside the editor do not reset it, see issue 049); the same input in LockNote's own dialogs and boxes (issue #32, below)
- **Input in LockNote's dialogs** (issue #32): every dialog runs its own message loop, so the main window's handlers never see what is typed in one. One thread hook (`ui/dialogs/activity.rs`, `WH_GETMESSAGE` on the UI thread only, installed once by `bind_events`, `INFO autolock: input hook of the dialogs installed`; a failure logs `ERROR autolock: input hook of the dialogs not installed...` and the lock then only counts the main window) sees every message any loop of the thread takes from the queue (`PM_REMOVE`). `counts_as_activity(msg, is_own_dialog(root), last_pos, pos)`: a key press (WM_KEYDOWN), a left click (WM_LBUTTONDOWN) or a mouse move to another screen position than the last WM_MOUSEMOVE of the thread (`mouse_really_moved`, so a dialog shown under a still cursor does not count), on any control of a window whose root (`GetAncestor(GA_ROOT)`) is one the lock cancels: a registered LockNote dialog (`style::is_registered_dialog`), the unlock window, or a standard dialog `#32770` of the thread (the message boxes of `confirm()` / `inform()`, file dialogs). Not counted: key releases, characters (their key press is), Alt+key, right click, wheel, popup menus, other applications (a thread hook sees only this thread). The hook only records the time (`take_input`, thread-local, taken once) and always calls `CallNextHookEx`; it never borrows the window state. The auto-lock tick (`on_autolock_tick` → `lock_flow::autolock_tick`) applies it with `AutoLock::note_activity_at` (the clock only moves forward), then requests the lock if the delay ran out (`INFO autolock: input in a LockNote dialog counted, lock postponed` when it made the difference). Under the curtain the input is ignored (`INFO autolock: input in a dialog under the curtain ignored, the password lifts it`): a lock already due is never postponed and the curtain is lifted only by the password. A dialog with nobody at it is still cancelled at the delay (#30). Tests: `dialogs::activity::tests` (decision table `input_in_a_dialog_is_activity_and_nothing_else_is`, live hook on a registered dialog and on a MessageBoxW, wiring scan `the_dialog_input_is_wired_from_the_hook_to_the_auto_lock`), `lock_flow::tests` (`input_in_a_dialog_before_the_delay_keeps_the_note_open`, `a_dialog_with_nobody_at_it_is_cancelled_at_the_delay`, `input_under_the_curtain_does_not_lift_or_postpone_the_lock`, `input_after_the_lock_does_nothing`), `autolock::tests::activity_noted_at_a_time_only_moves_the_clock_forward`
- **UI values**: Disabled, 5, 10, 15, 30 minutes

### Lock when Windows locks or sleeps

- **Setting**: `lock_on_system_lock` (bool, default on; File > Settings > Preferences, checkbox `settings.lock_on_system_lock` in the Behavior section). Written to the settings block only when off (`lock_on_system_lock=off`), so a note keeping the default keeps the header of earlier versions; absent or unreadable = on. Travels in full backups and File > Import from another LockNote (`every_settings_field_has_a_decision`: travels; frozen fixture `v1_system_lock_off.lnbak`).
- **Events** (`ui/editor/system_lock.rs`, classification `lock_flow::system_lock_event`): `WM_WTSSESSION_CHANGE` with `WTS_SESSION_LOCK` (Win+L, screen lock) and `WM_POWERBROADCAST` with `PBT_APMSUSPEND` (sleep, hibernation). Nothing else (unlock, logoff, console disconnect, resume, the suspend query) locks. Both messages are seen by the raw handler of the main window and are not consumed.
- **Action**: `lock_flow::on_system_lock` → `lock_flow::request`, the single rule of Ctrl+L (curtain at once, harmless answers to the open dialogs, save then wipe; no other path to the wipe). Option off: nothing (`INFO lock: system event ignored, option off`); already locked: nothing; session ending (`exiting`, #29 rule): nothing. A second event while the lock is pending under the curtain does not save again. The option is read with `try_borrow` (`system_lock_enabled`): if the settings are borrowed at that moment the lock is requested (`WARN systemlock: settings busy at a system event, the lock is requested`), the safe side.
- **Registration**: `WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)` on the main window before the message loop when the option is on, and again, when the option is on and it is not registered yet, after Preferences > OK and after an import that replaces the settings (`apply_backup`: full backup or another exe; a note started with the option off then gets it from the import) (`ensure_registered`, state `SessionNotify`). `WM_POWERBROADCAST` needs no registration. A refusal logs `WARN systemlock: session notifications not registered, a Windows lock will not lock LockNote reason=...` and shows `systemlock.register_failed` (at start, or last, after the other changes of Preferences or of the import); the option stays on and is tried again at the next Preferences > OK or import. Turning the option off keeps the registration until the end (the handler reads the option at each event). `WTSUnRegisterSessionNotification` after the message loop ends (`INFO systemlock: session notifications unregistered`); the exits that end the process from inside a loop (end of session, stuck close) leave it to the process end. The `windows` crate gains the feature `Win32_System_RemoteDesktop` (no new crate).
- **Curtain subtitle**: `on_system_lock_event` calls `update_curtain_subtitle` right after a requested lock, as `request_lock` (Ctrl+L) and `on_autolock_tick` do (checked by `the_system_lock_is_wired`).
- **Known limits** (not checked in the real application): a PC using Modern Standby (S0 low power) may go to sleep without sending `PBT_APMSUSPEND`, and then LockNote is not locked by the sleep (a screen lock still locks it); a Remote Desktop disconnect or a switch to another user sends no `WTS_SESSION_LOCK` and does not lock. `PBT_APMSUSPEND` leaves the application about 2 seconds: the save before the wipe is synchronous, so a slow save (an `.exe` on a network share) can be cut by the sleep. In that case the note is not wiped while the save has not succeeded, and the curtain stays up, as with Ctrl+L.
- **Tests**: `lock_flow::tests` (`only_a_session_lock_or_a_suspend_is_a_system_lock_event`, `a_system_lock_runs_the_sequence_of_ctrl_l`, `a_system_lock_with_the_option_off_does_nothing`, `a_system_lock_when_already_locked_does_nothing`, `a_system_lock_while_the_session_ends_does_nothing`, `a_system_lock_under_a_dialog_follows_the_single_rule`, `a_system_lock_with_a_failed_save_keeps_the_curtain_and_saves_once`), `system_lock::tests` (registration sequence with a fake, wiring scans `the_system_lock_is_wired` and `an_import_registers_the_session_notifications`, busy settings `busy_settings_at_a_system_event_request_the_lock`), `preferences_dialog::tests` (`a_checkbox_shows_and_reads_the_option`, `the_system_lock_checkbox_is_wired_the_right_way_round`), `settings::tests::lock_on_system_lock_is_on_unless_the_note_says_off`, `backup::tests::the_system_lock_option_travels_from_an_exe_and_a_backup`, `frozen_v1_system_lock_off_fixture_still_decodes`.

### Clipboard Guard

- **Setting**: `clipboard_clear` (seconds, 0 = disabled, default: 30)
- **Trigger**: on copy/cut from editor or vault
- **Action**: snapshot clipboard content → start timer → on tick: if clipboard still matches snapshot, clear it
- **UI values**: Disabled, 10, 30, 60 seconds
- **Vault integration**: copy from vault card also triggers the guard
- **Write results** (issue #31): no clipboard write discards its result (`ui::tests::no_clipboard_write_discards_its_result` scans `src`). The status text comes from `ui::copy_feedback`: the "Copied" text only after a successful write, `clipboard.failed` ("Copy failed: {err}") otherwise; `TotpPanel::copy_code` and `VaultPanel::copy_secret_value` return the write result, and the guard is armed only after a successful vault copy. The history exclusion logs each failed step (`WARN clipboard: history exclusion ...`). An auto-clear that cannot open or empty the clipboard logs `WARN clipboard: auto-clear failed` and stays armed, so the next tick tries again. The read before it follows `clipboard_guard::clear_step` (pass 3): our copy → clear, another content → done (guard disarmed), a failed read → `ReadFailure::Busy` (text there but the clipboard held by another application) retries with the guard kept armed, logged on the first failure then once in 60 (`warn_read_failure`), `ReadFailure::NotText` (an image, files, nothing: someone else's content) is done (pass 5). The secret copied with the Copy button of Add Key arms the guard too (`show_add_key` hands it back), and so does the one of the 2FA setup (`TotpSetupDialog::show` → `SecurityDialog::show` → `on_security`, pass 5)

### Modal dialogs and the timers (issue #30)

- **One guard**: `ui/editor/modal_guard.rs`. `EditorForm::modal()` returns an RAII `ModalGuard` (nesting counter `ModalDepth`); its drop (also on an early return or a panic) restarts the auto-save delay when the last modal closes. Used by `confirm()` (every Yes/No of the main window), `inform()` (every information box of the editor, pass 5; scan tests forbid direct calls), the close prompt, its notice, the save-failure question, the temporary files dialog, Rename Tab and the unlock window of `unlock_from_disk`.
- **Every other modal is seen too**: `modal_open()` is true while a guard is alive, while a LockNote dialog is open (`dialogs::style::open_dialog_count()`: registered by `apply_dialog_theme`, forgotten at `WM_NCDESTROY`) or while a standard dialog `#32770` or a popup menu `#32768` of the thread is visible (nwg message boxes, file dialogs, the tab context menus). The LockNote dialogs are counted by registration, not visibility, so the curtain can hide them without letting the lock run inside their loop.
- **Auto-save**: its ticks go through `TimerGate::tick(modal_open, input_blocked)`: `Skip` while a modal is open, the note is locked or the curtain is up (pass 9: the lock's own retry is the only save under the curtain, so no failure box covers the password field), `RestartDelay` on the first tick after a modal closed (`autosave.mark_saved()`), then `Run`. A failed auto-save shows its reason (`on_save`) and logs `WARN autosave: save failed, retried after the delay reason=...`. Tested (nesting, panic, tick sequence; `auto_save_waits_under_the_curtain_and_handles_its_result`).
- **The lock rule** (owner decision on #30, pass 8; `ui/editor/lock_flow.rs`, steps on the window in `FormLockSteps`):
  1. As soon as a lock is due (auto-lock delay reached, Lock button, Ctrl+L, Windows locked or going to sleep with `lock_on_system_lock` on), `lock_flow::request` moves the lock epoch and puts the note under the curtain at once (`INFO lock: due, note hidden under the curtain epoch=N`, `INFO lock: curtain shown`). There is one curtain kind: the lock screen with its password field, title `lock.curtain.title`, button `lock.curtain.show`; subtitle (`update_curtain_subtitle`, priority `curtain_subtitle`, pass 9): `lock.curtain.waiting_for` while a window is still open, naming it (a LockNote dialog, the unlock window, else a standard dialog: `first_dialog_title`), even after a failed save, which is retried only once that window is gone; else `lock.curtain.save_failed` after a failed save; else `lock.curtain` ("enter your password"). Test `the_curtain_names_the_window_it_waits_for_before_a_failed_save`. A request is never dropped, whatever box is open.
  2. At that moment every open LockNote dialog gets its harmless answer: `cancel_open_dialogs` posts WM_CLOSE to every registered LockNote dialog (close prompt → Cancel, save-failed question → Keep open, stuck-close offer → Keep waiting, other dialogs → Cancel) and to the unlock window of `unlock_from_disk` (→ Cancel; known through `dialogs::unlock::open_window` while shown, pass 9, so the curtain never waits for it forever), IDCANCEL + IDNO + WM_CLOSE to every visible standard dialog `#32770` (a Yes/No box → No), EndMenu for a popup menu (`INFO lock: open dialogs answered No / Cancel count=N`); the LockNote dialogs are hidden behind the curtain (hidden again on every tick, shown again when the curtain is lifted). Any answer returning after the curtain went up is treated as the harmless one by one shared check, `lock_flow::answer_applies` (same epoch, no curtain, not locked), used by `still_valid` and therefore by `confirm()`, the close prompt (`FormCloseSteps::ask` → Cancel), the save-failed question of the close flow (→ Keep open) and `offer_close_without_saving` (→ Keep waiting).
  3. The real lock (`do_lock`: epoch, ssh-agent keys, `wipe_plaintext_stores`, lock screen) runs from the main loop only when no window is open and the save succeeded or there was nothing to save (`try_lock`): `lock_flow::tick` (200 ms) asks the dialogs again every `RECANCEL_EVERY` (1 s) while one is open, then saves; a failed save keeps the curtain, wipes and discards nothing (`WARN lock: save before the lock failed, note kept under the curtain, retried every 10 s`) and is retried every `SAVE_RETRY` (10 s): every attempt records its time (`mark_tried`), and a new request while the lock is already pending does not save again (`a_second_request_does_not_save_again_the_retry_keeps_its_pace`). The persistence guard is taken only in the `save` and `lock_now` steps (scan test).
  4. The password typed on the curtain lifts it (`lift_curtain`: the backoff is checked there first, then `curtain_password_ok`, constant time with the password in memory; wrong passwords get the lock screen's attempt counter and backoff `curtain_wrong_password_delay`, never an exit) through `lock_flow::lift` (`INFO lock: curtain lifted with the password`): the note comes back with its changes, and the reason of a failed save is shown then (`lock.save_failed`). Once wiped, it is the normal lock screen (unlock from the file); when a retry succeeds while the curtain is up, the curtain becomes that lock screen without clearing a half-typed password and keeps a running backoff with its message; the attempt counter starts again (the curtain has no cap, its wrong passwords must not make the lock screen's first typo reach `LOCK_SCREEN_MAX_ATTEMPTS` = 5 and quit), and any other curtain message (Quit refused, wrong password) is cleared (`lock_screen_field`, tests `the_curtain_becoming_the_lock_screen_keeps_the_typed_password_and_the_backoff`, `curtain_attempts_never_make_the_first_lock_screen_typo_quit`, `only_the_backoff_message_survives_the_curtain`).
  5. There is no "Lock without saving": to drop changes, lift the curtain and close without saving. Quit is refused under the curtain with feedback on it (`INFO close: refused under the curtain (password needed)`, `lock.curtain.quit_refused`); logoff / shutdown keeps its #29 rule under the curtain (the note is not locked: `end_session_save` saves it with Ask / Always; with `never` and changes, nothing is saved and the changes behind the curtain are lost, the user's choice; a failed save blocks the shutdown with its reason, and a shutdown forced anyway loses them).
  Tests (`lock_flow::tests`): `a_due_lock_with_nothing_open_saves_then_locks`, `a_failed_save_keeps_the_curtain_and_the_changes_then_retries`, `the_password_lifts_the_curtain_and_shows_why_the_save_failed`, `a_window_that_does_not_close_keeps_the_curtain_until_it_does`, and the invariant table `the_single_rule_holds_for_every_known_scenario` (close prompt left open, save-failed question open, stuck-close offer open, Ctrl+L under a stuck dialog + failed save, Ctrl+L without dialog + failed save, auto lock during the lock's own processing, Yes over the curtain, About open under the curtain: the note is hidden at once, no destructive answer acts, nothing unsaved is discarded, the wipe happens only after a successful save with no window). Wiring: `the_lock_and_dialog_decisions_are_wired`.
- **The curtain is a lock for display and input**: `input_blocked()` (locked or curtain up) guards `handle_shortcut`, the menu handler (only Quit, About and the tray stay), the drop handler, the editor's WM_KEYDOWN / WM_CHAR and the panel grip (`every_input_entry_point_uses_the_blocked_predicate`); `layout_controls` only fits the lock screen while blocked (`layout_mode`), so resize, maximize, restore and DPI changes show nothing behind it; the menus are greyed; the window's activation focuses the password field (`focus_password_field`).
- **A close stuck behind a dialog** (no curtain up): after `CLOSE_WAIT` (10 s) `close_step` offers once "Keep waiting" / "Close without saving" (`close.stuck`, naming the window); "Close without saving" runs the end-of-session exit from inside the stuck dialog's loop (mark exiting, ssh-agent unload, wipe, `finish_exit_once`), then the process ends. The close path never cancels the close flow's own boxes (close prompt, its save-failed question, the stuck-close offer: shown through `close_box`, flag `close_box_open`; `close_step` returns `Wait` while one is open, since the highlight tick also runs inside their loop), and a second close request (title bar, tray Quit) while one is open leaves it open (`close_request` → `AlreadyAsking`, `INFO close: requested again while the close flow asks, its box stays open`); a due lock still answers them (rule above). Tests: `a_close_stuck_behind_a_dialog_offers_to_close_without_saving`, `a_second_close_leaves_the_close_box_open`, `the_stuck_close_offer_survives_the_close_ticks_but_not_a_due_lock`. The unlock window of `unlock_from_disk` (global hotkey after a wipe) is neither a registered dialog nor a standard one: it is known while shown (`dialogs::unlock::open_window`, test `the_unlock_window_is_known_while_shown`), so a Quit or a due lock asks it to close (WM_CLOSE = Cancel) like the other dialogs.
- **Mouse activity**: a WM_MOUSEMOVE with an unchanged cursor position (Windows sends one after a dialog closes) does not reset the auto-lock (`mouse_really_moved`, also used for the dialogs' input, issue #32).
- **Defense in depth**: `confirm(params)` is the only way to ask a Yes/No question of the main window (owner = main window, under a `modal()` guard), true only for Yes when `still_valid(epoch)`; scan tests forbid other box calls in the editor. The callers of a dialog that returns a result applied to the note re-check `still_valid(epoch)`: rename tab (menu and context menu), vault add / edit, attachment open / save, export, tab context menus, stego, Security, Preferences, Add Key, the drop choice, and since pass 9 the safety backups dialog (create / restore), the full backup export (before writing), the temporary files dialog's "close LockNote", print (after the password confirmation and after the print dialog), prompt add / edit, vault category rename and SSH key generation (scan `note_changing_dialogs_recheck_the_lock_epoch`; the Yes/No questions are covered by `confirm()`, and the remaining dialogs re-check `is_locked` and only change the note in memory, which the blocked input keeps out of reach under the curtain). `still_valid` is `lock_flow::answer_still_valid` on the window (`answer_applies` + not exiting), the same function the lock fake uses for its late answers (`the_fake_and_still_valid_share_one_check`). Removals with an index read before a question use `remove_checked`. No `Ref` of a store the wipe touches (password, attachments, tabs, settings) is held across a dialog (`no_dialog_holds_a_borrow_of_a_wiped_store`). `wipe_plaintext_stores` (lock and end of session, TOTP secrets included; the unlock reads them back with the settings) never panics: a store still borrowed is logged (`WARN wipe: ... deferred`) and retried on the next tick while locked or exiting (`wipe_retry_due`, cleared at unlock). The export reads the note after its last question, into `Zeroizing` buffers. CloseConfirmDialog and SaveFailedDialog disable their owner while shown (`DisabledWhile`, previous state restored).
- **No change under or after a lock**: while locked or under the curtain every menu command is greyed (`set_menus_for_lock`, also after the end of the session; a test checks every menu field of the form) and ignored except File > Quit, Help > About and the tray items (`INFO menu: command ignored while locked`); Rename Tab drops its result if the note locked meanwhile. `on_close` defers while `modal_open()` and refuses under the curtain (see above).

### Auto-Save

- **Setting**: `auto_save` (seconds, 0 = disabled, default: 30)
- **Timer**: interval = `auto_save * 1000` ms
- **Trigger**: timer tick
- **Action**: if any tab is modified, perform full save (same as Ctrl+S)
- **UI values**: Disabled, 15, 30, 60, 120 seconds

---

## 14. Updater

### Version & Endpoint

```
CurrentVersion = "1.0.1"
GitHubRepo = "ctardy/LockNote"
ApiUrl = "https://api.github.com/repos/ctardy/LockNote/releases/latest"
```

### Startup Check (silent)

1. BackgroundWorker fetches latest release from GitHub API
2. Compares version (semantic version parsing)
3. If newer: prompts user with version comparison
4. On confirm: downloads, extracts, migrates data

### Manual Check (Help menu)

Same flow but shows feedback even if up to date:
- "You are running the latest version."
- Or error message if check fails

### Update Flow

1. Download `.zip` from GitHub release assets
2. Extract via Shell32 COM (`shell.NameSpace().CopyHere()` with flag 0x14)
3. Find `LockNote.exe` in extracted directory (recursive search)
4. Read current encrypted payload (`storage::read_data`, §15)
5. Write new exe + that payload to the staging .tmp file, atomically (`storage::write_staged_image`); being more recent than the .exe, it is promoted at exit like a save
6. Clean up temp directory
7. Ask "Restart LockNote now to apply it?". Yes: close (final save), the swap helper replaces the exe and starts it again (`--relaunch`, see the swap helper). No: the exe is replaced at the next exit, without restart.

### Version Comparison

Semantic version: `major.minor.patch` — compares each component numerically. Leading `"v"` stripped from tag names.

### Data Preservation

The encrypted payload is migrated to the new binary using the same marker system. The marker bytes are obtained via `Storage.GetMarkerForUpdate()`.

### TLS Requirement

.NET 4.8 `WebClient` requires TLS 1.2 forced at startup:
```csharp
ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072; // TLS 1.2
```

---

## 15. Lifecycle & File Swap

The running `.exe` cannot overwrite itself. Every save writes the whole image (`[program][marker][payload]`) to a staging file, `%LOCALAPPDATA%\LockNote\{hash}.tmp`, and a helper moves that file over the `.exe` once the process has exited. **Until that move succeeds, the `.tmp` is the only copy of the latest save**: the `.exe` still holds the previous one, and copying the `.exe` elsewhere at that moment does not carry the latest notes. Nothing in LockNote deletes a `.tmp` on a guess (issue 055).

The payload is opaque bytes for everything in this section: a two-slot payload (duress password, §4) is staged, decided and swapped like any other (`two_slot_payload_goes_through_staging_decision_and_swap_unchanged`).

Whether a `.tmp` is the latest state is decided **by content, never by modification dates**: a file server, a clock change or a copy can put dates in any order. A companion file records which notes of the `.exe` the pending save was based on; as long as the `.exe` still holds them, nothing else has written it and the `.tmp` wins.

Code: `src/storage/mod.rs` (staging, order of the pair, session, conflict, cleanup, swap lock), `src/storage/inventory.rs` (the pending `.tmp` files of the directory and who they belong to, deletion of an orphan asked by the user), `src/storage/decision.rs` (image format, companion, facts and decision; compiled into the helper too, which takes the decision again before renaming), `src/storage/swap_common.rs` (what the application and the helper share: names, log, swap lock), `src/bin/locknote_swap.rs` (the helper, embedded in the main binary as `assets/locknote-swap-embedded.exe`), `src/ui/mod.rs` (`run`, `settle_and_open`), `src/main.rs` (swap lock at startup).

### Files

```
%LOCALAPPDATA%\LockNote\{hash}.tmp     pending image: [program][marker][payload]
%LOCALAPPDATA%\LockNote\{hash}.base    its companion (text)
%LOCALAPPDATA%\LockNote\conflicts\     versions set aside by a conflict (never deleted)
%LOCALAPPDATA%\LockNote\swap-error.log one dated line per event
```

- `hash` = first 8 bytes of SHA256(exePath.ToUpperInvariant()) as hex (`swap_common::exe_hash`); unchanged since the first version, so a `.tmp` left by an earlier version is found under the same name
- Case-insensitive path hashing (Windows paths)
- One `.tmp` per exe path: exes at different paths do not collide, and none touches the `.tmp` of another
- OS temp dir instead of `%LOCALAPPDATA%` when that variable is missing (`swap_common::staging_dir`; the swap log follows it)

Companion (`storage::Companion`), written atomically like the `.tmp`, strict reading (unknown or repeated key, bad value: unusable):

```
LockNote staging companion 1
exe=<full path of the exe>
base=<SHA-256 of the payload the session started from | none>
program=<exe | updater>
volume=<8 hex: serial number of the volume of the exe>   (optional)
```

- `volume` (issue 057): written by every companion write (`write_companion_in`, `inventory::volume_serial` of the exe); a volume that cannot be read (or whose serial number is 0) is logged once per process (`WARN companion written without volume: ...`) and the line left out, the save goes on. The decision ignores it (`Companion::parse`); only the Temporary files dialog reads it (`Companion::parse_with_volume`) to tell an orphan from an exe whose drive letter now names another disk. At most one line, exactly 8 hex digits, else the companion is malformed. The swap helper parses companions with the same code: the embedded helper must be rebuilt from this source (`scripts/build-pro.cmd` / `build.cmd` do it), or an older one would judge such a companion malformed and abandon the swap.

- `base`: the payload the session opened (the `.exe`'s, or the base already recorded when it opened the `.tmp`). Every write of the `.tmp` keeps it.
- `program=updater`: the program part of the `.tmp` was downloaded by the updater and is kept; otherwise the program of the `.exe` is the one that counts.
- The `.tmp`, the payload and `.lnbak` formats are unchanged.

Order of the pair (`storage::stage_pair_in`, the only function that writes a `.tmp`; issue 055, pass 3). **Invariant: the companion on disk never claims more than the `.tmp` on disk justifies**, whatever step fails or is cut short by a crash:

- writing: when a `.tmp` is already there, its companion is first brought to what holds for that `.tmp` and for the new one (the `base` they share, else the current one; `program=updater` only if both say it); then the `.tmp`; then the final companion. A `.tmp` staged again without a new save (conflict resolved by "Yes") keeps its modification date;
- removing: the `.tmp` goes first (moved over the `.exe`, into `conflicts\`, or deleted when stale); its companion is removed only once the `.tmp` is gone (a stale `.tmp` that cannot be deleted keeps its companion).

A cut between two steps leaves the previous pair, or the new `.tmp` under a companion that claims less than the final one. Proof: `storage::pending_tests::every_failure_of_a_pair_step_leaves_a_state_judged_without_loss_or_downgrade` (a failure injected at each of the 30 steps of every function that writes, moves or removes the pair, then the next start, a session and two exits) and `brute_force_no_payload_is_lost` (the same injection at every step of the first life of each of its combinations).

### What is done with an existing .tmp (`storage::PendingDecision`)

One pure function, `decide_pending(tmp, companion, exe)`, used at startup, when opening the session, when reading another LockNote file (import) and at exit:

| Order | When | Decision | Effect |
|---|---|---|---|
| 1 | no `.tmp` | `None` | open the `.exe` |
| 2a | the `.tmp` cannot be read, or is not a regular file; or its companion exists but cannot be read (an I/O error: held without sharing by an antivirus or a backup tool, access denied) or is not a regular file | `TmpUnreadable` | the `.tmp` may be the latest save, and without its companion nothing tells what it was based on: logged; no session is opened (message naming the file that cannot be read, then LockNote quits without changing anything); nothing promoted or set aside, at startup, at exit or by the helper, as long as the file stays unreadable (released by the next exit, the companion gives the normal decision again); an import from that file is refused, naming the same file |
| 2b | the `.tmp` holds no usable image: no marker (unless `program=updater`), fewer than 80 bytes after the marker | `Ignored(reason)` | neither promoted nor deleted; logged; the session opens on the `.exe`, and its first save moves that `.tmp` into `conflicts\` instead of overwriting it |
| 3 | the `.exe` cannot be read | `ExeUnreadable` | logged; no session is opened (message naming the file, then LockNote quits without changing anything); nothing promoted |
| 4 | the `.exe` holds the same payload as the `.tmp` (and the `.tmp` holds no program from the updater that differs) | `Stale` | `.tmp` and companion deleted at startup (logged) |
| 5 | companion present, `base` = payload of the `.exe` | `Promote` | the session opens on the `.tmp`; it is moved over the `.exe` at exit — **whatever the dates** |
| 6 | companion present, `base` ≠ payload of the `.exe` | `Conflict(ExeChanged)` | the `.exe` was written by something else: question before any password |
| 7 | companion read but unusable (malformed, not UTF-8, written for another exe) | `Conflict(CompanionInvalid)` | question (no guess) |
| 8 | no companion (left by a version ≤ 1.2.23): `.exe` strictly more recent | `Conflict(LegacyExeNewer)` | question |
| 9 | no companion, otherwise | `Promote` | at startup, the companion is written at once with `base` = payload of the `.exe` now; from then on rule 5/6 applies |

Rules 8-9 are the only place dates are compared, at startup only. At an exit that did not go through the startup step (it failed before the `.tmp` was settled), a `.tmp` without companion is not promoted (logged); the next start decides.

A companion without `.tmp` is removed at startup (logged).

Validity is structural (marker, minimum size). A `.tmp` truncated inside its payload but still 80 bytes long is not detected here; LockNote no longer writes such a file (atomic staging write).

### The session (`storage::open_session`)

After the startup step, `open_session` opens the notes per the decision and keeps, in memory, the encrypted payload it opened and later the one it last wrote. Reading the notes again during the session (`read_session_data`: unlock after a lock, the updater) returns that payload, never what the files hold at that moment: nothing written by something else can replace the session's last save, whatever the dates.

### Startup Flow

```
main():
  1. single-instance guard
  2. swap lock of this exe (`Local\LockNote_Swap_{hash}`), waited up to 60 s;
     not obtained -> message, quit, nothing touched (logged)
  3. clean debris older than 1 minute (see Cleanup): no .tmp is deleted
  4. note recent swap-log entries in LockNote-crash.log (log < 5 min old)
  5. ui::run(exe):
       a. settle_pending_at_startup: companion without .tmp removed; Stale -> deleted;
          Ignored / TmpUnreadable / ExeUnreadable / Conflict logged; legacy .tmp to promote
          -> companion written
          TmpUnreadable (the .tmp or its companion), ExeUnreadable or a failure
          -> message naming the file, quit without changing anything
          Conflict -> question below
       b. open_session -> payload (failure -> message, quit)
       c. no data  -> CreatePasswordDialog -> EditorForm (new note)
          data     -> UnlockDialog (-> TOTP) -> EditorForm
       d. on return, whatever the way out: storage::promote_pending_on_exit,
          then the swap lock is released (already handed to the helper if one was launched)
```

### Conflict

Typical causes: the `.exe` was replaced or written elsewhere (manual update, copy from another machine, another computer on a share) while a save was still waiting in the `.tmp`; or a `.tmp` left by ≤ 1.2.23 is older than the `.exe`.

A Yes / No / Cancel message box (`conflict.*` keys) shows the two modification dates (UTC), the path of the `.exe` and the folder where the other version goes. It appears before the notes are decrypted, hence before the language of the encrypted settings is known: like the unlock window, it is shown in the language in force at startup: the Windows display language when LockNote has it, English otherwise (issue #34, see §12 *Language before decryption and names of a new note*).

- **Yes, keep the pending save** (`resolve_conflict_keep_tmp`): the whole `.exe` is first copied to `conflicts\` and read back; unless `program=updater`, the `.tmp` is staged again as `[program of the .exe][marker][payload of the .tmp]`, keeping its date; last, the companion takes the payload the `.exe` holds now as its `base` (order of the pair: a failure at any step leaves the conflict unresolved, and the message "could not be applied" is true). The decision is then `Promote`. No date is involved (an `.exe` dated in the future is no obstacle).
- **No, keep the program file** (`resolve_conflict_keep_exe`): the `.tmp` is moved to `conflicts\`, its companion removed.
- **Cancel**: LockNote quits; both files stay as they are and the question comes back at the next start.

Each resolution is logged with the choice and the path of the version set aside. A failure while applying the choice is shown, logged, and LockNote quits; nothing is deleted.

`%LOCALAPPDATA%\LockNote\conflicts\{hash}-{unix seconds}-{exe|tmp}.exe` (a counter is inserted before the origin when the name is taken; names are created exclusively, never reused). Both origins are complete LockNote files, hence `.exe`: they open with File > Import from another LockNote... (its file filter is `*.exe`) and the password they had. LockNote never deletes these files. The name is reserved (an empty file) before the version moves in: a crash or power cut between the two leaves an empty `.exe` there, with no loss (the version is still where it was).

When the `.exe` holds no notes at all (a clean program dropped over it), the message says so; keeping the pending save puts it behind that new program.

A conflict that appears during a session (the `.exe` written elsewhere while LockNote runs from it) does not interrupt the session: its saves keep going to the `.tmp`; at exit the `.tmp` is not promoted (logged) and the question comes at the next start.

### Save Flow

```
Save():
  1. Collect all data (settings + tabs + vault + attachments)
  2. Compress
  3. Encrypt with current password
  4. storage::write_data (open session only, else an error):
       program  = .tmp's if companion says program=updater, else the .exe's (dates play no part)
       a .tmp the session did not open is moved into conflicts\ first
       then, in the order of the pair (stage_pair_in), each file atomically:
       companion as it holds for the old and new .tmp -> {hash}.base (if it changes)
       [program][marker][payload]                     -> {hash}.tmp
       final companion (base of the session)          -> {hash}.base (if it changes)
```

- Before step 1 the editor text is read strictly (§11.2 "Reading the text"): a lone surrogate refuses the save with nothing synced, written or marked clean.
- Atomic write (`write_staging_file`): the bytes go to `{name}.{16 hex}.part` (exclusive creation), are flushed (`sync_all`), then that file is renamed over the target. A failure at any step is reported to the caller, removes the part file and leaves the previous file untouched.
- The updater stages `[new program][marker][payload of the session]` (or the program alone when there are no notes yet) through `storage::write_staged_update`, with `program=updater` in the companion, written only once the `.tmp` holds that program (order of the pair): the exit promotes it even without notes, and later saves keep that program. A downloaded program that already holds a marker is refused.

### Exit / Swap

**Close flow** (`ui/editor/close_flow.rs`, issue #22): `on_close` captures the window state, then `run_close` decides (pure, tested through the `CloseSteps` trait): with unsaved changes, `save_on_close` Always saves, Never declines, Ask shows the prompt (Cancel stays open); then the ssh-agent keys are unloaded and, unless the save was declined, a final save runs; only then are the password and the text wiped. **A failed save stops the close, unless the user then chooses to close without saving** (pass 2): the saves of the close flow use `save_note` (no "Save Error" box; the reason is logged in English by the save: `WARN save: failed stage=encrypt|write err=...`), then `close_without_saving` shows one dialog holding the translated reason (`close_confirm::SaveFailedDialog`, pass 3: LockNote's own buttons `close.keep_open` / `close.close_unsaved` instead of a Yes/No box labelled in the Windows language, owned by the main window, shown under a `modal()` guard). **"Keep LockNote open" is the default** (Enter; Esc and the title bar give `Dismissed`, which keeps it open too: `closes_without_saving`, tested) (`on_close` returns false, text and password stay, logged `WARN close: ... save failed, window stays open`); "Close without saving" closes without any further save (logged `... closing without saving (user choice)`), so a save that keeps failing (unreachable share, full disk) cannot make LockNote impossible to close.

ssh-agent ordering: the keys are unloaded after the prompt and before the final save, so the saved list matches the agent; when that unload shortens the list of an unmodified note, `unload_agent_keys` saves it with `save_note` (no box) and, on failure, marks the note modified, so the final save, or its single question, reports the problem once.

**No borrow across a dialog** (pass 3): a dialog's nested loop can run WM_ENDSESSION, which wipes the stores (since pass 4 the lock never runs inside a dialog's loop: WM_ENDSESSION is the only wipe that can). Dialogs get `password_copy()` (a `Zeroizing` copy), never a `Ref` (`no_dialog_holds_a_borrow_of_the_password` scans the editor), and every wipe goes through `wipe_or_defer`: `try_borrow_mut`, and when the password is still borrowed a `WARN wipe: ... deferred` and a retry on the next 200 ms highlight tick, never a panic (the release build aborts on panic).

**Logoff / shutdown** (`ui/editor/end_session.rs`, issue #29; no dialog may be shown): WM_QUERYENDSESSION runs `query_end_session`: `end_session_save(locked, modified, save_on_close, close_declined, exiting)` gives `Nothing` when the note is locked (password wiped, saved at lock), when LockNote is `exiting` (the session already ended, or the close flow's `wipe` ran: `FormCloseSteps::wipe` sets `exiting` first, `INFO close: exiting, the text and the password are wiped`, because its `set_text("")` marks the note modified through EN_CHANGE and wipes the password, and a WM_QUERYENDSESSION sent meanwhile is dispatched before the WM_QUIT that `stop_thread_dispatch` posts: it would try a save that cannot succeed and block the shutdown; issue #33), when the close flow running now was already answered not to save (`close_declined`, below), or when it is modified with `never`; `WindowState` when it is not modified; `Note` otherwise. Ask saves like Always, since no prompt is possible and losing the text is worse. The save is `save_note` (no box). On failure of a `Note` save the shutdown is blocked: `ShutdownBlockReasonCreate` with `endsession.blocked` (translated, holds the reason) and FALSE returned (`WARN endsession: save failed, shutdown blocked`). A `WindowState` save (unmodified note: only the window position and size are at stake) is tried too, but its failure only logs `WARN endsession: window state not saved (note unmodified), shutdown not blocked` and TRUE is returned (issue #33). `close_declined` is the `EditorForm` cell `close_save_declined` (issue #33): `run_close` sets it (`CloseSteps::mark_save_declined`, `INFO close: save declined, a logoff now saves nothing`) as soon as the user answers "Don't save" at the prompt (before the "Remember my choice" notice) or "Close without saving" after a failed save or final save; `on_close` clears it when the flow ends with LockNote still open (no path does after such an answer today: the flow then always closes). So a logoff while a later box of that close flow is shown (the notice, the ssh-agent error box of `unload_agent_keys(true)`) saves nothing, the user's answer stands; with `never` no answer is recorded, the setting already saves nothing. WM_ENDSESSION with wParam TRUE runs `end_session` (pass 3): `mark_exiting` first (`exiting` and `is_locked` set: `save_note` refuses every save, shortcuts and menu commands are refused as on a locked note, so no command such as Security > change password can run on the wiped state), `unload_agent_keys(false)` (logs only; being "locked" it does not save the shortened ssh-agent list: no second save in the shutdown time budget, the keys stay listed on disk and are removed again at the next unlock), `wipe_plaintext_stores` (as the lock: text, password, tabs, attachments, vault, prompts) plus `wipe_totp_secrets`, then `ui::finish_exit_once` (the same promote + swap-lock release as `ui::run`; a flag makes it run once whichever comes first; if Windows kills the process during the promote, the swap is atomic and the `.tmp` is kept for the next start), then `nwg::stop_thread_dispatch`. wParam FALSE (cancelled) only removes the block reason (`end_session_message`, tested both ways); a later successful save also removes it (`clear_shutdown_block`). Under the lock curtain (#30) the note is not locked, so the same rule applies: saved with Ask / Always, nothing saved with `never` (the unsaved changes behind the curtain are lost, as the user chose; documented in the guides' sections 6 and 17). A close prompt open at WM_QUERYENDSESSION, not answered yet, does not change the rule: Ask saves, as documented in the user guides (the prompt cannot be answered any more); the same for the save-failed question after Save. Tested: decision table (with `close_declined`, `exiting` and the unmodified rows), block with reason, no block for an unmodified note, sequence tests through `CloseSteps` with a logoff inside each box of the close flow (prompt, notice, save-failed question, ssh-agent box) and after its wipe, a source scan that the window passes `close_save_declined` and `exiting` and sets them, order unload → wipe → exit, run-once.

`ui::run` calls `storage::promote_pending_on_exit` once (through `finish_exit_once`), after the session, for every way out: window closed, closed while locked, too many wrong passwords on the lock overlay, create-password / unlock / TOTP dialog cancelled. `EditorForm::on_close` does not launch anything.

```
promote_pending_on_exit(exe):
  decision == Promote:
     no companion yet               -> logged, not promoted (decided at the next start)
     program of .tmp != program of .exe and not program=updater
                                     -> .tmp staged again behind the program of the .exe (logged)
     extract the helper to %TEMP%\locknote-swap-{pid}-{32 hex}.exe, create the event
     Local\LockNote_SwapReady_{16 hex}, start the helper detached:
        <parent pid> <tmp> <exe> <ready event> [--relaunch]
        (--relaunch: the user answered Yes to "Restart LockNote now?" after
        an update, storage::request_relaunch_after_swap)
     wait (up to 15 s) for the event or for the end of the helper process,
     whichever comes first; not ready in time: end the helper (up to 5 s),
     then release the swap lock
  Conflict / TmpUnreadable / ExeUnreadable / Ignored -> logged, nothing launched
  otherwise                          -> nothing
  helper not extracted / not started / not ready -> logged, .tmp kept
```

Swap lock: the named mutex `Local\LockNote_Swap_{hash}` (`swap_common::SwapLock`). The application holds it from startup to exit; the helper signals the ready event in the same call that queues it on the mutex (`SignalObjectAndWait`), so it owns the lock as soon as the application releases it, before any other LockNote of this exe can start (the single-instance mutex is still held by the exiting process). Two swaps of the same exe, or a swap and a session, never overlap. When an owner dies holding it (crash, kill), the mutex is destroyed with its last handle: the next owner gets it as `Free`, without a log line. `Abandoned` (logged) is reported only when another process held a handle on it at that moment (it was waiting for it).

Late helper (issue #39): under load a new process can stall several seconds before it runs. A helper not queued within the 15 s (`HELPER_READY_WAIT`) is ended by the application (`end_late_helper`, `TerminateProcess` with code 3, then up to 5 s for it to be gone) before the lock is released; it cannot hold the lock yet and touches no file before it does. The log line says so: `swap helper launch failed, .tmp kept: ... err=helper started but not queued on the swap lock within 15 s; it was ended, nothing touched (it held no lock)`. Nothing is promoted at this exit: the `.tmp` stays, is read by the next session and promoted at its exit (a restart asked after an update does not happen; the user is told, as whenever no helper is queued). Left alive, such a helper could reach the lock later, behind the next session of this exe (the single-instance mutex no longer stands in its way once its parent has exited), and act for a session that is over: a move over an exe still in use (a false `MoveFileExW failed`), the swap of the next session done in its place (that session's helper then logs `the .tmp is gone`), or a restart decided by the previous session. A helper that ended by itself in the meantime (`TerminateProcess` refuses an ended process) is logged as `it had already ended (exit code N), nothing touched`. Should a helper outlive that step (`it could not be ended` / `still ran after 5 s` in the line), it still cannot do harm to the notes: it waits at most 60 s for the lock, never acts while a session holds it, and once it holds it, moves only the `.tmp` present then, after the re-check of step 3 on the files as they are: never an older save over newer notes. A helper that starts after the application closed the ready event cannot open it (the event is destroyed with its last handle) and exits with code 3, nothing touched.

The lock is `Local\`: it only covers the sessions and helpers of one Windows session on one computer. Another computer writing the same `.exe` on a share, or another Windows session, is not kept out; the helper's re-check (below) narrows that window but does not close it.

Helper (`locknote-swap`):

1. Take the swap lock (signalling the ready event when given), up to 60 s. Not obtained, or the ready event cannot be opened: log, exit code 3, nothing touched.
2. Wait for the parent process to exit (30 s cap).
3. Re-check: take the decision again (`decision::decide_pending`, the function the application uses) on the `.tmp`, its companion and the `.exe` as they are now. Anything but `Promote` stops the swap: log "swap abandoned, nothing touched" with the cause, exit code 1, the `.tmp` and its companion stay, and the next start judges them:
   - the `.exe` no longer holds the `base` (written by something else), or the companion became invalid: `Conflict`, the question at the next start;
   - the `.exe` already holds the notes of the `.tmp` (`Stale`): the `.tmp` is deleted at the next start, without a question;
   - the `.exe`, the `.tmp` or its companion cannot be read (`ExeUnreadable`, `TmpUnreadable`): the next start shows the file named and quits without changing anything while it stays unreadable;
   - the `.tmp` no longer holds a usable image (`Ignored`), or is gone (`None`): nothing to promote.
   Then `MoveFileExW(tmp, exe, REPLACE_EXISTING | WRITE_THROUGH)`.
4. Only on `ERROR_NOT_SAME_DEVICE` (17: the `.exe` is on another volume than `%LOCALAPPDATA%`: USB key, second disk, network share):
   1. read the `.tmp` (size, SHA-256, modification time);
   2. write it next to the `.exe` as `{exe name}.{16 hex}.lnswap` (exclusive creation), `sync_all`;
   3. read that copy back and compare size and SHA-256 with the `.tmp`;
   4. give the copy the modification time of the `.tmp`;
   5. re-check as in step 3 (the copy may have taken long), then `MoveFileExW(copy, exe, REPLACE_EXISTING | WRITE_THROUGH)`: a rename within one volume;
   6. delete the `.tmp` only if it is unchanged since step 1 (same modification time, size and SHA-256).
   A failure at steps 2-5 removes the copy and keeps the `.tmp`. `MOVEFILE_COPY_ALLOWED` is not used: it copies straight onto the target, and an interruption would leave a half-written `.exe`.
5. Once the `.tmp` is gone, its companion `{hash}.base` is removed (a failure is logged; the next start removes it).
6. Any failure is appended to `%LOCALAPPDATA%\LockNote\swap-error.log` (`[unix seconds] message`, with the Win32 error), the helper exits with code 1, and the `.tmp` stays: the next start opens it and the next exit tries again. Exit codes: 0 done, 1 swap failed or abandoned by the re-check, 2 bad arguments, 3 lock not obtained, 4 the `.exe` was replaced but could not be started again.
7. With `--relaunch`, after the swap lock is released and the lines of the swap are logged: when the swap is done and the parent has exited, start the `.exe` again (in its own folder, no argument; a failure is logged, exit code 4). When the swap did not complete, or the parent was still running at the 30 s cap (it holds the single-instance mutex: the new session would quit at once), nothing is started: the log says "LockNote not restarted after the update". On the application side, when the user asked for the restart but no helper is queued at exit (`promote_pending_on_exit` returns false: nothing to promote, conflict, launch failure), a message says LockNote was not restarted and names `swap-error.log`, before the swap lock is released. The restart is done by the helper embedded in the version being left: an update *to* the version that brings it does not restart yet, the next one does.

Remaining window: the re-check reads the whole `.exe`, so a writer the `Local\` lock does not cover (another computer on a share, another Windows session) can still write the `.exe` from the start of that read to the end of the rename; that write is then replaced. Measured (refuter, issue 055, 2026-11-16): on an SMB share, 166 ms of re-check + 5 ms of rename for a 3 MB `.exe`, 1.9 s + 111 ms for 48 MB; on `D:` (exFAT), 124 + 13 ms and 1.67 s + 53 ms. Known limit: one computer is the supported use (confirmed by the user). Also outside that use: an `.exe` rewritten in place, not atomically, by another computer while the companion says `base=none` could be read half-written and judged promotable.

Known failure codes: 17 handled as above; 5 the `.exe` is still running, read-only (NTFS) or held by another program; 183 read-only target on exFAT; 3 drive or folder absent.

Not covered: a crash or kill of LockNote, and the end of the Windows session, do not go through `promote_pending_on_exit`. The `.tmp` is then promoted at the end of the next session.

### Cleanup (startup)

`storage::cleanup_swap_leftovers` runs once the swap lock is held (no helper of this exe is at work). It removes only what LockNote itself may have left, by exact name pattern, regular files only (`symlink_metadata`), older than 1 minute:

- `{hash}.tmp.{16 hex}.part` and `{hash}.base.{16 hex}.part` of the running exe in `%LOCALAPPDATA%\LockNote\` (a save interrupted before its rename);
- `locknote-swap-*.exe` in `%TEMP%` (extracted helpers);
- `{exe name}.{16 hex}.lnswap` next to the running exe (a cross-volume swap interrupted between its copy and its rename).

It never removes a `.tmp`, whichever exe it belongs to. The only way a `.tmp` of another exe goes away other than by its own exe is a deletion asked by the user in File > Settings > Temporary files, for an orphan only (§11.4 TempFilesDialog, issue 057).

### Tests

`cargo test storage::pending_tests` (decision table without clock, rule by content in both date orders, legacy `.tmp` of the real case, session reads, program part (A5) and update without notes (A8), unreadable exe, unusable / ignored / stale `.tmp`, both resolutions with their log lines, names never reused, atomic write and failed rename, cleanup, brute force over `.tmp` × exe × dates × companion, the runbook procedure and the log lines it announces; issue 055 pass 3: the test hook `pair_step` that makes each step changing the pair fail in turn, `every_failure_of_a_pair_step_leaves_a_state_judged_without_loss_or_downgrade`, the N1, R3 and N2 cases, `unreadable_tmp_stops_the_startup_like_an_unreadable_exe` (R1), `unreadable_exe_is_named_in_the_message` (R5), `a_helper_that_ends_before_it_is_ready_is_not_waited_for` (R6), `a_helper_late_for_the_hand_over_is_ended_before_the_lock_is_released`, `a_late_helper_that_ended_by_itself_is_reported_as_ended`, `the_swap_lock_is_released_only_after_the_wait_for_the_helper` (issue #39); final touch: `a1_companion_held_at_startup_is_not_a_conflict`, `a1b_companion_held_through_the_answer`, `a2_import_with_an_unreadable_tmp_does_not_return_the_older_notes`), `cargo test storage::inventory` (issue 057: each status of a listed `.tmp`, files not listed, missing folder, files deleted while listing, deletion of an orphan and its log line, refusal for every other status, for the open file, for a file back between the listing and the deletion, while another thread holds the swap lock; review: another volume, no volume recorded, unreachable folder, altered or relative path, a real name with an unpaired surrogate, an abandoned lock), `pending_tests::companion_volume_line_is_optional_and_read_strictly`, `cargo test storage::swap_common` (hash of existing names, swap lock between threads, abandoned lock), `cargo test --bin locknote-swap` (cross-volume path through injected primitives: success, failed rename, copy reading back different, `.tmp` changed meanwhile, missing folder; swap lock: two swaps, hand-over, timeout, abandoned; exit codes, companion; N3, the re-check before each rename: `exe_written_after_the_exit_decision_is_not_overwritten`, `exe_written_during_a_cross_volume_copy_is_not_overwritten`, `swap_goes_on_while_the_decision_is_still_to_promote`, `companion_unreadable_at_the_recheck_abandons_the_swap`; issue #39, the late helper: `a_helper_started_after_the_application_stopped_waiting_touches_nothing`, `a_late_helper_behind_the_next_session_never_brings_an_older_save_back`), `cargo test --test swap_helper` (the real helper binary, `LOCALAPPDATA` redirected: exit codes 0 / 1 / 3, `helper_touches_nothing_when_the_pending_save_is_no_longer_current`). A real second volume: `set LOCKNOTE_TEST_OTHER_VOLUME=<new directory on another volume>` then `cargo test --test swap_helper -- --ignored` and `cargo test cleanup_next_to_an_exe_on_another_volume -- --ignored`. Every test works in a directory unique to its process; no test writes to the real `%LOCALAPPDATA%\LockNote`.

---

## 16. Keyboard Shortcuts

### Editor Shortcuts

| Shortcut | Action |
|----------|--------|
| Ctrl+S | Save |
| Ctrl+Q | Quit |
| Ctrl+F | Find |
| Ctrl+H | Find & Replace |
| Ctrl+Shift+F | Search All Tabs (§11.3a) |
| Ctrl+G | Go to line |
| Ctrl+Shift+O | Go to Heading (§11.3a) |
| Ctrl+Shift+P | Command palette (§11.3a; no menu item) |
| Ctrl+Shift+M | Markdown Preview on / off (§11.3a; Esc also leaves it) |
| Ctrl+D | Duplicate line |
| Ctrl+Shift+K | Delete line |
| Alt+Up / Alt+Down | Move the line(s) up / down (no menu item) |
| Ctrl+Shift+U / Ctrl+U | UPPERCASE / lowercase (Edit > Convert Case) |
| Tab / Shift+Tab | Indent / outdent the touched lines (selection over 2+ lines); Shift+Tab alone outdents the current line |
| Ctrl+. | Toggle a `• ` bullet |
| Ctrl+Enter | Toggle the line's checkbox, or add `[ ] ` |
| Ctrl+wheel, Ctrl+= / Ctrl+-, Ctrl+Numpad+ / Ctrl+Numpad- | Zoom in / out (session only) |
| Ctrl+0 | Back to the font size of Preferences |
| Ctrl+Shift+V | Paste plain text |
| Ctrl+A | Select all |
| F5 | Insert timestamp, local time of the machine (`YYYY-MM-DD HH:MM:SS`, `editor::helpers::local_now`, as the prompt variables; no time zone shown) |
| Ctrl+T | New tab |
| Ctrl+W | Close tab |
| Ctrl+Shift+T | Reopen the last tab closed in this session (§7, *Reopen Closed Tab*) |
| F2 | Rename the active tab (issue #24; inert in the vault tree, see §8) |
| Ctrl+Tab | Next tab |
| Ctrl+Shift+Tab | Previous tab |
| Ctrl+B | Toggle vault panel |
| Ctrl+J | Toggle attachments panel |
| Ctrl+P | Print |

### Global Hotkey

- Default: Ctrl+Shift+L
- Configurable in Settings
- Toggles window minimize/restore
- Registered via Windows `RegisterHotKey` API
- Requires at least one modifier (Ctrl, Alt, or Shift)

### Dialog Shortcuts

| Shortcut | Context | Action |
|----------|---------|--------|
| Enter | SearchBar | Find Next / Replace |
| Escape | SearchBar | Hide search, refocus editor |
| Enter | Any dialog | OK / Confirm |
| Escape | Any dialog | Cancel |

---

## 17. Feature Matrix

Since 2.0 every feature is in LockNote: what the Public edition had (single encrypted exe, themes, find & replace, go to line, line numbers, occurrence highlighting, word selection by double-click, window placement, word wrap, font, tray, auto-update, line commands, timestamp, password strength meter, paste as plain text) and what was Pro only up to 1.2.x: multi-tab notes and tab colours, compression, i18n (EN/FR/ES/DE), vault (category tree), prompts, password generator, TOTP authenticator and 2FA at unlock, auto-lock, clipboard auto-clear, auto-save, global hotkey, show/hide line numbers, file drag & drop import, encrypted attachments, steganography, print / export, SSH keys, full backup and safety backups.

---

## 18. Constants & Magic Values

| Value | Use | Location |
|-------|-----|----------|
| `0xAA` | Marker XOR key | Storage |
| `100,000` | PBKDF2 iterations | Crypto |
| `256` | AES key size (bits) | Crypto |
| `16` | Salt size (bytes) | Crypto |
| `16` | IV size (bytes) | Crypto |
| `32` | HMAC-SHA256 size (bytes) | Crypto |
| `64` | Total derived key material (bytes) | Crypto |
| `80` | Minimum encrypted payload (bytes) | Crypto/Storage |
| `16` | Marker size (bytes) | Storage |
| `"LNGZ:"` | Compression prefix | Compression |
| `30` | TOTP period (seconds) | Totp |
| `6` | TOTP digit count | Totp |
| `20` | TOTP secret size (bytes) | Totp |
| `5` | Max unlock attempts | UnlockDialog |
| `200` | Highlight debounce (ms) | LineNumberTextBox |
| `2` | Min selection length for highlight | LineNumberTextBox |
| `6` | Default min password length | Settings |
| `4` | Min password length of a file without the key (`Settings::parse_fallback`) | Settings |
| `1–64` | Password length range | Settings |
| `6–72` | Font size range (pt) | Theme/Settings |
| `80–200` | Tab width range (px) | TabBar |
| `30` | TabBar height (px) | TabBar |
| `52` | Vault card height (px) | VaultPanel |
| `0x4C4E` | Hotkey ID ("LN") | EditorForm |
| `0x0312` | WM_HOTKEY message | EditorForm |
| `50` | Stego payload/image ratio warning (%) | Stego |
| `100 MiB` | Stego max payload size | Stego |
| `30 s` | Swap helper: longest wait for the parent process to exit | locknote-swap |
| `17` | `ERROR_NOT_SAME_DEVICE`: the only error that starts the copy-then-rename swap | locknote-swap |
| `60 s` | Minimum age of the debris removed at startup | Storage |
| `0x14` | Shell32 CopyHere flags (no UI) | Updater |
| `"1.0.1"` | Current version | Updater |

---

## 19. Security Properties

### Cryptographic Guarantees

1. **Encrypt-then-MAC**: HMAC is computed over `salt || iv || ciphertext`. Verification before decryption prevents padding oracle attacks.
2. **Constant-time HMAC comparison**: prevents timing side-channel attacks.
3. **Random salt + IV per encryption**: same plaintext produces different ciphertext (IND-CPA).
4. **100k PBKDF2 iterations**: GPU-resistant key derivation.
5. **Separate keys**: encryption key and MAC key derived independently from 64-byte key material.

### Memory Safety

- All sensitive buffers (keys, plaintexts, ciphertexts) cleared with `Array.Clear()` after use
- Password cleared from memory on app close and auto-lock
- Editor text cleared on close
- TOTP secrets cleared on Dispose

### Marker Obfuscation

Binary marker stored XORed to avoid:
- Antivirus false positives from pattern matching
- Casual discovery of data boundary via hex editor/strings

### Clipboard Protection

- Auto-clear after configurable timeout
- Only clears if clipboard still contains the copied secret (avoids clearing unrelated data)

### Auto-Lock

- Locks after configurable inactivity period
- Clears editor and password from memory
- Requires re-authentication to resume

### Screen capture

Option `exclude_from_capture` (Preferences, off by default), `src/ui/capture_exclusion.rs`:

- **What**: every top-level window of LockNote gets the display affinity `WDA_EXCLUDEFROMCAPTURE` (`SetWindowDisplayAffinity`): shown on the monitor, left out of screenshots, screen recordings and screen sharing. Off: `WDA_NONE`.
- **One point for every window**: a thread hook `WH_CALLWNDPROCRET` on the UI thread (installed the first time the option is on) applies the affinity at the return of `WM_CREATE` of each window of the thread (created, not shown yet), whoever creates it: the main window, the nwg dialogs, the message boxes of `confirm()` / `inform()`, the common file dialogs, popups. Decision `covers(style, parent, desktop)`: no `WS_CHILD` and the `GA_PARENT` ancestor is the desktop (an owned window counts; a child or a message-only window does not, the call refuses those). At `HCBT_CREATEWND` the call is refused (invalid parameter): too early. A test scan forbids `SetWindowDisplayAffinity` anywhere else.
- **When**: `set_enabled` stores the setting for the hook and applies it to the existing top-level windows of the thread (`EnumThreadWindows`): at startup after the main window is built (hidden) and before it is shown, on OK of Preferences, after each unlock (lock screen and unlock window) and after an import (full backup or another exe). The startup unlock window (and the questions before decryption) are not covered: the setting is inside the encrypted note.
- **Off while never on**: `set_enabled(false)` touches no window while the option was never on in this session (`needs_walk(enabled, ever_on)`): no window has an affinity, and a refusal of `WDA_NONE` must not tell a user who never chose the option that hiding failed.
- **Failure**: the affinity is read back after each call (`GetWindowDisplayAffinity`, decision `outcome(asked, got)`); an error, or an affinity that differs (Microsoft documents that before Windows 10 version 2004 `WDA_EXCLUDEFROMCAPTURE` acts as `WDA_MONITOR`, a black rectangle), is logged `WARN capture: display affinity not applied when=... class=... err=...` (the window class, never its title) and the editor tells it once per session (`capture.failed`, after every state change of the flow). A window created later that is refused is logged only.
- **Always excluded**: the QR code window (§ QR code export) is excluded with the option off too (`exclude_always`, same call and read-back); it is modal and closed by a lock, so turning the option off cannot reach it while it is open. The Markdown preview is a child of the main window and follows it.
- **Limits**: windows created by other threads (none in LockNote; a shell extension inside a file dialog could) are not covered. LockNote 2.2.0 ignores the unknown key `exclude_from_capture` and drops it at its next save.

### Attack Surface

- No network communication except update checks (opt-in) and the OpenBao sync, which the user starts (Tools > Sync with OpenBao..., read only, §10e)
- No temp files with unencrypted content
- No registry storage of secrets
- Encrypted payload never decrypted to disk

---

## 20. Backward Compatibility

| Scenario | Behavior |
|----------|----------|
| No settings header | All defaults applied |
| Unknown settings keys | Silently ignored |
| No `[LOCKNOTE_TABS]` | Single tab "Note 1" with all content |
| No `[LOCKNOTE_VAULT]` | Empty vault |
| Block header inside a line of text, or escaped with `\x00` | Text, not a block (§5) |
| File from 1.2.23 or older with an unescaped block header line in a text | Still cut at that line when read; escaped at the next save by this version (§5) |
| Default single tab whose plain text the reading chain could take for a block (block header between line breaks, `\r` alone included; whole session block at its end; tabs header at its start) | Saved in the tabs block, escaped, instead of plain text (§5) |
| No `"LNGZ:"` prefix | Treated as uncompressed |
| Payload starting with `LNSLOTS1` (duress password set, §4) | Two slots, the one the password opens is read; LockNote 2.2.0 and older show a cryptographic error (rarely a wrong password) |
| Note without a duress password | Single blob, byte for byte the format of 2.2.0 |
| No tab color | Color = null (no tinting) |
| Pro data opened in Public | First tab extracted, rest ignored |
| Public data opened in Pro | Single tab created from content |

---

## 21. Test Coverage

### Public Tests (21 tests, 4 classes)

| Class | Tests | Coverage |
|-------|-------|----------|
| CryptoTests | 9 | Round-trip, empty, Unicode, large text, wrong password, truncated, corrupted, randomness, min size |
| StorageTests | 7 | Tmp path (deterministic, different paths, case-insensitive), read non-existent, round-trip, no marker, overwrite |
| SettingsTests | 16 | Defaults, header parsing, close actions, unknown keys, round-trip, multiline, font validation, word wrap, crypto chain |

### Pro Tests (53 tests, 8 classes)

| Class | Tests | Coverage |
|-------|-------|----------|
| TabStoreTests | 14 | Legacy, null, single/multi tabs, escaping, round-trip, empty content, delimiters, tab numbering, modified flag, active tab |
| CompressionTests | 8 | Round-trip, prefix, legacy pass-through, null, empty, large text, Unicode, encrypt pipeline |
| SecretStoreTests | 13 | No vault, null, single/multi secrets, no category, round-trip, multiline, combine, full pipeline |
| TotpTests | 23 | Base32 encode/decode, RFC 6238 vectors (5), verify, null inputs, remaining seconds, URI parse/build, secret generation, entry serialization |
| AutoLockTests | 5 | Default, round-trip, disabled, parsed, missing |
| ClipboardClearTests | 5 | Default, round-trip, disabled, parsed, missing |
| AutoSaveTests | 5 | Default, round-trip, disabled, parsed, missing |

### Test Infrastructure

- Custom `[Test]` attribute + reflection-based runner
- Assert: IsTrue, IsFalse, AreEqual, AreNotEqual, IsNull, IsNotNull, Throws<T>
- No external dependencies (NUnit-compatible API)
- Exit code 1 on any failure

---

## 22. Rust Rewrite Considerations

### Single Binary Goal

The Rust binary must remain a single `.exe` that embeds encrypted data after itself — identical to the current design. The PE format allows appending arbitrary data after the image.

### Recommended Crate Mapping

| Feature | Current (.NET) | Rust Crate |
|---------|---------------|-----------|
| AES-256-CBC | System.Security.Cryptography | `aes`, `cbc`, `cipher` |
| HMAC-SHA256 | System.Security.Cryptography | `hmac`, `sha2` |
| PBKDF2-SHA256 | Rfc2898DeriveBytes | `pbkdf2` |
| Random bytes | RNGCryptoServiceProvider | `rand`, `getrandom` |
| GZip | System.IO.Compression | `flate2` |
| Base32 | Manual | `data-encoding` or `base32` |
| Base64 | System.Convert | `base64` (std or crate) |
| HMAC-SHA1 (TOTP) | System.Security.Cryptography | `hmac`, `sha1` |
| GUI | WinForms | See UI section below |
| System tray | NotifyIcon | `tray-icon` or Win32 API |
| Global hotkey | RegisterHotKey (Win32) | `windows` crate (raw Win32) |
| Clipboard | System.Windows.Forms | `clipboard-win` or `arboard` |
| HTTP (updates) | WebClient | `ureq` (sync, no async runtime) |
| JSON (updates) | Manual parsing | `serde_json` or `jzon` |
| Registry (future) | Microsoft.Win32 | `winreg` |
| Shell32 ZIP extract | COM/reflection | `zip` crate (pure Rust) |

### UI Framework Options

| Framework | Native feel | Size | Maturity | Notes |
|-----------|------------|------|----------|-------|
| **egui** + eframe | Custom (GPU) | ~3 MB | Mature | Immediate mode, very portable |
| **Slint** | Near-native | ~2 MB | Mature | Declarative, good for forms |
| **iced** | Custom | ~4 MB | Growing | Elm-like, good theming |
| **native-windows-gui** | 100% native | ~1 MB | Stable | WinAPI wrapper, Windows only |
| **Win32 raw** | 100% native | Minimal | N/A | Maximum control, most work |

**Recommendation**: `native-windows-gui` or raw Win32 via the `windows` crate for closest parity with current WinForms look. Keeps binary small and truly native. Alternative: `egui` for cross-platform potential (future macOS/Linux).

### Binary Self-Modification

In Rust, the same marker-based approach works:
1. Read own executable path via `std::env::current_exe()`
2. Read file, search for marker (backward scan)
3. Write new data to .tmp staging file (atomic write)
4. On exit: start the embedded `locknote-swap` helper, which waits for the process to end and moves the .tmp over the .exe with `MoveFileExW` (§15). The original spawned `cmd.exe /c ping ... & move`; the helper replaced it in issue 034.

### Memory Safety Advantages

- Rust's ownership system prevents many buffer-related bugs
- `zeroize` crate for guaranteed secure memory clearing
- No garbage collector means deterministic cleanup
- `secrecy::Secret<T>` wrapper to prevent accidental logging of sensitive data

### Build-Time Feature Flags (Open-Core)

```toml
[features]
default = ["public"]
public = []
pro = ["tabs", "vault", "totp", "compression", "i18n", "auto-lock", "clipboard-guard", "auto-save", "global-hotkey", "steganography"]
tabs = []
vault = []
totp = []
compression = []
i18n = []
auto-lock = []
clipboard-guard = []
auto-save = []
global-hotkey = []
steganography = []
```

Build commands:
```bash
cargo build --release                    # up to 1.2.x: Public edition
cargo build --release --features pro     # up to 1.2.x: Pro edition
```

Since 2.0 there is no feature: `cargo build --release` builds the one edition (`scripts\build.cmd`).

This replaces the current "file replacement at build time" model with Cargo's native feature flag system, which is more idiomatic and maintainable.

### Estimated Binary Size

| Component | Estimated |
|-----------|----------|
| Rust runtime (no-std not needed) | ~200 KB |
| Crypto (aes, hmac, sha2, pbkdf2) | ~100 KB |
| GUI (native-windows-gui) | ~300 KB |
| Compression (flate2) | ~100 KB |
| HTTP (ureq) | ~200 KB |
| Application code | ~200 KB |
| **Total (stripped, LTO)** | **~1–1.5 MB** |

Current C# .exe: ~200 KB (but requires .NET Framework 4.8 runtime, ~60 MB pre-installed on Windows).

### Migration Strategy

1. **Phase 1 — Core**: Crypto, Storage, Settings, binary format (ensure byte-compatible output)
2. **Phase 2 — Public UI**: Main editor, dialogs, theme, search, updater
3. **Phase 3 — Pro features**: Tabs, vault, TOTP, compression, i18n
4. **Phase 4 — Pro extras**: Auto-lock, clipboard guard, auto-save, global hotkey
5. ~~**Phase 5 — Licensing**~~: dropped, LockNote is free and open source from 2.0 (issue 059)

### Critical Compatibility Requirement

The Rust binary **MUST** read data written by the C# binary and vice versa. This means:
- Identical wire format: `[salt 16][iv 16][hmac 32][ciphertext]`
- Identical PBKDF2 parameters: SHA-256, 100,000 iterations, 64-byte output
- Identical AES parameters: 256-bit key, CBC mode, PKCS7 padding
- Identical marker bytes (XOR with 0xAA)
- Identical text serialization (settings header, tab format, vault format)
- UTF-8 encoding throughout
- Same compression prefix `"LNGZ:"`

**This must be verified with cross-implementation test vectors**: encrypt in C#, decrypt in Rust and vice versa.

---

## Appendix A: Open Issues / Planned Features

Checked against the Rust code on 2026-11-28 (lane l07). The numbers are those of the list kept since the C# codebase: the same numbers in comments of the Rust code name other issues (issue #27 there is the close prompt's "Remember my choice", issue #28 the crypto line of the About box).

| # | Feature | Status | Notes |
|---|---------|--------|-------|
| 10 | Remember window size | Done | `window_x`, `window_y`, `window_width`, `window_height`, `window_maximized` (section 6), captured by `GetWindowPlacement` when the window closes (`ui/editor/close_flow.rs`) |
| 15 | ~~Password hint~~ | Removed | Removed — security risk (hints leak info); a stored `password_hint` is ignored when read (`settings/mod.rs`) |
| 16 | Configurable key derivation cost | Open, not scheduled | The key is derived with Argon2id, not PBKDF2 (section 4). The format impact is already solved: every payload stores `m_cost`, `t_cost`, `p_lanes` and `decrypt` uses the stored values; LockNote always encrypts with `DEFAULT_M_COST` / `DEFAULT_T_COST` / `DEFAULT_P_LANES` and offers no setting. A stored `pbkdf2_iterations` (C# era) is ignored when read |
| 27 | OpenBao sync | Thinking | REST API to external vault server; nothing in the Rust code |
| 28 | Version history | Replaced | Snapshots removed; whole-note safety backups instead (section 10d) |

## Appendix B: File-Level Dependency Graph

**Historical**: this is the graph of the C#/.NET 4.8 files of the original codebase (up to 1.2.x), kept for reference. It does not describe the Rust code: see section 2 and the module layout under `src/` (for example, `SettingsDialog.cs` and `AboutDialog.cs` have no Rust counterpart; the File > Settings submenu opens `preferences_dialog.rs` and `security_dialog.rs`, Help > About is a message box).

```
Program.cs
  ├── Storage.cs        (read encrypted data)
  ├── Crypto.cs         (decrypt)
  ├── Compression.cs    (decompress, Pro)
  ├── Settings.cs       (parse settings)
  ├── CreatePasswordDialog.cs
  ├── UnlockDialog.cs
  └── EditorForm.cs
        ├── LineNumberTextBox.cs
        │     └── Theme.cs
        ├── SearchBar.cs
        ├── TabBar.cs           (Pro)
        ├── TabStore.cs         (Pro)
        │     └── NoteTab.cs
        ├── VaultPanel.cs       (Pro)
        │     ├── SecretStore.cs
        │     │     └── SecretEntry.cs
        │     └── SecretEditDialog.cs
        ├── Totp.cs             (Pro)
        │     └── TotpEntry.cs
        ├── TotpSetupDialog.cs  (Pro)
        ├── Lang.cs             (Pro)
        ├── SettingsDialog.cs
        ├── CloseConfirmDialog.cs
        ├── GoToLineDialog.cs
        ├── RenameTabDialog.cs  (Pro)
        ├── AboutDialog.cs
        └── Updater.cs
```

---

*End of specification.*
