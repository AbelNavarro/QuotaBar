# QuotaBar reference

Details behind the [README](../README.md): settings files, terminal commands, providers, privacy boundaries and building from source.

## Settings files

Double-click launch reads **quotabar.json** beside the executable and also recognizes an existing **accounts.json** there. Move your settings with the executable to keep your selections. The settings file contains labels and source locations. Never put tokens in it.

Menu choices are saved in **quotabar.settings.json** beside the accounts file.

## Widget behavior

The strip uses the primary taskbar and does not reserve space in it. It floats when the taskbar is on the left or right edge of the screen. A floating strip does not remember its position.

If you have configured Antigravity, confirm the executable path each time you launch to enable its CLI.

## Terminal commands

Run these commands from a trusted folder. Explicit terminal commands look for settings in that folder first, then beside the executable. Use only one configuration file per folder. If both exist, quotabar.json takes precedence.

~~~powershell
.\quotabar.exe --demo
.\quotabar.exe --snapshot | Out-Host
.\quotabar.exe --widget
~~~

Use `--widget --allow-agy` only if you accept repeated Antigravity CLI quota calls and possible CLI-managed login renewal. Each enabled source runs independently at the chosen interval, or sooner when a quota resets. Rate limits pause automatic polling for an hour at any interval. Refresh now skips that pause, so use it sparingly while Rate limited appears. On an expired Claude or Codex token the column shows Expired and pauses. Use the provider normally to renew the login, then choose Refresh now. It never prompts a model to refresh a token.

## Build from source and providers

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

## Releases

GitHub Actions builds and tests every change on Windows. Publishing a release attaches quotabar.exe and SHA256SUMS.txt to it. The tag must match the version in Cargo.toml.
