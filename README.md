# QuotaBar

**See your Claude Code and Codex usage limits in the Windows taskbar, for up to four accounts at once.**

![QuotaBar in the Windows taskbar, showing four accounts with usage bars and reset times](docs/taskbar.png)

Work login, personal login, Codex, all with different limits and reset times. QuotaBar shows them side by side, so you know which account still has room before you start a long task.

- **Every account in one place.** Mix Claude Code, Codex and Google Antigravity logins, even from different WSL2 distributions.
- **Both limits at a glance.** Five-hour usage on top, weekly usage below, each with the time until it resets.
- **Out of your way.** It lives in the taskbar, so it hides with it behind full-screen apps and games.
- **Nothing to install.** One small executable. No account, no telemetry.
- **Careful with your logins.** Claude and Codex credentials are only read, never changed or renewed, and checks use no model calls.

## Quick start

1. Download **quotabar.exe** from [Releases](https://github.com/AbelNavarro/QuotaBar/releases) and put it in its own folder.
2. Double-click it. The preview is unsigned, so Windows may show a warning. You can compare the file with SHA256SUMS.txt from the same release first.
3. Choose **Yes** to show the Codex login on this PC, or **No** to look around with sample data.

You need 64-bit Windows 10 or 11.

## Add your accounts

Right-click the strip and choose **Edit accounts**. List one to four accounts, in the order you want to see them:

```json
[
  {"label": "Work", "provider": "claude", "distro": "Ubuntu", "location": "~/.claude"},
  {"label": "Personal", "provider": "claude", "distro": "Debian", "location": "~/.claude"},
  {"label": "Codex", "provider": "codex_windows"}
]
```

Save the file, then quit and reopen QuotaBar.

| Account | provider | Also needs |
| --- | --- | --- |
| Claude Code in WSL2 | `claude` | `distro` and `location`, usually `~/.claude` |
| Codex in WSL2 | `codex` | `distro` and `location`, usually `~/.codex` |
| Codex on Windows | `codex_windows` | Nothing else |
| Google Antigravity CLI in WSL2 | `agy` | `distro` and `location`, the path to `agy` |

- Run `wsl --list` to see your distribution names. WSL2 accounts need Python 3 in that distribution.
- Two logins in one distribution work too. Point each `location` to its own configuration folder.
- Claude Code installed directly on Windows is not supported yet.
- Never put tokens or passwords in this file. QuotaBar uses the logins you already have.

## Everyday use

![Right-click menu with the refresh interval choices](docs/menu.png)

| To | Do this |
| --- | --- |
| Check all accounts now | Right-click > **Refresh now** |
| Change how often it checks | Right-click > **Refresh every** 5, 15, 30 or 60 minutes |
| Move it along the taskbar | Drag it sideways |
| Use a free window instead | Right-click > **Show in** > **Floating window** |
| Close it | Right-click > **Quit QuotaBar** |

**Amber** means a reset is near: within an hour for the five-hour limit, or a day for the weekly one. **Red** means the limit is used up.

If an account shows **Expired**, use that tool once to renew its login, then choose **Refresh now**.

## Good to know

- This is an early preview. Claude and Codex usage comes from undocumented endpoints that can change without notice.
- Four accounts take about 790 pixels, so on a small screen the strip can cover taskbar buttons. Drag it to a free spot.
- Antigravity is off until you allow it at each launch, because its own CLI may renew its login.

Terminal commands, error meanings, privacy details and build steps are in the [reference](docs/REFERENCE.md).

## License

Not chosen yet. No open-source license has been granted.

QuotaBar is a [Colluvio](https://colluvio.org) experiment. It is not affiliated with Anthropic, OpenAI or Google.
