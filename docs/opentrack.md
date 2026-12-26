# opentrack desktop guide

A tray (or menu-bar) dashboard for Claude Code and Codex: live session and weekly limits
with reset times and pacing, plus token usage and estimated cost from the same data `aitrack`
reads — including other machines synced through your aitrack data repo.

## What it shows

<img src="popup.png" alt="opentrack's popup with limits per provider, spend, the monthly budget and the top models" width="300">

The popup answers whether anything is about to run out and what was spent; the dashboard window has
the details.

- **Limits** — each provider's session and weekly limits as a bar with the reset time and pace under
  it, then the rest in smaller bars: Claude Code's per-model weekly limits and extra usage and
  Codex's credits. The provider that needs attention comes first. A small limit shows its reset time
  and pace on hover.
- **Pacing** — whether each limit is on track to last until it resets, with alerts when one is
  almost used up or on pace to run out. Settings picks how much left counts as almost used up
  (5, 10, 20 or 30%; 10% by default) and can add an alert for a weekly limit that resets within
  a day with over half of it left; that one also fires from the last limits read while they
  cannot be refreshed, as with an expired login. The tick on a bar is the even-pace
  marker: where usage would be now if the limit were used evenly until it resets. A bar is grey while its limit is on track and takes the warning or critical colour
  when it is not.
- **Spend** — under the limits, the popup shows the estimated cost and tokens of today, the last 7 and
  the last 30 days, a column per day for the last two weeks, and the three models that cost most.
  Numbers come from the same report builder as `aitrack usage`, so they match the CLI.
- **Budget** — set a monthly budget in Settings and the popup and the Overview page show the calendar
  month's estimated cost against it. It is the [`budget.monthly`](cli.md#configuration) the CLI uses, so
  setting it in either place sets both. It covers every machine, whatever tag the window is narrowed
  to, but not a provider that is turned off. An alert comes at 80% and when it is used up, once a
  month each; turn it off under Alerts. Nothing is blocked.
- **Dashboard window** — a resizable window opened with **Open dashboard** in the popup or **Dashboard** in the tray
  menu; it comes back where you left it. Cmd or Ctrl with 1 to 7 picks a page, with comma opens
  Settings, with R refreshes and with W closes it. Closing it leaves opentrack running in the tray.
  On macOS it has a Dock icon while open. Its pages:
  - **Overview** — cost for today, 7 days, 30 days and all time, every limit, cost per day stacked by
    provider, and a year of activity: a column per week from Monday with the current streak, the
    longest streak and the peak day. Hover a day for its cost.
  - **Trends** — cost over 30 or 90 days, or 52 weeks, stacked by model or by provider. Six models
    have a colour of their own, those used most lately first, and the rest is **Other**. Below, this month
    as it adds up beside the last one, with the forecast and the budget, and the models and projects
    that changed the most since the same time before, once your usage goes back that far. The forecast
    is an estimate: what the month has cost so far, plus the daily mean of the last 28 days for each
    day left. It needs a week of usage.
  - **Models** — every model used in the chosen period with its share, tokens and cost.
  - **Projects** — projects (the git `owner/repo` of the folder the work ran in), the same way; open
    one for the models used in it and their share of it. Days synced before 7.0 that mixed several models
    and projects, and compacted days, show as **Model not recorded**. Usage that no project explains is shown as `(unattributed)`, and
    work in folders without a remote as `(no remote)`. Older synced days stay unattributed. The
    numbers come from the same report builder as `aitrack top projects`.
  - **Machines** — with a synced data repo, the estimated cost per machine: its share of the period, a
    30-day activity strip on one scale for every machine, its local time when its timezone differs,
    and when it last synced. A machine that has not synced for three days is marked stale. This
    machine always shows its live logs. Open a machine for its split per provider and its top models.
    **Add tag** names a machine, such as `work` or `personal`: one tag per machine, set from any of
    them and pushed to the data repo at once. Once a machine has a tag, a strip on the pages about
    usage narrows every number to one tag or to the untagged machines; limits and the popup always
    cover everything. A machine still on aitrack 6 has to be updated before it can be tagged.
  - **Limits** — every provider's limits with their reset time and pace. Under them, a history of the last 180
    days: how full each limit typically got before it reset, how often it was used up and how long
    before its reset. It starts empty and fills while opentrack runs, leaves out windows without any
    use, and stays on this machine in `limit-history.json`; it is never synced or logged.
  - **Wrapped** — the year as a story to page through with a click, **Next** and **Back** or the arrow
    keys: tokens, a calendar of the days you worked, your model of each month, your weekdays, the
    estimated cost, how many projects there were and a summary. The numbers are those of
    `aitrack wrapped`. Earlier years with usage can be picked below. It counts projects without
    naming them.
- **Tray icon** — the opentrack "O" filled like a pie, coloured by pace. It follows the most used
  provider and limit by default; Settings picks a provider and session or weekly instead. Choose
  **Bars** for a rounded progress bar per available limit (session, weekly and model limits),
  grouped by provider in the order set in Settings, or **Icon** for
  the "O". Turn off **Colored** under Tray in Settings for monochrome; macOS adapts it to the menu-bar appearance.
  A limit whose reset has passed is left out until fresh numbers arrive.

Dates, times and numbers are written the US English way whatever the system language: a 12-hour
clock, commas between thousands and a decimal point. Costs are in US dollars and the interface
text is English only. Limit meters expose their value to screen readers, and the control that has
keyboard focus is outlined.

The popup opens next to the tray, takes the height of what it shows and hides when you click
elsewhere. **Keep open** in Settings turns it into a window that stays open and keeps the place you
drag it to by its footer. The footer's compact button switches to the
**compact view**: one line per enabled provider with its session limit, and the limit that needs
attention when there is one. Closing it hides
it; quit from the tray menu or the Quit button in Settings. Escape hides the popup, but not one
kept open. Settings and What's new open in the dashboard window. Starting opentrack while it is running
opens the running one's dashboard window, or its Settings with `opentrack --settings`.

## When something is wrong

- **Sign-in problems** say what to run. Sign in with that tool, then press Retry.
- **Rate limits** — a retry-after the provider stated cannot be skipped by Refresh or Retry; the
  provider shows how long is left and a link to its usage page. With no stated retry-after, Retry
  tries again at once.
- **No numbers** — while usage is loading, failed to load or does not exist yet, totals show a dash
  and say which, never `$0.00`. A real zero still shows `$0.00`.
- **Old limits** — a limit past its reset reads "Reset passed, waiting for new data". Limits kept
  from an earlier fetch show no pace. The footer's age is that of the oldest limits on screen.

## Where data comes from

opentrack reuses the logins your tools already saved and never writes to them:

| Provider    | Credentials read                                | Request                                          |
| ----------- | ----------------------------------------------- | ------------------------------------------------ |
| Claude Code | `~/.claude/.credentials.json` (macOS: Keychain) | `GET https://api.anthropic.com/api/oauth/usage`  |
| Codex       | `$CODEX_HOME/auth.json`, `~/.codex/auth.json`   | `GET https://chatgpt.com/backend-api/wham/usage` |

Tokens are not refreshed by opentrack: when one expires, the provider shows a message until you
next use that tool. With **Renew Claude login** in General on (off by default), opentrack runs `claude auth status`
in the background instead, which has Claude Code renew and save its own login without sending a prompt. It needs
the `claude` command installed. When Claude Code left more than one login behind, such as an old file beside the
Keychain item, the one that is still valid is used. When the macOS Keychain prompt is denied or goes unanswered, opentrack asks again only on Retry or Refresh, or after six hours. Codex limits need a ChatGPT login; an API-key-only Codex setup shows none.

Usage history comes from the local Claude/Codex logs. A provider turned off in Settings is neither
read nor contacted. Usage is merged with the other machines in your aitrack data repo when one is configured (`aitrack init`). opentrack
`git pull`s that repo every 30 minutes (can be turned off). It commits and pushes only when you
press the sync button, which does what `aitrack sync` does for the providers that are on, including refusing
a clone whose `origin` differs from `repoUrl`; that shows as a failed sync. The sync button does not
read the logs of a provider that is turned off: the days that provider already has in this machine's
synced file stay as they are (only [`compactAfterDays`](cli.md#compacting-old-history) still applies to them), and its newer usage is
pushed by the first sync after it is turned on again, as far as its logs still hold it. `aitrack sync` in the terminal has no such switch and always
syncs every provider.

**Sync settings** (off by default) shares the settings that mean the same on every machine through
that repo: the theme, limits shown as used or left, reset times, the providers' order and which
are on, alerts with their threshold and the unused-limit and budget alerts, the
compact view, and the tray's provider and limit. Start at login, the shortcut, Keep open, the
tray's style and colour and the two data repo switches stay with each machine. The shared settings
are one file, `opentrack/settings.json`, with the time they last changed, and the newest change
wins as a whole rather than key by key. opentrack takes a newer file over its own settings after a
pull, and a machine that turns the setting on takes what the repo already has, over anything
changed there before that. Changes made here
go out the next time you press the sync button, never on their own; with **Include other
machines** off, that is also the only time other machines' changes come in. When two machines push
at once, the later change is kept and the other machine takes it. With
[`encryptData`](cli.md#encrypting-the-synced-files) on, the file is encrypted like the machine
files and stays encrypted whichever machine rewrites it; a machine without the passphrase leaves
it alone and its sync says so.

A failed pull remains visible until recovery and retries after one minute; a successful
pull restores the 30-minute schedule. Failed local reads retain their own warning.
Quota and usage update times advance only after successful updates and survive app
restarts. Failed refreshes display the age of retained data. Mixed priced/unpriced
usage displays a partial estimate rather than implying a complete dollar total.

A failed refresh, sync or settings save shows its error with a Retry. Until a failed save
succeeds, settings shared by another machine do not replace the changes it holds.

Shortly after launch and every six hours, opentrack fetches `latest.json` from the latest
GitHub release. When it lists a newer version, opentrack offers **Install and restart**;
the download must carry a signature from the release key or it is refused. On Linux only
the AppImage updates itself; a `.deb` install is told of the new version without that action. A release withdrawn
after being offered stops being offered at the next check. Development builds never check.

The first time a version starts, after an update or a first install, opentrack shows a
banner the next time you open it: **Updated to 6.0.0** (or **opentrack 6.0.0** on a first install)
with **What's new** and a close button. What's new lists that version's changes to opentrack,
taken from the changelog built into the app, so nothing is fetched: its features, fixes and
performance work, plus breaking changes that name no other part of aitrack. **Full release
notes** below them opens the release on GitHub in your browser. Opening the notes or closing the
banner dismisses it for that version; **What's new** next to the version in Settings brings the
notes back at any time. A waiting update takes the banner's place until it is installed. A version
with no changes to opentrack shows neither, and development builds show no banner.

Settings and the last snapshot live in the app's data folder
(`~/Library/Application Support/dev.bircni.opentrack` on macOS, `%APPDATA%\dev.bircni.opentrack` on
Windows, `~/.local/share/dev.bircni.opentrack` on Linux): `settings.json`, `cache.json` (discarded
rather than migrated when its format is older), `window.json` (where the dashboard window was),
`limit-history.json` (see **Limits** above), and `opentrack.log`, with the previous run's in
`opentrack.log.1`. `settings.json` also remembers, for this machine only, which version's notes
you were shown. **Export…** next to Logs in Settings zips both logs to a place you choose, for
attaching to a bug report. There is no account, telemetry or backend. Besides providers and your data repo, opentrack only contacts GitHub: for the update
check, and for the pricing refresh the sync button runs like `aitrack sync` (at most daily).

### What the log holds

One line per event, as `<UTC time> <LEVEL> <topic> <what>`:

```
2026-11-19T08:15:02.114Z INFO  start version=5.2.0 os=macos arch=aarch64 install=app-bundle data_dir=~/Library/Application Support/dev.bircni.opentrack
2026-11-19T08:15:03.530Z INFO  quota provider=codex ok
2026-11-19T09:40:11.902Z WARN  quota provider=claude_code failed kind=Network: Claude Code request failed: timed out
2026-11-19T09:41:12.377Z INFO  quota provider=claude_code ok
```

- the start of a run: the version, the system and how opentrack was installed;
- per provider, whether its limits could be read, with the kind of failure and its message;
- whether usage could be read, the data repo pulled, the settings saved and shared, a tag or the
  budget saved (not which), and the cache written;
- what `aitrack sync` would print for a sync you start, which names this machine and counts its
  days, and why a sync failed;
- update checks and installs, and problems with the tray, notifications, the shortcut, starting at
  login, opening a provider's usage page, an unreadable file in its data folder, and
  another opentrack that holds the lock or does not answer.

A state is logged when it changes, not at every poll: a provider that fails the same way for an
hour is one line, and its recovery another. Each file stops at 256 KB, the older lines moving to
`opentrack.log.1`, so the two never exceed 512 KB.

The log holds no token counts, costs, limits, project names or alert texts. Credentials in URLs,
bearer tokens, Claude, Codex and git host tokens and the value of anything named `token`,
`password`, `passphrase` or `secret` are written as `***`, and the home folder as `~`. Git's own
error messages are logged as git wrote them, so they can name the data repo's URL. Read the
archive before attaching it to a public issue.

## Downloads

```sh
brew install --cask bircni/tap/opentrack   # macOS 13.5+, Apple Silicon
winget install bircni.opentrack            # 64-bit Windows
npx aitrack install-opentrack              # macOS (Apple Silicon), 64-bit Windows or Linux
```

The cask lives in [bircni/homebrew-tap](https://github.com/bircni/homebrew-tap), not in
Homebrew's own cask repository, which only accepts notarized apps. It removes the
quarantine flag after installing, since an app that is not notarized would otherwise be
refused by Gatekeeper. opentrack then updates itself, so `brew upgrade` leaves it alone
unless you pass `--greedy`.

`aitrack install-opentrack` fetches the same release the in-app updater uses, checks its
signature and installs it: on macOS it replaces `opentrack.app` in `/Applications`
(`--dir` for another folder), on Windows it runs the installer, and on Linux it writes
`opentrack.AppImage` to `~/.local/bin` (`--dir` for another folder).

Windows installers, macOS disk images (Apple Silicon, macOS 13.5+) and Linux AppImage and
`.deb` packages (x86_64) are also attached to the
[same GitHub releases](https://github.com/bircni/aitrack/releases) as aitrack. Choose the
`.exe` on Windows, or the `.dmg` on an Apple Silicon Mac and drag opentrack to Applications. On
Linux, run the `.AppImage` after `chmod +x`, or install the `.deb` with
`sudo apt install ./opentrack_*_amd64.deb`.

Windows builds are unsigned. macOS builds are ad hoc signed and are not notarized.
SmartScreen or Gatekeeper may block the first launch.

See [Contributing](../CONTRIBUTING.md#desktop-development) to build from source.

## Linux

Linux packages are built on Ubuntu 24.04 for x86_64; distributions with an older glibc may
not start them. The behaviour differs from macOS and Windows in a few places:

- **Tray icon** — shown through AppIndicator / StatusNotifierItem. KDE Plasma, Xfce, Cinnamon
  and Ubuntu's GNOME session show it; stock GNOME needs the AppIndicator extension. A tray
  click always opens the menu, so open the popup with **Open** there. The icon has no
  hover tooltip.
- **Display backend** — opentrack runs through X11 (XWayland in a Wayland session) so it can
  position the popup and register the global shortcut. Set `OPENTRACK_WAYLAND=1` to
  override this; the popup is then placed by the compositor, typically in the centre, and
  the shortcut only fires while an XWayland window has focus.
- **Popup position** — the popup opens in the top-right corner of the screen.
- **Global shortcut** — needs X11 or XWayland; without it Settings shows why it could not be
  registered.
- **Launch at login** — writes `~/.config/autostart/opentrack.desktop`, pointing at the
  AppImage or the installed binary. After moving the AppImage, start it once from its new
  place so the entry follows.
- **Credentials** — there is no Keychain to fall back on, so the files are the only source:
  Claude Code's `.credentials.json` in `$CLAUDE_CONFIG_DIR`, `~/.config/claude` or `~/.claude`, and
  Codex's `auth.json` in `$CODEX_HOME`, `~/.codex` or `~/.config/codex`.
- **Updates** — the AppImage replaces itself in place, so keep it in a folder you can write
  to. A `.deb` install cannot: it shows that a new version is available, and you install the new
  `.deb` from the GitHub release with your package manager.
- **AppImage** — needs FUSE 2 to start (`libfuse2`, or `libfuse2t64` on Ubuntu 24.04); use the
  `.deb` otherwise.

## Acknowledgements

opentrack follows the design of [OpenQuota](https://github.com/deviffyy/OpenQuota) (MIT), whose
provider research and pacing model it ports to Rust in aitrack-core. The provider
logos come from OpenQuota's frontend.
