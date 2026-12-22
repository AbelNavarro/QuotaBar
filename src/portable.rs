use crate::{valid_source, widget, Source};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    ptr::null_mut,
};
use windows_sys::{core::w, Win32::UI::WindowsAndMessaging::*};

const NATIVE: &str = "[\n  {\"label\":\"Codex\",\"provider\":\"codex_windows\"}\n]\n";

fn choose(dir: &Path) -> PathBuf {
    let own = dir.join("quotabar.json");
    let legacy = dir.join("accounts.json");
    if !own.exists() && legacy.is_file() {
        legacy
    } else {
        own
    }
}

pub fn settings_path(desktop: bool) -> PathBuf {
    if !desktop {
        if let Ok(dir) = env::current_dir() {
            let file = choose(&dir);
            if file.exists() {
                return file;
            }
        }
    }
    choose(
        &env::current_exe()
            .expect("Windows executable path")
            .with_file_name(""),
    )
}

fn parse(data: &[u8]) -> Option<Vec<Source>> {
    let list: Vec<Source> =
        serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data)).ok()?;
    ((1..=4).contains(&list.len()) && list.iter().all(valid_source)).then_some(list)
}

pub fn read(path: &Path) -> Option<Vec<Source>> {
    parse(&fs::read(path).ok()?)
}

fn dialog(message: &str, style: u32) -> i32 {
    let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            w!("QuotaBar"),
            style | MB_SETFOREGROUND,
        )
    }
}

fn create(path: &Path, contents: &str) -> std::io::Result<()> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?
        .write_all(contents.as_bytes())
}

fn open_editor(path: &Path) {
    let Some(root) = env::var_os("SystemRoot") else {
        return;
    };
    if Command::new(PathBuf::from(root).join("System32/notepad.exe"))
        .arg(path)
        .spawn()
        .is_err()
    {
        dialog(
            &format!(
                "Open {} in a text editor, then restart QuotaBar.",
                path.display()
            ),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// The accounts file this run uses. Only --widget prefers the current folder.
pub fn active_path() -> PathBuf {
    settings_path(!env::args_os().skip(1).any(|s| s == "--widget"))
}

pub fn interval_not_saved() {
    dialog(
        "The refresh interval could not be saved. It applies until you quit QuotaBar.",
        MB_OK | MB_ICONINFORMATION,
    );
}

pub fn edit() {
    let path = active_path();
    if !path.exists() && create(&path, include_str!("../accounts.example.json")).is_err() {
        dialog(
            "Could not create quotabar.json. Move QuotaBar to a writable folder and try again.",
            MB_OK | MB_ICONERROR,
        );
        return;
    }
    open_editor(&path);
    dialog(
        "Save your changes, then quit and reopen QuotaBar to load the updated accounts.",
        MB_OK | MB_ICONINFORMATION,
    );
}

pub fn launch() {
    let path = settings_path(true);
    let list = if !path.exists() {
        match dialog("Welcome to QuotaBar\n\nUse your existing Windows Codex login for read-only quota checks?\n\nYes — open the live widget and save the account choice next to the app.\nNo — preview four sample accounts without signing in.\nCancel — exit.\n\nRight-click the widget and choose Edit accounts to configure WSL2 sources.",MB_YESNOCANCEL|MB_ICONINFORMATION|MB_DEFBUTTON2){
            IDYES=>{
                if create(&path,NATIVE).is_err(){
                    dialog("Your selection could not be saved. QuotaBar will use Windows Codex for this session only.",MB_OK|MB_ICONINFORMATION);
                }
                parse(NATIVE.as_bytes()).unwrap()
            }
            IDNO=>return widget::run(vec![],false),
            _=>return,
        }
    } else if let Some(list) = read(&path) {
        list
    } else {
        if dialog(&format!("QuotaBar could not load {}.\n\nUse a JSON array with one to four accounts. Open the file in Notepad to fix it?",path.display()),MB_YESNO|MB_ICONWARNING)==IDYES{
            open_editor(&path);
        }
        return;
    };
    let agy: Vec<_> = list
        .iter()
        .filter(|s| s.provider == "agy")
        .map(|s| format!("{}: {}", s.distro, s.location))
        .collect();
    let allow= !agy.is_empty() && dialog(&format!("Enable Antigravity for this session?\n\nQuotaBar will run the following WSL executable(s) periodically with usage --json. The CLI may renew its own login. Only continue if you trust these paths.\n\n{}\n\nChoose No to leave AGY off.",agy.join("\n")),MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2)==IDYES;
    widget::run(list, allow);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_run_and_examples_are_valid() {
        assert_eq!(
            parse(NATIVE.as_bytes()).unwrap()[0].provider,
            "codex_windows"
        );
        assert_eq!(
            parse(include_bytes!("../accounts.example.json"))
                .unwrap()
                .len(),
            4
        );
        for bad in ["[]", "garbage", "[{}]"] {
            assert!(parse(bad.as_bytes()).is_none())
        }
    }
    #[test]
    fn legacy_config_is_respected_and_never_overwritten() {
        let dir = env::temp_dir().join(format!("quotabar-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let own = dir.join("quotabar.json");
        let legacy = dir.join("accounts.json");
        assert_eq!(choose(&dir), own);
        create(&legacy, NATIVE).unwrap();
        assert_eq!(choose(&dir), legacy);
        create(&own, NATIVE).unwrap();
        assert_eq!(choose(&dir), own);
        assert!(create(&own, "[]").is_err());
        assert_eq!(fs::read_to_string(&own).unwrap(), NATIVE);
        for file in [own, legacy] {
            fs::remove_file(file).unwrap()
        }
        fs::remove_dir(dir).unwrap();
    }
}
