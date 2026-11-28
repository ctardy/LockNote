// Tab layout — pure geometry of the tab strip (issue 047).
//
// Single source for the toolbar button positions (used by layout_controls)
// and for which tabs are drawn, which go into the "…" overflow menu, and
// where "…" and "+" sit (used by paint, left click and right click).
//
// Every size is authored at 96 DPI (the constants below) and scaled to the
// DPI of the main window by `StripMetrics::for_dpi`, like the dialogs
// (`ui/dialogs/metrics.rs`, same rounding). The functions take the metrics as
// a parameter and stay pure: painting, the click handlers and layout_controls
// all build them from the same `GetDpiForWindow` value.

use super::tab_bar::Tab;
use crate::ui::dialogs::metrics::scale;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarBtn {
    Prompts,
    Vault,
    Totp,
    Attach,
    Lock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub x: i32,
    pub w: i32,
}

// Sizes at 96 DPI. Read them through `StripMetrics`, never directly in the
// window code: at any other DPI they are scaled.

pub const PLUS_BTN_W: i32 = 28;
pub const OVERFLOW_BTN_W: i32 = 32;
/// Gap between the drop-down button and the toolbar side of the strip.
pub const OVERFLOW_RIGHT_INSET: i32 = 8;
/// Narrowest tab worth drawing ("×" 16 px + margins + ellipsis).
pub const MIN_SLOT_W: i32 = 36;
/// Gap kept between the last tab control ("+") and the toolbar buttons.
pub const TOOLBAR_GAP: i32 = 4;
/// Height of the toolbar buttons, vertically centred in the strip.
pub const TOOLBAR_BTN_H: i32 = 24;
/// Mouse travel (px) before a press on a tab becomes a drag.
pub const DRAG_THRESHOLD: i32 = 4;
/// Height of the tab strip in pixels (also used by `layout_controls`).
pub const TAB_STRIP_H: i32 = 36;
/// Space kept above the tabs: they sit on the bottom edge of the strip.
pub const TAB_TOP_INSET: i32 = 4;
/// Visual gap between two tabs; each slot gives half of it on each side.
pub const TAB_GAP: i32 = 4;
/// Horizontal padding inside a tab.
pub const TAB_PAD_X: i32 = 18;
/// Radius of the rounded top corners of the active tab.
pub const TAB_RADIUS: i32 = 8;
/// Thickness of the accent line along the top edge of the active tab.
pub const ACCENT_LINE_H: i32 = 2;
/// Diameter of the tab color dot.
pub const DOT_SIZE: i32 = 8;
/// Space between the color dot and the tab name.
pub const DOT_GAP: i32 = 6;
/// Size of the close (x) box.
pub const CLOSE_SIZE: i32 = 16;
/// Distance between the close box and the right edge of the tab.
pub const CLOSE_RIGHT_INSET: i32 = 6;
/// Pixels added to a measured name so a rounding difference between the
/// measurement and the painting never clips a name that fits.
pub const TEXT_SLACK: i32 = 2;
/// Thickness of the drag frame and half the width of the insertion mark.
pub const DRAG_MARK_W: i32 = 2;
/// Character height (negative `lfHeight`) of the tab names: Segoe UI 15 px.
pub const FONT_PX: i32 = 15;

/// Geometry of the tab strip at one DPI: the 96-DPI sizes above, scaled
/// with the rounding of the dialogs (`metrics::scale`). At 96 DPI every
/// field is the constant of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StripMetrics {
    pub dpi: u32,
    pub strip_h: i32,
    pub tab_top_inset: i32,
    /// Always even: each slot gives `tab_gap / 2` on each side.
    pub tab_gap: i32,
    pub tab_pad_x: i32,
    pub tab_radius: i32,
    pub accent_line_h: i32,
    pub dot_size: i32,
    pub dot_gap: i32,
    pub close_size: i32,
    pub close_right_inset: i32,
    pub plus_btn_w: i32,
    pub overflow_btn_w: i32,
    pub overflow_right_inset: i32,
    pub min_slot_w: i32,
    pub toolbar_gap: i32,
    pub toolbar_btn_h: i32,
    pub drag_threshold: i32,
    pub drag_mark_w: i32,
    pub text_slack: i32,
    /// Negative `lfHeight` of the tab font (measurement and painting).
    pub font_height: i32,
}

impl StripMetrics {
    /// Metrics for `dpi`. A DPI of 0 (no answer from Windows) is not
    /// guessed here: the caller resolves it first (`lock_card::window_dpi`
    /// logs and falls back to the system DPI).
    pub fn for_dpi(dpi: u32) -> Self {
        let s = |v: i32| scale(v, dpi);
        // Lines stay at least one pixel thick at any DPI.
        let s1 = |v: i32| scale(v, dpi).max(1);
        Self {
            dpi,
            strip_h: s(TAB_STRIP_H),
            tab_top_inset: s(TAB_TOP_INSET),
            tab_gap: 2 * s(TAB_GAP / 2),
            tab_pad_x: s(TAB_PAD_X),
            tab_radius: s(TAB_RADIUS),
            accent_line_h: s1(ACCENT_LINE_H),
            dot_size: s(DOT_SIZE),
            dot_gap: s(DOT_GAP),
            close_size: s(CLOSE_SIZE),
            close_right_inset: s(CLOSE_RIGHT_INSET),
            plus_btn_w: s(PLUS_BTN_W),
            overflow_btn_w: s(OVERFLOW_BTN_W),
            overflow_right_inset: s(OVERFLOW_RIGHT_INSET),
            min_slot_w: s(MIN_SLOT_W),
            toolbar_gap: s(TOOLBAR_GAP),
            toolbar_btn_h: s(TOOLBAR_BTN_H),
            drag_threshold: s1(DRAG_THRESHOLD),
            drag_mark_w: s1(DRAG_MARK_W),
            text_slack: s1(TEXT_SLACK),
            font_height: -s(FONT_PX),
        }
    }

    /// The 96-DPI geometry: the reference the constants describe.
    #[cfg(test)]
    pub fn base() -> Self {
        Self::for_dpi(crate::ui::dialogs::metrics::BASE_DPI)
    }

    /// y of the toolbar buttons: vertically centred in the strip.
    pub fn toolbar_btn_y(&self) -> i32 {
        (self.strip_h - self.toolbar_btn_h) / 2
    }

    /// The three points of the drop-down triangle of the "…" button at `x`
    /// in a strip `strip_h` tall, centred in the room under the top inset.
    pub fn overflow_arrow(&self, x: i32, strip_h: i32) -> [(i32, i32); 3] {
        let cx = x + self.overflow_btn_w / 2;
        let cy = (self.tab_top_inset + strip_h) / 2;
        let half = scale(5, self.dpi);
        [(cx - half, cy - scale(2, self.dpi)), (cx + half, cy - scale(2, self.dpi)), (cx, cy + scale(3, self.dpi))]
    }
}

/// Toolbar buttons, right to left: (step from the previous right edge, width),
/// at 96 DPI.
fn toolbar_metrics(b: ToolbarBtn) -> (i32, i32) {
    match b {
        ToolbarBtn::Lock => (36, 32),
        ToolbarBtn::Attach | ToolbarBtn::Totp | ToolbarBtn::Vault => (55, 50),
        // "Prompts" is the longest label: 10 px more, so the count badge
        // does not cover it.
        ToolbarBtn::Prompts => (65, 60),
    }
}

/// Position of each toolbar button, laid out from the right edge in the
/// given order (`buttons[0]` is the right-most).
pub fn toolbar_slots(client_w: i32, buttons: &[ToolbarBtn], m: &StripMetrics) -> Vec<(ToolbarBtn, Slot)> {
    let mut right = client_w;
    buttons
        .iter()
        .map(|&b| {
            let (step, w) = toolbar_metrics(b);
            right -= scale(step, m.dpi);
            (b, Slot { x: right, w: scale(w, m.dpi) })
        })
        .collect()
}

/// Toolbar buttons of this build, right to left (same order as the
/// historical layout_controls code).
pub fn toolbar_buttons() -> Vec<ToolbarBtn> {
    #[allow(unused_mut)]
    let mut b = Vec::new();
    b.push(ToolbarBtn::Lock);
    b.push(ToolbarBtn::Attach);
    b.push(ToolbarBtn::Totp);
    b.push(ToolbarBtn::Vault);
    b.push(ToolbarBtn::Prompts);
    b
}

/// Right edge available to the tabs, "…" and "+": left of the toolbar.
pub fn tabs_right_limit(client_w: i32, buttons: &[ToolbarBtn], m: &StripMetrics) -> i32 {
    toolbar_slots(client_w, buttons, m)
        .iter()
        .map(|(_, s)| s.x - m.toolbar_gap)
        .min()
        .unwrap_or(client_w)
}

/// What a click at `x` in the tab strip lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabHit {
    Tab { index: usize, slot: Slot },
    Overflow,
    Plus,
    Nothing,
}

pub fn hit_test(layout: &TabLayout, x: i32) -> TabHit {
    let m = &layout.metrics;
    if let Some((index, slot)) = layout.slots.iter().find(|(_, s)| x >= s.x && x < s.x + s.w) {
        return TabHit::Tab { index: *index, slot: *slot };
    }
    if let Some(ox) = layout.overflow_x {
        if x >= ox && x < ox + m.overflow_btn_w {
            return TabHit::Overflow;
        }
    }
    if x >= layout.plus_x && x < layout.plus_x + m.plus_btn_w {
        return TabHit::Plus;
    }
    TabHit::Nothing
}

/// Tab a drag started on `from` (pressed at `start_x`) drops onto when the
/// button is released at `x`. `None`: not a drag yet (below the threshold),
/// released on "…", "+" or nothing, or on the tab itself.
pub fn drag_target(layout: &TabLayout, start_x: i32, x: i32, from: usize) -> Option<usize> {
    if (x - start_x).abs() < layout.metrics.drag_threshold {
        return None;
    }
    match hit_test(layout, x) {
        TabHit::Tab { index, .. } if index != from => Some(index),
        _ => None,
    }
}

/// x of the insertion mark while dragging tab `from` over tab `to` (slot
/// `slot`): the dragged tab lands after `to` when moving right, before it
/// when moving left, so the mark sits on that edge of the target.
pub fn drop_edge_x(slot: Slot, from: usize, to: usize) -> i32 {
    if to > from { slot.x + slot.w } else { slot.x }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// Visible tab shape inside its slot: the slot minus the gap, from the top
/// inset down to the bottom of the strip.
pub fn tab_rect(slot: Slot, strip_h: i32, m: &StripMetrics) -> PxRect {
    PxRect {
        left: slot.x + m.tab_gap / 2,
        top: m.tab_top_inset,
        right: slot.x + slot.w - m.tab_gap / 2,
        bottom: strip_h,
    }
}

/// Close (x) box of a tab, vertically centered in it.
pub fn close_rect(tab: &PxRect, m: &StripMetrics) -> PxRect {
    let top = tab.top + (tab.height() - m.close_size) / 2;
    let right = tab.right - m.close_right_inset;
    PxRect { left: right - m.close_size, top, right, bottom: top + m.close_size }
}

/// Color dot of a tab, vertically centered, at the left padding.
pub fn dot_rect(tab: &PxRect, m: &StripMetrics) -> PxRect {
    let top = tab.top + (tab.height() - m.dot_size) / 2;
    let left = tab.left + m.tab_pad_x;
    PxRect { left, top, right: left + m.dot_size, bottom: top + m.dot_size }
}

/// Text area of a tab: after the padding (and the dot), before the close box
/// or the right padding. Never inverted.
pub fn text_rect(tab: &PxRect, has_dot: bool, show_close: bool, m: &StripMetrics) -> PxRect {
    let left = tab.left + m.tab_pad_x + if has_dot { m.dot_size + m.dot_gap } else { 0 };
    let right = if show_close { close_rect(tab, m).left - scale(2, m.dpi) } else { tab.right - m.tab_pad_x };
    PxRect { left, top: tab.top, right: right.max(left), bottom: tab.bottom }
}

/// Does a click at (`x`, `y`) in the tab strip land on the close box of the
/// tab drawn in `slot`? Same geometry as the painting.
pub fn close_hit(slot: Slot, strip_h: i32, x: i32, y: i32, m: &StripMetrics) -> bool {
    close_rect(&tab_rect(slot, strip_h, m), m).contains(x, y)
}

/// A click at (`x`, `y`) on the tab in `slot` closes it: there is more than
/// one tab and the click is on its close box, at the height and DPI the
/// strip was laid out with (`layout.metrics`), as painted.
pub fn click_closes(layout: &TabLayout, slot: Slot, x: i32, y: i32, tab_count: usize) -> bool {
    tab_count > 1 && close_hit(slot, layout.metrics.strip_h, x, y, &layout.metrics)
}

/// Width a tab needs besides its text: padding, color dot, close box.
pub fn tab_chrome_w(has_dot: bool, show_close: bool, m: &StripMetrics) -> i32 {
    // Wide enough for the padding, dot and close box at any DPI.
    let slot = Slot { x: 0, w: 100_000 };
    let tr = tab_rect(slot, m.strip_h, m);
    let text = text_rect(&tr, has_dot, show_close, m);
    slot.w - text.width()
}

/// Width of each tab: the full name as measured by `text_w` (display text
/// includes the "•" modified prefix) plus the padding, the dot and the close
/// box. Never an estimate of the text: a name is not cut while there is room.
/// `text_w` measures with the font of `m` (`m.font_height`).
pub fn tab_widths(tabs: &[Tab], text_w: &dyn Fn(&str) -> i32, m: &StripMetrics) -> Vec<i32> {
    let show_close = tabs.len() > 1;
    tabs.iter()
        .map(|t| text_w(&t.display_text()).max(0) + m.text_slack + tab_chrome_w(tab_has_dot(t), show_close, m))
        .collect()
}

/// A tab shows a color dot when its color name resolves in the theme.
pub fn tab_has_dot(t: &Tab) -> bool {
    t.color.as_deref().and_then(crate::theme::get_tab_color).is_some()
}

#[derive(Debug, PartialEq, Eq)]
pub struct TabLayout {
    /// Drawn tabs: (tab index, slot), left to right.
    pub slots: Vec<(usize, Slot)>,
    /// Tabs listed in the "…" menu, ascending.
    pub hidden: Vec<usize>,
    /// x of the "…" button when some tabs are hidden.
    pub overflow_x: Option<i32>,
    pub plus_x: i32,
    /// The active tab was narrowed to fit (drawn with an ellipsis).
    pub truncated_active: bool,
    /// The geometry the layout was computed with (hit-tests use its sizes).
    pub metrics: StripMetrics,
}

impl TabLayout {
    /// No tab drawn, "+" at the left edge (nothing could be laid out).
    pub fn empty(m: StripMetrics) -> Self {
        TabLayout { slots: Vec::new(), hidden: Vec::new(), overflow_x: None, plus_x: 0, truncated_active: false, metrics: m }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TabLayoutError {
    ActiveOutOfRange { active: usize, len: usize },
}

/// Lay out the tabs in `[0, right_limit)` followed by "…" (if needed) and "+".
///
/// Names are never cut to make room: every tab keeps the width of its full
/// name; when they do not all fit, the drop-down button sits at the right
/// end of the strip and lists the tabs.
///
/// Rules: no drawn tab crosses the room left for the buttons; the active
/// tab is always drawn (swapped into the last visible position when it
/// would be hidden, narrowed with an ellipsis when it is wider than the
/// room — decision e); below `min_slot_w` of room no tab is drawn, only
/// "…" and "+". Every non-drawn tab is in `hidden`.
pub fn compute_tab_layout(
    widths: &[i32],
    right_limit: i32,
    active: usize,
    m: &StripMetrics,
) -> Result<TabLayout, TabLayoutError> {
    let len = widths.len();
    if len == 0 {
        return Ok(TabLayout::empty(*m));
    }
    if active >= len {
        return Err(TabLayoutError::ActiveOutOfRange { active, len });
    }
    let widths: Vec<i32> = widths.iter().map(|w| (*w).max(0)).collect();
    let limit = right_limit.max(0);

    // Everything fits next to "+": no overflow button.
    if widths.iter().sum::<i32>() + m.plus_btn_w <= limit {
        let mut x = 0;
        let slots = widths.iter().enumerate().map(|(i, &w)| { let s = (i, Slot { x, w }); x += w; s }).collect();
        return Ok(TabLayout { slots, hidden: Vec::new(), overflow_x: None, plus_x: x, truncated_active: false, metrics: *m });
    }

    // A single tab too wide: narrow it, still no overflow button.
    let solo_room = limit - m.plus_btn_w;
    if len == 1 && solo_room >= m.min_slot_w {
        return Ok(TabLayout {
            slots: vec![(0, Slot { x: 0, w: solo_room })],
            hidden: Vec::new(),
            overflow_x: None,
            plus_x: solo_room,
            truncated_active: true,
            metrics: *m,
        });
    }

    // Overflow: tabs share the room left of "…" and "+".
    let room = limit - m.plus_btn_w - m.overflow_btn_w - m.overflow_right_inset;
    let mut visible: Vec<usize> = Vec::new();
    let mut used = 0;
    if room >= m.min_slot_w {
        for (i, &w) in widths.iter().enumerate() {
            if used + w > room {
                break;
            }
            visible.push(i);
            used += w;
        }
        if !visible.contains(&active) {
            // Make room for the active tab at the end.
            while used + widths[active] > room {
                match visible.pop() {
                    Some(i) => used -= widths[i],
                    None => break,
                }
            }
            visible.push(active);
        }
    }

    let mut slots = Vec::with_capacity(visible.len());
    let mut x = 0;
    let mut truncated_active = false;
    for &i in &visible {
        let mut w = widths[i];
        if x + w > room {
            // Only the active tab can reach here (alone, wider than room).
            w = room - x;
            truncated_active = true;
        }
        slots.push((i, Slot { x, w }));
        x += w;
    }
    let hidden: Vec<usize> = (0..len).filter(|i| !visible.contains(i)).collect();
    // "+" follows the last tab; the drop-down button is right-aligned.
    let overflow_x = (limit - m.overflow_right_inset - m.overflow_btn_w)
        .max(x + m.plus_btn_w)
        .min((limit - m.overflow_btn_w).max(0));
    Ok(TabLayout { slots, hidden, overflow_x: Some(overflow_x), plus_x: x, truncated_active, metrics: *m })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DPIS: [u32; 4] = [96, 120, 144, 192];

    fn base() -> StripMetrics {
        StripMetrics::base()
    }

    fn layout(widths: &[i32], limit: i32, active: usize) -> TabLayout {
        compute_tab_layout(widths, limit, active, &base()).unwrap()
    }

    fn slot(l: &TabLayout, idx: usize) -> Option<Slot> {
        l.slots.iter().find(|(i, _)| *i == idx).map(|(_, s)| *s)
    }

    fn assert_non_negative(l: &TabLayout) {
        for (_, s) in &l.slots {
            assert!(s.x >= 0 && s.w >= 0, "{:?}", s);
        }
        assert!(l.overflow_x.map_or(true, |x| x >= 0));
        assert!(l.plus_x >= 0);
    }

    #[test]
    fn drag_target_rules() {
        // three tabs of 100 px: [0,100) [100,200) [200,300)
        let l = layout(&[100, 100, 100], 1000, 0);
        assert_eq!(drag_target(&l, 50, 250, 0), Some(2));
        assert_eq!(drag_target(&l, 250, 50, 2), Some(0));
        // below the threshold: a plain click, not a drag
        assert_eq!(drag_target(&l, 98, 98 + DRAG_THRESHOLD - 1, 0), None);
        assert_eq!(drag_target(&l, 98, 98 + DRAG_THRESHOLD, 0), Some(1));
        // released on the dragged tab itself, or past the tabs ("+")
        assert_eq!(drag_target(&l, 10, 90, 0), None);
        assert_eq!(drag_target(&l, 10, 310, 0), None);
    }

    #[test]
    fn drop_mark_is_on_the_landing_edge() {
        let s = Slot { x: 100, w: 80 };
        assert_eq!(drop_edge_x(s, 0, 1), 180); // moving right: after the target
        assert_eq!(drop_edge_x(s, 3, 1), 100); // moving left: before the target
    }

    #[test]
    fn toolbar_slots_matches_layout_controls() {
        use ToolbarBtn::*;
        let s = toolbar_slots(900, &[Lock, Attach, Totp, Vault, Prompts], &base());
        assert_eq!(
            s,
            vec![
                (Lock, Slot { x: 864, w: 32 }),
                (Attach, Slot { x: 809, w: 50 }),
                (Totp, Slot { x: 754, w: 50 }),
                (Vault, Slot { x: 699, w: 50 }),
                (Prompts, Slot { x: 634, w: 60 }),
            ]
        );
    }

    // Issue 058: Prompts is the left-most button, left of Vault.
    #[test]
    fn prompts_button_sits_left_of_vault() {
        use ToolbarBtn::*;
        assert_eq!(toolbar_buttons(), vec![Lock, Attach, Totp, Vault, Prompts]);
        assert_eq!(tabs_right_limit(900, &toolbar_buttons(), &base()), 634 - TOOLBAR_GAP);
    }

    #[test]
    fn right_limit_is_left_of_toolbar() {
        use ToolbarBtn::*;
        assert_eq!(tabs_right_limit(900, &[Lock, Attach, Totp, Vault], &base()), 699 - TOOLBAR_GAP);
        assert_eq!(tabs_right_limit(900, &[], &base()), 900);
    }

    #[test]
    fn hit_test_regions() {
        let l = layout(&[100; 10], 500, 8);
        let (last_idx, last) = *l.slots.last().unwrap();
        assert_eq!(hit_test(&l, last.x + 1), TabHit::Tab { index: last_idx, slot: last });
        assert_eq!(hit_test(&l, l.overflow_x.unwrap() + 1), TabHit::Overflow);
        assert_eq!(hit_test(&l, l.plus_x + 1), TabHit::Plus);
        assert_eq!(hit_test(&l, l.plus_x + PLUS_BTN_W + 5), TabHit::Nothing);
        // A right click on "…" must not resolve to a hidden tab.
        assert!(!matches!(hit_test(&l, l.overflow_x.unwrap()), TabHit::Tab { .. }));
    }

    #[test]
    fn no_visible_tab_crosses_limit() {
        let l = layout(&[100; 10], 500, 0);
        for (_, s) in &l.slots {
            assert!(s.x + s.w <= 500 - PLUS_BTN_W - OVERFLOW_BTN_W, "{:?}", s);
        }
        assert!(l.plus_x + PLUS_BTN_W <= 500);
    }

    #[test]
    fn last_tab_overflow_detected() {
        let l = layout(&[100, 100, 400], 270, 0);
        assert_eq!(l.hidden, vec![2]);
        assert!(l.overflow_x.is_some());
    }

    #[test]
    fn active_hidden_swapped_in() {
        let l = layout(&[100; 10], 500, 8);
        assert_eq!(l.slots.last().map(|(i, _)| *i), Some(8));
        assert!(!l.hidden.contains(&8));
        for (_, s) in &l.slots {
            assert!(s.x + s.w <= 500 - PLUS_BTN_W - OVERFLOW_BTN_W);
        }
    }

    #[test]
    fn hidden_lists_every_masked_tab() {
        let l = layout(&[100; 10], 500, 8);
        let mut all: Vec<usize> = l.slots.iter().map(|(i, _)| *i).chain(l.hidden.iter().copied()).collect();
        all.sort();
        assert_eq!(all, (0..10).collect::<Vec<_>>());
        let mut h = l.hidden.clone();
        h.dedup();
        assert_eq!(h, l.hidden);
    }

    #[test]
    fn all_fit() {
        let l = layout(&[100, 100], 500, 1);
        assert_eq!(l.hidden, Vec::<usize>::new());
        assert_eq!(l.overflow_x, None);
        assert_eq!(l.plus_x, 200);
        assert_eq!(slot(&l, 1), Some(Slot { x: 100, w: 100 }));
    }

    #[test]
    fn active_wider_than_area_is_truncated() {
        let l = layout(&[600], 300, 0);
        assert_eq!(slot(&l, 0), Some(Slot { x: 0, w: 300 - PLUS_BTN_W }));
        assert!(l.truncated_active);
        assert_eq!(l.overflow_x, None);
    }

    #[test]
    fn active_truncated_next_to_overflow() {
        let l = layout(&[100, 600], 300, 1);
        assert_eq!(l.slots, vec![(1, Slot { x: 0, w: 300 - PLUS_BTN_W - OVERFLOW_BTN_W - OVERFLOW_RIGHT_INSET })]);
        assert_eq!(l.hidden, vec![0]);
        assert!(l.truncated_active);
    }

    #[test]
    fn names_are_never_narrowed_to_make_room() {
        // 3 x 200 + "+" does not fit in 500: nobody is narrowed, the
        // drop-down button appears at the right end.
        let l = layout(&[200, 200, 200], 500, 1);
        for (_, s) in &l.slots {
            assert_eq!(s.w, 200);
        }
        assert_eq!(l.hidden, vec![2]);
        assert_eq!(l.overflow_x, Some(500 - OVERFLOW_RIGHT_INSET - OVERFLOW_BTN_W));
        assert!(!l.truncated_active);
    }

    #[test]
    fn dropdown_is_right_aligned_and_plus_follows_tabs() {
        let l = layout(&[100; 10], 500, 0);
        let last = l.slots.last().unwrap().1;
        assert_eq!(l.plus_x, last.x + last.w);
        assert_eq!(l.overflow_x, Some(500 - OVERFLOW_RIGHT_INSET - OVERFLOW_BTN_W));
        assert!(l.plus_x + PLUS_BTN_W <= l.overflow_x.unwrap());
    }

    #[test]
    fn full_width_tabs_when_everything_fits() {
        let l = layout(&[300, 120], 600, 0);
        assert_eq!(l.overflow_x, None);
        assert_eq!(slot(&l, 0).unwrap().w, 300);
        assert_eq!(slot(&l, 1).unwrap().w, 120);
    }

    #[test]
    fn tab_width_follows_measured_text() {
        let tabs = vec![Tab::new("Short"), Tab::new("A much longer tab name")];
        let w = tab_widths(&tabs, &|t| t.chars().count() as i32 * 8, &base());
        assert_eq!(w[1] - w[0], (22 - 5) * 8);
        assert_eq!(w[0], 5 * 8 + TEXT_SLACK + tab_chrome_w(false, true, &base()));
    }

    #[test]
    fn chrome_reserves_dot_and_close() {
        let m = base();
        assert!(tab_chrome_w(true, true, &m) > tab_chrome_w(false, true, &m));
        assert!(tab_chrome_w(false, true, &m) > tab_chrome_w(false, false, &m));
    }

    #[test]
    fn controls_never_leave_the_room_for_tiny_limits() {
        for limit in [0, 1, 36, 67] {
            let l = layout(&[100, 100], limit, 0);
            if let Some(ox) = l.overflow_x {
                assert!(ox + OVERFLOW_BTN_W <= limit.max(OVERFLOW_BTN_W), "limit {limit}: {ox}");
            }
            assert!(l.plus_x + PLUS_BTN_W <= limit.max(PLUS_BTN_W), "limit {limit}: plus {}", l.plus_x);
        }
    }

    #[test]
    fn tiny_area_degrades() {
        let l = layout(&[200], 50, 0);
        assert!(l.slots.is_empty());
        assert_eq!(l.hidden, vec![0]);
        assert_non_negative(&l);
    }

    #[test]
    fn negative_limit() {
        let l = layout(&[100, 100], -100, 0);
        assert!(l.slots.is_empty());
        assert_non_negative(&l);
    }

    #[test]
    fn empty_widths() {
        let l = layout(&[], 500, 0);
        assert!(l.slots.is_empty());
        assert_eq!(l.plus_x, 0);
    }

    #[test]
    fn active_out_of_range() {
        assert_eq!(
            compute_tab_layout(&[100, 100], 500, 5, &base()),
            Err(TabLayoutError::ActiveOutOfRange { active: 5, len: 2 })
        );
    }

    /// Fixed-pitch stand-in for the GDI measurement.
    fn mw(t: &str) -> i32 {
        t.chars().count() as i32 * 8
    }

    #[test]
    fn bullet_prefix_counted() {
        let mut t = Tab::new("nom");
        let clean = tab_widths(std::slice::from_ref(&t), &mw, &base())[0];
        t.is_modified = true;
        let modified = tab_widths(std::slice::from_ref(&t), &mw, &base())[0];
        assert_eq!(modified, mw("\u{2022} nom") + TEXT_SLACK + tab_chrome_w(false, false, &base()));
        assert!(modified >= clean);
    }

    #[test]
    fn tab_rect_keeps_gap_and_sits_on_bottom() {
        let m = base();
        let r = tab_rect(Slot { x: 100, w: 120 }, TAB_STRIP_H, &m);
        assert_eq!((r.left, r.right), (102, 218));
        assert_eq!((r.top, r.bottom), (TAB_TOP_INSET, TAB_STRIP_H));
        // Two adjacent slots leave exactly TAB_GAP between their tabs.
        let n = tab_rect(Slot { x: 220, w: 100 }, TAB_STRIP_H, &m);
        assert_eq!(n.left - r.right, TAB_GAP);
    }

    #[test]
    fn close_and_dot_are_inside_the_tab_and_centered() {
        let m = base();
        let t = tab_rect(Slot { x: 0, w: 80 }, TAB_STRIP_H, &m);
        let c = close_rect(&t, &m);
        assert_eq!((c.width(), c.height()), (CLOSE_SIZE, CLOSE_SIZE));
        assert!(c.left >= t.left && c.right <= t.right && c.top >= t.top && c.bottom <= t.bottom);
        assert_eq!(c.top - t.top, t.bottom - c.bottom);
        let d = dot_rect(&t, &m);
        assert_eq!((d.width(), d.height()), (DOT_SIZE, DOT_SIZE));
        assert_eq!(d.left - t.left, TAB_PAD_X);
        assert_eq!(d.top - t.top, t.bottom - d.bottom);
    }

    #[test]
    fn text_rect_follows_dot_and_close() {
        let m = base();
        let t = tab_rect(Slot { x: 0, w: 200 }, TAB_STRIP_H, &m);
        let plain = text_rect(&t, false, false, &m);
        assert_eq!((plain.left, plain.right), (t.left + TAB_PAD_X, t.right - TAB_PAD_X));
        let dot = text_rect(&t, true, true, &m);
        assert_eq!(dot.left, t.left + TAB_PAD_X + DOT_SIZE + DOT_GAP);
        assert!(dot.right <= close_rect(&t, &m).left);
        // Tiny tab: never inverted.
        let tiny = tab_rect(Slot { x: 0, w: MIN_SLOT_W }, TAB_STRIP_H, &m);
        let r = text_rect(&tiny, true, true, &m);
        assert!(r.right >= r.left);
    }

    #[test]
    fn close_hit_matches_close_rect() {
        let m = base();
        let slot = Slot { x: 50, w: 120 };
        let c = close_rect(&tab_rect(slot, TAB_STRIP_H, &m), &m);
        assert!(close_hit(slot, TAB_STRIP_H, c.left, c.top, &m));
        assert!(close_hit(slot, TAB_STRIP_H, c.right - 1, c.bottom - 1, &m));
        assert!(!close_hit(slot, TAB_STRIP_H, c.left - 1, c.top, &m));
        assert!(!close_hit(slot, TAB_STRIP_H, c.right, c.top, &m));
        assert!(!close_hit(slot, TAB_STRIP_H, c.left, c.top - 1, &m));
        assert!(!close_hit(slot, TAB_STRIP_H, c.left, c.bottom, &m));
    }

    #[test]
    fn colored_tab_reserves_room_for_dot() {
        let m = base();
        let mut t = Tab::new("nom");
        let plain = tab_widths(std::slice::from_ref(&t), &mw, &m)[0];
        t.color = Some("blue".to_string());
        assert!(tab_has_dot(&t));
        assert_eq!(tab_widths(std::slice::from_ref(&t), &mw, &m)[0], plain + DOT_SIZE + DOT_GAP);
        // Unknown color name: no dot, no reserved room.
        t.color = Some("no-such-color".to_string());
        assert!(!tab_has_dot(&t));
        assert_eq!(tab_widths(std::slice::from_ref(&t), &mw, &m)[0], plain);
    }

    // -----------------------------------------------------------------
    // DPI scaling (l08): the strip follows the DPI of the window.
    // -----------------------------------------------------------------

    /// GDI stand-in that scales with the font, like Segoe UI does.
    fn mw_at(dpi: u32) -> impl Fn(&str) -> i32 {
        move |t: &str| scale(t.chars().count() as i32 * 8, dpi)
    }

    #[test]
    fn metrics_at_96_dpi_are_the_historical_sizes() {
        let m = StripMetrics::for_dpi(96);
        assert_eq!(m.strip_h, TAB_STRIP_H);
        assert_eq!((m.tab_top_inset, m.tab_gap, m.tab_pad_x, m.tab_radius), (TAB_TOP_INSET, TAB_GAP, TAB_PAD_X, TAB_RADIUS));
        assert_eq!((m.accent_line_h, m.dot_size, m.dot_gap), (ACCENT_LINE_H, DOT_SIZE, DOT_GAP));
        assert_eq!((m.close_size, m.close_right_inset), (CLOSE_SIZE, CLOSE_RIGHT_INSET));
        assert_eq!((m.plus_btn_w, m.overflow_btn_w, m.overflow_right_inset), (PLUS_BTN_W, OVERFLOW_BTN_W, OVERFLOW_RIGHT_INSET));
        assert_eq!((m.min_slot_w, m.toolbar_gap, m.toolbar_btn_h), (MIN_SLOT_W, TOOLBAR_GAP, TOOLBAR_BTN_H));
        assert_eq!((m.drag_threshold, m.drag_mark_w, m.text_slack), (DRAG_THRESHOLD, DRAG_MARK_W, TEXT_SLACK));
        assert_eq!(m.font_height, -15);
        assert_eq!(m.toolbar_btn_y(), 6);
        assert_eq!(m.overflow_arrow(100, 36), [(111, 18), (121, 18), (116, 23)]);
    }

    #[test]
    fn strip_sizes_scale_at_125_150_and_200_percent() {
        for (dpi, strip_h, plus, overflow, font, btn_h) in
            [(120, 45, 35, 40, -19, 30), (144, 54, 42, 48, -23, 36), (192, 72, 56, 64, -30, 48)]
        {
            let m = StripMetrics::for_dpi(dpi);
            assert_eq!(m.strip_h, strip_h, "dpi {dpi}");
            assert_eq!(m.plus_btn_w, plus, "dpi {dpi}");
            assert_eq!(m.overflow_btn_w, overflow, "dpi {dpi}");
            assert_eq!(m.font_height, font, "dpi {dpi}");
            assert_eq!(m.toolbar_btn_h, btn_h, "dpi {dpi}");
            assert_eq!(m.tab_gap % 2, 0, "dpi {dpi}: the gap splits evenly between two slots");
            assert!(m.tab_pad_x > TAB_PAD_X && m.close_size > CLOSE_SIZE && m.dot_size > DOT_SIZE, "dpi {dpi}");
            assert!(m.accent_line_h >= ACCENT_LINE_H && m.tab_radius > TAB_RADIUS, "dpi {dpi}");
            assert!(m.drag_threshold >= DRAG_THRESHOLD, "dpi {dpi}");
        }
    }

    #[test]
    fn toolbar_scales_and_its_buttons_never_overlap() {
        for dpi in DPIS {
            let m = StripMetrics::for_dpi(dpi);
            let client_w = 1800;
            let slots = toolbar_slots(client_w, &toolbar_buttons(), &m);
            // Right-most button ends inside the window, each one left of the previous.
            assert!(slots[0].1.x + slots[0].1.w <= client_w, "dpi {dpi}");
            for pair in slots.windows(2) {
                let (right, left) = (pair[0].1, pair[1].1);
                assert!(left.x + left.w <= right.x, "dpi {dpi}: {left:?} overlaps {right:?}");
            }
            for (b, s) in &slots {
                let (_, w96) = toolbar_metrics(*b);
                assert_eq!(s.w, scale(w96, dpi), "dpi {dpi}: {b:?}");
            }
            // Buttons inside the strip, vertically.
            assert!(m.toolbar_btn_y() >= 0 && m.toolbar_btn_y() + m.toolbar_btn_h <= m.strip_h, "dpi {dpi}");
            // The tabs stop left of the left-most button.
            let limit = tabs_right_limit(client_w, &toolbar_buttons(), &m);
            let leftmost = slots.iter().map(|(_, s)| s.x).min().unwrap();
            assert_eq!(limit, leftmost - m.toolbar_gap, "dpi {dpi}");
        }
    }

    /// Every rule of the layout, at one DPI, for one set of tabs.
    fn check_layout_rules(dpi: u32, names: &[&str], active: usize, client_w: i32) {
        let m = StripMetrics::for_dpi(dpi);
        let tabs: Vec<Tab> = names.iter().map(|n| Tab::new(n)).collect();
        let widths = tab_widths(&tabs, &mw_at(dpi), &m);
        let limit = tabs_right_limit(client_w, &toolbar_buttons(), &m);
        let l = compute_tab_layout(&widths, limit, active, &m).unwrap();
        let ctx = format!("dpi {dpi} client {client_w} tabs {} active {active}", names.len());
        assert_eq!(l.metrics, m, "{ctx}");
        let room = limit - m.plus_btn_w - m.overflow_btn_w - m.overflow_right_inset;
        let all_fit = widths.iter().sum::<i32>() + m.plus_btn_w <= limit;
        let solo = names.len() == 1 && limit - m.plus_btn_w >= m.min_slot_w;
        if !all_fit && !solo && room < m.min_slot_w {
            // Window too narrow for one tab: only the buttons (by design).
            assert!(l.slots.is_empty(), "{ctx}");
            return;
        }
        // No two drawn tabs overlap, none crosses the room of the buttons.
        for pair in l.slots.windows(2) {
            assert!(pair[0].1.x + pair[0].1.w <= pair[1].1.x, "{ctx}: {:?}", l.slots);
        }
        let tabs_end = l.slots.last().map_or(0, |(_, s)| s.x + s.w);
        assert!(tabs_end <= l.plus_x, "{ctx}: tabs run under \"+\"");
        // "+" and the drop-down stay inside the room left of the toolbar.
        if limit >= m.plus_btn_w {
            assert!(l.plus_x + m.plus_btn_w <= limit, "{ctx}: \"+\" crosses the toolbar");
        }
        if let Some(ox) = l.overflow_x {
            assert!(ox >= l.plus_x + m.plus_btn_w, "{ctx}: drop-down over \"+\"");
            assert!(ox + m.overflow_btn_w <= limit, "{ctx}: drop-down crosses the toolbar");
            assert_eq!(hit_test(&l, ox + m.overflow_btn_w / 2), TabHit::Overflow, "{ctx}");
        } else {
            assert!(l.hidden.is_empty(), "{ctx}: hidden tabs without a drop-down");
        }
        assert_eq!(hit_test(&l, l.plus_x + m.plus_btn_w / 2), TabHit::Plus, "{ctx}");
        // The active tab is always drawn, and whole whenever it fits the room.
        let (_, a) = *l.slots.iter().find(|(i, _)| *i == active).unwrap_or_else(|| panic!("{ctx}: active not drawn"));
        if widths[active] <= room || all_fit {
            assert_eq!(a.w, widths[active], "{ctx}: active tab cut");
            assert!(!l.truncated_active, "{ctx}");
        }
        // Its name fits its text area once painted.
        let tr = tab_rect(a, m.strip_h, &m);
        let text = text_rect(&tr, false, names.len() > 1, &m);
        if !l.truncated_active {
            assert!(text.width() >= mw_at(dpi)(&tabs[active].display_text()), "{ctx}: name clipped");
        }
        // Close box and text inside the tab, close box under the strip height.
        if names.len() > 1 {
            let c = close_rect(&tr, &m);
            assert!(c.left >= text.right && c.right <= tr.right && c.top >= tr.top && c.bottom <= tr.bottom, "{ctx}");
            assert!(close_hit(a, m.strip_h, (c.left + c.right) / 2, (c.top + c.bottom) / 2, &m), "{ctx}");
        }
    }

    #[test]
    fn layout_rules_hold_at_100_125_150_and_200_percent() {
        let many: Vec<String> = (1..=20).map(|i| format!("Note {i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        for dpi in DPIS {
            for client_w in [600, 900, 1400, 2600] {
                check_layout_rules(dpi, &["Note 1"], 0, client_w);
                check_layout_rules(dpi, &["Note 1", "Passwords", "Work"], 1, client_w);
                for active in [0, 7, 19] {
                    check_layout_rules(dpi, &many, active, client_w);
                }
            }
        }
    }

    #[test]
    fn tab_parts_scale_with_the_dpi() {
        for dpi in DPIS {
            let m = StripMetrics::for_dpi(dpi);
            let t = tab_rect(Slot { x: 0, w: scale(200, dpi) }, m.strip_h, &m);
            assert_eq!(t.top, scale(TAB_TOP_INSET, dpi), "dpi {dpi}");
            assert_eq!(t.bottom, m.strip_h, "dpi {dpi}");
            let c = close_rect(&t, &m);
            assert_eq!((c.width(), c.height()), (scale(CLOSE_SIZE, dpi), scale(CLOSE_SIZE, dpi)), "dpi {dpi}");
            assert_eq!(c.top - t.top, t.bottom - c.bottom, "dpi {dpi}: close box centred");
            let d = dot_rect(&t, &m);
            assert_eq!(d.width(), scale(DOT_SIZE, dpi), "dpi {dpi}");
            assert_eq!(d.left - t.left, scale(TAB_PAD_X, dpi), "dpi {dpi}");
            let dot_text = text_rect(&t, true, true, &m);
            assert!(dot_text.left >= d.right, "dpi {dpi}: name over the dot");
            // The chrome a tab adds around its name grows with the DPI
            // (each part rounds on its own: a few pixels of difference).
            let expected = tab_chrome_w(true, true, &base()) * dpi as i32 / 96;
            assert!((tab_chrome_w(true, true, &m) - expected).abs() <= 3, "dpi {dpi}: {} vs {expected}", tab_chrome_w(true, true, &m));
        }
    }

    #[test]
    fn drag_threshold_and_hit_widths_follow_the_dpi() {
        let m = StripMetrics::for_dpi(192);
        let l = compute_tab_layout(&[200, 200, 200], 2000, 0, &m).unwrap();
        // 4 px at 96 DPI is 8 px at 200 %: a 5 px wobble is still a click.
        assert_eq!(drag_target(&l, 100, 105, 0), None);
        assert_eq!(drag_target(&l, 195, 203, 0), Some(1));
        // "+" is 56 px wide at 200 %.
        assert_eq!(hit_test(&l, l.plus_x + 55), TabHit::Plus);
        assert_eq!(hit_test(&l, l.plus_x + 56), TabHit::Nothing);
    }

    #[test]
    fn a_short_move_across_a_tab_edge_is_a_drag_only_below_the_scaled_threshold() {
        // The same 5 px move from tab 0 into tab 1: below the 8 px threshold
        // at 200 %, past the 4 px threshold at 96 DPI.
        for (dpi, expected) in [(192, None), (96, Some(1))] {
            let m = StripMetrics::for_dpi(dpi);
            let l = compute_tab_layout(&[200, 200, 200], 2000, 0, &m).unwrap();
            let edge = l.slots[1].1.x;
            assert_eq!(hit_test(&l, edge - 2), TabHit::Tab { index: 0, slot: l.slots[0].1 }, "dpi {dpi}");
            assert_eq!(drag_target(&l, edge - 2, edge + 3, 0), expected, "dpi {dpi}");
        }
        // Exactly the threshold into tab 1 is a drag, one pixel less is not.
        for dpi in DPIS {
            let m = StripMetrics::for_dpi(dpi);
            let l = compute_tab_layout(&[200, 200, 200], 2000, 0, &m).unwrap();
            let edge = l.slots[1].1.x;
            let t = m.drag_threshold;
            assert_eq!(drag_target(&l, edge - 1, edge - 1 + t, 0), Some(1), "dpi {dpi}");
            assert_eq!(drag_target(&l, edge - 1, edge - 2 + t, 0), None, "dpi {dpi}");
        }
    }

    #[test]
    fn a_click_on_the_painted_close_box_closes_the_tab_at_every_dpi() {
        for dpi in DPIS {
            let m = StripMetrics::for_dpi(dpi);
            let l = compute_tab_layout(&[200, 200], 2000, 0, &m).unwrap();
            let slot = l.slots[0].1;
            // The box as tab_paint draws it: at the height of the strip.
            let c = close_rect(&tab_rect(slot, m.strip_h, &m), &m);
            let (cx, cy) = ((c.left + c.right) / 2, (c.top + c.bottom) / 2);
            assert!(click_closes(&l, slot, cx, cy, 2), "dpi {dpi}: centre of the drawn x");
            assert!(click_closes(&l, slot, c.left, c.bottom - 1, 2), "dpi {dpi}: bottom-left of the drawn x");
            assert!(!click_closes(&l, slot, cx, c.top - 1, 2), "dpi {dpi}: above the drawn x");
            assert!(!click_closes(&l, slot, cx, c.bottom, 2), "dpi {dpi}: below the drawn x");
            // A lone tab has no close box.
            assert!(!click_closes(&l, slot, cx, cy, 1), "dpi {dpi}: lone tab");
        }
    }

    #[test]
    fn drop_down_arrow_stays_inside_its_button_at_every_dpi() {
        for dpi in DPIS {
            let m = StripMetrics::for_dpi(dpi);
            let pts = m.overflow_arrow(100, m.strip_h);
            for (x, y) in pts {
                assert!(x > 100 && x < 100 + m.overflow_btn_w, "dpi {dpi}: x {x}");
                assert!(y > m.tab_top_inset && y < m.strip_h, "dpi {dpi}: y {y}");
            }
        }
    }
}
