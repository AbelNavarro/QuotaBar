#![windows_subsystem = "windows"]

mod draw;
mod portable;
mod refresh;
mod settings;
mod widget;
mod windows_codex;
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::{
    env,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    label: String,
    #[serde(default)]
    distro: String,
    user: Option<String>,
    provider: String,
    #[serde(default)]
    location: String,
    group: Option<String>,
}

#[derive(Deserialize)]
struct Reading {
    remaining: f64,
    reset: Option<u64>,
}

impl Reading {
    fn used(&self) -> f64 {
        100.0 - self.remaining
    }
}

#[derive(Deserialize)]
struct Report {
    five_hour: Option<Reading>,
    seven_day: Option<Reading>,
    error: Option<String>,
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn probe(source: &Source, allow_agy: bool) -> Result<Report, &'static str> {
    if source.provider == "codex_windows" {
        return windows_codex::probe();
    }
    if source.provider == "agy" && !allow_agy {
        return Err("skipped (requires --allow-agy)");
    }
    let exe = PathBuf::from(env::var_os("SystemRoot").ok_or("Windows required")?)
        .join("System32/wsl.exe");
    let mut cmd = Command::new(exe);
    cmd.args(["--distribution", &source.distro]);
    if let Some(user) = &source.user {
        cmd.args(["--user", user]);
    }
    cmd.args([
        "--cd",
        "/",
        "--exec",
        "/usr/bin/timeout",
        "-k",
        "2s",
        "25s",
        "/usr/bin/python3",
        "-I",
        "-B",
        "-",
        &source.provider,
        &source.location,
        source.group.as_deref().unwrap_or("Gemini Models"),
    ]);
    let mut child = cmd
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "wsl unavailable")?;
    let mut input = child.stdin.take().unwrap();
    let writer = thread::spawn(move || input.write_all(include_bytes!("probe.py")));
    let stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(4096).read_to_end(&mut bytes).map(|_| bytes)
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => {
                return Err(if status.code() == Some(124) {
                    "timeout"
                } else {
                    "wsl failure"
                })
            }
            Ok(None) if start.elapsed() < Duration::from_secs(35) => {
                thread::sleep(Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("timeout");
            }
        }
    }
    writer.join().ok().and_then(Result::ok).ok_or("stdin")?;
    let bytes = reader.join().ok().and_then(Result::ok).ok_or("stdout")?;
    let report: Report = serde_json::from_slice(&bytes).map_err(|_| "invalid response")?;
    if let Some(s) = &report.error {
        const ERRORS: &[&str] = &[
            "auth",
            "missing_account",
            "missing_token",
            "expired",
            "missing",
            "schema",
            "identity",
            "store",
            "limited",
            "io",
            "cli_error",
            "no_windows",
            "group",
            "too_large",
            "python_version",
            "forbidden",
            "http_error",
        ];
        return Err(ERRORS
            .iter()
            .copied()
            .find(|e| *e == s)
            .unwrap_or("unknown error"));
    }
    if report.five_hour.is_none() && report.seven_day.is_none() {
        return Err("no readings");
    }
    Ok(report)
}

fn display(r: Option<Reading>, now: u64) -> String {
    let Some(r) = r else { return "--".into() };
    if !(0.0..=100.0).contains(&r.remaining) {
        return "invalid".into();
    }
    let reset = match r.reset {
        Some(t) if t <= now => return "reset passed".into(),
        Some(t) => {
            let m = (t - now).div_ceil(60);
            format!("{}h {:02}m", m / 60, m % 60)
        }
        None => "reset unknown".into(),
    };
    format!("{:5.1}%  {}", r.used(), reset)
}

fn valid_source(s: &Source) -> bool {
    if s.label.trim().is_empty() || s.label.chars().any(char::is_control) {
        return false;
    }
    if s.provider == "codex_windows" {
        return s.distro.is_empty()
            && s.user.is_none()
            && s.location.is_empty()
            && s.group.is_none();
    }
    matches!(s.provider.as_str(), "claude" | "codex" | "agy")
        && valid_name(&s.distro)
        && !s.location.is_empty()
        && s.user.as_deref().is_none_or(valid_name)
}

fn options(args: &[String]) -> Option<(bool, Option<&str>)> {
    let mut allow_agy = false;
    let mut only = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--allow-agy" if !allow_agy => allow_agy = true,
            "--only" if only.is_none() => only = Some(it.next()?.as_str()),
            _ => return None,
        }
    }
    Some((allow_agy, only))
}

fn main() {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if args.is_empty() {
        return portable::launch();
    }
    // Keep explicit terminal commands available without flashing a console in Explorer.
    unsafe {
        use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
    if args == ["--demo"] {
        return widget::run(vec![], false);
    }
    if args == ["--example"] {
        print!("{}", include_str!("../accounts.example.json"));
        return;
    }
    let widget_mode = args.first().is_some_and(|s| s == "--widget");
    if widget_mode || args.first().is_some_and(|s| s == "--snapshot") {
        args.remove(0);
    }
    let Some((allow, only)) = options(&args) else {
        eprintln!("Usage: quotabar [--widget | --snapshot] [--only LABEL] [--allow-agy] or quotabar --demo or quotabar --example");
        std::process::exit(2);
    };
    let path = portable::settings_path(false);
    let Some(mut sources) = portable::read(&path) else {
        eprintln!(
            "Check {} (1 to 4 entries). See accounts.example.json.",
            path.display()
        );
        std::process::exit(2);
    };
    if let Some(label) = only {
        sources.retain(|s| s.label == label);
        if sources.len() != 1 {
            eprintln!("--only requires exactly one matching label.");
            std::process::exit(2);
        }
    }
    if widget_mode {
        return widget::run(sources, allow);
    }
    let jobs: Vec<_> = sources
        .into_iter()
        .map(|s| {
            let label = s.label.clone();
            (label, thread::spawn(move || probe(&s, allow)))
        })
        .collect();
    let mut incomplete = false;
    println!("{:20} {:26} Weekly used", "Source", "5h used");
    for (label, job) in jobs {
        match job.join().unwrap_or(Err("worker failed")) {
            Ok(r) => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                let a = display(r.five_hour, now);
                let b = display(r.seven_day, now);
                incomplete |= !a.contains('%') || !b.contains('%');
                println!("{label:20} {a:26} {b}");
            }
            Err(e) => {
                incomplete = true;
                println!("{label:20} {e}");
            }
        }
    }
    if incomplete {
        std::process::exit(1);
    }
}

#[test]
fn selecting_a_label_does_not_authorize_agy() {
    assert_eq!(
        options(&["--only".into(), "Antigravity".into()]),
        Some((false, Some("Antigravity")))
    );
    assert_eq!(options(&["--only".into()]), None);
    assert_eq!(
        options(&["--allow-agy".into(), "--only".into(), "A".into()]),
        Some((true, Some("A")))
    );
}

#[test]
fn reset_boundaries() {
    let reading = || {
        Some(Reading {
            remaining: 0.,
            reset: Some(3600),
        })
    };
    assert_eq!(display(reading(), 0), "100.0%  1h 00m");
    assert_eq!(display(reading(), 3600), "reset passed");
    assert_eq!(display(None, 0), "--");
}
