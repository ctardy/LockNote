// QrCodeDialog — a QR code to scan with a phone (issue 031).
//
// The matrix comes from features::qr_export; this window only paints it:
// a frame filled white (the quiet zone included, whatever the theme: a
// scanner needs dark modules on light), then one black rectangle per run of
// dark modules, each module a whole number of pixels (sharp edges). The
// frame is scaled with the DPI by the shared dialog pass and the module size
// is computed from its real size at every paint.
//
// Only a Close button (Esc and Enter close too): no copy of the image and no
// PNG file in v1, the QR code holds a secret in plain text. The window is
// excluded from screen captures and shares (WDA_EXCLUDEFROMCAPTURE): the
// phone scans the screen itself. Registered by `apply_dialog_theme`, it is
// closed by the lock like every LockNote dialog. The matrix is dropped
// (wiped) before `show` returns.

use native_windows_gui as nwg;
use std::cell::RefCell;
use std::rc::Rc;

use crate::features::qr_export::{self, QrMatrix};

fn t(key: &str) -> String {
    crate::features::i18n::get(key).to_string()
}

/// Id of the paint handler on the QR frame.
const QR_PAINT_HANDLER_ID: usize = 0x40111;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_PAINT: u32 = 0x000F;

pub struct QrCodeDialog;

impl QrCodeDialog {
    /// Show `matrix` until the user closes the window (or a lock closes
    /// it). `caption` says what the code holds. `owner` is disabled while
    /// the dialog is open. `Err` when the window could not paint the code
    /// (nothing was shown).
    pub fn show(owner: Option<nwg::ControlHandle>, title: &str, caption: &str, matrix: QrMatrix) -> Result<(), String> {
        let mut window = Default::default();
        nwg::Window::builder()
            .size((400, 480))
            .position((300, 200))
            .title(title)
            .flags(nwg::WindowFlags::WINDOW | nwg::WindowFlags::VISIBLE)
            .build(&mut window)
            .map_err(|e| format!("window: {e}"))?;

        super::apply_dialog_theme(&window);
        exclude_from_capture(&window.handle);

        let mut font = Default::default();
        nwg::Font::builder()
            .family("Segoe UI")
            .size(16)
            .build(&mut font)
            .map_err(|e| format!("font: {e}"))?;

        let mut lbl_caption = Default::default();
        nwg::Label::builder()
            .text(caption)
            .parent(&window)
            .position((20, 12))
            .size((360, 44))
            .font(Some(&font))
            .build(&mut lbl_caption)
            .map_err(|e| format!("caption: {e}"))?;

        let mut frame = Default::default();
        nwg::Frame::builder()
            .parent(&window)
            .position((40, 64))
            .size((320, 320))
            .flags(nwg::FrameFlags::VISIBLE)
            .build(&mut frame)
            .map_err(|e| format!("frame: {e}"))?;

        let mut btn_close = Default::default();
        nwg::Button::builder()
            .text(&t("qr.close"))
            .parent(&window)
            .position((300, 400))
            .size((80, 30))
            .font(Some(&font))
            .build(&mut btn_close)
            .map_err(|e| format!("close button: {e}"))?;
        super::bind_enter_to_button(window.handle, btn_close.handle);

        let shared: Rc<RefCell<Option<QrMatrix>>> = Rc::new(RefCell::new(Some(matrix)));
        let painter = {
            let shared = shared.clone();
            nwg::bind_raw_event_handler(&frame.handle, QR_PAINT_HANDLER_ID, move |hwnd, msg, _wparam, _lparam| match msg {
                WM_ERASEBKGND => Some(1), // all painted in WM_PAINT
                WM_PAINT => {
                    paint(hwnd as isize, shared.borrow().as_ref());
                    Some(0)
                }
                _ => None,
            })
            .map_err(|e| format!("paint handler: {e}"))?
        };

        let window_handle = window.handle;
        let handler = nwg::full_bind_event_handler(&window_handle, move |evt, _evt_data, handle| {
            if ends_the_loop(&evt, handle == btn_close.handle) {
                nwg::stop_thread_dispatch();
            }
        });

        let owner_disabled = super::disable_owner(owner, true);
        nwg::dispatch_thread_events();
        drop(owner_disabled);
        nwg::unbind_event_handler(&handler);
        if let Err(e) = nwg::unbind_raw_event_handler(&painter) {
            eprintln!("WARN qr_code: paint handler not unbound err={e}");
        }
        // Wiped here, whatever still holds the Rc.
        let wiped = shared.borrow_mut().take();
        drop(wiped);
        Ok(())
    }
}

/// Whether an event of the window ends its loop: the Close button, or a
/// WM_CLOSE (the title bar's X, Esc through the dialog pass, and the lock,
/// which posts WM_CLOSE to every registered dialog). Without it a lock
/// would only hide the window and the loop would keep the matrix alive.
fn ends_the_loop(evt: &nwg::Event, on_close_button: bool) -> bool {
    match evt {
        nwg::Event::OnWindowClose => true,
        nwg::Event::OnButtonClick => on_close_button,
        _ => false,
    }
}

/// Keep the window out of screen captures and shares (Windows 10 2004+)
/// whatever the option "Hide LockNote from screenshots" says (the phone
/// scans the screen itself), through the one hook module
/// (`ui::capture_exclusion`). A refusal (older Windows) is logged; the
/// window still shows: the warning asked before opening it is the
/// protection.
fn exclude_from_capture(handle: &nwg::ControlHandle) {
    let Some(h) = handle.hwnd() else {
        eprintln!("WARN qr_code: no window handle, capture exclusion not applied");
        return;
    };
    if let Err(e) = crate::ui::capture_exclusion::exclude_always(windows::Win32::Foundation::HWND(h as *mut _), "qr code") {
        eprintln!("WARN qr_code: capture exclusion refused err={e}");
    }
}

/// White area, black dark modules. Nothing but white when the matrix is
/// gone or the area is too small (logged).
fn paint(hwnd: isize, matrix: Option<&QrMatrix>) {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, FillRect, GetStockObject, BLACK_BRUSH, HBRUSH, PAINTSTRUCT, WHITE_BRUSH};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let white = HBRUSH(GetStockObject(WHITE_BRUSH).0);
        let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);
        let mut area = RECT::default();
        if let Err(e) = GetClientRect(hwnd, &mut area) {
            eprintln!("ERROR qr_code: GetClientRect failed err={e:?}");
        } else {
            FillRect(hdc, &area, white);
            if let Some(m) = matrix {
                match qr_export::layout(area.right - area.left, area.bottom - area.top, m.width()) {
                    Some(l) => {
                        for (left, top, right, bottom) in qr_export::dark_rects(m, &l) {
                            FillRect(hdc, &RECT { left, top, right, bottom }, black);
                        }
                    }
                    None => eprintln!(
                        "ERROR qr_code: area too small w={} h={} modules={}",
                        area.right - area.left,
                        area.bottom - area.top,
                        m.width()
                    ),
                }
            }
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

#[cfg(test)]
mod tests {
    /// Wiring a test cannot see without showing a window on the user's
    /// screen: the dialog is registered (closed by the lock like every
    /// LockNote dialog), kept out of captures, paints through the pure
    /// layout, and drops the matrix once its loop ends.
    #[test]
    fn the_dialog_is_registered_excluded_from_capture_and_wipes_its_matrix() {
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/qr_code.rs"));
        let show = &src[src.find("pub fn show(").unwrap()..src.find("fn exclude_from_capture(").unwrap()];
        let theme = show.find("super::apply_dialog_theme(&window);").expect("registered");
        let capture = show.find("exclude_from_capture(&window.handle);").expect("capture exclusion");
        let frame = show.find("nwg::Frame::builder()").unwrap();
        assert!(theme < capture && capture < frame, "registered and excluded before the code is drawn");
        let dispatch = show.find("nwg::dispatch_thread_events();").unwrap();
        let wipe = show.find("let wiped = shared.borrow_mut().take();").expect("matrix taken");
        assert!(dispatch < wipe && show[wipe..].contains("drop(wiped);"));
        let paint = &src[src.find("fn paint(").unwrap()..];
        assert!(paint.contains("qr_export::layout(") && paint.contains("qr_export::dark_rects(m, &l)"));
        // Only a Close button in v1: no file, no clipboard.
        assert_eq!(show.matches("nwg::Button::builder()").count(), 1);
        assert!(!show.contains("clipboard") && !show.contains("File"));
    }

    /// A WM_CLOSE (the lock) and the Close button end the loop, nothing else.
    #[test]
    fn a_close_or_the_close_button_ends_the_loop() {
        use native_windows_gui as nwg;
        assert!(super::ends_the_loop(&nwg::Event::OnWindowClose, false));
        assert!(super::ends_the_loop(&nwg::Event::OnButtonClick, true));
        assert!(!super::ends_the_loop(&nwg::Event::OnButtonClick, false));
        assert!(!super::ends_the_loop(&nwg::Event::OnMouseMove, false));
        assert!(!super::ends_the_loop(&nwg::Event::OnResize, false));
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/qr_code.rs"));
        let show = &src[src.find("pub fn show(").unwrap()..src.find("fn ends_the_loop(").unwrap()];
        assert!(
            show.contains("if ends_the_loop(&evt, handle == btn_close.handle) {\n                nwg::stop_thread_dispatch();"),
            "{}",
            show
        );
        assert_eq!(show.matches("nwg::stop_thread_dispatch()").count(), 1);
    }

    /// The whole frame is painted white first (quiet zone and light
    /// modules, whatever the theme), then the dark modules in black.
    #[test]
    fn the_frame_is_white_under_the_dark_modules() {
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/qr_code.rs"));
        let paint = &src[src.find("fn paint(").unwrap()..src.find("#[cfg(test)]").unwrap()];
        assert!(paint.contains("let white = HBRUSH(GetStockObject(WHITE_BRUSH).0);"));
        assert!(paint.contains("let black = HBRUSH(GetStockObject(BLACK_BRUSH).0);"));
        let got_rect = paint.find("GetClientRect(hwnd, &mut area)").unwrap();
        let fill = paint.find("FillRect(hdc, &area, white);").expect("white fill");
        let dark = paint.find("FillRect(hdc, &RECT { left, top, right, bottom }, black);").expect("dark modules");
        assert!(got_rect < fill && fill < dark);
        assert_eq!(paint.matches("FillRect(").count(), 2);
    }

    /// The owner is disabled for the whole loop (no second QR window, no
    /// edit of the note behind it) and enabled again after.
    #[test]
    fn the_owner_is_disabled_while_the_code_is_shown() {
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/qr_code.rs"));
        let show = &src[src.find("pub fn show(").unwrap()..src.find("fn exclude_from_capture(").unwrap()];
        let disable = show.find("let owner_disabled = super::disable_owner(owner, true);").expect("owner disabled");
        let dispatch = show.find("nwg::dispatch_thread_events();").unwrap();
        let enable = show.find("drop(owner_disabled);").expect("owner enabled again");
        assert!(disable < dispatch && dispatch < enable);
    }

    /// The affinity really is "exclude from capture" (0x11), not WDA_NONE
    /// (0) or WDA_MONITOR (1, a black box that still shows the window's
    /// place), whatever the option: the window goes through
    /// `capture_exclusion::exclude_always`, which asks for it.
    #[test]
    fn the_capture_affinity_is_exclude_from_capture() {
        assert_eq!(crate::ui::capture_exclusion::affinity_for(true), 0x0000_0011);
        let src = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/dialogs/qr_code.rs"));
        let body = &src[src.find("fn exclude_from_capture(").unwrap()..src.find("fn paint(").unwrap()];
        assert!(body.contains("crate::ui::capture_exclusion::exclude_always(windows::Win32::Foundation::HWND(h as *mut _), \"qr code\")"), "{}", body);
        let hook = crate::read_source(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/capture_exclusion.rs"));
        let always = &hook[hook.find("pub(crate) fn exclude_always(").expect("exclude_always")..];
        let always = &always[..always.find("
}
").unwrap()];
        assert!(always.contains("apply_logged(hwnd, affinity_for(true), when)"), "{}", always);
    }
}
