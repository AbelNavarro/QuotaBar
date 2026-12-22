//! The strip's windows. The UI thread owns all Win32 and display state.
//!
//! A hidden controller window owns the timer and the menu. The visible strip is
//! a child of the taskbar or a floating window. Explorer destroys the child when
//! it restarts, so the strip can be recreated at any time.
use super::{
    draw::{self, Column},
    portable, probe,
    refresh::{self, Command, Snapshot},
    settings::{self, Placement, Settings},
    Reading, Report, Source,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Console::FreeConsole, LibraryLoader::GetModuleHandleW},
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
            WindowsAndMessaging::*,
        },
    },
};

/// Pixels at 100% scaling between the strip and the notification area.
const TRAY_GAP: f32 = 8.;
/// Seconds without a taskbar before floating instead. Explorer restarts sooner.
const TASKBAR_PATIENCE: u32 = 10;

struct View {
    columns: Vec<Column>,
    updates: mpsc::Receiver<(usize, Snapshot)>,
    workers: Vec<mpsc::Sender<Command>>,
    settings: Settings,
    settings_file: PathBuf,
    /// Width at 100% scaling.
    width: f32,
    demo: bool,
}

/// Window state. A Cell, because Win32 calls can re-enter the window procedures.
#[derive(Clone, Copy)]
struct Ui {
    controller: HWND,
    strip: HWND,
    /// The taskbar holding the strip, or null while it floats.
    host: HWND,
    x: i32,
    y: i32,
    size: (i32, i32),
    scale: f32,
    /// Consecutive seconds without a usable taskbar.
    missing: u32,
    /// Windows refused to attach the strip, so stop trying until asked again.
    refused: bool,
    /// Cursor position and offset where a drag along the taskbar began.
    drag: Option<(i32, u32)>,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    static UI: Cell<Ui> = const {
        Cell::new(Ui {
            controller: null_mut(),
            strip: null_mut(),
            host: null_mut(),
            x: 0,
            y: 0,
            size: (0, 0),
            scale: 1.,
            missing: 0,
            refused: false,
            drag: None,
        })
    };
}

fn view<T>(f: impl FnOnce(&mut View) -> T) -> Option<T> {
    VIEW.with(|v| v.borrow_mut().as_mut().map(f))
}
fn ui() -> Ui {
    UI.with(Cell::get)
}
fn update_ui(f: impl FnOnce(&mut Ui)) {
    let mut state = ui();
    f(&mut state);
    UI.with(|u| u.set(state));
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn demo_columns() -> Vec<Column> {
    let sample = |used: f64, seconds: u64| {
        Some(Reading {
            remaining: 100. - used,
            reset: Some(now() + seconds),
        })
    };
    const HOUR: u64 = 3600;
    [
        ("Work", (0., 13 * 60), (21., 13 * HOUR)),
        ("Personal", (3., 16_380), (34., 90 * HOUR)),
        ("Codex", (100., 8_940), (49., 103 * HOUR)),
        ("AGY", (0., 17_220), (38., 103 * HOUR)),
    ]
    .into_iter()
    .zip(draw::PALETTE)
    .map(|((label, five, seven), color)| Column {
        label: label.into(),
        color,
        result: Ok(Report {
            five_hour: sample(five.0, five.1),
            seven_day: sample(seven.0, seven.1),
            error: None,
        }),
    })
    .collect()
}

pub fn run(sources: Vec<Source>, allow: bool) {
    let demo = sources.is_empty();
    let (tx, updates) = mpsc::channel();
    let mut columns = if demo { demo_columns() } else { Vec::new() };
    let mut workers = Vec::new();
    let settings_file = settings::path(&portable::active_path());
    let settings = settings::load(&settings_file);
    for (i, source) in sources.into_iter().enumerate() {
        columns.push(Column {
            label: source.label.clone(),
            result: Err("loading"),
            color: draw::PALETTE[i],
        });
        let send = tx.clone();
        let (worker, commands) = mpsc::channel();
        workers.push(worker);
        thread::spawn(move || {
            refresh::poll(
                &source,
                settings.minutes,
                commands,
                |s| probe(s, allow),
                |result| send.send((i, result)).is_ok(),
            )
        });
    }
    if !draw::start() {
        panic!("Could not start GDI+")
    }
    let width = draw::width(&columns);
    VIEW.with(|v| {
        *v.borrow_mut() = Some(View {
            columns,
            updates,
            workers,
            settings,
            settings_file,
            width,
            demo,
        })
    });
    unsafe {
        // The taskbar uses the same mode, which a child window has to match.
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(null());
        for (name, handler) in [
            (CONTROLLER, handle_controller as WindowHandler),
            (STRIP, handle_strip),
        ] {
            let class = WNDCLASSW {
                lpfnWndProc: Some(handler),
                hIcon: LoadIconW(instance, 1usize as *const u16),
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                panic!("Could not register QuotaBar")
            }
        }
        let controller = create_window(CONTROLLER, WS_EX_TOOLWINDOW);
        if controller.is_null() {
            panic!("Could not create QuotaBar")
        }
        update_ui(|u| u.controller = controller);
        sync();
        SetTimer(controller, 1, 1000, None);
        FreeConsole();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

type WindowHandler = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
const CONTROLLER: *const u16 = w!("Colluvio.QuotaBar.Controller");
const STRIP: *const u16 = w!("Colluvio.QuotaBar");

/// Creates a hidden popup window. The strip gets its size and place later.
unsafe fn create_window(class: *const u16, style: WINDOW_EX_STYLE) -> HWND {
    CreateWindowExW(
        style,
        class,
        w!("QuotaBar"),
        WS_POPUP,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    )
}

enum Taskbar {
    Found {
        hwnd: HWND,
        bounds: RECT,
        /// Left edge of the notification area.
        tray: i32,
    },
    /// On the left or right screen edge, too narrow for the strip.
    Vertical,
    Missing,
}

unsafe fn find_taskbar() -> Taskbar {
    let hwnd = FindWindowW(w!("Shell_TrayWnd"), null());
    let mut bounds = RECT::default();
    if hwnd.is_null() || GetWindowRect(hwnd, &mut bounds) == 0 {
        return Taskbar::Missing;
    }
    if bounds.bottom - bounds.top > bounds.right - bounds.left {
        return Taskbar::Vertical;
    }
    let area = FindWindowExW(hwnd, null_mut(), w!("TrayNotifyWnd"), null());
    let mut rect = RECT::default();
    let tray = if !area.is_null()
        && GetWindowRect(area, &mut rect) != 0
        && rect.left > bounds.left
        && rect.left < bounds.right
    {
        rect.left
    } else {
        bounds.right
    };
    Taskbar::Found { hwnd, bounds, tray }
}

/// Makes the window a child of the taskbar, so both hide and show together.
unsafe fn attach(strip: HWND, taskbar: HWND) -> bool {
    let style = GetWindowLongW(strip, GWL_STYLE) as u32;
    let child = style & !WS_POPUP | WS_CHILD | WS_CLIPSIBLINGS;
    SetWindowLongW(strip, GWL_STYLE, child as i32);
    SetParent(strip, taskbar);
    if GetParent(strip) != taskbar {
        return false;
    }
    // Windows 11 can leave the moved surface under the taskbar's own drawing
    // until the layered style is applied again.
    let extended = GetWindowLongW(strip, GWL_EXSTYLE);
    SetWindowLongW(strip, GWL_EXSTYLE, extended & !(WS_EX_LAYERED as i32));
    SetWindowLongW(strip, GWL_EXSTYLE, extended);
    true
}

/// Creates or replaces the strip so that it lives in `host`, or floats if null.
unsafe fn rebuild(host: HWND) -> bool {
    let old = ui().strip;
    if IsWindow(old) != 0 {
        DestroyWindow(old);
    }
    let layer = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
    let strip = create_window(
        STRIP,
        if host.is_null() {
            layer | WS_EX_TOPMOST
        } else {
            layer
        },
    );
    let ready = !strip.is_null() && (host.is_null() || attach(strip, host));
    if !ready && !strip.is_null() {
        DestroyWindow(strip);
    }
    update_ui(|u| {
        u.strip = if ready { strip } else { null_mut() };
        u.host = host;
        u.size = (0, 0);
        u.drag = None;
    });
    ready
}

/// Position in a taskbar, given its bounds, the notification area's left edge
/// and the wanted distance from it. Returns coordinates inside the taskbar.
fn place(bounds: &RECT, tray: i32, size: (i32, i32), offset: i32) -> (i32, i32) {
    let room = tray - bounds.left - size.0;
    (
        (room - offset).max(0),
        (bounds.bottom - bounds.top - size.1) / 2,
    )
}

/// Fits the strip in the taskbar height, keeping the usual size if there is room.
fn fit(dpi: u32, taskbar_height: i32) -> f32 {
    (dpi as f32 / 96.).min((taskbar_height - 2) as f32 / draw::HEIGHT)
}

/// Brings the strip in line with the settings and the current taskbar.
unsafe fn sync() {
    let Some((settings, width)) = view(|v| (v.settings, v.width)) else {
        return;
    };
    let taskbar = if settings.placement == Placement::Floating || ui().refused {
        Taskbar::Vertical
    } else {
        find_taskbar()
    };
    if let Taskbar::Missing = taskbar {
        update_ui(|u| u.missing += 1);
        if ui().missing < TASKBAR_PATIENCE {
            return;
        }
    } else {
        update_ui(|u| u.missing = 0);
    }
    let host = match taskbar {
        Taskbar::Found { hwnd, .. } => hwnd,
        _ => null_mut(),
    };
    let fresh = IsWindow(ui().strip) == 0 || ui().host != host;
    if fresh && !rebuild(host) {
        update_ui(|u| u.refused = !host.is_null());
        return;
    }
    let state = ui();
    let (scale, size, position) = if let Taskbar::Found { bounds, tray, .. } = taskbar {
        let dpi = GetDpiForWindow(host).max(96);
        let height = bounds.bottom - bounds.top;
        // An auto-hidden taskbar can shrink to a sliver. Keep the last layout.
        if height < 24 * dpi as i32 / 96 && !fresh {
            return;
        }
        let scale = fit(dpi, height.max(24));
        let size = pixels(width, scale);
        let offset = (settings.taskbar_offset as f32 + TRAY_GAP) * dpi as f32 / 96.;
        (scale, size, Some(place(&bounds, tray, size, offset as i32)))
    } else {
        let scale = GetDpiForWindow(state.strip).max(96) as f32 / 96.;
        let size = pixels(width, scale);
        // Start above the taskbar, then stay where the user drags it.
        let position = fresh.then(|| {
            let mut area = RECT::default();
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut RECT as *mut _, 0);
            let margin = (12. * scale) as i32;
            (
                (area.right - size.0 - margin).max(area.left),
                (area.bottom - size.1 - margin).max(area.top),
            )
        });
        (scale, size, position)
    };
    let (x, y) = position.unwrap_or((state.x, state.y));
    let resized = state.size != size || state.scale != scale;
    if resized || (x, y) != (state.x, state.y) || fresh {
        update_ui(|u| (u.x, u.y, u.size, u.scale) = (x, y, size, scale));
        let keep_place = if position.is_none() { SWP_NOMOVE } else { 0 };
        SetWindowPos(
            state.strip,
            HWND_TOP,
            x,
            y,
            size.0,
            size.1,
            SWP_NOACTIVATE | keep_place,
        );
    }
    if resized || fresh {
        redraw();
    }
    if fresh {
        ShowWindow(state.strip, SW_SHOWNOACTIVATE);
    }
}

fn pixels(width: f32, scale: f32) -> (i32, i32) {
    (
        (width * scale).ceil() as i32,
        (draw::HEIGHT * scale).round() as i32,
    )
}

unsafe fn redraw() {
    let Ui {
        strip, size, scale, ..
    } = ui();
    if IsWindow(strip) == 0 || size.0 < 1 || size.1 < 1 {
        return;
    }
    let screen = GetDC(null_mut());
    let memory = CreateCompatibleDC(screen);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0,
            biHeight: -size.1,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !bitmap.is_null() && !bits.is_null() {
        view(|v| draw::paint(bits as *mut u8, size, scale, &v.columns, v.demo, now()));
        let old = SelectObject(memory, bitmap);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            strip,
            screen,
            null(),
            &SIZE {
                cx: size.0,
                cy: size.1,
            },
            memory,
            &POINT::default(),
            0,
            &blend,
            ULW_ALPHA,
        );
        SelectObject(memory, old);
    }
    if !bitmap.is_null() {
        DeleteObject(bitmap);
    }
    DeleteDC(memory);
    ReleaseDC(null_mut(), screen);
}

unsafe fn radio_menu(base: usize, items: &[(usize, String)], selected: usize) -> Option<HMENU> {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return None;
    }
    for (value, label) in items {
        let label: Vec<u16> = label.encode_utf16().chain([0]).collect();
        AppendMenuW(menu, MF_STRING, base + value, label.as_ptr());
    }
    CheckMenuRadioItem(
        menu,
        (base + items[0].0) as u32,
        (base + items[items.len() - 1].0) as u32,
        (base + selected) as u32,
        MF_BYCOMMAND,
    );
    Some(menu)
}

unsafe fn show_menu() {
    const QUIT: usize = 2;
    const EDIT: usize = 3;
    const REFRESH: usize = 4;
    const TASKBAR: usize = 10;
    const FLOATING: usize = 11;
    // Interval items use this base plus their number of minutes.
    const EVERY: usize = 100;
    let Some((settings, live)) = view(|v| (v.settings, !v.workers.is_empty())) else {
        return;
    };
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let intervals = refresh::MINUTES.map(|m| (m as usize, format!("{m} minutes")));
    let places = [
        (TASKBAR, "Taskbar".to_string()),
        (FLOATING, "Floating window".to_string()),
    ];
    let place = match settings.placement {
        Placement::Taskbar => TASKBAR,
        Placement::Floating => FLOATING,
    };
    // The demo has nothing to fetch.
    let refresh_state = if live {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    };
    AppendMenuW(menu, refresh_state, REFRESH, w!("Refresh now"));
    // Once attached, a submenu is destroyed together with its parent.
    for (label, submenu) in [
        (
            w!("Refresh every"),
            radio_menu(EVERY, &intervals, settings.minutes as usize),
        ),
        (w!("Show in"), radio_menu(0, &places, place)),
    ] {
        if let Some(submenu) = submenu {
            if AppendMenuW(menu, MF_POPUP, submenu as usize, label) == 0 {
                DestroyMenu(submenu);
            }
        }
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, 1, w!("Keep open"));
    AppendMenuW(menu, MF_STRING, EDIT, w!("Edit accounts…"));
    AppendMenuW(menu, MF_STRING, QUIT, w!("Quit QuotaBar"));
    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    // The strip can belong to Explorer's taskbar, and activating that would
    // close the menu at once. The controller owns it instead.
    let owner = ui().controller;
    SetForegroundWindow(owner);
    let choice = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        owner,
        null(),
    ) as usize;
    PostMessageW(owner, WM_NULL, 0, 0);
    DestroyMenu(menu);
    match choice {
        QUIT => {
            DestroyWindow(owner);
        }
        EDIT => portable::edit(),
        REFRESH => refresh_now(),
        TASKBAR | FLOATING => {
            update_ui(|u| (u.refused, u.missing) = (false, 0));
            change(|v| {
                v.settings.placement = if choice == TASKBAR {
                    Placement::Taskbar
                } else {
                    Placement::Floating
                }
            });
        }
        c if c > EVERY => change(|v| {
            v.settings.minutes = (c - EVERY) as u64;
            refresh::send(&v.workers, Command::Every(v.settings.minutes));
        }),
        _ => {}
    }
}

unsafe fn refresh_now() {
    view(|v| {
        for column in &mut v.columns {
            column.result = Err("loading");
        }
        refresh::send(&v.workers, Command::Refresh);
    });
    redraw();
}

/// Applies and saves a menu choice.
unsafe fn change(f: impl FnOnce(&mut View)) {
    let saved = view(|v| {
        f(v);
        settings::save(&v.settings_file, &v.settings).is_ok()
    });
    sync();
    // The message box runs its own loop, so the view must not be borrowed here.
    if saved == Some(false) {
        portable::choice_not_saved();
    }
}

unsafe extern "system" fn handle_controller(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER => {
            let changed = view(|v| {
                let mut changed = false;
                while let Ok((i, r)) = v.updates.try_recv() {
                    v.columns[i].result = r;
                    changed = true;
                }
                changed
            });
            sync();
            if changed == Some(true) || now() % 10 == 0 {
                redraw();
            }
            0
        }
        WM_DESTROY => {
            let strip = ui().strip;
            if IsWindow(strip) != 0 {
                DestroyWindow(strip);
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn cursor_x() -> i32 {
    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    pt.x
}

/// Moves the strip along the taskbar while the left button is held.
unsafe fn drag() {
    let state = ui();
    let (Some((start, offset)), Taskbar::Found { hwnd, bounds, tray }) =
        (state.drag, find_taskbar())
    else {
        return;
    };
    let dpi = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
    let room = (tray - bounds.left - state.size.0) as f32 / dpi - TRAY_GAP;
    let wanted = offset as f32 + (start - cursor_x()) as f32 / dpi;
    view(|v| v.settings.taskbar_offset = wanted.clamp(0., room.max(0.)) as u32);
    sync();
}

unsafe extern "system" fn handle_strip(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let floating = ui().host.is_null();
    match msg {
        // A floating strip uses native caption dragging.
        WM_NCHITTEST => (if floating { HTCAPTION } else { HTCLIENT }) as isize,
        // Windows would forward these to the taskbar and wait for Explorer.
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_CONTEXTMENU => 0,
        // Never quit on a mouse press or double-click.
        WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_RBUTTONDOWN => 0,
        WM_NCRBUTTONUP | WM_RBUTTONUP => {
            show_menu();
            0
        }
        WM_LBUTTONDOWN => {
            if let Some(offset) = view(|v| v.settings.taskbar_offset) {
                let x = cursor_x();
                update_ui(|u| u.drag = Some((x, offset)));
                SetCapture(hwnd);
            }
            0
        }
        WM_MOUSEMOVE => {
            drag();
            0
        }
        WM_LBUTTONUP => {
            if ui().drag.is_some() {
                ReleaseCapture();
            }
            0
        }
        WM_CAPTURECHANGED => {
            let started = ui().drag;
            update_ui(|u| u.drag = None);
            view(|v| {
                if started.is_some_and(|(_, offset)| offset != v.settings.taskbar_offset) {
                    // Losing a position is not worth a message box.
                    let _ = settings::save(&v.settings_file, &v.settings);
                }
            });
            0
        }
        WM_DPICHANGED => {
            sync();
            0
        }
        WM_PAINT => {
            // The layered surface already holds the picture.
            ValidateRect(hwnd, null());
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_stays_inside_the_taskbar() {
        let bounds = RECT {
            left: 0,
            top: 1032,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(place(&bounds, 1700, (700, 42), 8), (992, 3));
        assert_eq!(place(&bounds, 1700, (700, 42), 300), (700, 3));
        // Neither a large offset nor a narrow taskbar pushes it off the left.
        assert_eq!(place(&bounds, 1700, (700, 42), 5000).0, 0);
        assert_eq!(place(&bounds, 600, (700, 42), 8).0, 0);
        // A taskbar on another monitor still uses its own coordinates.
        let second = RECT {
            left: -1920,
            right: 0,
            ..bounds
        };
        assert_eq!(place(&second, -220, (700, 42), 8), (992, 3));
    }

    #[test]
    fn strip_shrinks_only_when_the_taskbar_is_short() {
        assert_eq!(fit(96, 48), 1.);
        assert_eq!(fit(144, 72), 1.5);
        assert!((fit(96, 40) * draw::HEIGHT - 38.).abs() < 0.01);
        assert!((fit(96, 30) * draw::HEIGHT - 28.).abs() < 0.01);
    }
}
