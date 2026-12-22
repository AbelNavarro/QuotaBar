//! When each source is checked again, and the saved refresh interval.
use super::{Report, Source};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const MINUTES: [u64; 4] = [5, 15, 30, 60];
pub const DEFAULT_MINUTES: u64 = 15;
const RATE_LIMIT_PAUSE: u64 = 3600;

pub type Snapshot = Result<Report, &'static str>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Check now, even if the source is paused or waiting out a rate limit.
    Refresh,
    /// Use a new interval, counted from the last check.
    Every(u64),
}

/// What the last result allows the next automatic check to do.
#[derive(Debug, PartialEq)]
enum Next {
    /// Only an explicit refresh can help, for example after a new login.
    Paused,
    RateLimited,
    /// After the interval, or sooner when a quota resets in this many seconds.
    Interval {
        reset: Option<u64>,
    },
}

impl Next {
    fn after(result: &Snapshot, now: u64) -> Self {
        match result {
            Ok(report) => Next::Interval {
                reset: [&report.five_hour, &report.seven_day]
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r.reset?.checked_sub(now))
                    .min(),
            },
            Err("limited") => Next::RateLimited,
            Err(
                "auth"
                | "expired"
                | "identity"
                | "forbidden"
                | "missing_token"
                | "missing_account"
                | "store"
                | "skipped (requires --allow-agy)",
            ) => Next::Paused,
            Err(_) => Next::Interval { reset: None },
        }
    }

    fn seconds(&self, minutes: u64) -> Option<u64> {
        let interval = minutes * 60;
        match self {
            Next::Paused => None,
            Next::RateLimited => Some(RATE_LIMIT_PAUSE),
            Next::Interval { reset } => Some(reset.unwrap_or(interval).clamp(60, interval)),
        }
    }
}

/// Waits for the next check. Returns false once the widget is gone.
fn wait(commands: &Receiver<Command>, next: &Next, checked: Instant, minutes: &mut u64) -> bool {
    loop {
        let command = match next.seconds(*minutes) {
            None => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(s) => {
                commands.recv_timeout(Duration::from_secs(s).saturating_sub(checked.elapsed()))
            }
        };
        match command {
            Ok(Command::Every(m)) => *minutes = m,
            Ok(Command::Refresh) | Err(RecvTimeoutError::Timeout) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// Checks one source until the widget closes.
pub fn poll(
    source: &Source,
    mut minutes: u64,
    commands: Receiver<Command>,
    probe: impl Fn(&Source) -> Snapshot,
    publish: impl Fn(Snapshot) -> bool,
) {
    loop {
        let result = probe(source);
        let checked = Instant::now();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let next = Next::after(&result, now);
        // This result answers any refresh requested while it was being fetched.
        // Drain before publishing, so a later click always starts a new check.
        for command in commands.try_iter() {
            if let Command::Every(m) = command {
                minutes = m;
            }
        }
        if !publish(result) || !wait(&commands, &next, checked, &mut minutes) {
            return;
        }
    }
}

pub fn send(workers: &[Sender<Command>], command: Command) {
    for worker in workers {
        let _ = worker.send(command);
    }
}

#[derive(Deserialize, Serialize)]
struct Settings {
    refresh_minutes: u64,
}

/// Kept apart from the accounts file, which QuotaBar never rewrites.
pub fn settings_path(accounts: &Path) -> PathBuf {
    accounts.with_file_name("quotabar.settings.json")
}

pub fn load(path: &Path) -> u64 {
    fs::read(path)
        .ok()
        .and_then(|data| {
            let data = data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data);
            serde_json::from_slice::<Settings>(data).ok()
        })
        .map(|s| s.refresh_minutes)
        .filter(|m| MINUTES.contains(m))
        .unwrap_or(DEFAULT_MINUTES)
}

pub fn save(path: &Path, minutes: u64) -> io::Result<()> {
    let mut json = serde_json::to_string(&Settings {
        refresh_minutes: minutes,
    })?;
    json.push('\n');
    fs::write(path, json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reading;
    use std::{cell::Cell, sync::mpsc, thread};

    fn report(five: Option<u64>, seven: Option<u64>) -> Snapshot {
        let reading = |reset| {
            Some(Reading {
                remaining: 50.,
                reset,
            })
        };
        Ok(Report {
            five_hour: reading(five),
            seven_day: reading(seven),
            error: None,
        })
    }

    #[test]
    fn interval_applies_unless_a_reset_comes_first() {
        let far = Next::after(&report(Some(90_000), Some(500_000)), 0);
        for m in MINUTES {
            assert_eq!(far.seconds(m), Some(m * 60));
        }
        let soon = Next::after(&report(Some(1_600), None), 1_000);
        assert_eq!(soon.seconds(60), Some(600));
        assert_eq!(soon.seconds(5), Some(300));
        // Never faster than once a minute, and a past reset is ignored.
        assert_eq!(
            Next::after(&report(Some(1_001), None), 1_000).seconds(15),
            Some(60)
        );
        assert_eq!(
            Next::after(&report(Some(999), None), 1_000).seconds(15),
            Some(900)
        );
        assert_eq!(Next::after(&Err("timeout"), 0).seconds(30), Some(1800));
    }

    #[test]
    fn a_short_interval_never_overrides_rate_limits_or_pauses() {
        for m in MINUTES {
            assert_eq!(Next::after(&Err("limited"), 0).seconds(m), Some(3600));
            for e in ["expired", "auth", "skipped (requires --allow-agy)"] {
                assert_eq!(Next::after(&Err(e), 0).seconds(m), None);
            }
        }
    }

    #[test]
    fn interval_changes_count_from_the_last_check() {
        let (tx, rx) = mpsc::channel();
        let next = Next::Interval { reset: None };
        let mut minutes = 60;
        let Some(checked) = Instant::now().checked_sub(Duration::from_secs(600)) else {
            return; // Too soon after boot to represent an earlier check.
        };
        // Ten minutes after a check, choosing five minutes makes it due at once.
        tx.send(Command::Every(5)).unwrap();
        assert!(wait(&rx, &next, checked, &mut minutes));
        assert_eq!(minutes, 5);
        // Choosing thirty keeps waiting, so closing the widget is what ends it.
        tx.send(Command::Every(30)).unwrap();
        drop(tx);
        minutes = 60;
        assert!(!wait(&rx, &next, checked, &mut minutes));
        assert_eq!(minutes, 30);
    }

    #[test]
    fn refresh_wakes_paused_sources_and_merges_clicks_during_a_check() {
        let source: Source =
            serde_json::from_str(r#"{"label":"Codex","provider":"codex_windows"}"#).unwrap();
        let (tx, rx) = mpsc::channel();
        let (out, results) = mpsc::channel();
        let clicks = tx.clone();
        let worker = thread::spawn(move || {
            let first = Cell::new(true);
            poll(
                &source,
                15,
                rx,
                |_| {
                    if first.replace(false) {
                        clicks.send(Command::Refresh).unwrap();
                        clicks.send(Command::Refresh).unwrap();
                    }
                    Err("expired")
                },
                |r| out.send(r.err()).is_ok(),
            )
        });
        let limit = Duration::from_secs(5);
        assert_eq!(results.recv_timeout(limit), Ok(Some("expired")));
        // Clicks during the first check, or a new interval, start nothing.
        tx.send(Command::Every(5)).unwrap();
        assert!(results.recv_timeout(Duration::from_millis(200)).is_err());
        tx.send(Command::Refresh).unwrap();
        assert_eq!(results.recv_timeout(limit), Ok(Some("expired")));
        drop(results);
        tx.send(Command::Refresh).unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn settings_round_trip_and_bad_values_use_the_default() {
        let dir = std::env::temp_dir().join(format!("quotabar-refresh-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = settings_path(&dir.join("accounts.json"));
        assert_eq!(path, dir.join("quotabar.settings.json"));
        assert_eq!(load(&path), 15);
        for m in MINUTES {
            save(&path, m).unwrap();
            assert_eq!(load(&path), m);
        }
        for bad in [
            "",
            "[]",
            r#"{"refresh_minutes":0}"#,
            r#"{"refresh_minutes":7}"#,
        ] {
            fs::write(&path, bad).unwrap();
            assert_eq!(load(&path), 15);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
