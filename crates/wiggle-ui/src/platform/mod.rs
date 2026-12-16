//! Platform integration. Windows carries the native frame; macOS and Linux
//! get the same API backed by tao's cross-platform window methods.

#[cfg(target_os = "windows")]
pub mod chrome;

#[cfg(not(target_os = "windows"))]
pub mod chrome {
    use std::cell::Cell;

    thread_local! {
        static WINDOW: Cell<*const tao::window::Window> = const { Cell::new(std::ptr::null()) };
    }

    #[derive(Clone, Copy)]
    pub struct FrameColors;

    impl FrameColors {
        pub fn from_palette(_palette: &crate::core::palette::Palette) -> Self {
            Self
        }
    }

    /// Remember the tao window so the custom titlebar controls can drive it.
    pub fn attach_window(window: &tao::window::Window) {
        WINDOW.with(|slot| slot.set(window as *const tao::window::Window));
    }

    fn with_window(action: impl FnOnce(&tao::window::Window)) {
        WINDOW.with(|slot| {
            let ptr = slot.get();
            if !ptr.is_null() {
                action(unsafe { &*ptr });
            }
        });
    }

    pub fn install(
        _hwnd: isize,
        _ui: crate::Weak<crate::AppWindow>,
        _frame: FrameColors,
    ) {
    }

    pub fn reveal_maximized() {
        with_window(|window| window.set_visible(true));
    }

    pub fn set_splash_active(_active: bool) {}

    pub fn begin_drag() {
        with_window(|window| {
            let _ = window.drag_window();
        });
    }

    pub fn minimize() {
        with_window(|window| window.set_minimized(true));
    }

    pub fn toggle_maximize() {
        with_window(|window| {
            let maximized = window.is_maximized();
            window.set_maximized(!maximized);
        });
    }

    pub fn close() {
        with_window(|window| window.set_visible(false));
        std::process::exit(0);
    }

    pub fn hwnd() -> isize {
        0
    }
}
