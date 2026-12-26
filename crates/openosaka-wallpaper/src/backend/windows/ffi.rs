//! The hand-written `extern "system"` Win32 declarations (no `windows-sys`) and thin safe wrappers; with the COM calls
//! of `audio`, the only `unsafe` of the Windows frontend. Written from documentation, NOT
//! native-verified. 64-bit only (`GetWindowLongPtrW`).
#![expect(
    clippy::upper_case_acronyms,
    reason = "Win32 type names (RECT, GUID, WNDCLASSW) are kept as the API spells them"
)]
#[cfg(not(target_pointer_width = "64"))]
compile_error!("the Windows wallpaper frontend supports 64-bit Windows only");

use std::{
    ffi::c_void,
    io, ptr,
    sync::{
        LazyLock, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use super::logic::{Hwnd, Layout, Notice, Probe, Rect, SPAWN_VARIANTS, idle_for, is_desktop_class, is_shell_class};

#[repr(C)]
#[derive(Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `POINT`: passed by value to `WindowFromPoint`.
#[repr(C)]
#[derive(Clone, Copy)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

/// `POWERBROADCAST_SETTING`: `data` is the first byte of `data_length` bytes.
#[repr(C)]
struct PowerBroadcastSetting {
    power_setting: GUID,
    data_length: u32,
    data: [u8; 1],
}

/// `LASTINPUTINFO`: `time` is the `GetTickCount` value of the last input of this session.
#[repr(C)]
struct LASTINPUTINFO {
    size: u32,
    time: u32,
}

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu_name: *const u16,
    class_name: *const u16,
}

#[repr(C)]
struct OSVERSIONINFOW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd_version: [u16; 128],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    fn FindWindowExW(parent: Hwnd, after: Hwnd, class: *const u16, title: *const u16) -> Hwnd;
    fn SendMessageTimeoutW(
        hwnd: Hwnd,
        msg: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    fn EnumWindows(callback: unsafe extern "system" fn(Hwnd, isize) -> i32, lparam: isize) -> i32;
    fn SetParent(child: Hwnd, parent: Hwnd) -> Hwnd;
    fn GetAncestor(hwnd: Hwnd, flags: u32) -> Hwnd;
    fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut RECT) -> i32;
    fn SetLayeredWindowAttributes(hwnd: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
    fn RegisterClassW(class: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Hwnd,
        menu: isize,
        instance: isize,
        param: *const c_void,
    ) -> Hwnd;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn RegisterPowerSettingNotification(recipient: isize, guid: *const GUID, flags: u32) -> isize;
    fn UnregisterPowerSettingNotification(handle: isize) -> i32;
    fn GetLastInputInfo(info: *mut LASTINPUTINFO) -> i32;
    fn GetCursorPos(point: *mut POINT) -> i32;
    fn WindowFromPoint(point: POINT) -> Hwnd;
    fn GetForegroundWindow() -> Hwnd;
    fn GetClassNameW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn IsZoomed(hwnd: Hwnd) -> i32;
    fn IsIconic(hwnd: Hwnd) -> i32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn GetWindowThreadProcessId(hwnd: Hwnd, process: *mut u32) -> u32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmGetWindowAttribute(hwnd: Hwnd, attribute: u32, value: *mut c_void, size: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetTickCount() -> u32;
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHQueryUserNotificationState(state: *mut i32) -> i32;
}

#[link(name = "wtsapi32")]
unsafe extern "system" {
    fn WTSRegisterSessionNotification(hwnd: Hwnd, flags: u32) -> i32;
    fn WTSUnRegisterSessionNotification(hwnd: Hwnd) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
}

/// `DWMWA_CLOAKED`: nonzero for a window that exists but is not shown, such as one on another virtual desktop or a
/// suspended store application.
const DWMWA_CLOAKED: u32 = 14;
const PROGMAN_SPAWN_WORKER: u32 = 0x052C;
const SMTO_ABORTIFHUNG: u32 = 0x0002;
const GA_PARENT: u32 = 1;
/// `GetAncestor` flag for the root window: the top-level window that holds the given one.
const GA_ROOT: u32 = 2;
/// `GetSystemMetrics` index: nonzero when the left and right mouse buttons are swapped.
const SM_SWAPBUTTON: i32 = 23;
/// UTF-16 units read of a window class name: the desktop classes are far shorter, and a longer one is no desktop.
const CLASS_NAME_UNITS: usize = 64;
const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
const WS_POPUP: u32 = 0x8000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_EX_TOOLWINDOW: isize = 0x80;
const WS_EX_NOACTIVATE: isize = 0x0800_0000;
const WS_EX_TRANSPARENT: isize = 0x20;
const WS_EX_LAYERED: isize = 0x0008_0000;
const LWA_ALPHA: u32 = 2;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;
const HWND_BOTTOM: Hwnd = 1;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;
const NOTIFY_FOR_THIS_SESSION: u32 = 0;
const DEVICE_NOTIFY_WINDOW_HANDLE: u32 = 0;

const GUID_SESSION_DISPLAY_STATUS: GUID =
    GUID { data1: 0x2B84_C20E, data2: 0xAD23, data3: 0x4DDF, data4: [0x93, 0xDB, 0x05, 0xFF, 0xBD, 0x7E, 0xFC, 0xA5] };
const GUID_POWER_SAVING_STATUS: GUID =
    GUID { data1: 0xE009_58C0, data2: 0xC213, data3: 0x4ACE, data4: [0xAC, 0x77, 0xFE, 0xCC, 0xED, 0x2E, 0xEE, 0xA5] };
/// Value as printed by Microsoft's (prerelease-marked) power setting GUID page; UNKNOWN on real Windows.
const GUID_ENERGY_SAVER_STATUS: GUID =
    GUID { data1: 0x550E_8400, data2: 0xE29B, data3: 0x41D4, data4: [0xA7, 0x16, 0x44, 0x66, 0x55, 0x44, 0x00, 0x00] };
/// `GUID_ACDC_POWER_SOURCE`: 0 mains (AC), 1 battery (DC), 2 a short-term supply (a UPS).
const GUID_ACDC_POWER_SOURCE: GUID =
    GUID { data1: 0x5D3E_9A59, data2: 0xE9D5, data3: 0x4B00, data4: [0xA6, 0xBD, 0xFF, 0x34, 0xFF, 0x51, 0x65, 0x48] };
/// The `GUID_ACDC_POWER_SOURCE` value for a computer running on battery.
const POWER_SOURCE_DC: u32 = 1;

/// The power settings the helper window is told about: the display, the battery and energy savers, the power source.
const POWER_SETTINGS: [GUID; 4] =
    [GUID_SESSION_DISPLAY_STATUS, GUID_POWER_SAVING_STATUS, GUID_ENERGY_SAVER_STATUS, GUID_ACDC_POWER_SOURCE];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn nonzero(hwnd: Hwnd) -> Option<Hwnd> {
    (hwnd != 0).then_some(hwnd)
}

fn find_window(class: &str) -> Option<Hwnd> {
    let class = wide(class);
    // SAFETY: `class` is a NUL-terminated UTF-16 string alive for the call; a null title is allowed.
    nonzero(unsafe { FindWindowW(class.as_ptr(), ptr::null()) })
}

static SHELL_DEFVIEW: LazyLock<Vec<u16>> = LazyLock::new(|| wide("SHELLDLL_DefView"));
static WORKER_WINDOW: LazyLock<Vec<u16>> = LazyLock::new(|| wide("WorkerW"));

fn find_child(parent: Hwnd, after: Hwnd, class: &[u16]) -> Option<Hwnd> {
    // SAFETY: as `find_window`; handles are plain values, invalid ones make the call return null.
    nonzero(unsafe { FindWindowExW(parent, after, class.as_ptr(), ptr::null()) })
}

unsafe extern "system" fn classic_worker_proc(hwnd: Hwnd, lparam: isize) -> i32 {
    if find_child(hwnd, 0, &SHELL_DEFVIEW).is_none() {
        return 1;
    }
    // SAFETY: `lparam` points to the `Probe` held by `probe_tree`; EnumWindows is synchronous.
    let probe = unsafe { &mut *(lparam as *mut Probe) };
    probe.classic_icon_host = Some(hwnd);
    probe.classic_worker = find_child(0, hwnd, &WORKER_WINDOW);
    0
}

/// Reads the shell hierarchy without changing it.
fn probe_tree(probe: &mut Probe) {
    probe.progman = find_window("Progman");
    probe.classic_icon_host = None;
    probe.classic_worker = None;
    // SAFETY: the callback only dereferences `probe`, which lives past the synchronous call.
    unsafe { EnumWindows(classic_worker_proc, probe as *mut _ as isize) };
    probe.progman_worker = probe.progman.and_then(|p| find_child(p, 0, &WORKER_WINDOW));
    probe.progman_defview = probe.progman.and_then(|p| find_child(p, 0, &SHELL_DEFVIEW));
}

/// Requests a shell wallpaper host. The undocumented message variants and their effects vary by Explorer version.
pub(super) fn probe() -> Probe {
    let mut probe = Probe::default();
    probe_tree(&mut probe);
    if let Some(progman) = probe.progman {
        for (wparam, lparam) in SPAWN_VARIANTS {
            // Do not send the legacy variant if the first variants already exposed a WorkerW.
            if wparam == 0 && (probe.classic_worker.is_some() || probe.progman_worker.is_some()) {
                break;
            }
            let mut result = 0usize;
            // SAFETY: the handle is a plain value and `result` lives through the bounded call.
            let (sent, error) = unsafe {
                SetLastError(0);
                let sent = SendMessageTimeoutW(
                    progman,
                    PROGMAN_SPAWN_WORKER,
                    wparam,
                    lparam,
                    SMTO_ABORTIFHUNG,
                    1000,
                    &mut result,
                );
                (sent, if sent == 0 { GetLastError() } else { 0 })
            };
            probe.spawn_results[probe.spawn_attempts] = (sent, error);
            probe.spawn_attempts += 1;
            probe_tree(&mut probe);
        }
    }
    probe
}

/// Windows build number (`RtlGetVersion`, unaffected by manifest shimming); 0 if the call fails.
pub(super) fn windows_build() -> u32 {
    // SAFETY: `info` is a valid, correctly sized OSVERSIONINFOW with `size` set as the API requires.
    unsafe {
        let mut info = OSVERSIONINFOW {
            size: std::mem::size_of::<OSVERSIONINFOW>() as u32,
            major: 0,
            minor: 0,
            build: 0,
            platform: 0,
            csd_version: [0; 128],
        };
        if RtlGetVersion(&mut info) == 0 { info.build } else { 0 }
    }
}

/// Window rectangle in screen coordinates.
pub(super) fn window_rect(hwnd: Hwnd) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer.
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    })
}

/// The rectangle of the window in front, unless it is the desktop (the shell's own windows span the screen), or `None`.
pub(super) fn foreground_rect() -> Option<Rect> {
    // SAFETY: no arguments; the call returns a window handle or zero.
    let hwnd = nonzero(unsafe { GetForegroundWindow() })?;
    let mut name = [0u16; CLASS_NAME_UNITS];
    // SAFETY: `name` holds `CLASS_NAME_UNITS` UTF-16 units, which is the length passed.
    let length = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    let length = usize::try_from(length).ok()?;
    if is_desktop_class(&name[..length]) {
        return None;
    }
    window_rect(hwnd)
}

/// Whether `hwnd` is an application's window somebody sees: visible, not minimised, not cloaked, not this process's and
/// not the desktop or a taskbar.
fn is_application(hwnd: Hwnd) -> bool {
    // SAFETY: a handle is a plain value; each call answers zero for one that is gone.
    let shown = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
    if !shown {
        return false;
    }
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a `u32`, the size passed, as the attribute requires.
    let asked =
        unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32) };
    if asked >= 0 && cloaked != 0 {
        return false;
    }
    let mut process = 0;
    // SAFETY: `process` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
    if process == std::process::id() {
        return false;
    }
    let mut name = [0u16; CLASS_NAME_UNITS];
    // SAFETY: `name` holds `CLASS_NAME_UNITS` UTF-16 units, which is the length passed.
    let length = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    usize::try_from(length).is_ok_and(|length| !is_shell_class(&name[..length]))
}

unsafe extern "system" fn maximized_proc(hwnd: Hwnd, lparam: isize) -> i32 {
    // SAFETY: a handle is a plain value.
    if unsafe { IsZoomed(hwnd) } != 0
        && is_application(hwnd)
        && let Some(rect) = window_rect(hwnd)
    {
        // SAFETY: `lparam` points to the vector held by `maximized_windows`; EnumWindows is synchronous.
        unsafe { &mut *(lparam as *mut Vec<Rect>) }.push(rect);
    }
    1
}

/// Writes into `rects` the rectangles of the maximized application windows.
pub(super) fn maximized_windows(rects: &mut Vec<Rect>) {
    rects.clear();
    // SAFETY: the callback only dereferences `rects`, which lives past the synchronous call.
    unsafe { EnumWindows(maximized_proc, rects as *mut _ as isize) };
}

/// The rectangle of the focused application window, or `None` while the desktop, a taskbar or nothing has the focus.
pub(super) fn focused_window() -> Option<Rect> {
    // SAFETY: no arguments; the call returns a window handle or zero.
    let hwnd = nonzero(unsafe { GetForegroundWindow() })?;
    is_application(hwnd).then(|| window_rect(hwnd)).flatten()
}

/// Moves and sizes the child to `screen` (screen coordinates), converting to the parent's client
/// area, and keeps the layout's z-order. `show` also maps the window.
pub(super) fn place(hwnd: Hwnd, layout: &Layout, screen: Rect, show: bool) -> Result<(), String> {
    let parent = layout.parent();
    let origin = window_rect(parent).ok_or("cannot read the wallpaper parent window rectangle")?;
    let rel = screen.relative_to((origin.left, origin.top));
    let mut flags = SWP_NOACTIVATE | SWP_FRAMECHANGED | if show { SWP_SHOWWINDOW } else { 0 };
    let after = match *layout {
        Layout::Classic { .. } => {
            flags |= SWP_NOZORDER;
            0
        }
        Layout::ProgmanChild { below, .. } => below.unwrap_or(HWND_BOTTOM),
    };
    // SAFETY: plain handle values and integers; failure is reported through the return value.
    if unsafe { SetWindowPos(hwnd, after, rel.left, rel.top, screen.width() as i32, screen.height() as i32, flags) }
        == 0
    {
        return Err("SetWindowPos failed".to_owned());
    }
    Ok(())
}

/// Sets a style word, where a zero return can also mean the previous word was zero.
fn set_window_style(hwnd: Hwnd, index: i32, value: isize) -> io::Result<()> {
    // SAFETY: the caller supplies a window handle and one of the two style indices.
    unsafe {
        SetLastError(0);
        if SetWindowLongPtrW(hwnd, index, value) == 0 {
            let error = GetLastError();
            if error != 0 {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
        }
    }
    Ok(())
}

/// Re-parents `hwnd` under the layout's parent as a non-interactive, non-activating child and
/// places it on `screen`; `show` also maps it. The 24H2 layout is layered with alpha 255 (Microsoft
/// guidance via the Lively issue; UNKNOWN whether presentation works on it).
pub(super) fn attach(hwnd: Hwnd, layout: &Layout, screen: Rect, show: bool) -> Result<(), String> {
    // SetParent does not update the style. Set WS_CHILD (and clear WS_POPUP) before attaching
    // a top-level window to a non-null parent, as required by the SetParent documentation.
    set_window_style(hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN) as isize)
        .map_err(|error| format!("setting wallpaper child style: {error}"))?;
    let parent = layout.parent();
    // SAFETY: both handles are plain values; Win32 rejects invalid handles. Clear last error
    // because a successful SetParent may return zero if there was no previous parent.
    unsafe {
        SetLastError(0);
        if SetParent(hwnd, parent) == 0 {
            let error = GetLastError();
            if error != 0 {
                return Err(format!("SetParent failed: {}", io::Error::from_raw_os_error(error as i32)));
            }
        }
        // GA_PARENT reads the actual parent, not the owner of a top-level window.
        let actual = GetAncestor(hwnd, GA_PARENT);
        if actual != parent {
            return Err(format!(
                "SetParent did not attach the wallpaper window (expected {parent:#x}, got {actual:#x})"
            ));
        }
    }
    // SAFETY: reads the extended style word of the attached wallpaper window.
    let mut ex =
        unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
    if layout.layered() {
        ex |= WS_EX_LAYERED;
    }
    set_window_style(hwnd, GWL_EXSTYLE, ex).map_err(|error| format!("setting wallpaper extended style: {error}"))?;
    // SAFETY: `hwnd` is the window just given WS_EX_LAYERED; alpha 255 is fully opaque.
    if layout.layered() && unsafe { SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) } == 0 {
        return Err(format!("SetLayeredWindowAttributes failed: {}", io::Error::last_os_error()));
    }
    place(hwnd, layout, screen, show)
}

/// `SHQueryUserNotificationState` value (1..=7), or `None` if the call fails.
pub(super) fn shell_notification_state() -> Option<i32> {
    let mut state = 0;
    // SAFETY: `state` is a valid out pointer; an HRESULT >= 0 means it was written.
    (unsafe { SHQueryUserNotificationState(&mut state) } >= 0).then_some(state)
}

/// The cursor position in virtual-desktop pixels, or `None` if the call fails.
pub(super) fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: `point` is a valid out pointer.
    (unsafe { GetCursorPos(&mut point) } != 0).then_some((point.x, point.y))
}

/// Whether the top-level window that holds the window under `point` is the desktop (see `is_desktop_class`).
pub(super) fn root_is_desktop_at(point: (i32, i32)) -> bool {
    // SAFETY: the point is passed by value; the call returns a handle or zero.
    let Some(under) = nonzero(unsafe { WindowFromPoint(POINT { x: point.0, y: point.1 }) }) else { return false };
    // SAFETY: both handles are plain values; Win32 rejects a stale one with a zero return.
    let Some(root) = nonzero(unsafe { GetAncestor(under, GA_ROOT) }) else { return false };
    let mut name = [0u16; CLASS_NAME_UNITS];
    // SAFETY: `name` holds `CLASS_NAME_UNITS` UTF-16 units, which is the length passed.
    let length = unsafe { GetClassNameW(root, name.as_mut_ptr(), name.len() as i32) };
    usize::try_from(length).is_ok_and(|length| length > 0 && is_desktop_class(&name[..length]))
}

/// Whether the system swaps the left and right mouse buttons.
pub(super) fn buttons_swapped() -> bool {
    // SAFETY: `GetSystemMetrics` has no preconditions.
    unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 }
}

/// How long ago the last input of this session was, or `None` if the call fails.
pub(super) fn last_input_age() -> Option<Duration> {
    let mut info = LASTINPUTINFO { size: size_of::<LASTINPUTINFO>() as u32, time: 0 };
    // SAFETY: `info` is a valid, initialised `LASTINPUTINFO` whose `size` field is set, as the call requires.
    let ok = unsafe { GetLastInputInfo(&mut info) } != 0;
    // SAFETY: `GetTickCount` has no preconditions.
    ok.then(|| idle_for(unsafe { GetTickCount() }, info.time))
}

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static SINK: OnceLock<Box<dyn Fn(Notice) + Send + Sync>> = OnceLock::new();

/// Reads a power-setting notification into a [`Notice`].
///
/// # Safety
/// `lparam` must be the `lParam` of a `WM_POWERBROADCAST` / `PBT_POWERSETTINGCHANGE` message.
unsafe fn power_notice(lparam: isize) -> Option<Notice> {
    // SAFETY: for PBT_POWERSETTINGCHANGE, lParam points to a POWERBROADCAST_SETTING valid for the
    // duration of the message whose `data_length` bytes follow `data`.
    let setting = unsafe { &*(lparam as *const PowerBroadcastSetting) };
    if (setting.data_length as usize) < 4 {
        return None;
    }
    // SAFETY: `data_length >= 4` was checked above, so four bytes follow `data` inside the message's
    // POWERBROADCAST_SETTING; `read_unaligned` needs no alignment.
    let value = unsafe { ptr::addr_of!(setting.data).cast::<u32>().read_unaligned() };
    let guid = setting.power_setting;
    if guid == GUID_SESSION_DISPLAY_STATUS {
        Some(Notice::DisplayOff(value == 0))
    } else if guid == GUID_POWER_SAVING_STATUS {
        Some(Notice::BatterySaver(value != 0))
    } else if guid == GUID_ENERGY_SAVER_STATUS {
        Some(Notice::EnergySaver(value != 0))
    } else if guid == GUID_ACDC_POWER_SOURCE {
        Some(Notice::OnBattery(value == POWER_SOURCE_DC))
    } else {
        None
    }
}

unsafe extern "system" fn helper_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
    let taskbar_created = TASKBAR_CREATED.load(Ordering::Relaxed);
    let notice = match msg {
        _ if taskbar_created != 0 && msg == taskbar_created => Some(Notice::ExplorerRestarted),
        WM_DISPLAYCHANGE => Some(Notice::DisplayChange),
        WM_WTSSESSION_CHANGE => super::logic::session_lock(wparam).map(Notice::SessionLock),
        // SAFETY: msg/wparam identify a PBT_POWERSETTINGCHANGE message, as `power_notice` requires.
        WM_POWERBROADCAST if wparam == PBT_POWERSETTINGCHANGE => unsafe { power_notice(lparam) },
        _ => None,
    };
    if let (Some(notice), Some(sink)) = (notice, SINK.get()) {
        sink(notice);
    }
    // SAFETY: forwards the unmodified message of this window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Hidden top-level window that receives `TaskbarCreated` (broadcast to top-level windows only),
/// display changes, session lock and power-setting notices, and forwards them to a sink. Must be
/// created on the thread that pumps messages (the winit event loop thread).
pub(super) struct Helper {
    hwnd: Hwnd,
    power: Vec<isize>,
    session: bool,
}

impl Helper {
    pub(super) fn create(sink: impl Fn(Notice) + Send + Sync + 'static) -> Result<Self, String> {
        SINK.set(Box::new(sink)).map_err(|_| "notification helper already created".to_owned())?;
        let class = wide("OpenOsakaWallpaperHelper");
        let message = wide("TaskbarCreated");
        // SAFETY: strings are NUL-terminated and outlive the calls; the class and window procedure
        // are valid for the process lifetime; zero-sized hidden popup window is never shown.
        let (hwnd, power, session) = unsafe {
            TASKBAR_CREATED.store(RegisterWindowMessageW(message.as_ptr()), Ordering::Relaxed);
            let instance = GetModuleHandleW(ptr::null());
            let class_def = WNDCLASSW {
                style: 0,
                wnd_proc: Some(helper_proc),
                cls_extra: 0,
                wnd_extra: 0,
                instance,
                icon: 0,
                cursor: 0,
                background: 0,
                menu_name: ptr::null(),
                class_name: class.as_ptr(),
            };
            if RegisterClassW(&class_def) == 0 {
                return Err("RegisterClassW failed for the notification helper".to_owned());
            }
            let hwnd =
                CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, 0, 0, instance, ptr::null());
            if hwnd == 0 {
                return Err("CreateWindowExW failed for the notification helper".to_owned());
            }
            let session = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) != 0;
            let power = POWER_SETTINGS
                .iter()
                .filter_map(|guid| {
                    let handle = RegisterPowerSettingNotification(hwnd, guid, DEVICE_NOTIFY_WINDOW_HANDLE);
                    if handle == 0 {
                        openosaka_runtime::warning!(
                            "startup",
                            "wallpaper: power notification registration failed for {guid:?}"
                        );
                        None
                    } else {
                        Some(handle)
                    }
                })
                .collect::<Vec<_>>();
            (hwnd, power, session)
        };
        if !session {
            openosaka_runtime::warning!("startup", "wallpaper: session lock notifications unavailable");
        }
        eprintln!(
            "helper window ready (session notifications {}; power notifications registered {}/{})",
            if session { "on" } else { "unavailable" },
            power.len(),
            POWER_SETTINGS.len()
        );
        Ok(Self { hwnd, power, session })
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // SAFETY: handles were created in `create` and are released once here.
        unsafe {
            for handle in &self.power {
                UnregisterPowerSettingNotification(*handle);
            }
            if self.session {
                WTSUnRegisterSessionNotification(self.hwnd);
            }
            DestroyWindow(self.hwnd);
        }
    }
}
