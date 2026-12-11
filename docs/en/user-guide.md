# LockNote 2.7 user guide

[Français](../fr/guide-utilisateur.md) | [README](../../README.md)

LockNote is an encrypted notepad for Windows that stores the program and your
notes in a single `.exe` file. You install nothing, you need no account, and
nothing goes to a cloud. Since 2.0.0 every feature is free; there is no Pro
edition any more.

This guide describes every function of LockNote 2.7. Menu names are the
English labels of the application. The French labels are in the
[French guide](../fr/guide-utilisateur.md).

## Contents

1. [First launch and password](#1-first-launch-and-password)
2. [How your notes are stored](#2-how-your-notes-are-stored)
3. [Unlocking at startup](#3-unlocking-at-startup)
4. [Locking and the lock screen](#4-locking-and-the-lock-screen)
5. [The main window](#5-the-main-window)
6. [Saving and closing](#6-saving-and-closing)
7. [Tabs](#7-tabs)
8. [Editor features](#8-editor-features)
9. [Vault](#9-vault)
10. [Prompts](#10-prompts)
11. [TOTP manager](#11-totp-manager)
12. [Two-factor authentication at unlock](#12-two-factor-authentication-at-unlock)
    - [12a. Duress password](#12a-duress-password)
13. [Attachments](#13-attachments)
14. [Steganography](#14-steganography)
15. [SSH keys and ssh-agent](#15-ssh-keys-and-ssh-agent)
16. [Password generator](#16-password-generator)
17. [Auto-lock, auto-save and clipboard auto-clear](#17-auto-lock-auto-save-and-clipboard-auto-clear)
18. [Global hotkey and system tray](#18-global-hotkey-and-system-tray)
19. [Language and theme](#19-language-and-theme)
20. [Safety backups](#20-safety-backups)
    - [20a. Cloud backup (Mon Écrin or another sync client)](#20a-cloud-backup-mon-écrin-or-another-sync-client)
21. [Full backup (.lnbak)](#21-full-backup-lnbak)
22. [Import from another LockNote](#22-import-from-another-locknote)
23. [Temporary files](#23-temporary-files)
24. [Updates](#24-updates)
25. [Migrating from LockNote 1.2.x](#25-migrating-from-locknote-12x)
26. [Settings reference](#26-settings-reference)
27. [Keyboard shortcuts](#27-keyboard-shortcuts)
28. [What is written unencrypted to disk](#28-what-is-written-unencrypted-to-disk)

---

## 1. First launch and password

**What it does.** The first time you open a `LockNote.exe` that holds no notes,
LockNote asks you to choose the password that encrypts them.

**How to use it.**

1. Double-click `LockNote.exe`.
2. The **Create Password** window opens ("Welcome to LockNote"). Type your
   password in **Password (min. 6 characters):**, then the same password in
   **Confirm:**.
3. Click **Create** (or press Enter).

**Options and defaults.**

- Minimum length: 6 characters for a new note. You can change it later in
  File > Settings > Security (see [section 26](#26-settings-reference)).
- The strength meter under the password is for information only. It adds one
  point for each of: at least 8 characters, at least 12, at least 16, a
  lowercase letter, an uppercase letter, a digit, another character. 0 to 1
  point reads **Weak**, 2 to 3 **Fair**, 4 to 5 **Strong**, 6 to 7
  **Very strong**. Only the minimum length is enforced.

**Warnings.**

- Errors are shown in the window: "Password is too short." or
  "Passwords do not match."
- **Cancel** closes LockNote without creating anything.
- There is no way to recover a forgotten password. Your notes are encrypted
  with it (AES-256-CBC + HMAC-SHA256, key derived with Argon2id, 64 MiB,
  3 iterations, 4 lanes).
- This window, the unlock window and the startup messages are shown in the
  language of Windows when it is English, French, Spanish or German, and in
  English otherwise: the language you choose is stored inside the encrypted
  notes and is only known once they are decrypted. After that, your choice
  applies.
- A new note starts in that same language: its language setting, the name of
  its first tab and its vault categories. You can change the language later
  (see [section 19](#19-language-and-theme)); names already created stay as
  they are.

## 2. How your notes are stored

**What it does.** Your notes are stored at the end of the `.exe` itself. Copy
the exe (to a USB key, another computer) and your notes travel with it.

**How a save works.** A running program cannot rewrite its own file. Every
save therefore goes first to a staging file in `%LOCALAPPDATA%\LockNote`,
named `<hash>.tmp`, with a companion file `<hash>.base`. When LockNote closes,
a small helper built into the exe copies the `.tmp` over the exe. This also
works when the exe is on another drive (USB key, second disk, network share).

**Warnings.**

- **Until LockNote has closed, the `.tmp` file is the only copy of your
  latest save. Never delete it by hand.** File > Settings > Temporary files...
  shows these files and what each one is ([section 23](#23-temporary-files)).
- Copy the exe only after LockNote has closed. A copy made while it runs does
  not hold the latest save.
- The `.tmp` holds the same encrypted data as the exe: nothing is written in
  clear.
- Only one LockNote runs at a time. Starting a second one brings the window of
  the running one to the front.

**Two versions of your notes.** If, at startup, the exe holds other notes than
the ones the pending save was based on (the exe was replaced or written
elsewhere while a save was waiting), LockNote asks before any password:
"LockNote - Two versions of your notes". It shows both dates (UTC) and the
folder where the version you do not keep goes:

- **Yes**: keep the pending save.
- **No**: keep the notes of the program file.
- **Cancel**: quit without changing anything; the question comes back at the
  next start.

The version you do not keep is never deleted: it is moved to
`%LOCALAPPDATA%\LockNote\conflicts\` as a complete LockNote `.exe`, which you
can open with File > Import from another LockNote... and the password it had.

If LockNote cannot read the program file or a pending save, it shows a message
naming the file and closes without changing anything.

## 3. Unlocking at startup

**What it does.** When the exe already holds notes, LockNote asks for the
password before showing them.

**How to use it.**

1. Start LockNote. The **Unlock** window asks: "Enter your password to unlock
   your notes."
2. Type the password. The eye button shows or hides what you type. "Caps Lock
   is on" is shown while Caps Lock is on and the field has the focus.
3. Press Enter or click **Unlock**. "Decrypting..." is shown while the key is
   derived.
4. If two-factor authentication is on, the 6-digit code is asked next
   ([section 12](#12-two-factor-authentication-at-unlock)).

**Limits.**

- 5 attempts. After a wrong password the window shows "Incorrect password.
  (N/5)". From the 2nd wrong attempt you must wait before the next one: 1 s
  after the 2nd, 2 s after the 3rd, 4 s after the 4th ("Retry in Ns..."). After
  the 5th, "Maximum attempts reached. Exiting." and LockNote closes.
- **Cancel** or Esc closes LockNote.

## 4. Locking and the lock screen

**What it does.** Locking hides your notes and wipes the password and the
decrypted contents from memory until you type the password again.

**Where it is.**

- The **Lock** button (padlock) at the right end of the tab strip.
- **Ctrl+L**.
- Automatically after a period of inactivity (auto-lock,
  [section 17](#17-auto-lock-auto-save-and-clipboard-auto-clear)).
- Automatically when Windows locks (Win+L, screen lock) or the PC goes to
  sleep, unless File > Settings > Preferences > **Lock LockNote when Windows
  locks or goes to sleep** is unticked (it is ticked by default). It works
  exactly like Ctrl+L. If Windows refuses to tell LockNote that the session
  locks, a message says so (at start, or after Preferences or an import that
  turns the option on): the option stays ticked, but lock with Ctrl+L before
  you leave. A Remote Desktop disconnect or a switch to another user does not
  lock LockNote, and some PCs (Modern Standby) go to sleep without telling
  it: there too, lock with Ctrl+L.

**What happens when LockNote locks.**

1. The SSH keys this file loaded into ssh-agent are removed from it.
2. Unsaved changes are saved.
3. The active tab and the caret line are remembered.
4. The editor, the vault, the prompts and the attachments are emptied in
   memory.
5. The window shows the lock screen: "LockNote is locked", a password field
   with an eye button, and **Unlock**.

**How to unlock.** Type the password and press Enter or click **Unlock**. You
come back to the same tab and line.

**Limits and warnings.**

- 5 attempts, with the same waiting times as at startup (1 s, 2 s, 4 s). After
  the 5th wrong password LockNote closes.
- The lock screen asks only for the password, not for the two-factor code.
- While locked, keyboard shortcuts do nothing and files dropped on the window
  are ignored.
- Closing LockNote while it is locked exits without saving: the save was made
  when it locked.

## 5. The main window

**Menu bar.** File, Edit, View, Tab, Tools, Help.

| Menu | Items |
|---|---|
| File | Save, Print..., Export..., Export full backup..., Import full backup..., Import from another LockNote..., Safety backups..., Cloud backup..., Settings... (Preferences..., Security..., Temporary files...), Quit |
| Edit | Cut, Copy, Paste, Paste as Plain Text, Find..., Replace..., Search All Tabs..., Go to Line..., Go to Heading..., Duplicate Line, Delete Line, Lines (Sort Lines Ascending, Sort Lines Descending, Remove Duplicate Lines, Join Lines, Trim Trailing Whitespace), Convert Case (UPPERCASE, lowercase, Title Case), Select All, Insert Timestamp |
| View | Always on Top, Word Wrap, Line Numbers, Markdown Preview |
| Tab | New Tab, Close Tab, Rename Tab..., Next Tab, Previous Tab, Compare with Last Save... |
| Tools | Vault Manager..., Vault Audit..., Prompts, TOTP Manager, Attachments, Password Generator..., Steganography (Hide in Image..., Extract from Image...), SSH Keys (Generate SSH Key..., Load into ssh-agent...), Sync with OpenBao... |
| Help | Check for Updates..., About LockNote... |

**Tab strip.** Your tabs, the **+** button (new tab) and, on the right, the
buttons **Prompts**, **Vault**, **TOTP**, **Attach** and **Lock**. Each button
opens or closes its side panel; it is highlighted while its panel is open.
The strip follows the Windows display scale (125 %, 150 %, 200 %...): taller
strip, larger names and buttons. When the window moves to a screen with another
scale, the strip adjusts at once; the window itself keeps its size.

**Side panels.** Vault, Prompts, TOTP and Attachments open on the right of the
editor, one at a time. The Vault panel is open when LockNote starts. Drag the
thin bar between the editor and the panel to resize it. The width is kept for
the session and saved with the note; it is not part of a full backup.

**Status bar.**

- Left: words, characters and lines of the active tab.
- Middle: the full path of the LockNote file. Click it to copy the path to the
  clipboard ("Path copied").
- Right: the caret position ("Ln 3, Col 5", see section 8), then a dot with
  **Saved** or **Modified**, then **Encrypted**, then the encoding (UTF-8).

**Window title.** "LockNote", or "LockNote *" when there are unsaved changes.

**Window position.** The size, position and maximized state are restored at
the next start (saved with the note when it closes). If the saved position is
no longer on a screen (unplugged monitor), the window opens at a default place.

**About.** Help > About LockNote... shows the version, the encryption used and
the address of the project.

## 6. Saving and closing

**Save.** File > Save, or **Ctrl+S**. The save shortcut can be changed in
File > Settings > Preferences > **Save shortcut:** (click the field, then press
the new combination: Ctrl, Shift and/or Alt with a letter A-Z or F1-F24; at
least one modifier is required). The new shortcut works at once; the menu shows
it from the next start (the command palette shows it at once).

**On close.** File > Quit, Ctrl+Q, Alt+F4 or the window's close button.
What happens with unsaved changes depends on File > Settings > Preferences >
**On close:**

- **Ask** (default): "Unsaved changes. Save before closing?" **Save** saves,
  **Don't Save** closes without saving, **Cancel** keeps LockNote open.
  **Remember my choice** with Save sets On close to Always save, so the
  question is not asked again. With Don't Save it cannot be remembered: the
  settings are stored inside the note, which is not saved; LockNote says so
  (choose Never save in the Preferences and save instead). Cancel never
  changes the setting.
- **Always save**: saves without asking.
- **Never save**: closes without saving.

Unless you chose not to save, LockNote saves once more when it closes, which
also stores the window position and the settings.

**Auto-save.** See [section 17](#17-auto-lock-auto-save-and-clipboard-auto-clear).

**Windows logoff or shutdown.** LockNote cannot ask anything then. It saves
the notes, as if you had answered Save, unless On close is **Never save**
(then unsaved changes are lost, as with a normal close); a locked LockNote
was already saved when it locked. The same rule applies while the notes are
hidden after a lock that could not save yet: they are saved with their
changes, unless On close is **Never save**, which you chose: then those
unsaved changes are lost. Then it closes as usual (SSH keys removed
from ssh-agent, an update or a pending save applied). If the save fails,
Windows shows "LockNote could not save your notes (...)" on its shutdown
screen: cancel, then save or copy your text. If the notes had no unsaved
changes, only the window position is at stake: a failed save does not stop
the shutdown. If you were closing LockNote and had already answered
**Don't Save** (or **Close without saving** after a failed save), the
logoff respects that answer and saves nothing, even if a message of that
close is still shown; a close question you have not answered yet is
treated as above. The list of SSH keys this file
loaded is not saved again at that moment: at the next unlock LockNote
removes those keys from ssh-agent once more, so a key you added to
ssh-agent by hand in between is removed too; add it again if needed.

**Warning.** If a save fails, a "Save Error" message says why. Your changes are
still in the window: try again before closing. When a save fails while
closing (**Save** at the prompt, Always save, or the last save), LockNote
says "LockNote could not save: ..." with the reason. **Keep LockNote open**
(the default, also Enter, Esc or the title bar's close button) keeps your
text in the window; **Close without saving** closes and the unsaved changes
are lost. The SSH keys loaded into ssh-agent by this file were already
removed at that point; load them again if you keep LockNote open.

**Very large note.** Everything saved together (settings, tabs, vault,
prompts and attachments, the attachments growing by about a third once
encoded) has two limits:

- **Writing: 256 MiB.** Over that, the save is refused: "The note is too
  large to be saved: ... Nothing was written. Remove attachments or text,
  then save again." Nothing is written, not even in part, and your changes
  stay in the window. If the note locks with that save refused, it locks as
  after any failed save and tries again. 256 MiB is what LockNote 2.0.0 to
  2.2.0 and LockNote Pro 1.2.13 to 1.2.27 can open (Pro 1.2.12 and older
  open any size): a note saved by this version still opens if you go back
  to one of them. The free LockNote 1.x versions cannot open it, whatever
  its size.
- **Reading: 512 MiB.** Every note up to 512 MiB opens, even one an older
  version saved over 256 MiB (they did not limit the save). To save it with
  this version, first make it smaller than 256 MiB.

An attachment that would take the attachments over 256 MiB once encoded
(about 192 MiB of files) is refused when you add it: "This file cannot be
attached: ... Nothing was added. Remove other attachments first." So the
200 MB setting for all attachments cannot be reached in full. An accepted
attachment can still leave the note too large to save with a lot of text;
the save then says so.

If LockNote cannot read saved notes (larger than it can open, damaged data,
or not enough memory), it says so ("LockNote cannot open your notes.
Nothing was changed.", or at startup "LockNote cannot open your notes
safely") and opens nothing: an empty note is never shown in their place, so
nothing can be saved over them. The same applies to Import from another
LockNote and to a backup file.

**Invalid character.** Another program can type or paste half of an emoji
or symbol into the editor. LockNote cannot store such a character. A save,
a tab switch, an export, a backup and the commands that rewrite text then
stop with an "Invalid character" message that gives its line, and nothing
is written. The character may show as an empty box, or not at all. After
a refused tab switch, export, backup or command, LockNote selects it: press
Delete, then try again. A refused save (Ctrl+S, autosave) gives its line
without selecting it.

The input fields (passwords, vault secrets, prompts, tab and key names,
Find & Replace) refuse such a character the same way: the action stops
with "This field held an invalid character", nothing is saved, compared
or counted as a wrong password, and the dialog stays open. A password
field is emptied: type the password again. In a visible field the
character is selected: press Delete. The hidden value of a vault secret
is kept: click Show, the character is selected, press Delete, then OK. Search fields show it as a
replacement mark and keep working. Before this fix, a password typed with
half of an emoji in it was saved as the text `Decoding error`: if a note,
an SSH key, a steganography image or a backup was protected that way,
type `Decoding error` to open it, then change its password.

## 7. Tabs

**What it does.** One LockNote file holds up to 20 tabs, each with its own
text, name and optional colour.

**How to use it.**

- **New tab**: the **+** button, Tab > New Tab or **Ctrl+T**. New tabs are
  named "Note N" ("Nota N" in Spanish, "Notiz N" in German), N being the
  number of tabs. The name is kept if you change the language later. At 20
  tabs: "Maximum number of tabs reached (20)." Extract from Image, which also
  opens a tab, is refused too (section on steganography).
- **Switch**: click a tab, or **Ctrl+Tab** / **Ctrl+Shift+Tab** (Tab > Next Tab /
  Previous Tab).
- **Close**: the close box on the tab, Tab > Close Tab, **Ctrl+W**, or right
  click > Close Tab. A tab that holds text asks first: "Close tab "name"? Its
  content will be lost." The last tab cannot be closed.
- **Reopen a closed tab**: Tab > Reopen Closed Tab or **Ctrl+Shift+T** (also
  in the command palette). The last tab you closed comes back with its name,
  colour and text, at its former place (at the end if that place no longer
  exists), and becomes the active tab. The last 10 closed tabs can come back,
  the most recent first. They are kept in memory for this session only:
  never saved, and forgotten when LockNote locks, imports a backup or closes.
  The menu item is greyed while no tab was closed. At 20 tabs, "Maximum
  number of tabs reached (20)." and the closed tab stays available. Ctrl+Z
  does not undo a reopening; the note counts as modified.
- **Rename**: Tab > Rename Tab... (**F2**), or right click on the tab > Rename Tab....
  The name cannot be empty.
- **Colour**: right click on the tab > Color > a colour (blue, green, red,
  orange, purple, yellow, pink, gray), or No color. The tab shows a dot of that
  colour.
- **Reorder**: press on a tab, drag it onto another tab and release. A mark
  shows where it will land.
- **Hidden tabs**: when the tabs do not fit, a drop-down button appears at the
  right of the strip. It lists every tab; choose one to switch to it.

The active tab and the caret line are restored after a lock and at the next
start.

## 8. Editor features

### Editing commands

| Command | Where | Shortcut |
|---|---|---|
| Cut, Copy, Paste | Edit menu, right click in the editor | Ctrl+X, Ctrl+C, Ctrl+V |
| Paste as Plain Text | Edit menu, right click | Ctrl+Shift+V |
| Select All | Edit menu, right click | Ctrl+A |
| Undo, Redo | keyboard only | Ctrl+Z, Ctrl+Y |
| Duplicate Line | Edit menu | Ctrl+D |
| Delete Line | Edit menu | Ctrl+Shift+K |
| Move lines up / down | keyboard only | Alt+Up, Alt+Down |
| Sort, remove duplicates, join, trim | Edit > Lines | none |
| UPPERCASE, lowercase | Edit > Convert Case | Ctrl+Shift+U, Ctrl+U |
| Title Case | Edit > Convert Case | none |
| Indent / outdent lines | keyboard only | Tab, Shift+Tab |
| Insert Timestamp | Edit menu | F5 |
| Bullet on the current line | keyboard only | Ctrl+. (period) |
| Checkbox on the current line | keyboard only | Ctrl+Enter |
| Command palette | keyboard only | Ctrl+Shift+P |
| Zoom in, zoom out, reset | keyboard and mouse | Ctrl+wheel, Ctrl+=, Ctrl+-, Ctrl+0 |

- **Insert Timestamp** inserts the date and time as `YYYY-MM-DD HH:MM:SS`, in
  the local time of the computer (no time zone shown). When daylight saving
  time ends, the same hour happens twice, so two timestamps from that hour
  can look identical or out of order.
- **Bullets**: Ctrl+. adds "• " at the start of the line, or removes it. On a
  bullet line, Enter starts a new bullet line; Enter on an empty bullet line
  ends the list. This works only when the bullet starts the line (no
  indentation before it).
- **Double-click** selects the whole run of text between two spaces, so a
  password such as `Pass@word1!` is selected whole. Nothing is copied: copy is
  always Ctrl+C.
- **Select All** (Ctrl+A) selects the whole text, emoji included.
- **Occurrence highlighting**: when you select a word (2 to 256 characters, on
  one line), its other occurrences in the tab are highlighted.
- **Links**: text starting with `http://` or `https://` is shown as a link; a
  click opens it in your browser.
- **Line numbers** are shown in a margin on the left of the text.

### Undo and tabs

All tabs share one editor, so there is a single undo history, and it is
emptied every time the editor shows another tab (a click on a tab, the tab
overflow menu, Ctrl+Tab / Ctrl+Shift+Tab, a new tab, a closed tab, a
steganography extraction opened in a new tab). Ctrl+Z / Ctrl+Y therefore never
bring one tab's text into another. Right after a switch there is nothing to
undo or redo in that tab; later edits undo normally, back to the text the tab
was shown with. Going back to a tab shows its latest text, but its earlier
edits can no longer be undone.

A font change (zoom, Preferences), a theme change and the highlighting of
the occurrences of the selected word pause the undo history while they run,
so that they never become an undo step. If Windows refuses to resume it, a
message says "The undo history could not be restored: your next changes
might not be undoable. Save your note." It is shown once, when the zoom or
the highlighting is over (after unlocking, or when the open dialog closes,
if LockNote is locked or another dialog is open, Find & Replace included),
and again only if the history worked again in between. If LockNote locks
while the message is open, it closes and is shown again after unlocking.

### Indent and outdent (Tab, Shift+Tab)

- **Tab with a selection over two lines or more** inserts one tab at the start
  of every touched line, empty lines included. **Shift+Tab** removes one
  leading tab from each touched line or, when there is no tab, up to 4 leading
  spaces. Afterwards the selection covers the touched lines entirely, so you
  can press Tab or Shift+Tab again on the same lines.
- A line where the selection ends at column 0 is not touched. A whole line
  selected with its line break (for example Home then Shift+Down) is indented
  instead of being replaced by a tab; afterwards the selection still ends at
  column 0 of the next line.
- **Tab with no selection or a selection on one line** inserts a tab character,
  replacing the selection, as before.
- **Shift+Tab with no selection or a selection on one line** removes one level
  (one tab, else up to 4 spaces) from the current line; the caret moves left
  with the text. With nothing to remove, nothing happens and the selection
  stays as it was.
- Each indent or outdent is one Ctrl+Z step. Ctrl+Tab and Ctrl+Shift+Tab still
  switch tabs.
- Limits: an indented bullet line (a tab, then "• a") is no longer seen as a
  bullet: Enter does not continue the list and Ctrl+. adds a second bullet.
  After a Shift+Tab that removed indentation, a selection made backwards
  becomes a forward selection.

### Numbered lists and checkboxes

- **Numbered lists**: press Enter on a line starting with "N. " or "N) " (N = 1
  to 9 digits, optionally indented with spaces or tabs): the next line starts
  with N+1, the same punctuation and the same indentation ("007. " continues
  as "8. "). Enter on an empty item ("3. " with nothing after it) ends the
  list: the line is cleared and no new line is added.
- **Checkboxes**: "[ ] " (unchecked), "[x] " or "[X] " (checked) at the start
  of a line, optionally after indentation and/or a "• " or "- " bullet. Enter
  on a checkbox line continues with an unchecked "[ ] " item with the same
  indentation and bullet; Enter on an empty item ends the list.
- **Ctrl+Enter** toggles the checkbox of the current line ("[ ] " and "[x] ").
  On a line without a checkbox it inserts "[ ] " after the indentation and
  bullet (on "1. task" it gives "[ ] 1. task").
- With a selection, Enter behaves normally. Enter in the middle of a list line
  moves the rest of the line onto the new item. Lists are plain text: nothing
  else is stored.

### Line operations

- **Alt+Up / Alt+Down** move the current line, or every line touched by the
  selection, up or down by one line. The selection moves with the lines and
  keeps its direction; the caret keeps its column. Nothing happens at the
  first line (Alt+Up) or the last line (Alt+Down). Holding the keys repeats
  the move, one undo step per move. These shortcuts are not shown in a menu.
- **Edit > Lines**:
  - **Sort Lines Ascending / Sort Lines Descending**: Windows user locale,
    case and accents ignored (as in the vault tree); equal lines keep their
    order; empty lines come first in ascending order. If the system comparison
    fails, the text is left unchanged and a message explains why in plain
    words.
  - **Remove Duplicate Lines**: exact match (case and spaces count), the first
    occurrence is kept.
  - **Join Lines**: one line, one space between the joined lines, their leading
    whitespace removed; the first line keeps its indentation.
  - **Trim Trailing Whitespace**: removes spaces, tabs and other whitespace at
    the end of each line.
- Scope: the lines touched by the selection when it spans two lines or more,
  otherwise the whole tab (without the empty line after a final line break, so
  a note that ends with a line break keeps it). A selection that ends at the
  very start of a line does not include that line.
- Afterwards the resulting lines are selected, so you can chain operations
  (sort, then remove duplicates). Each operation is one Ctrl+Z step; an
  operation that changes nothing adds no undo step and does not mark the note
  modified.

### Convert case

Edit > Convert Case: **UPPERCASE** (Ctrl+Shift+U), **lowercase** (Ctrl+U),
**Title Case** (menu only: in each word the first letter becomes a capital and
the rest lowercase).

- It converts the selection or, with no selection, the word under the caret
  (the run of text a double-click selects, punctuation included:
  `user@mail.com` is one word). On whitespace or in an empty tab, nothing
  happens.
- Title Case splits words on whitespace only: "don't" -> "Don't",
  "jean-PIERRE" -> "Jean-pierre", "(hello)" -> "(Hello)", "42abc" -> "42Abc".
- Accents and other scripts are handled, and the length can change
  ("straße" -> "STRASSE"). The converted text is then selected, so you can
  chain conversions.
- One conversion is one Ctrl+Z step and marks the tab modified; text already
  in the requested case is left alone (no undo step). If the save shortcut is
  set to Ctrl+U, Ctrl+U saves.

### Command palette

Ctrl+Shift+P opens the command palette (no menu item; not while LockNote is
locked).

- A filter field above a list. With an empty filter the list shows every menu
  command (File, Edit, View, Tab, Tools, Help) with its shortcut on the right,
  then "Tab: <name>" for each tab, "Vault: <name>" for each secret and
  "Prompt: <name>" for each prompt. Two secrets with the same name show their
  category: "Vault: admin (Work)".
- Filtering ignores case and spaces; the letters you type must appear in
  order, not necessarily side by side ("dl" finds "Delete Line"). Labels that
  start with the typed text come first. Accented letters must be typed as they
  are ("e" does not find "é").
- Up/Down move the selection by one row, Page Up/Page Down by one visible
  page (stopping at the first or last row). Enter runs the selected row, as
  does a double click on a row. Esc closes the palette and returns to the
  editor.
- A command row does what its menu item does. A tab row switches to that tab.
  A vault row copies the secret as a click in the vault panel does (the panel
  opens, "Copied: <name>", clipboard cleared after the configured delay); the
  value is never shown. A prompt row inserts the prompt into the note (see
  section 10), even when the prompts panel is closed.
- If the note locks while the palette is open, or a tab, secret or prompt is
  added, removed, moved or renamed meanwhile, a tab, secret or prompt row does
  nothing. Commands still run.

### Find and replace

- **Edit > Find...** (Ctrl+F) opens the **Find** window; **Edit > Replace...**
  (Ctrl+H) opens **Find & Replace**. The selected text, if any, is the starting
  search.
- **Find:** the text to look for. **Previous** and **Next** move between
  matches. The counter shows "3 / 12", "12 matches" or "No matches".
- Options: **Match case**, **Whole word**, **Regular expression**.
- In Find & Replace: **Replace:** the new text, **Replace** (the current
  match), **Replace All** ("N occurrences replaced.").
- **Close** closes the window.

**Regular expression.** The box is not saved: it is unchecked each time the
window opens.

- `^` and `$` match at the start and end of every line; `\n` matches a line
  break.
- **Match case** still applies (unchecked: case ignored, accented letters
  included). **Whole word** wraps the pattern as `\b(?:pattern)\b`.
- An invalid pattern, or one too big (over 1 MiB once compiled), shows
  "Invalid regular expression" and matches nothing. `\p{L}` and other Unicode
  property classes are not available and count as invalid; `\w`, `\d`, `\s`
  and `\b` do handle Unicode. An empty pattern does nothing.
- In the replacement, `$1`, `${2}` and `${name}` insert a group and `$$` a
  `$`. Write `${1}x` when a letter follows a group number.
- **Replace** replaces only when the selection is exactly a match; otherwise
  it moves to the next match. **Replace All** makes one undoable change per
  match.
- Empty matches (`^`, `x*`) work: Next and Previous always move on, and
  replacing `^` with "> " prefixes every line.

### Search all tabs

Edit > Search All Tabs... (Ctrl+Shift+F). Not available while LockNote is
locked. The main window cannot be used while this window is open.

- **Search:** is filled with the selection when it is on one line, and the
  search runs at once (a selection over several lines opens an empty field).
  **Match case**: without it, case is ignored but accents are not.
- The list refreshes on Enter in the field, when Match case changes, or 0.3 s
  after the last key typed. The status line shows "N matches" or "No matches".
- What is searched, in this order:
  - every tab, the active one with its unsaved changes: one line per match,
    "<tab name> : <line number> : <excerpt>";
  - vault secrets whose name or category matches: "Vault: <category> /
    <name>". Secret values are never searched or shown;
  - prompts whose name or text matches: "Prompt: <name>".
- At most 1000 results; a last line then says "More results not shown (limit:
  1000)".
- **Go to**, Enter in the list or a double click opens the result: a tab
  result switches to the tab and selects the match; a vault result opens the
  vault panel on that secret (or puts its name in the panel's search field if
  the vault changed); a prompt result opens the prompts panel on that prompt
  (its search is kept unless it would hide the prompt).
- If LockNote locks, the window closes and nothing is opened.

### Go to line

Edit > Go to Line... (Ctrl+G). The field shows the current line; type a number
between 1 and the number of lines shown ("Line number (1 - N):"), then OK.
Otherwise: "Invalid line number."

### Go to heading

Edit > Go to Heading... (Ctrl+Shift+O) lists the Markdown headings of the
active tab, indented by level:

- `#` to `######` followed by a space (up to 3 leading spaces); a closing `#`
  run is dropped and an empty title is not listed;
- a non-empty line followed by a line of 3 or more `=` (level 1) or `-`
  (level 2);
- lines inside a code block fenced with three backticks are ignored (a block
  that is never closed runs to the end of the tab).

The **Filter:** field narrows the list as you type (case ignored, anywhere in
the title); the first match is selected. Enter, OK or a double click moves the
caret to the start of that heading's line and closes the window; Esc or Cancel
closes it without moving. A hint says when the tab has no heading or nothing
matches. If the save shortcut is set to Ctrl+Shift+O, it saves instead.

### Markdown preview

View > Markdown Preview (Ctrl+Shift+M, or "Markdown Preview" in the command
palette) shows the active tab formatted, read-only, in place of the editor:

- headings (`#` to `######`, or a line underlined with `===` / `---`), in
  larger bold type;
- `**bold**`, `*italic*`, `` `code` `` and code blocks fenced with three
  backticks (shown as written, in a fixed-width font);
- `>` quotes, `-` / `*` / `+` bullet lists and `1.` numbered lists (indent
  by 2 spaces per level), `[ ]` / `[x]` checkboxes shown as boxes;
- links: `[text](https://...)`, `<https://...>` and plain web addresses are
  underlined; a click opens them in your browser. Only `http` and `https`
  links are clickable; any other link is shown as written;
- `---` on its own line draws a horizontal line.

Anything else is shown as written; each line of the tab stays one line. The
preview follows the light or dark theme. You can select and copy its text
(Ctrl+A, Ctrl+C).

Ctrl+Shift+M again or Esc goes back to editing. Any other shortcut or menu
command, switching tabs, an import and the lock also go back to editing
first. The preview never changes the tab: nothing is modified or saved, and
nothing of it is kept once it is closed. A tab larger than 512 KB (or with
more than 50000 formatted parts or 1000 links) is not previewed: a message
says so and the tab stays in edit mode. If the save shortcut is set to Ctrl+Shift+M, it
saves instead.

### Compare with last save

Tab > Compare with Last Save... compares the active tab as of the last save (or
as loaded at start or unlock) with its current text, in a read-only window:

- hunk headers `@@ -a,b +c,d @@` (start line and line count in the saved
  text, then in the current text), then lines starting with `- ` (removed),
  `+ ` (added) or two spaces (unchanged), with 3 unchanged lines around each
  change;
- the text uses the editor font, does not wrap and scrolls both ways; Close,
  Enter or Esc closes the window.

Identical text shows "No changes since the last save." instead. Line endings
alone and a final line break do not count. Over 20000 lines on either side, a
message says the tab is too long to compare. A new tab, or one imported from a
backup, counts as never saved: all its lines show as added until the next
save. The saved copy is kept in memory only and wiped when LockNote locks.

### Caret position

The status bar shows "Ln X, Col Y" (from 1; hard lines, as in the line-number
margin, so word wrap does not change them; a tab or an emoji counts as one
column), and "(N selected)" when text is selected, a line break counting as 1.
For a selection made backwards, the position is the caret's, at the start of
the selection. It updates within about 200 ms. In a narrow window it is hidden
when it does not fit.

### Zoom

- Ctrl+mouse wheel over the editor or the line numbers, Ctrl+= or Ctrl+Numpad+
  zoom in; Ctrl+- or Ctrl+Numpad- zoom out; Ctrl+0 returns to the size set in
  Preferences. The keys follow the keyboard layout (on a French keyboard,
  Ctrl+- is the 6 key).
- 1 pt per step, between 6 and 48 pt. A size from the settings above 48 pt (up
  to 72) is kept by zoom in, brought back to 48 by zoom out, restored by
  Ctrl+0.
- The line numbers, line spacing and current-line band follow the zoom. The
  view, the selection and its direction are kept.
- The zoom is for the session only: it is never saved, does not mark the note
  modified and is not an undo step. No zoom while LockNote is locked.
- AltGr combinations still type their characters (AltGr+0 = @ on a French
  keyboard). Ctrl+= no longer switches to subscript.

### Word wrap

View > Word Wrap. On by default. The choice is saved with the note.

### Line numbers

View > Line Numbers shows or hides the line numbers on the left of the text.
On by default. When hidden, the text takes their width. The choice is saved
with the note (at the next save, the save at close included) and restored at
the next start.

### Always on top

View > Always on Top keeps the window above the others. It is not remembered:
it is off at each start.

### Font

File > Settings > Preferences: **Editor font:** (Consolas, Courier New, Lucida
Console, Cascadia Mono, Segoe UI; default Consolas) and **Font size:** (8 to 24;
default 11). The new font applies on OK, without restarting, and ends any zoom.
A font from an imported backup also applies at once. If the font cannot be
applied, a message says the editor keeps its current font.

### Print

File > Print... (Ctrl+P).

1. Confirm your password ("Enter your password to print:").
2. Choose the printer in the Windows print dialog.

- If text is selected, only the selection is printed; otherwise the whole
  active tab.
- The editor font and size are used, with margins of about 1 inch. Long lines
  wrap at a space or tab (a word wider than the line is cut); indentation is
  kept. Tabs line up every half inch, as in the editor.
- Each page shows the tab name at the top and "Page N / M" at the bottom. An
  empty note prints one page.
- An error (print dialog, printer driver, page too small for the font) is
  shown in a "Print" message. If LockNote locks while the password or print
  window is open, nothing is printed.

### Export as a text file

File > Export...

1. Confirm your password ("Enter your password to export:").
2. **Export Encoding**: choose **UTF-8** (default), **UTF-8 with BOM**,
   **Windows-1252** or **ISO-8859-1 (Latin-1)**, then OK.
3. Choose the file name (Text Files (*.txt)).

**Warnings.** Only the active tab is exported, and **the file is not
encrypted**. If some characters cannot be written in the chosen encoding, they
are replaced and LockNote asks whether to continue.

### Import a text file (drag and drop)

Drop a file from Explorer onto the LockNote window. A window "Dropped file"
offers:

- for a text file: **Insert text** (inserted at the caret), **Add attachment**
  or **Cancel**;
- for another file: **Add attachment** or **Cancel**.

Limits: only the first file of a multiple drop is taken; folders are refused;
inserted text must be UTF-8 and at most 32 MiB, otherwise "This file could not
be read as text."

## 9. Vault

**What it does.** The vault stores secrets (passwords, API keys, multi-line
values such as keys or certificates) by category, encrypted with the note.

**Where it is.** The **Vault** button of the tab strip, Tools > Vault Manager...
or **Ctrl+B**. The panel is open when LockNote starts.

**The panel.**

- A search field ("Search a name") at the top, and on its right the
  **Collapse all** / **Expand all** button.
- A tree: every category, sorted by name, with its secrets under it. Only the
  name of a secret is shown, never its value.
- Buttons: **Add**, **Edit**, **Del**, **Copy**, **Reveal**. Edit, Del, Copy and
  Reveal need a selected secret.

**Copy a secret.** Click the secret in the tree, or select it and click
**Copy**. The value goes to the clipboard and "Copied: name" is shown for
2 seconds. The copy is kept out of the Windows clipboard history (Win+V) and is
cleared by the clipboard auto-clear. Clicking a category copies nothing.

**Reveal.** **Reveal** shows the value for 5 seconds in a read-only field under
the tree, then hides it.

**Date of change and previous value.** Under the tree, the selected secret
shows "Value changed: <date>" (local time), or "Value changed: unknown" for a
secret saved by LockNote 2.2.0 or older, followed by "· previous value kept"
when there is one. When you change the value (Edit, or **Generate...** then
**Use**), the old value becomes the previous value (only one is kept) and the
date is updated; renaming the secret or changing its category does not change
either. Right click on the secret:

- **Reveal previous value**: shown for 5 seconds, like Reveal;
- **Copy previous value**: copied like the value (kept out of Win+V, cleared by
  the clipboard auto-clear);
- **Restore previous value…**: after confirmation, the value and the previous
  value swap places;
- **Clear previous value…**: after confirmation, the previous value is deleted.

These items are greyed when the secret has no previous value. LockNote 2.2.0
opens a note saved with this history and keeps every secret, but drops the
dates and previous values when it saves.

**Add or edit a secret.**

1. **Add** (or select a secret and **Edit**).
2. In **New Secret** / **Edit Secret**: **Name:** (required), **Category:**,
   **Value:**.
3. The value is masked on one line. **Show** switches to a multi-line field
   that shows the whole value; click it again to mask it.
4. **Copy** copies the value. **Generate...** opens the password generator; its
   **Use** button puts the password in the value.
5. OK saves the secret in the vault; Cancel closes without change.

**Delete a secret.** Select it, **Del**, then confirm.

**Search.** Type in the search field: the tree shows only the secrets whose
name contains the text, ignoring case and accents. The search never looks at
values.

**Fold the categories.** Click the mark left of a category (or double-click
it) to fold or open it. **Collapse all** folds every category that holds a
secret; once they are all folded the button reads **Expand all** and opens
them all. The folded categories stay folded when the vault changes (add,
edit, delete, move) and through a lock. They are saved with the note, at the
next save or when LockNote closes, and are folded again at the next start.
During a search every category shown is open, and the button is greyed. A
secret selected from elsewhere (command palette, Search in All Tabs, a secret
just added or edited) opens its category. A renamed category keeps its state.
The folded categories are not part of a backup export.

**Categories.** Right click in the tree:

- **New category…** (anywhere);
- **Rename…** and **Delete** (on a category);
- **Show as QR code...** (on a secret): its value as a QR code, after a
  warning (the code shows the secret in plain text to anyone who sees the
  screen). A phone's camera or any QR scanner reads it. The window has only
  **Close**, is kept out of screenshots and screen sharing, and closes when
  LockNote locks. A value over 666 bytes is refused (too dense to scan from
  the screen). Accented letters and other non-ASCII characters are encoded as
  UTF-8, which most scanners read; an old scanner may show them wrongly.

Rules: 1 to 40 characters, no `:`, `[` or `]`, names unique (ignoring case and
accents), 50 categories at most. **General** always exists and cannot be renamed
or deleted. Deleting a category moves its secrets to General after confirmation.
A new note starts with General, Email, Cloud, Finance, API Keys, Passwords and
Crypto, translated when the note is created in French, Spanish or German
(General keeps its name in every language). Notes created before keep their
categories as they are, whatever the language.

**Drag and drop.** Drag a secret onto a category (or onto a secret of that
category) to move it there. Esc cancels the drag.

**After a change**, the vault is saved with the next save of the note.

**Vault audit.** Tools > **Vault Audit...** (or the command palette) lists, in
a read-only window:

- **Same value as another secret**: secrets that share exactly the same value,
  by group;
- **Weak**: values with fewer than 12 characters, one kind of character only
  (only lower case, only digits...), a sequence (abc, 321), a repetition (aaa,
  abab) or a very common password (password, azerty, 123456..., also with
  digits or symbols after it, such as "Password123!" or "123456!!");
- **Unchanged for more than a year**: passwords whose value last changed more
  than a year ago, with their age in days (secrets saved before LockNote kept
  the date of change are not listed here);
- **Not checked: not a password**: SSH keys, otpauth:// links, values on
  several lines and empty values. They are not judged on strength, but still
  compared for duplicates.

Only names and categories are shown, never a value. The check runs on this
computer: nothing is sent. Double click a secret (or select it and click
**Open in vault**) to open the vault panel on it. A lock closes the window.

### Sync with OpenBao

Tools > Sync with OpenBao... copies the secrets of an OpenBao (or HashiCorp
Vault) server into the vault. It only reads: nothing is ever sent to the
server, and nothing is deleted from the vault. The **Help** button of the
window opens this section.

**How it works.** A sync is one-way and manual: each time you click
**Fetch**, LockNote lists the path on the server
(`GET /v1/<mount>/metadata/<path>?list=true`), then reads each secret of it
(`GET /v1/<mount>/data/<path>/<secret>`), with your token in the
`X-Vault-Token` header. Nothing runs in the background and nothing is
pushed back: edit a synced secret in LockNote and the server keeps its
value; the next sync proposes to replace the local value with the server's.
The server must use a **KV version 2** secrets engine, and the token needs
`list` on the path and `read` on its secrets, for example (policy for the
folder `team` of the mount `secret`):

```hcl
path "secret/metadata/team" { capabilities = ["list"] }
path "secret/data/team/*"   { capabilities = ["read"] }
```

For a single secret (path `team/db`): `list` on `secret/metadata/team/db`
and `read` on `secret/data/team/db`. Without the `list` right, the sync
stops at "Access denied (401/403)...".

1. **Server URL** (`https://host:8200`; plain `http` is only accepted for
   `127.0.0.1` / `localhost`), **KV v2 mount** (`secret` by default),
   **Path**: a folder (every secret in it; sub-folders are not read) or one
   secret, empty for the whole mount.
2. **Token**. If a token is stored in the note, leave the field empty to use
   it: it is only sent to the server it was stored for, so after changing
   the URL, type the token again. **Remember the token in this note** keeps
   it, encrypted with the note (the box is checked each time the window
   opens); unchecked, a stored token is forgotten.
3. **Fetch** ("Contacting host..."). **Cancel** abandons the request.
4. LockNote then shows what would change in the category **OpenBao**
   (created on the first import): the secrets to add and those whose value
   would be replaced (names only, never values), and asks. **No** changes
   nothing. Each field of a server secret becomes a vault secret named
   `<secret>/<field>`.

Secrets with the same name in another category are never touched; a secret
removed from the server stays in the vault. A value replaced by the import is
kept as the secret's previous value, and the change is dated, as when you
edit it. Skipped and counted in the
preview: sub-folders, deleted secrets, names that are invalid (brackets,
invisible characters, more than 200 characters) and values holding a NUL
character or larger than 256 KiB. A path whose secrets add up to more than
8 MiB (names and values) or 5,000 fields is refused: choose a narrower one. The token is never written to a
full backup (`.lnbak`); restoring one (or importing an exe) keeps the token
of the current note only if it names the same OpenBao server, otherwise the
token is dropped. Messages: "Access denied (401/403)..." (wrong or expired
token, or no right to read the path), "Nothing found at this path (404).",
"The server did not answer in time." (20 s per request, 2 minutes in all),
"Cannot reach the server: ...", "The stored token belongs to another
server...". If the note locks while the window is open, the window closes
and nothing is imported.

### Add a secret from the command line

`locknote-cli.exe`, shipped next to `LockNote.exe`, adds a secret to the
vault from a terminal, a script or an AI agent, which never learns your
master password, nor the value when LockNote generates it:

```
locknote-cli vault add --name vm_example_pwd --category General --generate
```

- `--generate` (advised): LockNote draws the value with its password
  generator options. It is never printed nor sent back: copy it from the
  vault.
- `--stdin`: the value is read from standard input (UTF-8, one trailing
  line break removed, 1 MiB at most; any other line break ending it is
  kept). It is never accepted as an argument,
  which would stay in the shell history. In Windows PowerShell 5.1, keep
  accents with `$OutputEncoding = [Text.UTF8Encoding]::new($false)` before
  piping the value.
- `--category`: an existing category of the note (case and accents
  ignored); it is never created. A secret of the same name in the category
  is refused.
- `--exe <path>`: the `LockNote.exe` to change, by default the one next to
  `locknote-cli.exe`. Give the path you usually start LockNote from (the
  same drive letter, not the network path `\\server\share\...` instead):
  otherwise the addition goes through a pending save of its own, and
  LockNote asks at the next start which version to keep.
- An open LockNote older than 2.5 has no command channel: the command waits,
  then says so; close it first.

**LockNote open and unlocked**: a window asks you to confirm (name,
category, calling program, never the value), then LockNote saves the note
(every tab). Locked or busy (a window open): the command refuses, try again.
**LockNote closed**: the command opens the password window (and the 2FA
code); you type it, then LockNote adds, saves and closes. A pending save to
settle, or another copy of LockNote open: the command refuses and changes
nothing.

Exit codes: 0 added and saved, 2 usage error, 3 refused (name, category,
duplicate, value), 4 cancelled, 5 LockNote not available (locked, busy,
another copy open, pending save, no note yet, old history block), 6 failure.
`locknote-cli /?` shows the help, `LockNote.exe /?` points to it. The
automatic update replaces `LockNote.exe` only: an older `locknote-cli.exe`
keeps working as long as it speaks the same protocol
(`locknote-cli --version`).

## 10. Prompts

**What it does.** Stores texts you reuse (for example prompts for an AI tool)
and copies them in one click.

**Where it is.** The **Prompts** button of the tab strip, or Tools > Prompts.

**How to use it.**

- **Search name or text**: filters on the name and the text, ignoring case and
  accents. The status line shows the count ("N prompt(s)", "N of M prompt(s)").
- The list shows "Category · Name", sorted by category then name. Selecting a
  prompt shows its text in the preview below.
- **A click on a prompt copies its text** ("Copied: name"). The **Copy** button
  does the same.
- **Insert** puts the selected prompt into the note: it replaces the editor
  selection, or is inserted at the caret. One Ctrl+Z undoes it; the status
  line shows "Inserted: name". Nothing is inserted while LockNote is locked.
  The command palette (Ctrl+Shift+P) has a "Prompt: name" row per prompt that
  does the same, even with the panel closed.
- **Add** / **Edit**: **Name:**, **Category:** (free text, with a list of the
  categories already used, "General" first) and **Text:** (several lines; Enter
  adds a line, Tab adds a tab, Ctrl+Tab leaves the field). All three are
  required.
- **Del** deletes the selected prompt after confirmation.

**Variables.** A prompt text may contain `{date}` (YYYY-MM-DD), `{time}`
(HH:MM:SS), `{datetime}` (YYYY-MM-DD HH:MM:SS), `{clipboard}` (the current
clipboard text, empty if there is none) and `{tab}` (the name of the active
tab). Date and time are the local time of the computer, the same clock and
format as Insert Timestamp (F5); neither shows a time zone.
Write `{{` and `}}` for literal braces. Unknown names (`{xyz}`), another case
(`{Date}`) and lone braces stay as written. Variables are expanded when the
prompt is copied or inserted; the stored prompt keeps them.

**Limits.** A text is at most 1 MiB. A category cannot contain `:`.

**Warning.** A prompt is not treated as a secret: its copy is not cleared by
the clipboard auto-clear and is not hidden from the clipboard history.

## 11. TOTP manager

**What it does.** Shows the current 6-digit one-time codes (RFC 6238, 30-second
period) of the TOTP keys stored in the note.

**Where it is.** The **TOTP** button of the tab strip, or Tools > TOTP Manager.

**The panel.** A list "Name — code", refreshed every second, and the time
left before the next code. Buttons: **Copy Code**, **Add Key**, **Remove**,
**QR**.

**Copy a code.** Select an entry, then **Copy Code** ("Code copied to
clipboard."). If Windows refuses the copy (another application holds the
clipboard), the panel says "Copy failed: ..." instead: nothing was copied.
The same rule applies to every Copy button of LockNote.

**Add a key.**

1. **Add Key**, then type the **Entry name:**.
2. In the **TOTP Setup** window, the **Secret:** field is empty ("Base32 or
   otpauth:// link"). Paste the secret the site gives: the Base32 text
   (spaces and lowercase are accepted, e.g. `jbsw y3dp ehpk 3pxp`) or the
   `otpauth://totp/...` link of its QR code. Or click **Generate** for a new
   random secret, then enter it at the site or in your authenticator app
   (**Copy**, or the **OtpAuth URI:** shown below).
3. **Confirm** adds the key. A secret that is not valid is refused with the
   reason (empty, not Base32, a length Base32 never gives because part of it
   is missing or it was pasted twice, shorter than 80 bits, a link that is not
   `otpauth://totp/`, a link without secret, or a link asking for other codes
   than SHA1 / 6 digits / 30 seconds) and nothing is added. **Verify** is optional here: type a code
   and click it to check the secret before confirming.
4. Enter the code LockNote then shows in the panel where the site asks for it.

**Remove a key.** Select it, **Remove**, then confirm ("This cannot be undone.").

**Move a key to a phone.** Select it, **QR**, then answer **Yes** to the
warning. The window shows a standard `otpauth://totp/` QR code: scan it with
Google Authenticator, Aegis or another authenticator app, which then gives the
same codes as LockNote. Anyone who sees the screen can scan it too: close the
window once scanned. It is kept out of screenshots and screen sharing, and it
closes when LockNote locks. A key that is not valid Base32 (LockNote shows no
code for it either), or an entry without a name, is refused with the reason.

**Warnings.** A TOTP code you copy is not cleared by the clipboard auto-clear.
The keys are saved with the note and travel in a full backup.

## 12. Two-factor authentication at unlock

**What it does.** Asks for a 6-digit code from an authenticator app after the
password, when LockNote starts.

**Where it is.** File > Settings > Security... > **Enable TOTP two-factor
authentication**.

**Turn it on.**

1. Tick the box. The **TOTP Setup** window opens with a new secret.
2. Add the secret (Base32 or OtpAuth URI) to your authenticator app.
3. Type a code, **Verify**, then **Confirm**.
4. Click OK in the Security window, then save the note.

Closing the setup window without confirming unticks the box.

**At startup.** After the password, the **Two-factor authentication** window
asks: "Enter the 6-digit code from your authenticator app." Type it and click
**Verify**. 3 attempts; after the 2nd wrong code you wait 2 s. After the 3rd,
"Maximum attempts reached." and LockNote closes. **Cancel** closes LockNote.

**Turn it off.** Untick the box: LockNote asks for a current code first. A
wrong code keeps the option on.

**Warnings.**

- The code does not protect a copy of the file. Its secret is stored in the
  settings, inside the encrypted notes, so the code is checked only after the
  notes are decrypted: whoever copies the exe (share, cloud or safety backup)
  and finds the password opens the notes without the code. Only the strength
  of the password protects a copy.
- The attempt counters (5 for the password, 3 for the code) are kept in
  memory only: starting LockNote again resets them. They slow down guesses
  typed into the window, they do not block them.
- The code is asked at startup only. Unlocking the lock screen asks only for
  the password.
- Keep the secret somewhere safe: without the app or the secret you cannot open
  your notes.
- Importing a full backup or another LockNote replaces this setting with the
  one of the imported data.

## 12a. Duress password

**What it does.** A second password that opens a harmless decoy instead of
your notes. If someone forces you to open LockNote, you type the duress
password: LockNote opens normally and shows the decoy. Same window, same
title, same menus.

**Where it is.** File > Settings > Security... > **Duress password...**

**Set it up.**

1. Click **Duress password...** (the other changes of the Security window
   apply as with OK).
2. Type your password again.
3. Type the duress password twice and write the decoy content (one tab).
   The duress password must differ from your password by at least 3
   characters and follow the minimum length.
4. Click **Set the decoy**. LockNote first writes a safety backup of your
   notes (a manual one, File > Safety backups), then saves the note and the
   decoy together. If the backup or the save fails, nothing changes.

**Use it.** At startup, the duress password opens the decoy, your password
opens your notes. Everything you save with the duress password changes the
decoy only: your notes are kept exactly as they were.

**Change the decoy.** Close LockNote, open it with the duress password, edit
the decoy and save. Or, from your notes, **Duress password...** >
**Replace the decoy** writes a new one (new duress password and text).

**Disable it.** **Duress password...** > **Disable**. The decoy is replaced by
random data, as large as the bigger of the decoy and your notes: the file
keeps its shape and never shrinks.

**Replace** and **Disable** first ask "The current decoy will be lost: it is
not kept in any backup. Continue?". The safety backup holds your notes only,
never the decoy.

**Rules.**

- The lock screen only reopens the content it locked: typing the other
  password there is a wrong password. To switch, close LockNote.
- In the decoy, the Security window has no **Duress password...** button, so
  nothing done in the decoy can overwrite your notes.
- Your password cannot be changed to the duress password (and the reverse):
  "This password cannot be used for this note." The password stays as it
  was. (Both contents would then open with one password, and LockNote would
  refuse to open either.)
- The decoy starts with your language, theme and locks, without your
  two-factor check, TOTP entries, vault categories or OpenBao server and
  token, and with side panels at their default width.
- A full backup or an export made in the decoy holds the decoy only. An
  import replaces the content that is open (the decoy in the decoy), never
  the other one.
- Unlocking tries both contents every time, so it takes about twice as long
  as before, whichever password you type. The file also grows by about the
  size of your notes: the decoy is padded to their size.
- Once set (even after **Disable**), the file can no longer be opened by
  LockNote 2.2 or older: their unlock window shows a cryptographic error
  (invalid Argon2 parameters), not counted as an attempt; in rare cases it
  shows "wrong password" instead. Keep a full backup if you may need an
  older version.
- If you forget your password, the decoy does not help: the two contents are
  not linked.

**What it does not protect.**

- The file shows that it holds two slots of the same kind. It does not show
  whether the second one holds a decoy or random data (after **Disable**),
  nor which one holds your notes. But someone who knows LockNote can tell
  that the feature was set at least once.
- Sizes: when the duress password is set, both slots have the same size. A
  slot grows to the size of the other one at each save, but the decoy can
  only grow when you save it: if your notes grow a lot after that, the slot
  you did not open is larger, which is a hint. Save the decoy again (open
  with the duress password) to even them out.
- The safety backups made with your password stay in
  `%LOCALAPPDATA%\LockNote\auto-backups`, listed in the decoy too (they do
  not open with the duress password). Delete them from the decoy's
  File > Safety backups window if they could betray you; keep a copy
  elsewhere.
- Someone in the decoy who knows LockNote may notice the missing
  **Duress password...** button, and the Security window that is shorter
  for lack of it.
- In the decoy, Change password can test guesses at your real password:
  "This password cannot be used for this note" answers a guess that opens
  your notes (one key derivation per try, no attempt limit). A copy of the
  exe allows the same guesses offline anyway; a strong password is the
  protection in both cases.
- The 3-character distance between the two passwords is checked when the
  duress password is set, not when you change your password later: LockNote
  never knows the other password, only whether a new one opens it.
- The decoy and your notes share the safety backups folder and its
  retention: periodic backups made in the decoy can push the automatic
  backups of your notes out of the newest ones kept (the safety backup of
  the setup is manual: the retention never purges it). A password change in the decoy offers
  to delete every safety backup, those of your notes included.
- `import.log`, written in clear next to the backups, records a manual
  safety backup at the moment the duress password is set.
- It does not resist a forensic analysis of the computer (memory, swap,
  staging files of an earlier save, copies of the exe made before the
  feature was set).

## 13. Attachments

**What it does.** Stores files inside the encrypted note.

**Where it is.** The **Attach** button of the tab strip, Tools > Attachments,
or **Ctrl+J**. You can also drop a file onto the window and choose **Add
attachment**.

**The panel.** A list "name (size)", the number of files and their total size.
Buttons: **Add**, **Open**, **Save**, **Del**.

- **Add**: choose a file.
- **Save**: choose where to write a copy of the selected attachment.
- **Open** (or double-click): choose where to write a copy, then LockNote opens
  that copy with its default program. For an executable type (`.exe`, `.bat`,
  `.cmd`, `.ps1`, `.js`, `.lnk`, `.msi`, `.reg` and similar) LockNote asks
  first: "Open attachment?".
- **Del**: deletes the selected attachment after confirmation.

**Limits.** 10 MB per file and 50 MB in total by default (settings: up to
50 MB per file and 200 MB in total). A file over the limit is refused, and
so is a file that would take the attachments over 256 MiB once encoded
(about 192 MiB of files): the note could no longer be saved (see "Very
large note"). Before Open, LockNote checks the SHA-256 of the stored data;
damaged data gives "Attachment data is corrupted (SHA-256 mismatch)."

**Warning.** Open and Save write the file **unencrypted** where you chose.
Delete that copy yourself when you no longer need it.

## 14. Steganography

**What it does.** Hides the text of the active tab, encrypted, inside a copy of
an image (JPEG, PNG or BMP). The image still looks the same.

**Hide.** Tools > Steganography > Hide in Image...

1. **Select Carrier Image**: choose the image.
2. **Save Steganographic Image**: choose where to write the new image.
3. **Choose Image Password**: a password for this image, typed twice. It can
   differ from your note password.
4. "Content hidden successfully." shows the size.

**Extract.** Tools > Steganography > Extract from Image...

1. **Select Image to Extract From**.
2. **Image Password**: the password used to hide the data.
3. The text opens in a new tab named after the image file. It never replaces
   the text of a tab. When 20 tabs are already open, the extraction is
   refused before the image is chosen: "All 20 tabs are open. Close a tab,
   then extract again."

**Limits and warnings.**

- Only the text of the active tab is hidden (no other tab, vault or
  attachment).
- If the hidden data would exceed 50 % of the image size: "Notes too large for
  this image." Choose a larger image.
- "Do not share via WhatsApp, Instagram, etc. Image recompression destroys
  hidden data."
- "Wrong password or not LockNote data.": by design LockNote cannot tell the
  two apart. "No hidden data detected in this image." means there is nothing
  after the end of the image.
- Formats other than JPEG, PNG and BMP are refused.

## 15. SSH keys and ssh-agent

### Generate a key

Tools > SSH Keys > Generate SSH Key...

1. **Type:** Ed25519 (recommended, default), ECDSA P-256, ECDSA P-384,
   RSA 3072 or RSA 4096.
2. **Name in the vault:**, **Comment:** (one line, no tab or control
   character), **Passphrase (optional):** and **Confirm passphrase:**. With a
   passphrase, the private key is encrypted in the standard OpenSSH format.
3. **Generate** ("Generating...": RSA 4096 takes a few seconds). The
   **Fingerprint:** (`SHA256:...`) and the **Public key:** are shown.
4. Then:
   - **Copy public key**;
   - **Save to vault**: stores two secrets in the category **SSH Keys**
     (created if needed): `<name>` (private key) and `<name>.pub` (public key).
     A name already used is refused;
   - **Export...**: writes `<file>` and `<file>.pub`. The private file is
     readable by your Windows account only. LockNote never overwrites a file.
     Without a passphrase, it asks for confirmation first.
5. **Close**. A key you neither saved nor exported is dropped.

### Load a key into ssh-agent

Tools > SSH Keys > Load into ssh-agent...

1. **Key:** choose a vault secret that holds an OpenSSH private key (any
   category).
2. **Passphrase (if the key has one):**.
3. Read the warning, then **Load**. "Key loaded into ssh-agent" shows its
   fingerprint.

**What LockNote does with it.** The key is handed to the Windows OpenSSH agent
service. LockNote removes it from the agent when it locks and when it closes,
and, after an abnormal end, at the next start or unlock of this file. Loading a
key also saves the file. The same key added by hand with `ssh-add` is removed
too.

**Errors.** If the service is not running, LockNote shows the commands to run
in an administrator PowerShell:

```powershell
Get-Service ssh-agent | Set-Service -StartupType Automatic
Start-Service ssh-agent
```

Other messages: "Wrong passphrase.", "This key is protected: enter its
passphrase.", "ssh-agent refused the operation.", "ssh-agent did not answer in
time.". If no secret holds a private key: "No SSH private key in the vault."

## 16. Password generator

**Where it is.** Tools > Password Generator..., and the **Generate...** button
of the secret window of the vault.

**How to use it.**

- A password is drawn when the window opens, on **Generate**, and whenever an
  option changes. **Show** / **Hide** reveals or masks it.
- **Copy** copies it (kept out of the clipboard history, cleared by the
  clipboard auto-clear).
- **Use** (only from the secret window) closes the generator and puts the
  password in the value of the secret.
- **Close** closes the window.

**Options and defaults.**

| Option | Default |
|---|---|
| Length (8-64) | 16 |
| Uppercase (A-Z), Lowercase (a-z), Digits (0-9), Symbols | all ticked |
| Allowed symbols | ``!@#$%^&*()-_=+[]{};:,.?`` (ASCII punctuation only, duplicates dropped) |
| Exclude look-alike characters (0Oo1lI\|) | not ticked |

The password always holds at least one character of every ticked type. When
the options make it impossible, the field is emptied and the reason is shown
(for example "Select at least one type of character."). The options you last
used are kept with the note.

## 17. Auto-lock, auto-save and clipboard auto-clear

### Auto-lock

File > Settings > Security... > **Auto-lock:** Off, 1, 5, 10, 15 (default), 30
or 60 min.

LockNote locks ([section 4](#4-locking-and-the-lock-screen)) when there has been
no key press, no mouse movement or click on its window and no change to the
text for that long. Typing, clicking or moving the mouse in a LockNote window
or message (a dialog such as the one where you type a secret, a question)
counts too; input in other applications does not. It checks every 10
seconds. Unsaved changes are saved
first; if that save fails, LockNote does not lock and tries again after another
period. A new value applies at once.

While a LockNote window or message is open over the main window (a dialog,
the close question...), auto-save waits and its delay starts again when it
closes. It also waits while the notes are hidden (see below): LockNote's own
save attempts are the only ones then.

**When LockNote locks** (auto-lock delay reached, Lock button, Ctrl+L,
Windows locked or going to sleep), your
notes are hidden at once ("Notes hidden"); only your password shows them
again (**Show notes**; wrong passwords are slowed down as on the lock
screen). At that moment every open LockNote window or question gets its
harmless answer: the close question is cancelled, "Close without saving?"
keeps LockNote open, a Yes/No question is answered **No**, other windows
are closed as Cancel (what you typed in them is lost, your notes are not).
With the auto-lock delay, this only happens to a window nobody is using:
typing, clicking or moving the mouse in it counts as activity. The Lock
button and Ctrl+L close the windows even while you use them. An answer
clicked after that does nothing.

LockNote then saves and locks for good as soon as no window is open any
more. If a window cannot close at once (the temporary files window while it
reads a network share), the screen names it and LockNote waits. If the save
fails, nothing is lost: your notes stay hidden with their unsaved changes,
LockNote tries to save again every 10 seconds, and when you type your
password they come back with their changes and the reason of the failed
save. To drop the changes, show the notes, then close without saving.

LockNote cannot be closed while the notes are hidden (Quit says so on that
screen). A Windows logoff or shutdown follows its usual rule
([section 6](#6-saving-and-closing)): the hidden notes are saved with their
changes, unless On close is **Never save** (then nothing is saved and those
changes are lost, since you chose never to save on close). If that save
fails, Windows shows LockNote's warning; a shutdown you force anyway loses
the unsaved changes.

Closing LockNote (tray Quit) while a window is open cancels that window
first, then closes as usual; if the window still has not closed after 10
seconds, LockNote names it and offers **Keep waiting** or **Close without
saving**.

While LockNote is locked, the menus only offer File > Quit and Help >
About.

### Auto-save

File > Settings > Preferences... > **Auto-save:** Off, 10, 30 (default), 60, 120
or 300 sec.

When there are unsaved changes, LockNote saves them at that interval. It never
saves while locked. A new value applies from the next start of LockNote.

### Clipboard auto-clear

File > Settings > Security... > **Clipboard clear:** Off, 10, 30 (default), 60
or 120 sec.

After that delay LockNote empties the clipboard, only if it still holds the
value it copied (it checks every 5 seconds). It applies to copies of a vault
secret (tree, **Copy** button, secret window) and of the password generator. It
does not apply to text copied from the editor, TOTP codes, prompts or the file
path. A new value applies from the next start of LockNote.

## 18. Global hotkey and system tray

**Global hotkey.** **Ctrl+Shift+L**, from any program, hides the LockNote
window or shows it again. When LockNote is locked, it shows the lock screen.
File > Settings > Preferences shows the hotkey; it cannot be changed there. If
another program already uses this combination, the hotkey does nothing.

**System tray.** File > Settings > Preferences > **Minimize to tray** (off by
default). When it is on, minimizing the window hides it; click the LockNote
icon in the notification area to bring it back. A right click on the icon
offers **Restore** and **Quit**.

**Hide from screenshots and screen sharing.** File > Settings > Preferences >
**Hide LockNote from screenshots and screen sharing** (off by default). When
it is on, every LockNote window (the main window, the dialogs, the questions
and messages) stays visible on your screen but does not appear in
screenshots, screen recordings or a shared screen (Teams, Zoom...): they show
what is behind it instead. It applies at once after OK, after unlocking and
after importing a full backup; it is saved with the note and travels in a
full backup. The unlock window shown when LockNote starts is not hidden: the
setting is inside the encrypted note. It needs Windows 10 version 2004 or
later: if Windows refuses, LockNote says so once per session and the windows
stay visible in captures.

## 19. Language and theme

**Language.** File > Settings > Preferences > **Language:** English, Français,
Español or Deutsch (default: the language of Windows when the note was
created, English if Windows uses another language). After OK: "Please restart LockNote to
apply the language change." The choice is saved with the note. The windows
shown before the note is decrypted follow the language of Windows
([section 1](#1-first-launch-and-password)). Changing the language does not
rename tabs or categories that already exist.

**Theme.** File > Settings > Preferences > **Theme:** Dark (default) or Light.
It applies at once, without restart.

**High contrast.** When a Windows contrast theme is on (Settings >
Accessibility > Contrast themes), LockNote uses its colours instead of the
Dark or Light theme, from startup and as soon as you turn it on, off or pick
another one. Your Dark / Light choice is kept and comes back when high
contrast is turned off.

**Narrator.** Narrator and other screen readers read the tab strip: each tab
by its name, "selected" for the active one, then "modified" and its colour;
"New tab" and "More tabs" are buttons. Switching tab is announced. The lock
button and the side panel resize grip have a name too. The note text is never
read from the tab strip.

## 20. Safety backups

**What it does.** Before an action that replaces your notes, LockNote writes an
encrypted backup of the whole note, without asking:

- before **Import full backup** and **Import from another LockNote** ("Before
  import");
- before downloading an **update** ("Before update");
- when you ask for one ("Manual").

If that backup cannot be written, the action does not happen ("A safety backup
could not be written, so nothing was imported." / "...so the update was not
downloaded.").

**Where they are.** `%LOCALAPPDATA%\LockNote\auto-backups\`, as `.lnbak` files
encrypted with the note password of that moment.

**The window.** File > Safety backups...

- The list, newest first (date in UTC, kind, size), and the details of the
  selected backup.
- **Restore**: asks for the password the backup was made with, shows what it
  holds, writes a new "Before import" backup of the current note, then replaces
  the whole note. Save to keep the result.
- **Create backup now**: writes a manual backup ("Backup created.").
- **Delete**: deletes the selected backup after confirmation.
- **Open folder**: opens the folder in Explorer.
- **Close**.

**Retention.** After each new backup, LockNote deletes old automatic ones: it
always keeps the 3 newest of each kind ("Before import", "Before update"), then
deletes those older than 30 days, then the oldest until the folder holds at
most 1 GiB. Manual backups are never deleted automatically.

**After a password change.** Backups keep the password they were made with.
LockNote offers to delete them ("...can still be opened with it. Delete them
now?"). Answer No to keep them.

**Limit.** A restore replaces the whole note; you cannot restore one tab only.

## 20a. Cloud backup (Mon Écrin or another sync client)

**What it does.** LockNote writes an encrypted full backup of your note into a
folder you choose. Your sync client (Mon Écrin, or any program that sends a
folder to the cloud) sends that folder. LockNote never connects to the cloud
itself and needs no account.

**What each file holds.** The same file as File > Export full backup...
([section 21](#21-full-backup-lnbak)): every tab (with the text not yet saved,
since a backup follows a save), the vault, the TOTP codes and the two-factor
secret of the lock screen, the attachments, the prompts library and the note's
settings. Not in it, on purpose: the size and position of the window and the
panels, the OpenBao token, the cloud backup folder and its settings, and the
duress password with its decoy note. The file is encrypted with your note
password (Argon2id, 64 MiB, 3 passes) before it leaves your computer; LockNote
then reads it back, decrypts it and checks that it holds as many tabs, secrets,
attachments and prompts as the note, else the backup is reported as failed.

**Set it up once.**

1. Create a folder on a local disk, for example
   `C:\Users\<you>\LockNote-cloud`. Do not put it on the network share that
   holds your LockNote exe.
2. In LockNote: File > Cloud backup... > **Choose...**, pick the folder, then
   save the note (the setting is saved with it).
3. In Mon Écrin: add that folder in **Back up** direction ("Sauvegarder") and
   turn automatic sync on (it is off by default). Leave the deletion setting at
   its default.

**When.** After a save (Ctrl+S, auto-save, or the save when closing), at most
once per interval (10 minutes by default; 0 = after every save). The backup is
written in the background: the save does not wait for it. Nothing is written by
the save of a lock nor at the end of the Windows session. **Back up now** in
the window writes one at once.

**The files.** Each backup is named after the note and its date and time, for
example `LockNote-perso-2026-12-09_14-32-05.lnbak` (`LockNote-perso` is the
name of your LockNote exe without `.exe`: give each note its own exe name if
several notes use the same folder). After each backup LockNote deletes the
oldest ones, per the settings:

- **Keep the last** N backups (15 by default, 1 to 100);
- **and one backup a day for** N days (7 by default, 0 = no): the newest of
  each of those days is kept too, so a mistake noticed a few days later can
  still be undone.

LockNote never touches any other file of the folder.

**Space in the service.** Mon Écrin keeps the files deleted from the folder in
its trash (365 days by default), and the trash counts in your storage. With a
backup of a few megabytes every 10 minutes of work, it can reach several
gigabytes in a year: empty the trash on the service from time to time, or
raise the interval.

**The window.** File > Cloud backup... has three parts:

- **Folder sent to the cloud**: the path, **Open the folder** (opens it in the
  Explorer), **Choose...**, **Turn off** (the files already written stay);
- **Settings**: the interval, the number kept and the daily history; a value
  out of range is refused with its range, and nothing is changed;
- **State**: the last backup, the number of backups and their total size; and,
  after an update from 2.6.0, the number of files of the previous format
  (`-daily-`, `-weekly-`, `-monthly-`) with **Delete the previous format's
  files**.

Then a short explanation, **Back up now** and **Close**. The settings are saved
with the note, at the next save.

**If it fails.** Your note is saved anyway. The first failure of a session
shows a message with the step and the folder; the next ones are only written to
the log. LockNote tries again by itself an hour later at the earliest (or right
away with **Back up now**). A backup still being written when you close
LockNote is finished first.

**Check it.** LockNote cannot know whether your sync client sent the files: it
may be closed, signed out, paused on a metered connection, or out of space.
Check on the service from time to time that the latest file is there, and try a
restore once.

**Restore.** Download a `.lnbak` from the service (Mon Écrin: the website or
the app), then File > Import full backup... ([section 21](#21-full-backup-lnbak))
with the password the note had when that file was written.

**After a password change.** The files keep the password they were made with.
LockNote offers to delete this note's files; your sync client then moves them
to the service's trash, where they stay as long as the service keeps it.

**What the service sees.** The file names (your exe name, the date and time of
each backup), their sizes and when they appear or are deleted; never the
content, encrypted by LockNote before it leaves your computer. Your note
password is the only protection: choose a long one.

**Duress password.** A decoy session never writes into the folder and never
offers to delete its files: File > Cloud backup... is greyed out there.

## 21. Full backup (.lnbak)

**What it does.** Writes everything the note holds in one encrypted `.lnbak`
file, which any later LockNote can read.

| Included | Not included |
|---|---|
| Tabs (name, text, colour), prompts, vault (with your categories), attachments, settings (including TOTP keys, two-factor authentication and the OpenBao server, mount and path) | Window position and size, side panel widths, active tab and caret line, keys loaded in ssh-agent, the OpenBao token |

### Export

File > Export full backup...

1. Confirm your password.
2. Choose the file. A name without extension gets `.lnbak`; an existing file
   asks before being replaced.
3. LockNote writes the file, reads it back to check it, then shows "Full backup
   saved to: ...".

The file is encrypted with the password of the note.

### Import

File > Import full backup...

1. Choose the `.lnbak` file.
2. **Password of this backup:** the password of the note the backup was made
   from. A wrong password lets you try again.
3. The confirmation shows the date and the numbers of tabs, prompts, secrets and
   attachments: "Replace ALL current content with this backup?"
4. A safety backup of the current note is written, then the content is
   replaced in the window.
5. "Backup imported. Save to keep it." Nothing is written until you save.

**Warnings.**

- Everything is replaced, settings and two-factor authentication included.
- The imported theme and editor font apply at once; the language applies
  after saving and restarting.
- A backup made by a newer LockNote is refused before any password: update
  LockNote. Files over 512 MiB are refused.

## 22. Import from another LockNote

**What it does.** Moves the data of another LockNote `.exe` into the one you are
running, for example to move to a new copy of the program.

**How to use it.** File > Import from another LockNote...

1. Choose the other `.exe` (not the one that is running). Choose it by its usual
   path, with the drive letter you always use: a pending save of that file is
   linked to its path, and LockNote reads that pending save when it is the
   latest one.
2. **Password of the LockNote file you are importing:**.
3. Confirm the replacement (numbers of tabs, prompts, secrets, attachments).
4. A safety backup of the current note is written, then the data is replaced.
5. Save. The data is then protected by the password of **this** file.

**What is not carried over.** Window position, active tab, caret line, keys
loaded in ssh-agent. The other file is only read, never modified.

## 23. Temporary files

**Where it is.** File > Settings > Temporary files...

**What it shows.**

- An explanation of the staging files ([section 2](#2-how-your-notes-are-stored))
  and the folder path, with **Open folder** and **Copy path**.
- **Waiting saves (.tmp):** each pending `.tmp`, with its date (UTC), size and
  status. Select one to see its details:
  - **This LockNote file**: the pending save of the file that is open. It is
    written into it when LockNote closes.
  - **Another LockNote file**: a save waiting for another LockNote file. Kept.
  - **Orphan: its LockNote file is gone**: the LockNote file no longer exists,
    but its folder does.
  - **Its folder is absent (drive disconnected?)**, **Its drive now names
    another disk**, **Its LockNote file cannot be checked**, **Left by an older
    version**, **Companion file unusable**, **Cannot be examined**: kept;
    reconnect the drive and open that file if it applies.
- **This LockNote file:** whether a save is waiting for the open file. When one
  is, **Close LockNote now** closes LockNote (with the usual save question) so
  that it is written into the file.
- **Swap log** and **Import log** open the log files.

**Delete orphan...** is enabled only for an orphan. After confirmation it
deletes that `.tmp` and its companion. **The notes it holds are lost.** Nothing
else in the folder is ever deleted by this window.

## 24. Updates

**Where it is.** Help > Check for Updates... LockNote checks only when you ask.

**How it works.**

1. LockNote reads the latest release of the public repository
   (github.com/ctardy/LockNote). If none is newer: "You are running the latest
   version (x.y.z)."
2. Otherwise: "A new version (x.y.z) is available. Would you like to download
   it?" Answer Yes.
3. A safety backup ("Before update") is written. If it fails, nothing is
   downloaded.
4. LockNote downloads `LockNote-windows-x64.zip` and checks it: the list of
   hashes `SHA256SUMS.txt` must carry a valid Ed25519 signature, and the
   archive must match its hash. Otherwise the update stops with an error.
5. The new program is placed in the staging file with your notes.
   "Restart LockNote now to apply it?"
   - **Yes**: LockNote closes (with a final save), the program file is
     replaced, and LockNote starts again.
   - **No**: the program file is replaced the next time LockNote closes.

Your notes are kept. If the replacement fails at that exit, a message says that
LockNote was not restarted and names the log file.

## 25. Migrating from LockNote 1.2.x

LockNote 2.0 reads the files of 1.2.x (exe and `.lnbak`).

1. **Update every LockNote copy you have.** A LockNote 1.2.1 deletes, when it
   starts, the pending `.tmp` files of the other copies (older than one minute)
   in `%LOCALAPPDATA%\LockNote`, which may hold their latest save. Do not keep
   1.2.1 copies next to 2.0 ones.
2. **If Help > Check for Updates of your copy offers 2.0**, accept: it keeps
   your notes. Before that, check that no line of your note is exactly a
   LockNote block header (`[LOCKNOTE_VAULT]`, `[LOCKNOTE_PROMPTS]`,
   `[LOCKNOTE_ATTACHMENTS]`, `[LOCKNOTE_HISTORY]`, `[LOCKNOTE_STATE]`, or
   `[LOCKNOTE_TABS]` as the first line): 2.0 reads such a line as the start of
   that block, and the rest of the note may be lost at the next save. Change
   such a line (add a character).
3. **If your copy does not offer 2.0**, migrate by hand:
   1. In the old LockNote: File > Export full backup... (`.lnbak`), then close
      it.
   2. Put the new `LockNote.exe` next to the old exe, open it and choose a
      password.
   3. File > Import full backup... with the `.lnbak` of step 1. Or File >
      Import from another LockNote..., choosing the old exe by its usual path.
   4. Check the tabs, the vault, the TOTP codes, the prompts and the
      attachments, then save.
   5. Before deleting the old exe, check in File > Settings > Temporary
      files... that it has no pending `.tmp` left.

**Not imported:** the password hint of old versions, the session state (active
tab and caret line) and the keys loaded into ssh-agent.

**Old licence file.** `%LOCALAPPDATA%\LockNote\license.dat`, left by older
versions, is no longer used. You can delete it.

## 26. Settings reference

The settings are stored inside the encrypted note and travel in a full backup
(except the window and panel sizes). Click OK to apply, then save the note.

### File > Settings > Preferences...

| Section | Option | Values | Default | Applies |
|---|---|---|---|---|
| Appearance | Theme: | Dark, Light | Dark | at once |
| Appearance | Language: | English, Français, Español, Deutsch | language of Windows at creation (English otherwise) | after restart |
| Appearance | Editor font: | Consolas, Courier New, Lucida Console, Cascadia Mono, Segoe UI | Consolas | at once |
| Appearance | Font size: | 8, 9, 10, 11, 12, 14, 16, 18, 20, 24 | 11 | at once |
| Behavior | On close: | Ask, Always save, Never save | Ask | at once |
| Behavior | Save shortcut: | modifier(s) + A-Z or F1-F24 | Ctrl+S | at once |
| Behavior | Auto-save: | Off, 10, 30, 60, 120, 300 sec | 30 sec | next start |
| Behavior | Minimize to tray | on / off | off | at once |
| Behavior | Hide LockNote from screenshots and screen sharing | on / off | off | at once |
| Behavior | Lock LockNote when Windows locks or goes to sleep | on / off | on | at once |
| Behavior | Global hotkey: | shown only | Ctrl+Shift+L | - |

### File > Settings > Security...

| Option | Values | Default | Applies |
|---|---|---|---|
| Change Password... | opens Create Password (new password twice) | - | after saving |
| Min. password length: | 1, 4, 6, 8, 12, 16 | 6 (4 for notes made with versions that had no such setting) | next password creation or change |
| Auto-lock: | Off, 1, 5, 10, 15, 30, 60 min | 15 min | at once |
| Clipboard clear: | Off, 10, 30, 60, 120 sec | 30 sec | next start |
| Enable TOTP two-factor authentication | on / off | off | next start (after saving) |
| Duress password... | applies the changes, then opens the duress password window ([section 12a](#12a-duress-password)); not shown in the decoy | - | saved at once |

**Change Password...**: "Password changed ✓" is shown in the window. The new
password protects the note once you click OK and save. LockNote then offers to
delete the safety backups made with the previous password.

### File > Settings > Temporary files...

See [section 23](#23-temporary-files).

## 27. Keyboard shortcuts

| Shortcut | Action |
|---|---|
| Ctrl+S | Save (can be changed) |
| Ctrl+Q, Alt+F4 | Quit |
| Ctrl+F | Find |
| Ctrl+H | Find & Replace |
| Ctrl+Shift+F | Search all tabs |
| Ctrl+G | Go to line |
| Ctrl+Shift+O | Go to heading |
| Ctrl+Shift+P | Command palette |
| Ctrl+Shift+M | Markdown preview on / off (Esc also goes back to editing) |
| Ctrl+D | Duplicate line |
| Ctrl+Shift+K | Delete line |
| Alt+Up, Alt+Down | Move the line(s) up, down |
| Ctrl+Shift+U, Ctrl+U | UPPERCASE, lowercase |
| Tab, Shift+Tab (on a selection of several lines) | Indent, outdent the lines |
| Shift+Tab | Outdent the current line |
| Ctrl+. | Add or remove a bullet on the line |
| Ctrl+Enter | Check or uncheck the line's checkbox, or add one |
| Ctrl+wheel, Ctrl+=, Ctrl+- | Zoom in, zoom out |
| Ctrl+0 | Font size from Preferences |
| Ctrl+A | Select all |
| Ctrl+Z, Ctrl+Y | Undo, redo |
| Ctrl+X, Ctrl+C, Ctrl+V | Cut, copy, paste |
| Ctrl+Shift+V | Paste as plain text |
| F5 | Insert timestamp |
| Ctrl+T | New tab |
| Ctrl+W | Close tab |
| Ctrl+Shift+T | Reopen closed tab |
| F2 | Rename tab |
| Ctrl+Tab, Ctrl+Shift+Tab | Next tab, previous tab |
| Ctrl+B | Vault panel |
| Ctrl+J | Attachments panel |
| Ctrl+L | Lock |
| Ctrl+P | Print |
| Esc | Back to the editor |
| Ctrl+Shift+L | Show or hide LockNote, from any program |

In dialogs, Enter validates and Esc cancels.

## 28. What is written unencrypted to disk

LockNote never writes your notes in clear, except when you ask for it:

- File > Export... (text file of the active tab);
- **Open** and **Save** of an attachment (a copy of the file);
- **Export...** of an SSH key (the private key file is protected by its
  passphrase if you gave one, and readable by your account only).

The staging files, the safety backups, the full backups, the cloud backup files
and the images made by the steganography are encrypted.

With a duress password, what an observer of the files can and cannot learn is
listed in [section 12a](#12a-duress-password) ("What it does not protect").
