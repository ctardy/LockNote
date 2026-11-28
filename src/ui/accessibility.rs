// Accessibility (Narrator and other screen readers) of the owner-drawn parts
// of the main window.
//
// The tab strip is one window that paints its tabs, its "+" and its "..."
// drop-down button itself, and the side panel grip is a bare window: without
// help a screen reader sees two nameless "client" areas. Each of them answers
// WM_GETOBJECT (OBJID_CLIENT) with a minimal MSAA `IAccessible` built from a
// snapshot (`Tree`) the window publishes: the tab strip after each paint
// (`tab_paint.rs`), the grip when it is asked. The toolbar buttons are real
// BUTTON windows and are named by their window text (the lock button gets
// one although it only draws a padlock).
//
// What a tab exposes: its name (the "modified" bullet left out), the "page
// tab" role, the "selectable" state and "selected" for the active tab, and a
// description with "modified" and its colour. A change of active tab sends
// EVENT_OBJECT_SELECTION; a rename sends EVENT_OBJECT_NAMECHANGE; tabs
// added, closed or moved send EVENT_OBJECT_REORDER. Never any note text:
// the snapshot holds names and colours only (not secrets, see tab_bar.rs).
//
// The snapshots live in a mutex-guarded registry keyed by window handle, so
// the COM object holds no reference to the editor. COM calls arrive on the
// UI thread (nwg::init runs CoInitialize): the registry lock is only held to
// copy or replace a snapshot, never while a window message is sent.

use std::sync::Mutex;

use crate::ui::tab_bar::Tab;
use crate::ui::tab_layout::{self as tl, PxRect, TabLayout};

// ---------------------------------------------------------------------------
// Pure model
// ---------------------------------------------------------------------------

/// MSAA role of a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The tab strip itself.
    TabList,
    Tab,
    Button,
    /// The "..." button that opens the list of the hidden tabs.
    DropDownButton,
    /// The side panel resize grip.
    Grip,
}

impl Role {
    /// ROLE_SYSTEM_* value.
    pub fn msaa(self) -> u32 {
        use windows::Win32::UI::Accessibility::{
            ROLE_SYSTEM_BUTTONDROPDOWN, ROLE_SYSTEM_GRIP, ROLE_SYSTEM_PAGETAB, ROLE_SYSTEM_PAGETABLIST,
            ROLE_SYSTEM_PUSHBUTTON,
        };
        match self {
            Role::TabList => ROLE_SYSTEM_PAGETABLIST,
            Role::Tab => ROLE_SYSTEM_PAGETAB,
            Role::Button => ROLE_SYSTEM_PUSHBUTTON,
            Role::DropDownButton => ROLE_SYSTEM_BUTTONDROPDOWN,
            Role::Grip => ROLE_SYSTEM_GRIP,
        }
    }
}

/// One child of an accessible window.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    /// Extra information read after the name ("modified, color Blue").
    pub description: String,
    pub role: Role,
    /// Tabs only: the active tab.
    pub selected: bool,
    /// Client rectangle; `None` when not drawn (a tab listed under "...").
    pub rect: Option<PxRect>,
    /// Name of the default action ("Switch", "Press"), empty for none.
    pub default_action: String,
    /// The click the default action stands for, in client coordinates.
    pub click: Option<(i32, i32)>,
}

impl Node {
    /// STATE_SYSTEM_* flags.
    pub fn msaa_state(&self) -> u32 {
        use windows::Win32::UI::Controls::STATE_SYSTEM_OFFSCREEN;
        use windows::Win32::UI::WindowsAndMessaging::{STATE_SYSTEM_SELECTABLE, STATE_SYSTEM_SELECTED};
        let mut s = 0;
        if self.role == Role::Tab {
            s |= STATE_SYSTEM_SELECTABLE;
            if self.selected {
                s |= STATE_SYSTEM_SELECTED;
            }
        }
        if self.rect.is_none() {
            s |= STATE_SYSTEM_OFFSCREEN.0;
        }
        s
    }
}

/// What an accessible window exposes: its own name and role, its children.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub name: String,
    pub role: Role,
    pub children: Vec<Node>,
}

impl Tree {
    /// MSAA child id (1-based) of the selected child.
    pub fn selected_child(&self) -> Option<i32> {
        self.children.iter().position(|n| n.selected).map(|i| i as i32 + 1)
    }

    /// The child of MSAA id `id` (1-based).
    pub fn child(&self, id: i32) -> Option<&Node> {
        if id < 1 {
            return None;
        }
        self.children.get(id as usize - 1)
    }

    /// The child whose rectangle holds the client point, as an MSAA id.
    pub fn child_at(&self, x: i32, y: i32) -> Option<i32> {
        self.children
            .iter()
            .position(|n| n.rect.is_some_and(|r| r.contains(x, y)))
            .map(|i| i as i32 + 1)
    }
}

/// Translated words of the tab strip (resolved by the window, in the UI
/// language of the moment).
#[derive(Clone, Debug, PartialEq)]
pub struct TabStripLabels {
    /// Name of the strip ("Tabs").
    pub strip: String,
    pub new_tab: String,
    pub more_tabs: String,
    /// Said after the name of a tab with unsaved changes ("modified").
    pub modified: String,
    /// "color {color}".
    pub color: String,
    /// Default action of a tab ("Switch").
    pub switch: String,
    /// Default action of a button ("Press").
    pub press: String,
}

fn centre(r: &PxRect) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

/// The tree of the tab strip: every tab in tab order (the hidden ones
/// without a rectangle), then "+", then "..." when shown. `color_label`
/// turns a colour name of the theme into its translated label.
pub fn tab_strip_tree(
    tabs: &[Tab],
    active: usize,
    layout: &TabLayout,
    strip_h: i32,
    labels: &TabStripLabels,
    color_label: &dyn Fn(&str) -> String,
) -> Tree {
    // The sizes the strip was laid out and painted with (its DPI).
    let m = &layout.metrics;
    let mut children = Vec::with_capacity(tabs.len() + 2);
    for (i, tab) in tabs.iter().enumerate() {
        let rect = layout.slots.iter().find(|(idx, _)| *idx == i).map(|(_, slot)| tl::tab_rect(*slot, strip_h, &layout.metrics));
        let mut extra = Vec::new();
        if tab.is_modified {
            extra.push(labels.modified.clone());
        }
        if tl::tab_has_dot(tab) {
            if let Some(color) = tab.color.as_deref() {
                extra.push(labels.color.replace("{color}", &color_label(color)));
            }
        }
        // A press left of the name, clear of the close box at the right end.
        let click = rect.map(|r| (r.left + m.tab_pad_x / 2, (r.top + r.bottom) / 2));
        children.push(Node {
            name: tab.name.clone(),
            description: extra.join(", "),
            role: Role::Tab,
            selected: i == active,
            rect,
            default_action: if rect.is_some() { labels.switch.clone() } else { String::new() },
            click,
        });
    }
    let plus = PxRect { left: layout.plus_x, top: m.tab_top_inset, right: layout.plus_x + m.plus_btn_w, bottom: strip_h };
    children.push(Node {
        name: labels.new_tab.clone(),
        description: String::new(),
        role: Role::Button,
        selected: false,
        rect: Some(plus),
        default_action: labels.press.clone(),
        click: Some(centre(&plus)),
    });
    if let Some(x) = layout.overflow_x {
        let more = PxRect { left: x, top: m.tab_top_inset, right: x + m.overflow_btn_w, bottom: strip_h };
        children.push(Node {
            name: labels.more_tabs.clone(),
            description: String::new(),
            role: Role::DropDownButton,
            selected: false,
            rect: Some(more),
            default_action: labels.press.clone(),
            click: Some(centre(&more)),
        });
    }
    Tree { name: labels.strip.clone(), role: Role::TabList, children }
}

/// The tree of the side panel grip: a named grip, no children.
pub fn grip_tree(name: &str) -> Tree {
    Tree { name: name.to_string(), role: Role::Grip, children: Vec::new() }
}

/// A WinEvent to send after a new snapshot: (event, MSAA child id).
pub type WinEvent = (u32, i32);

/// The WinEvents a screen reader needs when `new` replaces `old`. None for
/// the first snapshot (no client has seen the window yet).
pub fn events_between(old: Option<&Tree>, new: &Tree) -> Vec<WinEvent> {
    use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_REORDER, EVENT_OBJECT_SELECTION};
    let Some(old) = old else { return Vec::new() };
    let mut events = Vec::new();
    let same_shape = old.children.len() == new.children.len()
        && old.children.iter().zip(&new.children).all(|(a, b)| a.role == b.role);
    if !same_shape {
        events.push((EVENT_OBJECT_REORDER, 0));
    } else {
        for (i, (a, b)) in old.children.iter().zip(&new.children).enumerate() {
            if a.name != b.name {
                events.push((EVENT_OBJECT_NAMECHANGE, i as i32 + 1));
            }
        }
    }
    let old_sel = old.selected_child().and_then(|id| old.child(id).map(|n| (id, n.name.clone())));
    let new_sel = new.selected_child().and_then(|id| new.child(id).map(|n| (id, n.name.clone())));
    if let Some((id, _)) = new_sel.as_ref() {
        if old_sel != new_sel {
            events.push((EVENT_OBJECT_SELECTION, *id));
        }
    }
    events
}

// ---------------------------------------------------------------------------
// Registry of the published snapshots
// ---------------------------------------------------------------------------

static TREES: Mutex<Vec<(isize, Tree)>> = Mutex::new(Vec::new());

fn trees() -> std::sync::MutexGuard<'static, Vec<(isize, Tree)>> {
    TREES.lock().expect("accessibility registry lock poisoned")
}

/// Replace the snapshot of window `hwnd`; returns the WinEvents to send
/// (the lock is released before the caller sends them).
pub fn publish(hwnd: isize, tree: Tree) -> Vec<WinEvent> {
    let mut all = trees();
    match all.iter_mut().find(|(h, _)| *h == hwnd) {
        Some((_, slot)) => {
            if *slot == tree {
                return Vec::new();
            }
            let events = events_between(Some(slot), &tree);
            *slot = tree;
            events
        }
        None => {
            all.push((hwnd, tree));
            Vec::new()
        }
    }
}

/// A copy of the snapshot of `hwnd`.
pub fn tree_of(hwnd: isize) -> Option<Tree> {
    trees().iter().find(|(h, _)| *h == hwnd).map(|(_, t)| t.clone())
}

/// One `NotifyWinEvent` call: (event, object id, child id). The children
/// live in the client object (OBJID_CLIENT), the one `on_get_object`
/// answers, so Narrator looks for the child there.
pub fn notifications(events: Vec<WinEvent>) -> Vec<(u32, i32, i32)> {
    let client = windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT.0;
    events.into_iter().map(|(event, child)| (event, client, child)).collect()
}

/// Publish `tree` for `hwnd` and send the WinEvents it calls for.
pub fn publish_and_notify(hwnd: isize, tree: Tree) {
    for (event, object, child) in notifications(publish(hwnd, tree)) {
        unsafe {
            windows::Win32::UI::Accessibility::NotifyWinEvent(
                event,
                windows::Win32::Foundation::HWND(hwnd as *mut _),
                object,
                child,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// MSAA server
// ---------------------------------------------------------------------------

use windows::core::{implement, Interface, BSTR, GUID, PCWSTR};
use windows::Win32::Foundation::{DISP_E_MEMBERNOTFOUND, E_INVALIDARG, E_NOTIMPL, HWND, LPARAM, LRESULT, S_FALSE, WPARAM};
use windows::Win32::System::Com::{IDispatch, IDispatch_Impl, ITypeInfo, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{IAccessible, IAccessible_Impl};

use windows::Win32::Foundation::POINT;

/// The window calls of the MSAA object, behind a trait so that its guards
/// (hidden strip, disabled main window, point outside) are tested with a
/// fake; `LiveHost` makes the real calls.
pub trait WindowHost {
    /// IsWindowVisible: false on the lock screen (the strip is hidden).
    fn visible(&self) -> bool;
    /// IsWindowEnabled of the parent (the main window): false while a modal
    /// dialog is open.
    fn parent_enabled(&self) -> windows::core::Result<bool>;
    fn client_to_screen(&self, pt: POINT) -> windows::core::Result<POINT>;
    fn screen_to_client(&self, pt: POINT) -> windows::core::Result<POINT>;
    /// Whether a client point lies inside the window.
    fn client_contains(&self, pt: POINT) -> bool;
    /// PostMessageW to the parent.
    fn post_to_parent(&self, msg: u32, w: usize, l: isize) -> windows::core::Result<()>;
}

/// The real window calls of window `hwnd`.
pub struct LiveHost(pub isize);

impl LiveHost {
    fn hwnd(&self) -> HWND {
        HWND(self.0 as *mut _)
    }
    fn parent(&self) -> windows::core::Result<HWND> {
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(self.hwnd()) }
    }
}

impl WindowHost for LiveHost {
    fn visible(&self) -> bool {
        unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.hwnd()) }.as_bool()
    }
    fn parent_enabled(&self) -> windows::core::Result<bool> {
        let parent = self.parent()?;
        Ok(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(parent) }.as_bool())
    }
    fn client_to_screen(&self, mut pt: POINT) -> windows::core::Result<POINT> {
        if !unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd(), &mut pt) }.as_bool() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(pt)
    }
    fn screen_to_client(&self, mut pt: POINT) -> windows::core::Result<POINT> {
        if !unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(self.hwnd(), &mut pt) }.as_bool() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(pt)
    }
    fn client_contains(&self, pt: POINT) -> bool {
        let mut r = windows::Win32::Foundation::RECT::default();
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.hwnd(), &mut r) }.is_err() {
            eprintln!("WARN accessibility: GetClientRect failed hwnd={:#x}; point taken as outside", self.0);
            return false;
        }
        pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
    }
    fn post_to_parent(&self, msg: u32, w: usize, l: isize) -> windows::core::Result<()> {
        let parent = self.parent()?;
        unsafe { windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(parent), msg, WPARAM(w), LPARAM(l)) }
    }
}

/// What the window exposes now: the snapshot, without any child while the
/// window is hidden (the lock screen hides the strip: no tab name then).
pub fn exposed(mut tree: Tree, visible: bool) -> Tree {
    if !visible {
        tree.children.clear();
    }
    tree
}

/// The `IAccessible` of one window, answering from its published snapshot.
#[implement(IAccessible)]
pub struct WindowAccessible {
    hwnd: isize,
    /// The system's own client object of the window: parent, own location
    /// and state (visible, focusable...) come from it.
    standard: Option<IAccessible>,
    /// The window calls (`LiveHost`, a fake in the unit tests).
    host: Box<dyn WindowHost>,
}

impl WindowAccessible {
    pub fn new(hwnd: isize, standard: Option<IAccessible>, host: Box<dyn WindowHost>) -> Self {
        Self { hwnd, standard, host }
    }

    /// The snapshot as exposed now (see `exposed`).
    fn tree(&self) -> windows::core::Result<Tree> {
        let tree = tree_of(self.hwnd).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
        Ok(exposed(tree, self.host.visible()))
    }

    fn standard(&self) -> windows::core::Result<&IAccessible> {
        self.standard.as_ref().ok_or_else(|| windows::core::Error::from_hresult(DISP_E_MEMBERNOTFOUND))
    }
}

/// The child id a VARIANT holds (VT_I4).
fn child_id(v: &VARIANT) -> windows::core::Result<i32> {
    i32::try_from(v).map_err(|_| windows::core::Error::from_hresult(E_INVALIDARG))
}

fn self_variant() -> VARIANT {
    VARIANT::from(0i32)
}

fn not_found<T>() -> windows::core::Result<T> {
    Err(windows::core::Error::from_hresult(DISP_E_MEMBERNOTFOUND))
}

fn none<T>() -> windows::core::Result<T> {
    Err(windows::core::Error::from_hresult(S_FALSE))
}

impl IDispatch_Impl for WindowAccessible_Impl {
    fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _itinfo: u32, _lcid: u32) -> windows::core::Result<ITypeInfo> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
    fn GetIDsOfNames(&self, _riid: *const GUID, _names: *const PCWSTR, _cnames: u32, _lcid: u32, _dispid: *mut i32) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
    fn Invoke(
        &self,
        _dispid: i32,
        _riid: *const GUID,
        _lcid: u32,
        _flags: DISPATCH_FLAGS,
        _params: *const DISPPARAMS,
        _result: *mut VARIANT,
        _excep: *mut EXCEPINFO,
        _argerr: *mut u32,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
}

impl IAccessible_Impl for WindowAccessible_Impl {
    fn accParent(&self) -> windows::core::Result<IDispatch> {
        unsafe { self.standard()?.accParent() }
    }

    fn accChildCount(&self) -> windows::core::Result<i32> {
        Ok(self.tree()?.children.len() as i32)
    }

    fn get_accChild(&self, varchild: &VARIANT) -> windows::core::Result<IDispatch> {
        // The children are simple elements, not objects of their own.
        let id = child_id(varchild)?;
        if self.tree()?.child(id).is_some() { none() } else { Err(windows::core::Error::from_hresult(E_INVALIDARG)) }
    }

    fn get_accName(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        let id = child_id(varchild)?;
        let tree = self.tree()?;
        if id == 0 {
            return Ok(BSTR::from(tree.name.as_str()));
        }
        tree.child(id).map(|n| BSTR::from(n.name.as_str())).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))
    }

    fn get_accValue(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        not_found()
    }

    fn get_accDescription(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        let id = child_id(varchild)?;
        let tree = self.tree()?;
        if id == 0 {
            return none();
        }
        let node = tree.child(id).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
        if node.description.is_empty() { none() } else { Ok(BSTR::from(node.description.as_str())) }
    }

    fn get_accRole(&self, varchild: &VARIANT) -> windows::core::Result<VARIANT> {
        let id = child_id(varchild)?;
        let tree = self.tree()?;
        let role = if id == 0 {
            tree.role
        } else {
            tree.child(id).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?.role
        };
        Ok(VARIANT::from(role.msaa() as i32))
    }

    fn get_accState(&self, varchild: &VARIANT) -> windows::core::Result<VARIANT> {
        let id = child_id(varchild)?;
        let tree = self.tree()?;
        if id == 0 {
            return match self.standard.as_ref() {
                Some(std) => unsafe { std.get_accState(&self_variant()) },
                None => Ok(VARIANT::from(0i32)),
            };
        }
        let node = tree.child(id).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
        Ok(VARIANT::from(node.msaa_state() as i32))
    }

    fn get_accHelp(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        not_found()
    }

    fn get_accHelpTopic(&self, _helpfile: *mut BSTR, _varchild: &VARIANT) -> windows::core::Result<i32> {
        not_found()
    }

    fn get_accKeyboardShortcut(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        not_found()
    }

    fn accFocus(&self) -> windows::core::Result<VARIANT> {
        // Neither the strip nor the grip takes the keyboard focus.
        Ok(VARIANT::default())
    }

    fn accSelection(&self) -> windows::core::Result<VARIANT> {
        match self.tree()?.selected_child() {
            Some(id) => Ok(VARIANT::from(id)),
            None => Ok(VARIANT::default()),
        }
    }

    fn get_accDefaultAction(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        let id = child_id(varchild)?;
        let tree = self.tree()?;
        match tree.child(id) {
            Some(n) if !n.default_action.is_empty() => Ok(BSTR::from(n.default_action.as_str())),
            Some(_) => none(),
            None if id == 0 => none(),
            None => Err(windows::core::Error::from_hresult(E_INVALIDARG)),
        }
    }

    fn accSelect(&self, _flagsselect: i32, varchild: &VARIANT) -> windows::core::Result<()> {
        // Selecting a tab is switching to it.
        let id = child_id(varchild)?;
        match self.tree()?.child(id) {
            Some(n) if n.role == Role::Tab => self.accDoDefaultAction(varchild),
            _ => not_found(),
        }
    }

    fn accLocation(&self, pxleft: *mut i32, pytop: *mut i32, pcxwidth: *mut i32, pcyheight: *mut i32, varchild: &VARIANT) -> windows::core::Result<()> {
        let id = child_id(varchild)?;
        if id == 0 {
            return unsafe { self.standard()?.accLocation(pxleft, pytop, pcxwidth, pcyheight, &self_variant()) };
        }
        let tree = self.tree()?;
        let node = tree.child(id).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
        let Some(r) = node.rect else { return none() };
        let pt = self.host.client_to_screen(POINT { x: r.left, y: r.top })?;
        if pxleft.is_null() || pytop.is_null() || pcxwidth.is_null() || pcyheight.is_null() {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        unsafe {
            *pxleft = pt.x;
            *pytop = pt.y;
            *pcxwidth = r.width();
            *pcyheight = r.height();
        }
        Ok(())
    }

    fn accNavigate(&self, navdir: i32, varstart: &VARIANT) -> windows::core::Result<VARIANT> {
        use windows::Win32::UI::Accessibility::{
            NAVDIR_FIRSTCHILD, NAVDIR_LASTCHILD, NAVDIR_LEFT, NAVDIR_NEXT, NAVDIR_PREVIOUS, NAVDIR_RIGHT,
        };
        let start = child_id(varstart)?;
        let n = self.tree()?.children.len() as i32;
        let dir = navdir as u32;
        let target = match (start, dir) {
            (0, NAVDIR_FIRSTCHILD) if n > 0 => Some(1),
            (0, NAVDIR_LASTCHILD) if n > 0 => Some(n),
            (0, _) => return unsafe { self.standard()?.accNavigate(navdir, &self_variant()) },
            (s, NAVDIR_NEXT | NAVDIR_RIGHT) if s < n => Some(s + 1),
            (s, NAVDIR_PREVIOUS | NAVDIR_LEFT) if s > 1 => Some(s - 1),
            _ => None,
        };
        match target {
            Some(id) => Ok(VARIANT::from(id)),
            None => none(),
        }
    }

    fn accHitTest(&self, xleft: i32, ytop: i32) -> windows::core::Result<VARIANT> {
        let tree = self.tree()?;
        let pt = self.host.screen_to_client(POINT { x: xleft, y: ytop })?;
        // MSAA: VT_EMPTY for a point outside the object, the object itself
        // (CHILDID_SELF) for a point inside it but on no child.
        if !self.host.client_contains(pt) {
            return Ok(VARIANT::default());
        }
        Ok(VARIANT::from(tree.child_at(pt.x, pt.y).unwrap_or(0)))
    }

    fn accDoDefaultAction(&self, varchild: &VARIANT) -> windows::core::Result<()> {
        let id = child_id(varchild)?;
        let tree = self.tree()?;
        let node = tree.child(id).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
        let Some((x, y)) = node.click else { return not_found() };
        // A disabled main window (a modal dialog is open) takes no click;
        // neither does it take this one: posted messages would bypass it.
        may_act(self.host.parent_enabled()?, id)?;
        eprintln!("INFO accessibility: default action role={:?} child={id}", node.role);
        // The same messages as a click (tab_bar_wnd_proc): WM_APP+1 press,
        // then for a tab WM_APP+6 release at the same place (no drag).
        self.host.post_to_parent(WM_APP_TAB_PRESS, x as usize, y as isize)?;
        if node.role == Role::Tab {
            self.host.post_to_parent(WM_APP_TAB_RELEASE, x as usize, 0)?;
        }
        Ok(())
    }

    fn put_accName(&self, _varchild: &VARIANT, _szname: &BSTR) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }

    fn put_accValue(&self, _varchild: &VARIANT, _szvalue: &BSTR) -> windows::core::Result<()> {
        Err(windows::core::Error::from_hresult(E_NOTIMPL))
    }
}

/// The press and release a tab strip click posts to the main window
/// (tab_bar_wnd_proc: WM_APP+1, WM_APP+6).
const WM_APP_TAB_PRESS: u32 = 0x8001;
const WM_APP_TAB_RELEASE: u32 = 0x8006;

/// Whether the default action may run: never while the main window is
/// disabled (a modal dialog is open), refused with E_ACCESSDENIED (logged).
pub fn may_act(parent_enabled: bool, child: i32) -> windows::core::Result<()> {
    if parent_enabled {
        return Ok(());
    }
    eprintln!("WARN accessibility: default action refused child={child}: the main window is disabled (dialog open)");
    Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_ACCESSDENIED))
}

/// Whether WM_GETOBJECT asks for the client object (the object id is a
/// DWORD in lParam). Every other id (window, caret, scroll bars...) is left
/// to the system.
pub fn asks_for_client(lparam: LPARAM) -> bool {
    lparam.0 as i32 == windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT.0
}

/// WM_NCDESTROY of an accessible window: drop its snapshot (its handle may
/// be reused by another window).
pub fn forget(hwnd: isize) {
    trees().retain(|(h, _)| *h != hwnd);
}

/// WM_GETOBJECT of a window with a published snapshot: the client object.
/// `None` (the caller runs DefWindowProc) for other object ids, for a window
/// without a snapshot, or when the object cannot be handed out (logged).
pub fn on_get_object(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    use windows::Win32::UI::Accessibility::{CreateStdAccessibleObject, LresultFromObject};
    use windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;
    if !asks_for_client(lparam) {
        return None;
    }
    tree_of(hwnd.0 as isize)?;
    let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
    let standard = match unsafe { CreateStdAccessibleObject(hwnd, OBJID_CLIENT.0, &IAccessible::IID, &mut raw) } {
        Ok(()) if !raw.is_null() => Some(unsafe { <IAccessible as windows::core::Interface>::from_raw(raw) }),
        Ok(()) => None,
        Err(e) => {
            eprintln!("WARN accessibility: no standard client object hwnd={:#x} err={e}", hwnd.0 as isize);
            None
        }
    };
    let acc: IAccessible = WindowAccessible::new(hwnd.0 as isize, standard, Box::new(LiveHost(hwnd.0 as isize))).into();
    let r = unsafe { LresultFromObject(&IAccessible::IID, wparam, &acc) };
    if r.0 < 0 {
        eprintln!("WARN accessibility: LresultFromObject failed hwnd={:#x} hr={:#x}; default object used", hwnd.0 as isize, r.0);
        return None;
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Accessibility::{
        ROLE_SYSTEM_BUTTONDROPDOWN, ROLE_SYSTEM_GRIP, ROLE_SYSTEM_PAGETAB, ROLE_SYSTEM_PAGETABLIST, ROLE_SYSTEM_PUSHBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_REORDER, EVENT_OBJECT_SELECTION, STATE_SYSTEM_SELECTABLE, STATE_SYSTEM_SELECTED,
    };

    fn labels() -> TabStripLabels {
        TabStripLabels {
            strip: "Tabs".into(),
            new_tab: "New tab".into(),
            more_tabs: "More tabs".into(),
            modified: "modified".into(),
            color: "color {color}".into(),
            switch: "Switch".into(),
            press: "Press".into(),
        }
    }

    fn tab(name: &str, modified: bool, color: Option<&str>) -> Tab {
        let mut t = Tab::new(name);
        t.is_modified = modified;
        t.color = color.map(str::to_string);
        t.content = "SECRET NOTE TEXT".into();
        t
    }

    fn color_label(c: &str) -> String {
        format!("<{c}>")
    }

    /// Three tabs, the third hidden behind "...".
    fn three() -> (Vec<Tab>, TabLayout) {
        let tabs = vec![tab("Notes", false, None), tab("Work", true, Some("blue")), tab("Keys", false, Some("nope"))];
        let layout = TabLayout {
            slots: vec![(0, tl::Slot { x: 0, w: 100 }), (1, tl::Slot { x: 100, w: 120 })],
            hidden: vec![2],
            overflow_x: Some(400),
            plus_x: 220,
            truncated_active: false,
            metrics: tl::StripMetrics::for_dpi(96),
        };
        (tabs, layout)
    }

    #[test]
    fn every_tab_is_a_named_page_tab_and_the_active_one_is_selected() {
        let (tabs, layout) = three();
        let tree = tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label);
        assert_eq!(tree.name, "Tabs");
        assert_eq!(tree.role, Role::TabList);
        let names: Vec<&str> = tree.children.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Notes", "Work", "Keys", "New tab", "More tabs"]);
        for (i, n) in tree.children.iter().take(3).enumerate() {
            assert_eq!(n.role, Role::Tab);
            assert_eq!(n.selected, i == 1, "{}", n.name);
            assert!(n.msaa_state() & STATE_SYSTEM_SELECTABLE != 0);
            assert_eq!(n.msaa_state() & STATE_SYSTEM_SELECTED != 0, i == 1, "{}", n.name);
        }
        assert_eq!(tree.selected_child(), Some(2));
        assert_eq!(tree.children[3].role, Role::Button);
        assert_eq!(tree.children[4].role, Role::DropDownButton);
    }

    #[test]
    fn the_name_leaves_the_bullet_out_and_the_description_says_modified_and_the_colour() {
        let (tabs, layout) = three();
        let tree = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        assert_eq!(tree.children[1].name, "Work");
        assert_eq!(tree.children[1].description, "modified, color <blue>");
        assert_eq!(tree.children[0].description, "");
        // A colour name the theme does not know draws no dot: not announced.
        assert_eq!(tree.children[2].description, "");
    }

    #[test]
    fn the_tree_never_holds_note_text() {
        let (tabs, layout) = three();
        let tree = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        assert!(!format!("{tree:?}").contains("SECRET"));
    }

    #[test]
    fn a_hidden_tab_is_offscreen_without_location_or_action() {
        use windows::Win32::UI::Controls::STATE_SYSTEM_OFFSCREEN;
        let (tabs, layout) = three();
        let tree = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        let hidden = &tree.children[2];
        assert_eq!(hidden.rect, None);
        assert_eq!(hidden.click, None);
        assert!(hidden.msaa_state() & STATE_SYSTEM_OFFSCREEN.0 != 0);
        assert!(tree.children[0].msaa_state() & STATE_SYSTEM_OFFSCREEN.0 == 0);
    }

    #[test]
    fn rectangles_and_clicks_match_the_painted_strip() {
        let (tabs, layout) = three();
        let tree = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        for (i, slot) in [(0usize, tl::Slot { x: 0, w: 100 }), (1, tl::Slot { x: 100, w: 120 })] {
            let n = &tree.children[i];
            assert_eq!(n.rect, Some(tl::tab_rect(slot, 36, &layout.metrics)));
            let (x, y) = n.click.expect("click");
            // The click lands on the tab, never on its close box.
            assert!(matches!(tl::hit_test(&layout, x), tl::TabHit::Tab { index, .. } if index == i));
            assert!(!tl::close_hit(slot, 36, x, y, &layout.metrics));
        }
        let (px, _) = tree.children[3].click.expect("plus");
        assert_eq!(tl::hit_test(&layout, px), tl::TabHit::Plus);
        let (ox, _) = tree.children[4].click.expect("more");
        assert_eq!(tl::hit_test(&layout, ox), tl::TabHit::Overflow);
        assert_eq!(tree.child_at(px, 20), Some(4));
        assert_eq!(tree.child_at(5, 1), None, "above the tabs: the strip itself");
    }

    /// At 150 % the tree uses the scaled sizes the strip was laid out and
    /// painted with (l08): rectangles, clicks and the "+" / "..." boxes.
    #[test]
    fn rectangles_and_clicks_follow_the_dpi_of_the_strip() {
        let m = tl::StripMetrics::for_dpi(144);
        let (tabs, mut layout) = three();
        layout.metrics = m;
        let tree = tab_strip_tree(&tabs, 0, &layout, m.strip_h, &labels(), &color_label);
        for (i, slot) in [(0usize, tl::Slot { x: 0, w: 100 }), (1, tl::Slot { x: 100, w: 120 })] {
            let n = &tree.children[i];
            assert_eq!(n.rect, Some(tl::tab_rect(slot, m.strip_h, &m)));
            let (x, y) = n.click.expect("click");
            assert!(!tl::close_hit(slot, m.strip_h, x, y, &m), "the click misses the scaled close box");
        }
        let plus = tree.children[3].rect.expect("plus");
        assert_eq!((plus.top, plus.right - plus.left, plus.bottom), (m.tab_top_inset, m.plus_btn_w, m.strip_h));
        let more = tree.children[4].rect.expect("more");
        assert_eq!(more.right - more.left, m.overflow_btn_w);
        assert_ne!(m.plus_btn_w, tl::PLUS_BTN_W, "150 % really scales");
    }

    #[test]
    fn no_drop_down_node_when_every_tab_fits() {
        let tabs = vec![tab("A", false, None)];
        let layout = TabLayout { slots: vec![(0, tl::Slot { x: 0, w: 80 })], hidden: vec![], overflow_x: None, plus_x: 80, truncated_active: false, metrics: tl::StripMetrics::for_dpi(96) };
        let tree = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        assert_eq!(tree.children.len(), 2);
        assert_eq!(tree.children[1].role, Role::Button);
    }

    #[test]
    fn roles_are_the_msaa_ones() {
        assert_eq!(Role::TabList.msaa(), ROLE_SYSTEM_PAGETABLIST);
        assert_eq!(Role::Tab.msaa(), ROLE_SYSTEM_PAGETAB);
        assert_eq!(Role::Button.msaa(), ROLE_SYSTEM_PUSHBUTTON);
        assert_eq!(Role::DropDownButton.msaa(), ROLE_SYSTEM_BUTTONDROPDOWN);
        assert_eq!(Role::Grip.msaa(), ROLE_SYSTEM_GRIP);
        let g = grip_tree("Resize");
        assert_eq!((g.name.as_str(), g.role, g.children.len()), ("Resize", Role::Grip, 0));
    }

    #[test]
    fn switching_tab_announces_the_new_selection() {
        let (tabs, layout) = three();
        let a = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        let b = tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label);
        assert_eq!(events_between(None, &a), []);
        assert_eq!(events_between(Some(&a), &a), []);
        assert_eq!(events_between(Some(&a), &b), [(EVENT_OBJECT_SELECTION, 2)]);
    }

    #[test]
    fn rename_and_reorder_are_announced() {
        let (mut tabs, layout) = three();
        let a = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        tabs[1].name = "Job".into();
        let renamed = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        assert_eq!(events_between(Some(&a), &renamed), [(EVENT_OBJECT_NAMECHANGE, 2)]);
        // Renaming the active tab: name change and the selection re-read.
        let active_renamed = {
            let mut t = tabs.clone();
            t[0].name = "Diary".into();
            tab_strip_tree(&t, 0, &layout, 36, &labels(), &color_label)
        };
        assert_eq!(events_between(Some(&renamed), &active_renamed), [(EVENT_OBJECT_NAMECHANGE, 1), (EVENT_OBJECT_SELECTION, 1)]);
        tabs.push(tab("New", false, None));
        let added = tab_strip_tree(&tabs, 3, &layout, 36, &labels(), &color_label);
        assert_eq!(events_between(Some(&renamed), &added), [(EVENT_OBJECT_REORDER, 0), (EVENT_OBJECT_SELECTION, 4)]);
    }

    #[test]
    fn publishing_returns_events_only_after_the_first_snapshot() {
        let (tabs, layout) = three();
        let hwnd = 0x7A11_0001;
        let a = tab_strip_tree(&tabs, 0, &layout, 36, &labels(), &color_label);
        let b = tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label);
        assert_eq!(publish(hwnd, a.clone()), []);
        assert_eq!(publish(hwnd, a.clone()), []);
        assert_eq!(publish(hwnd, b.clone()), [(EVENT_OBJECT_SELECTION, 2)]);
        assert_eq!(tree_of(hwnd), Some(b));
        assert_eq!(tree_of(0x7A11_0002), None);
    }

    /// The COM object, called in-process like a screen reader would.
    #[test]
    fn the_msaa_object_answers_from_the_snapshot() {
        let (tabs, layout) = three();
        let hwnd = 0x7A11_0003;
        publish(hwnd, tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label));
        let acc: IAccessible = WindowAccessible::new(hwnd, None, Box::new(FakeHost::default())).into();
        unsafe {
            assert_eq!(acc.accChildCount().expect("count"), 5);
            assert_eq!(acc.get_accName(&VARIANT::from(0i32)).expect("strip name").to_string(), "Tabs");
            assert_eq!(acc.get_accName(&VARIANT::from(2i32)).expect("tab name").to_string(), "Work");
            assert_eq!(acc.get_accDescription(&VARIANT::from(2i32)).expect("desc").to_string(), "modified, color <blue>");
            let role = acc.get_accRole(&VARIANT::from(1i32)).expect("role");
            assert_eq!(i32::try_from(&role).expect("i4"), ROLE_SYSTEM_PAGETAB as i32);
            let role = acc.get_accRole(&VARIANT::from(0i32)).expect("role");
            assert_eq!(i32::try_from(&role).expect("i4"), ROLE_SYSTEM_PAGETABLIST as i32);
            let state = i32::try_from(&acc.get_accState(&VARIANT::from(2i32)).expect("state")).expect("i4") as u32;
            assert!(state & STATE_SYSTEM_SELECTED != 0);
            let state = i32::try_from(&acc.get_accState(&VARIANT::from(1i32)).expect("state")).expect("i4") as u32;
            assert!(state & STATE_SYSTEM_SELECTED == 0);
            assert_eq!(i32::try_from(&acc.accSelection().expect("selection")).expect("i4"), 2);
            assert_eq!(acc.get_accDefaultAction(&VARIANT::from(1i32)).expect("action").to_string(), "Switch");
            assert_eq!(acc.get_accDefaultAction(&VARIANT::from(4i32)).expect("action").to_string(), "Press");
            // Out-of-range child ids are refused, not answered with a guess.
            assert!(acc.get_accName(&VARIANT::from(6i32)).is_err());
            assert!(acc.get_accName(&VARIANT::from(-1i32)).is_err());
            // Navigation between the children.
            use windows::Win32::UI::Accessibility::{NAVDIR_FIRSTCHILD, NAVDIR_NEXT, NAVDIR_PREVIOUS};
            let first = acc.accNavigate(NAVDIR_FIRSTCHILD as i32, &VARIANT::from(0i32)).expect("first");
            assert_eq!(i32::try_from(&first).expect("i4"), 1);
            let next = acc.accNavigate(NAVDIR_NEXT as i32, &VARIANT::from(1i32)).expect("next");
            assert_eq!(i32::try_from(&next).expect("i4"), 2);
            let before_first = acc.accNavigate(NAVDIR_PREVIOUS as i32, &VARIANT::from(1i32)).expect("S_FALSE is a success");
            assert!(before_first.is_empty());
            // Location of a drawn tab (client coordinates without a window).
            let (mut l, mut t, mut w, mut h) = (0, 0, 0, 0);
            acc.accLocation(&mut l, &mut t, &mut w, &mut h, &VARIANT::from(2i32)).expect("location");
            let r = tl::tab_rect(tl::Slot { x: 100, w: 120 }, 36, &tl::StripMetrics::for_dpi(96));
            assert_eq!((l, t, w, h), (r.left, r.top, r.width(), r.height()));
            // Hit test.
            let hit = acc.accHitTest(r.left + 3, r.top + 3).expect("hit");
            assert_eq!(i32::try_from(&hit).expect("i4"), 2);
        }
    }

    /// Fake window calls: client = screen coordinates, a 1000x36 client
    /// area, and the posted messages recorded.
    #[derive(Clone)]
    struct FakeHost {
        visible: bool,
        parent_enabled: bool,
        posted: std::sync::Arc<Mutex<Vec<(u32, usize, isize)>>>,
    }

    impl Default for FakeHost {
        fn default() -> Self {
            Self { visible: true, parent_enabled: true, posted: Default::default() }
        }
    }

    impl WindowHost for FakeHost {
        fn visible(&self) -> bool {
            self.visible
        }
        fn parent_enabled(&self) -> windows::core::Result<bool> {
            Ok(self.parent_enabled)
        }
        fn client_to_screen(&self, pt: POINT) -> windows::core::Result<POINT> {
            Ok(pt)
        }
        fn screen_to_client(&self, pt: POINT) -> windows::core::Result<POINT> {
            Ok(pt)
        }
        fn client_contains(&self, pt: POINT) -> bool {
            (0..1000).contains(&pt.x) && (0..36).contains(&pt.y)
        }
        fn post_to_parent(&self, msg: u32, w: usize, l: isize) -> windows::core::Result<()> {
            self.posted.lock().expect("posted").push((msg, w, l));
            Ok(())
        }
    }

    fn object(hwnd: isize, host: &FakeHost) -> IAccessible {
        let (tabs, layout) = three();
        publish(hwnd, tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label));
        WindowAccessible::new(hwnd, None, Box::new(host.clone())).into()
    }

    /// The default action is a click on the main window: press then
    /// release for a tab, press only for a button.
    #[test]
    fn the_default_action_posts_the_click_of_the_node() {
        let host = FakeHost::default();
        let acc = object(0x7A11_0010, &host);
        let (x, y) = tree_of(0x7A11_0010).expect("snapshot").children[1].click.expect("click of the tab");
        unsafe { acc.accDoDefaultAction(&VARIANT::from(2i32)) }.expect("tab action");
        assert_eq!(*host.posted.lock().unwrap(), [(0x8001, x as usize, y as isize), (0x8006, x as usize, 0)]);
        host.posted.lock().unwrap().clear();
        unsafe { acc.accSelect(0, &VARIANT::from(2i32)) }.expect("select = switch");
        assert_eq!(host.posted.lock().unwrap().len(), 2);
        host.posted.lock().unwrap().clear();
        unsafe { acc.accDoDefaultAction(&VARIANT::from(4i32)) }.expect("+ pressed");
        assert_eq!(host.posted.lock().unwrap().len(), 1, "a button takes the press only");
    }

    /// While a modal dialog is open (main window disabled), neither the
    /// default action nor a selection posts anything.
    #[test]
    fn no_click_is_posted_while_a_dialog_is_open() {
        let host = FakeHost { parent_enabled: false, ..FakeHost::default() };
        let acc = object(0x7A11_0011, &host);
        for id in [1i32, 2, 4] {
            let e = unsafe { acc.accDoDefaultAction(&VARIANT::from(id)) }.expect_err("refused");
            assert_eq!(e.code(), windows::Win32::Foundation::E_ACCESSDENIED, "child {id}");
        }
        let e = unsafe { acc.accSelect(0, &VARIANT::from(2i32)) }.expect_err("refused");
        assert_eq!(e.code(), windows::Win32::Foundation::E_ACCESSDENIED);
        assert!(host.posted.lock().unwrap().is_empty());
        assert!(may_act(true, 1).is_ok());
        assert_eq!(may_act(false, 1).expect_err("refused").code(), windows::Win32::Foundation::E_ACCESSDENIED);
    }

    /// The lock screen hides the strip: no tab, no name, no action.
    #[test]
    fn a_hidden_strip_exposes_no_child() {
        let host = FakeHost { visible: false, ..FakeHost::default() };
        let acc = object(0x7A11_0012, &host);
        unsafe {
            assert_eq!(acc.accChildCount().expect("count"), 0);
            assert!(acc.get_accName(&VARIANT::from(2i32)).is_err());
            assert!(acc.accSelection().expect("selection").is_empty());
            assert!(acc.accDoDefaultAction(&VARIANT::from(2i32)).is_err());
            let r = tl::tab_rect(tl::Slot { x: 100, w: 120 }, 36, &tl::StripMetrics::for_dpi(96));
            let hit = acc.accHitTest(r.left + 3, r.top + 3).expect("hit");
            assert_eq!(i32::try_from(&hit).expect("i4"), 0, "the strip itself, no tab");
        }
        assert!(host.posted.lock().unwrap().is_empty());
        let (tabs, layout) = three();
        let tree = tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label);
        assert!(exposed(tree.clone(), false).children.is_empty());
        assert_eq!(exposed(tree.clone(), true), tree);
    }

    /// MSAA: a point outside the window is VT_EMPTY, not the strip.
    #[test]
    fn a_point_outside_the_strip_hits_nothing() {
        let acc = object(0x7A11_0013, &FakeHost::default());
        unsafe {
            assert!(acc.accHitTest(5, 500).expect("outside").is_empty());
            assert!(acc.accHitTest(-1, 5).expect("outside").is_empty());
            // Inside, on no child: the strip itself.
            let hit = acc.accHitTest(999, 1).expect("inside");
            assert_eq!(i32::try_from(&hit).expect("i4"), 0);
        }
    }

    #[test]
    fn only_the_client_object_is_answered() {
        use windows::Win32::UI::WindowsAndMessaging::{OBJID_CARET, OBJID_CLIENT, OBJID_VSCROLL, OBJID_WINDOW};
        assert!(asks_for_client(LPARAM(OBJID_CLIENT.0 as isize)));
        // The DWORD in lParam, sign-extended or not.
        assert!(asks_for_client(LPARAM(OBJID_CLIENT.0 as u32 as isize)));
        for id in [OBJID_WINDOW.0, OBJID_CARET.0, OBJID_VSCROLL.0, 1] {
            assert!(!asks_for_client(LPARAM(id as isize)), "{id}");
        }
    }

    #[test]
    fn a_destroyed_window_forgets_its_snapshot() {
        publish(0x7A11_0014, grip_tree("Resize"));
        forget(0x7A11_0014);
        assert_eq!(tree_of(0x7A11_0014), None);
        let grip = src("src/ui/editor/panel_grip.rs");
        let grip = grip.replace("\r\n", "\n");
        assert!(grip.contains("WM_NCDESTROY => {\n            crate::ui::accessibility::forget(hwnd.0 as isize);"));
        let tab_proc = tab_bar_proc();
        let at = tab_proc.find("0x0082 => {").expect("WM_NCDESTROY handled by the tab strip");
        assert!(tab_proc[at..].contains("crate::ui::accessibility::forget(hwnd.0 as isize);"));
    }

    fn tab_bar_proc() -> String {
        let build = src("src/ui/editor/build.rs").replace("\r\n", "\n");
        let proc_body = &build[build.find("unsafe extern \"system\" fn tab_bar_wnd_proc(").expect("tab bar proc")..];
        proc_body[..proc_body.find("let class_name").expect("end of proc")].to_string()
    }

    /// The real window answers through `LiveHost` and keeps the guards in
    /// `on_get_object`, `tree` and the default action.
    #[test]
    fn the_real_object_is_built_on_the_window_calls() {
        let s = src("src/ui/accessibility.rs").replace("\r\n", "\n");
        let body = &s[s.find("pub fn on_get_object(").expect("on_get_object")..];
        let body = &body[..body.find("\n}\n").expect("end")];
        assert!(body.contains("if !asks_for_client(lparam) {\n        return None;\n    }"), "{body}");
        assert!(body.contains("Box::new(LiveHost(hwnd.0 as isize))"));
        let tree = &s[s.find("    fn tree(&self)").expect("tree")..];
        assert!(tree[..tree.find("\n    }\n").expect("end")].contains("exposed(tree, self.host.visible())"));
        let act = &s[s.find("    fn accDoDefaultAction(").expect("action")..];
        let act = &act[..act.find("\n    }\n").expect("end")];
        let guard = act.find("may_act(self.host.parent_enabled()?, id)?;").expect("guard");
        assert!(guard < act.find("post_to_parent").expect("post"), "guard before any post");
    }

    #[test]
    fn a_window_without_snapshot_gets_the_default_object() {
        use windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;
        // No snapshot: DefWindowProc answers (the system's own object).
        assert!(on_get_object(HWND(0x7A11_0009 as *mut _), WPARAM(0), LPARAM(OBJID_CLIENT.0 as isize)).is_none());
        // Other object ids (window, caret, ...) are never answered here.
        publish(0x7A11_000A, grip_tree("Resize"));
        assert!(on_get_object(HWND(0x7A11_000A as *mut _), WPARAM(0), LPARAM(-1)).is_none());
    }

    /// A real window of the test process (never the application): two
    /// STATIC windows, a 1000x36 child strip in a tool popup placed off
    /// screen, answered through `on_get_object` and `LiveHost`.
    mod live {
        use super::*;
        use windows::core::w;
        use windows::Win32::Foundation::E_ACCESSDENIED;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Accessibility::ObjectFromLresult;
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, PeekMessageW, ShowWindow, MSG, OBJID_CARET, OBJID_CLIENT, OBJID_WINDOW,
            PM_REMOVE, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        };

        fn posted_clicks(parent: HWND) -> Vec<u32> {
            let mut out = Vec::new();
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, Some(parent), 0x8001, 0x8006, PM_REMOVE) }.as_bool() {
                out.push(msg.message);
            }
            out
        }

        #[test]
        fn live_the_strip_answers_only_its_client_object_and_keeps_its_guards() {
            let _live = crate::ui::editor::live_rich_edit::guard();
            let co = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            assert!(co.is_ok(), "CoInitializeEx: {co:?}");
            let parent = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP,
                    -20000, -20000, 1000, 36, None, None, None, None,
                )
            }
            .expect("parent window");
            let strip = unsafe {
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_CHILD, 0, 0, 1000, 36, Some(parent), None, None, None)
            }
            .expect("strip window");
            let h = strip.0 as isize;
            let (tabs, layout) = three();
            publish(h, tab_strip_tree(&tabs, 1, &layout, 36, &labels(), &color_label));
            // Window, caret...: the system's objects (DefWindowProc).
            for id in [OBJID_WINDOW.0, OBJID_CARET.0] {
                assert!(on_get_object(strip, WPARAM(0), LPARAM(id as isize)).is_none(), "object id {id}");
            }
            let r = on_get_object(strip, WPARAM(0), LPARAM(OBJID_CLIENT.0 as isize)).expect("client object");
            let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
            unsafe { ObjectFromLresult(r, &IAccessible::IID, WPARAM(0), &mut raw) }.expect("object from lresult");
            let acc = unsafe { IAccessible::from_raw(raw) };
            unsafe {
                // Hidden (the lock screen): no child.
                assert_eq!(acc.accChildCount().expect("count"), 0);
                let _ = ShowWindow(parent, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(strip, SW_SHOWNOACTIVATE);
                assert_eq!(acc.accChildCount().expect("count"), 5);
                assert_eq!(acc.get_accName(&VARIANT::from(2i32)).expect("name").to_string(), "Work");
                // A dialog is open: the main window is disabled, nothing posted.
                let _ = EnableWindow(parent, false);
                let e = acc.accDoDefaultAction(&VARIANT::from(2i32)).expect_err("refused");
                assert_eq!(e.code(), E_ACCESSDENIED);
                assert!(posted_clicks(parent).is_empty());
                let _ = EnableWindow(parent, true);
                acc.accDoDefaultAction(&VARIANT::from(2i32)).expect("switch");
                assert_eq!(posted_clicks(parent), [0x8001, 0x8006]);
                // A point of the screen outside the strip.
                assert!(acc.accHitTest(0, 0).expect("outside").is_empty());
            }
            drop(acc);
            forget(h);
            unsafe {
                let _ = DestroyWindow(strip);
                let _ = DestroyWindow(parent);
                CoUninitialize();
            }
        }
    }

    // ── Wiring of the real windows ──

    fn src(path: &str) -> String {
        crate::read_source(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
    }

    #[test]
    fn the_tab_strip_and_the_grip_answer_wm_getobject() {
        let build = src("src/ui/editor/build.rs");
        let proc_body = &build[build.find("unsafe extern \"system\" fn tab_bar_wnd_proc(").expect("tab bar proc")..];
        let proc_body = &proc_body[..proc_body.find("let class_name").expect("end of proc")];
        assert!(proc_body.contains("0x003D"), "WM_GETOBJECT handled by the tab strip");
        assert!(proc_body.contains("crate::ui::accessibility::on_get_object(hwnd, wparam, lparam)"));
        let grip = src("src/ui/editor/panel_grip.rs");
        let grip_proc = &grip[grip.find("fn grip_wnd_proc(").expect("grip proc")..grip.find("pub(super) fn create_panel_grip").expect("end")];
        assert!(grip_proc.contains("0x003D"), "WM_GETOBJECT handled by the grip");
        assert!(grip_proc.contains("accessibility::grip_tree(&crate::features::i18n::get(\"a11y.panel_grip\"))"));
        assert!(grip_proc.contains("crate::ui::accessibility::on_get_object(hwnd, wparam, lparam)"));
    }

    #[test]
    fn every_tab_strip_paint_publishes_its_snapshot() {
        let paint = src("src/ui/editor/tab_paint.rs");
        let body = &paint[paint.find("pub(super) fn paint_tab_bar(&self)").expect("paint")..];
        let publish = body.find("crate::ui::accessibility::publish_and_notify(tb_hwnd_val,").expect("snapshot published");
        let layout = body.find("self.current_tab_layout(w)").expect("layout");
        assert!(layout < publish, "published from the layout that was painted");
        assert!(body.contains("crate::ui::accessibility::tab_strip_tree(&tabs, active_idx, &layout, h,"));
        // The snapshot stays published: only WM_NCDESTROY forgets it.
        assert!(!paint.contains("accessibility::forget"), "the paint never drops its snapshot");
    }

    #[test]
    fn the_events_are_sent_for_the_client_object() {
        use windows::Win32::UI::WindowsAndMessaging::{EVENT_OBJECT_REORDER, EVENT_OBJECT_SELECTION, OBJID_CLIENT};
        let sent = notifications(vec![(EVENT_OBJECT_REORDER, 0), (EVENT_OBJECT_SELECTION, 2)]);
        assert_eq!(sent, vec![(EVENT_OBJECT_REORDER, OBJID_CLIENT.0, 0), (EVENT_OBJECT_SELECTION, OBJID_CLIENT.0, 2)]);
        assert!(notifications(Vec::new()).is_empty());
        // The real call sends exactly what `notifications` returns.
        let me = src("src/ui/accessibility.rs");
        let body = &me[me.find("pub fn publish_and_notify(").expect("publish_and_notify")..];
        let body = &body[..body.find("\n}\n").expect("end")];
        assert!(body.contains("for (event, object, child) in notifications(publish(hwnd, tree))"), "{body}");
        let call = &body[body.find("NotifyWinEvent(").expect("call")..];
        assert!(call.contains("event,") && call.contains("object,") && call.contains("child,"), "{call}");
        assert!(!call.contains("OBJID_"), "the object id comes from `notifications`: {call}");
    }

    #[test]
    fn the_lock_button_has_a_name() {
        let build = src("src/ui/editor/build.rs");
        let lock = &build[build.find("let mut toolbar_lock = nwg::Button::default();").expect("lock button")..];
        let lock = &lock[..lock.find(".build(&mut toolbar_lock)").expect("build")];
        assert!(lock.contains(".text(&t(\"a11y.lock_button\"))"), "{lock}");
    }
}
