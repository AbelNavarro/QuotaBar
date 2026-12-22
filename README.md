# QuotaBar

A [Colluvio](https://colluvio.org) experiment for checking coding quotas across WSL2 environments from Windows.

See five-hour and weekly quotas side by side for up to four logins. From 0.2.1, the Windows overlay and terminal show **percentage used** and time to reset. Bars fill as usage increases. The 0.2.0 preview displays remaining quota.

## Windows preview

Download **quotabar.exe** from [GitHub Releases](https://github.com/AbelNavarro/QuotaBar/releases). The preview is unsigned. Compare its SHA-256 with the release checksum. Put it in a trusted folder and **double-click**. No installer is needed.

On first launch choose **Yes** to check your existing Windows Codex login, **No** for an offline demo, or **Cancel** to exit. Demo mode and Windows Codex need no WSL or Python. Right-click the widget and select **Edit accounts** to open the settings in Notepad. Save, quit and reopen the widget to apply changes.

Double-click launch reads **quotabar.json** beside the executable and also recognizes an existing **accounts.json** there. Move your settings with the executable to keep your selections. The settings file contains labels and source locations. Never put tokens in it. If you have configured Antigravity, confirm the executable path each time you launch to enable its CLI.

Right-click and choose **Refresh now** to check every account immediately. **Refresh every** sets the automatic interval to 5, 15 (default), 30 or 60 minutes. The change applies at once and is saved in **quotabar.settings.json** beside the accounts file.

QuotaBar sits inside the taskbar, next to the notification area, and hides with it behind full-screen games and videos. Drag it sideways if it covers your taskbar buttons. The position is saved. Choose **Show in > Floating window** for a free window above everything else. QuotaBar also floats when the taskbar is on the left or right edge of the screen.

**Right-click and choose Quit QuotaBar to exit.** Press Esc to dismiss the menu. In the older v0.2.0 preview, right-click exits immediately. The top row is five hours and the lower row is seven days. The pill beside each percentage shows the time until that quota resets. Amber means the reset is near: within an hour for five-hour quotas, or a day for weekly ones. Red means the quota is used up. The strip uses the primary taskbar and does not reserve space in it. A floating strip does not remember its position.

### Optional terminal controls

Run these commands from a trusted folder. Explicit terminal commands look for settings in that folder first, then beside the executable. Use only one configuration file per folder. If both exist, quotabar.json takes precedence.

~~~powershell
.\quotabar.exe --demo
.\quotabar.exe --snapshot | Out-Host
.\quotabar.exe --widget
~~~

Use `--widget --allow-agy` only if you accept repeated Antigravity CLI quota calls and possible CLI-managed login renewal. Each enabled source runs independently at the chosen interval, or sooner when a quota resets. Rate limits pause automatic polling for an hour at any interval. Refresh now skips that pause, so use it sparingly while Rate limited appears. On an expired Claude or Codex token the column shows Expired and pauses. Use the provider normally to renew the login, then choose Refresh now. It never prompts a model to refresh a token.

## Build from source

Use a Windows Rust toolchain with a working linker and resource compiler (Windows SDK or MinGW windres). The multiresolution icon is embedded during the build. Its generator is in assets/make-icon.ps1. Each selected WSL2 distribution needs /usr/bin/python3 (3.9 or later recommended), GNU timeout, and an existing provider login. No pip dependencies. Use only distributions, executables and configuration files you trust.

~~~powershell
cargo build --locked
if (!(Test-Path accounts.json)) { Copy-Item accounts.example.json accounts.json }
~~~

Edit the local accounts.json before running. The example uses placeholder labels and distro names. Check the names with `wsl --list --verbose`. Each entry accepts an optional Linux `user` and uses the distro default otherwise. Use a Linux absolute path or a path starting with ~/ in that user's home. One to four entries are supported. Each entry follows the current login at its location, so check labels after changing accounts.

~~~powershell
.\target\debug\quotabar.exe --snapshot | Out-Host
~~~

To check a single login, use `quotabar.exe --only "Claude A"` with the exact label from accounts.json. An absent or ambiguous match stops the run before contacting any provider. PowerShell files saved with a UTF-8 byte order mark are accepted.

For Codex, missing_account and missing_token indicate incomplete local credentials. A rejected request returns auth, or expired when the rejected token also carries a past expiration time. The timestamp is a diagnostic hint only. The probe never uses token claims to choose an identity, sign in, or retry.

To include Google Antigravity CLI, check the installed version and path first. Its own authentication may refresh and save credentials. Run only if that is acceptable.

~~~powershell
.\target\debug\quotabar.exe --allow-agy
~~~

| Provider | Location | Behavior |
| --- | --- | --- |
| claude | Claude Code configuration directory | Reads existing file-backed OAuth credentials. Expired tokens return expired. No prompt or login command. |
| codex | CODEX_HOME directory | Requires ChatGPT file authentication and a matching response account ID. Explicit non-file stores are unsupported. For explicit store settings use Python 3.11+. |
| codex_windows | Omit distro, user and location | Reads the native Windows Codex file session. No CLI invocation or login renewal. |
| agy | Path to the Linux agy executable | Calls [agy usage --json](https://antigravity.google/docs/cli/commands/usage/) (v1.5.22+). Set group to an exact reported name. Default is Gemini Models. |

To follow the Windows Codex login, use `{"label":"Codex","provider":"codex_windows"}` in your local array. This reads auth.json under the Windows process's CODEX_HOME or, when unset, %USERPROFILE%\.codex. The usage response must match the requested account ID. Windows and WSL sessions expire independently. There is no automatic switch between them.

## Boundaries

The Rust host sends an embedded Python reader over stdin to each selected WSL distribution. Starting a probe can start a stopped distribution. Claude and Codex use direct HTTPS GET requests to undocumented usage endpoints on api.anthropic.com and chatgpt.com. These endpoints and response formats may change. The reader does not follow redirects, refresh these logins or call model endpoints. It assumes default file storage when Codex has no explicit store setting. Confirm that the file is current before use. Shell aliases and interactive settings are not loaded.

WSL credentials stay in their selected Linux environment. The native Windows reader contacts ChatGPT directly from Windows. No disk cache, telemetry, installation or changes to existing widgets. Only widget mode polls in the background. Never commit accounts.json, credentials or provider output. The AGY process is third-party software with its own behavior.

In terminal mode a missing period displays --. Expired windows display reset passed. A missing reset time is shown as unknown. The single check makes no automatic retries. Exit codes are 0 for complete results, 1 for partial or skipped results, 2 for invalid configuration or arguments. Check the selected file and distro for missing, the current login for auth or expired, and provider compatibility for schema, group or identity. Respect rate limits if limited appears.

## Offline tests

~~~powershell
cargo test --locked
python -B -m unittest discover -s tests -v
~~~

The tests use synthetic data. No provider account is required.

## Project status

Public prototype. License selection is pending. No open-source license has been granted yet.
