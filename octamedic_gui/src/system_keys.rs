use ggez::winit::{platform::windows::WindowExtWindows, window::Window};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::{SC_KEYMENU, WM_SYSCOMMAND},
    },
};

const SUBCLASS_ID: usize = 1;

/// Stops Windows opening the window's system menu from the keyboard. winit passes the keys to the
/// app and then on to Windows too, so Alt+Space, F10 and a tap of Alt, which OctaMED uses, would
/// open the menu as well. The keys still reach the app; Alt+F4 and the mouse work as usual.
pub fn keep_menu_closed(window: &Window) {
    let hwnd = window.hwnd() as HWND;
    unsafe {
        SetWindowSubclass(hwnd, Some(menu_filter), SUBCLASS_ID, 0);
    }
}

unsafe extern "system" fn menu_filter(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // the system keeps the low 4 bits of the command for itself
    if message == WM_SYSCOMMAND && wparam & 0xFFF0 == SC_KEYMENU as usize {
        return 0;
    }
    return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
}
