//! A movable taskbar overlay. The UI thread owns all Win32 and display state.
use super::{
    portable, probe,
    refresh::{self, Command, Snapshot},
    Reading, Report, Source,
};
use std::{
    cell::RefCell,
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
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
};

struct Column {
    label: String,
    result: Snapshot,
    color: u32,
}
struct View {
    columns: Vec<Column>,
    updates: mpsc::Receiver<(usize, Snapshot)>,
    workers: Vec<mpsc::Sender<Command>>,
    minutes: u64,
    settings: PathBuf,
    demo: bool,
}
thread_local! { static VIEW: RefCell<Option<View>> = const {RefCell::new(None)}; }

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn status(e: &str) -> &str {
    match e {
        "expired" => "Expired",
        "auth" => "Login rejected",
        "missing" => "Missing file",
        "limited" => "Rate limited",
        "loading" => "Checking…",
        "skipped (requires --allow-agy)" => "AGY off",
        "group" => "Group missing",
        "identity" => "ID mismatch",
        "cli_error" => "CLI error",
        _ => e,
    }
}
fn value(r: Option<&Reading>, t: u64) -> (String, f64) {
    let Some(r) = r.filter(|x| (0.0..=100.0).contains(&x.remaining)) else {
        return ("—".into(), 0.);
    };
    let countdown = match r.reset {
        Some(end) if end <= t => return ("Reset due".into(), 0.),
        Some(end) => {
            let m = (end - t).div_ceil(60);
            if m >= 1440 {
                format!("{}d {}h", m / 1440, (m % 1440) / 60)
            } else {
                format!("{}:{:02}", m / 60, m % 60)
            }
        }
        None => "—".into(),
    };
    (format!("{:.0}%  {countdown}", r.used()), r.used() / 100.)
}

pub fn run(sources: Vec<Source>, allow: bool) {
    let demo = sources.is_empty();
    let (tx, updates) = mpsc::channel();
    let mut columns = Vec::new();
    let mut workers = Vec::new();
    let settings = refresh::settings_path(&portable::active_path());
    let minutes = refresh::load(&settings);
    let palette = [0x88a2ff, 0xecc69b, 0xbce75e, 0xffb889];
    if demo {
        for (i, label) in ["Work", "Home", "Codex", "AGY"].iter().enumerate() {
            let sample = |pct, seconds| {
                Some(Reading {
                    remaining: pct,
                    reset: Some(now() + seconds),
                })
            };
            columns.push(Column {
                label: label.to_string(),
                color: palette[i],
                result: Ok(Report {
                    five_hour: sample([78., 45., 89., 62.][i], 3900 + i as u64 * 1800),
                    seven_day: sample([53., 81., 64., 37.][i], 120000 + i as u64 * 93600),
                    error: None,
                }),
            });
        }
    }
    for (i, source) in sources.into_iter().enumerate() {
        columns.push(Column {
            label: source.label.clone(),
            result: Err("loading"),
            color: palette[i],
        });
        let send = tx.clone();
        let (worker, commands) = mpsc::channel();
        workers.push(worker);
        thread::spawn(move || {
            refresh::poll(
                &source,
                minutes,
                commands,
                |s| probe(s, allow),
                |result| send.send((i, result)).is_ok(),
            )
        });
    }
    let count = columns.len() as i32;
    VIEW.with(|v| {
        *v.borrow_mut() = Some(View {
            columns,
            updates,
            workers,
            minutes,
            settings,
            demo,
        })
    });
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        let instance = GetModuleHandleW(null());
        let name = w!("Colluvio.QuotaBar");
        let class = WNDCLASSW {
            lpfnWndProc: Some(handle),
            hIcon: LoadIconW(instance, 1usize as *const u16),
            hInstance: instance,
            lpszClassName: name,
            hCursor: LoadCursorW(null_mut(), IDC_SIZEALL),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            panic!("Could not register QuotaBar")
        }
        let width = scale(32 + count * 192);
        let height = scale(44);
        let mut bar = RECT::default();
        let tray = FindWindowW(w!("Shell_TrayWnd"), null());
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let y = if GetWindowRect(tray, &mut bar) != 0
            && bar.right - bar.left >= width
            && bar.bottom - bar.top >= height
            && bar.top >= 0
            && bar.bottom <= sh
        {
            (bar.bottom + bar.top - height) / 2
        } else {
            (sh - height - scale(56)).max(0)
        };
        let x = (sw - width - scale(215)).max(0);
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            name,
            w!("QuotaBar"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            panic!("Could not create QuotaBar")
        }
        SetTimer(window, 1, 1000, None);
        ShowWindow(window, SW_SHOWNOACTIVATE);
        FreeConsole();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn scale(n: i32) -> i32 {
    unsafe { (n * GetDpiForSystem() as i32 + 48) / 96 }
}

unsafe fn show_menu(hwnd: HWND) {
    const QUIT: usize = 2;
    const EDIT: usize = 3;
    const REFRESH: usize = 4;
    // Interval items use this base plus their number of minutes.
    const EVERY: usize = 100;
    let Some((minutes, live)) = VIEW.with(|v| {
        v.borrow()
            .as_ref()
            .map(|view| (view.minutes, !view.workers.is_empty()))
    }) else {
        return;
    };
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let every = CreatePopupMenu();
    let mut ready = !every.is_null();
    for m in refresh::MINUTES {
        let label: Vec<u16> = format!("{m} minutes").encode_utf16().chain([0]).collect();
        ready = ready && AppendMenuW(every, MF_STRING, EVERY + m as usize, label.as_ptr()) != 0;
    }
    if ready {
        CheckMenuRadioItem(
            every,
            (EVERY as u64 + refresh::MINUTES[0]) as u32,
            (EVERY as u64 + refresh::MINUTES[refresh::MINUTES.len() - 1]) as u32,
            (EVERY as u64 + minutes) as u32,
            MF_BYCOMMAND,
        );
    }
    // The demo has nothing to fetch.
    let refresh_state = if live {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    };
    ready = ready && AppendMenuW(menu, refresh_state, REFRESH, w!("Refresh now")) != 0;
    // Once attached, the submenu is destroyed together with its parent.
    let attached = ready && AppendMenuW(menu, MF_POPUP, every as usize, w!("Refresh every")) != 0;
    if !attached && !every.is_null() {
        DestroyMenu(every);
    }
    let mut pt = POINT::default();
    let mut choice = 0;
    if attached
        && AppendMenuW(menu, MF_SEPARATOR, 0, null()) != 0
        && GetCursorPos(&mut pt) != 0
        && AppendMenuW(menu, MF_STRING, 1, w!("Keep open")) != 0
        && AppendMenuW(menu, MF_STRING, EDIT, w!("Edit accounts…")) != 0
        && AppendMenuW(menu, MF_STRING, QUIT, w!("Quit QuotaBar")) != 0
    {
        SetForegroundWindow(hwnd);
        choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
    }
    DestroyMenu(menu);
    if choice == EDIT as i32 {
        portable::edit();
    } else if choice == QUIT as i32 {
        DestroyWindow(hwnd);
    } else if choice == REFRESH as i32 {
        refresh_now(hwnd);
    } else if choice > EVERY as i32 {
        set_interval(choice as u64 - EVERY as u64);
    }
}

unsafe fn refresh_now(hwnd: HWND) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow_mut().as_mut() {
            for column in &mut view.columns {
                column.result = Err("loading");
            }
            refresh::send(&view.workers, Command::Refresh);
        }
    });
    InvalidateRect(hwnd, null(), 0);
}

fn set_interval(minutes: u64) {
    let saved = VIEW.with(|v| {
        v.borrow_mut().as_mut().is_none_or(|view| {
            view.minutes = minutes;
            refresh::send(&view.workers, Command::Every(minutes));
            refresh::save(&view.settings, minutes).is_ok()
        })
    });
    // The message box runs its own loop, so VIEW must not be borrowed here.
    if !saved {
        portable::interval_not_saved();
    }
}

unsafe extern "system" fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTCAPTION as isize,
        // Keep native caption dragging. Never quit on a mouse press or double-click.
        WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_RBUTTONDOWN => 0,
        WM_NCRBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU => {
            show_menu(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_TIMER => {
            VIEW.with(|v| {
                if let Some(view) = v.borrow_mut().as_mut() {
                    let mut changed = false;
                    while let Ok((i, r)) = view.updates.try_recv() {
                        view.columns[i].result = r;
                        changed = true;
                    }
                    if changed || now() % 10 == 0 {
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
            });
            0
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            VIEW.with(|v| {
                if let Some(view) = v.borrow().as_ref() {
                    paint(dc, view);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
unsafe fn fill(dc: HDC, x: i32, y: i32, width: i32, height: i32, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(
        dc,
        &RECT {
            left: scale(x),
            top: scale(y),
            right: scale(x + width),
            bottom: scale(y + height),
        },
        brush,
    );
    DeleteObject(brush);
}
unsafe fn text(dc: HDC, x: i32, y: i32, width: i32, height: i32, color: u32, s: &str) {
    let chars: Vec<_> = s.encode_utf16().collect();
    SetTextColor(dc, color);
    let mut rc = RECT {
        left: scale(x),
        top: scale(y),
        right: scale(x + width),
        bottom: scale(y + height),
    };
    DrawTextW(
        dc,
        chars.as_ptr(),
        chars.len() as i32,
        &mut rc,
        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
}
unsafe fn paint(dc: HDC, view: &View) {
    let width = 32 + 192 * view.columns.len() as i32;
    let mem = CreateCompatibleDC(dc);
    let bitmap = CreateCompatibleBitmap(dc, scale(width), scale(44));
    let old = SelectObject(mem, bitmap);
    let font = CreateFontW(
        -scale(12),
        0,
        0,
        0,
        500,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        w!("Segoe UI"),
    );
    let old_font = SelectObject(mem, font);
    SetBkMode(mem, TRANSPARENT as i32);
    fill(mem, 0, 0, width, 44, 0x231c17);
    text(mem, 5, 2, 26, 20, 0xcac2bb, "5h");
    text(mem, 5, 22, 26, 20, 0xcac2bb, "7d");
    let t = now();
    for (i, c) in view.columns.iter().enumerate() {
        let x = 32 + i as i32 * 192;
        fill(mem, x, 6, 1, 32, 0x483e38);
        text(mem, x + 6, 0, 61, 44, c.color, &c.label);
        match &c.result {
            Err(e) => text(mem, x + 69, 0, 118, 44, 0xcac2bb, status(e)),
            Ok(r) => {
                for (y, reading) in [(2, r.five_hour.as_ref()), (22, r.seven_day.as_ref())] {
                    let (s, f) = value(reading, t);
                    fill(mem, x + 69, y + 7, 36, 6, 0x50443e);
                    if f > 0. {
                        fill(
                            mem,
                            x + 69,
                            y + 7,
                            (36. * f).round().max(1.) as i32,
                            6,
                            c.color,
                        );
                    }
                    text(mem, x + 110, y, 81, 20, 0xfdfafa, &s);
                }
            }
        }
    }
    if view.demo {
        fill(mem, 0, 0, width, 2, 0x68b4ff);
    }
    BitBlt(dc, 0, 0, scale(width), scale(44), mem, 0, 0, SRCCOPY);
    SelectObject(mem, old_font);
    DeleteObject(font);
    SelectObject(mem, old);
    DeleteObject(bitmap);
    DeleteDC(mem);
}

#[test]
fn reset_and_missing_are_distinct() {
    let r = Reading {
        remaining: 0.,
        reset: Some(3600),
    };
    assert_eq!(value(Some(&r), 0), ("100%  1:00".into(), 1.0));
    let partial = Reading {
        remaining: 79.,
        reset: None,
    };
    assert_eq!(value(Some(&partial), 0), ("21%  —".into(), 0.21));
    let full = Reading {
        remaining: 100.,
        reset: None,
    };
    assert_eq!(value(Some(&full), 0), ("0%  —".into(), 0.));
    assert_eq!(value(Some(&r), 3600).0, "Reset due");
    assert_eq!(value(None, 0).0, "—");
}
