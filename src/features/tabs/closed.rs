// Closed tabs of the session (Tab > Reopen Closed Tab, Ctrl+Shift+T).
//
// In memory only: never written to the note nor to a backup (no format
// change). The texts are wiped when an entry leaves the stack (reopened,
// pushed out by the cap, cleared at a lock, an import or the close).

use zeroize::Zeroizing;

/// How many closed tabs the session remembers; the oldest goes first.
pub const CLOSED_TABS_MAX: usize = 10;

/// A tab as it was when closed: its name, color, text and position.
/// Wiped on drop (the text through `Zeroizing`, the name and color too).
#[derive(zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
pub struct ClosedTab {
    pub name: String,
    pub color: Option<String>,
    pub content: Zeroizing<String>,
    /// Index the tab had in the tab strip when it was closed.
    pub index: usize,
}

impl std::fmt::Debug for ClosedTab {
    /// Never the name nor the text (logs, test failures).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClosedTab")
            .field("index", &self.index)
            .field("content_len", &self.content.len())
            .finish_non_exhaustive()
    }
}

/// The closed tabs of the session, the most recent last.
#[derive(Default)]
pub struct ClosedTabs {
    stack: Vec<ClosedTab>,
}

impl ClosedTabs {
    pub fn new() -> Self {
        ClosedTabs { stack: Vec::new() }
    }

    /// Remember a closed tab. Past `CLOSED_TABS_MAX` the oldest is dropped
    /// (and wiped).
    pub fn push(&mut self, tab: ClosedTab) {
        self.stack.push(tab);
        if self.stack.len() > CLOSED_TABS_MAX {
            // Dropped here: wiped by ZeroizeOnDrop.
            self.stack.remove(0);
        }
    }

    /// The most recently closed tab, taken off the stack.
    pub fn pop(&mut self) -> Option<ClosedTab> {
        self.stack.pop()
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Forget every closed tab; their texts are wiped. Returns how many
    /// were forgotten.
    pub fn clear(&mut self) -> usize {
        let n = self.stack.len();
        // Each entry is wiped as it drops (ZeroizeOnDrop).
        self.stack.clear();
        n
    }
}

/// Where a reopened tab goes among `count` open tabs: back at the index it
/// had when it still exists, otherwise at the end.
pub fn reopen_position(original: usize, count: usize) -> usize {
    original.min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(name: &str, text: &str, index: usize) -> ClosedTab {
        ClosedTab { name: name.to_string(), color: None, content: Zeroizing::new(text.to_string()), index }
    }

    #[test]
    fn the_last_closed_tab_comes_back_first() {
        let mut s = ClosedTabs::new();
        s.push(closed("A", "a", 0));
        s.push(closed("B", "b", 1));
        assert_eq!(s.len(), 2);
        let b = s.pop().expect("B");
        assert_eq!((b.name.as_str(), b.content.as_str(), b.index), ("B", "b", 1));
        let a = s.pop().expect("A");
        assert_eq!(a.name, "A");
        assert!(s.pop().is_none());
        assert!(s.is_empty());
    }

    #[test]
    fn the_stack_keeps_the_ten_most_recent_tabs() {
        let mut s = ClosedTabs::new();
        for i in 0..CLOSED_TABS_MAX + 3 {
            s.push(closed(&format!("T{i}"), "x", i));
        }
        assert_eq!(CLOSED_TABS_MAX, 10);
        assert_eq!(s.len(), CLOSED_TABS_MAX);
        let mut names = Vec::new();
        while let Some(t) = s.pop() {
            names.push(t.name.clone());
        }
        let expected: Vec<String> = (3..CLOSED_TABS_MAX + 3).rev().map(|i| format!("T{i}")).collect();
        assert_eq!(names, expected, "the oldest went first");
    }

    #[test]
    fn clear_forgets_every_closed_tab() {
        let mut s = ClosedTabs::new();
        s.push(closed("A", "secret", 0));
        s.push(closed("B", "secret", 0));
        assert_eq!(s.clear(), 2);
        assert!(s.is_empty());
        assert!(s.pop().is_none());
        assert_eq!(s.clear(), 0);
    }

    #[test]
    fn name_color_and_text_are_kept() {
        let mut s = ClosedTabs::new();
        s.push(ClosedTab { name: "Work".into(), color: Some("blue".into()), content: Zeroizing::new("l1\nl2".into()), index: 3 });
        let t = s.pop().expect("tab");
        assert_eq!(t.name, "Work");
        assert_eq!(t.color.as_deref(), Some("blue"));
        assert_eq!(t.content.as_str(), "l1\nl2");
        assert_eq!(t.index, 3);
    }

    #[test]
    fn a_tab_goes_back_to_its_index_or_to_the_end() {
        assert_eq!(reopen_position(0, 3), 0);
        assert_eq!(reopen_position(2, 3), 2);
        assert_eq!(reopen_position(3, 3), 3, "it was the last tab");
        assert_eq!(reopen_position(7, 3), 3, "fewer tabs now: at the end");
        assert_eq!(reopen_position(5, 1), 1);
    }

    /// The name and color are wiped too when an entry leaves the stack (the
    /// text already is, through Zeroizing): does not build without the derive.
    #[test]
    fn a_closed_tab_is_wiped_on_drop() {
        fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        wiped_on_drop::<ClosedTab>();
        // What the drop runs: every field emptied.
        use zeroize::Zeroize;
        let mut t = ClosedTab { name: "Bank".into(), color: Some("red".into()), content: Zeroizing::new("pin".into()), index: 4 };
        t.zeroize();
        assert!(t.name.is_empty() && t.color.is_none() && t.content.is_empty());
        assert_eq!(t.index, 0);
    }

    #[test]
    fn debug_never_shows_the_name_or_the_text() {
        let t = ClosedTab { name: "Bank".into(), color: None, content: Zeroizing::new("pin 1234".into()), index: 1 };
        let shown = format!("{t:?}");
        assert!(!shown.contains("Bank") && !shown.contains("1234"), "{shown}");
    }
}
