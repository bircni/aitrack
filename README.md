<div align="center">

# aitrack + opentrack

**Your AI coding usage in the terminal and the menu bar.**

Track Claude Code and Codex with two apps built on the same usage data:
**aitrack** for reports and git sync, **opentrack** for live limits and a desktop dashboard.

[![npm version](https://img.shields.io/npm/v/aitrack?color=cb3837&logo=npm)](https://www.npmjs.com/package/aitrack)
[![CI](https://github.com/bircni/aitrack/actions/workflows/ci.yml/badge.svg)](https://github.com/bircni/aitrack/actions/workflows/ci.yml)
[![license](https://img.shields.io/npm/l/aitrack?color=blue)](LICENSE)

[Install the CLI](#aitrack-command-line-app) · [Download the desktop app](https://github.com/bircni/aitrack/releases) · [Documentation](#documentation)

</div>

## Choose your app

|                | aitrack                                   | opentrack                                              |
| -------------- | ----------------------------------------- | ------------------------------------------------------ |
| Where it runs  | Terminal on macOS, Windows and Linux      | macOS menu bar, Windows and Linux system tray          |
| Main use       | Usage reports, heatmaps, exports and sync | Live limits, spend at a glance and a usage dashboard   |
| Providers      | Claude Code and Codex                     | Claude Code and Codex                                  |
| Install        | npm / npx                                 | Download a desktop installer                           |
| Shared history | Optional git repo you control             | Reads the same history and can sync from the dashboard |

Use either app on its own, or both together. There is no aitrack account or telemetry.

## aitrack command-line app

Preview your local usage without configuring a sync repo:

```sh
npx aitrack show --tui
npx aitrack usage today
npx aitrack show
```

Or install the CLI once:

```sh
npm install -g aitrack
```

aitrack is a native binary for macOS (Apple Silicon), Linux (x86_64, arm64) and Windows (x86_64).
npm picks the right one; `npx` and `npm` need Node.js 18+, aitrack itself does not. The binaries
are also attached to each [GitHub release](https://github.com/bircni/aitrack/releases). Git is
needed for cross-machine sync.

<img src="docs/heatmap.png" alt="aitrack heatmap showing daily usage, token totals, estimated cost and streaks" width="720">

- View daily usage by provider and model, or choose a calendar or rolling period.
- Compare usage with the previous period and rank your busiest days, models or projects.
- Recap your year with `aitrack wrapped`.
- Render PNG heatmaps and export PDF or CSV reports.
- Inspect machine totals and sync Claude Code and Codex history across computers.

```sh
aitrack usage thismonth --compare
aitrack top projects
aitrack usage month --dir
aitrack export month --csv
```

[CLI guide: commands, configuration and data sources](docs/cli.md)

## opentrack desktop app

See how much of your allowance is left without leaving your work. opentrack shows live
provider limits alongside the usage history and cost estimates used by aitrack.

<img src="docs/dashboard.png" alt="opentrack's dashboard window with cost tiles, the monthly budget, both providers' limits and the cost per day" width="720">

- Session, weekly and per-model limits where the provider exposes them, and a history of how often each ran out.
- Reset times, pacing indicators and notifications when limits are running low.
- A dashboard window with breakdowns by model, project and machine, a year of activity and your year recapped.
- Trends over 30 days to a year, with a forecast for the month and a monthly budget that alerts you.
- Tags for your machines, such as work and personal, to look at one group at a time.
- A configurable tray icon or bars for your available limits, with colour or monochrome rendering.
- A tray popup with limits and spend, a compact view, a keep-open mode, global shortcut and optional launch at login.

Install opentrack with Homebrew on macOS 13.5+ (Apple Silicon), winget on x86_64 Windows, or
with the CLI on Apple Silicon macOS or x86_64 Windows or Linux:

```sh
brew install --cask bircni/tap/opentrack
winget install bircni.opentrack
npx aitrack install-opentrack
```

Or download it from [GitHub Releases](https://github.com/bircni/aitrack/releases):

| Platform                   | Download         | Install                                                |
| -------------------------- | ---------------- | ------------------------------------------------------ |
| Windows                    | `.exe` installer | Run the installer                                      |
| macOS 13.5+, Apple Silicon | `aarch64.dmg`    | Open the disk image and drag opentrack to Applications |
| Linux x86_64               | `amd64.AppImage` | Make it executable and run it                          |
| Debian, Ubuntu x86_64      | `amd64.deb`      | `sudo apt install ./opentrack_*_amd64.deb`             |

opentrack checks GitHub for new releases and offers to install them from the dashboard.

The desktop app is self-contained; you do not need Node.js or the CLI to view local usage and
limits. Sign in to Claude Code or Codex as usual: opentrack
reads their saved credentials. Codex live limits require a ChatGPT login.

Windows builds are unsigned; macOS builds are ad hoc signed and not notarized.
SmartScreen or Gatekeeper may block the first launch. On Linux the tray icon needs a desktop
with AppIndicator support; see the [Linux notes](docs/opentrack.md#linux).

[Desktop guide: limits, credentials, settings and sync](docs/opentrack.md)

## Share history across machines

Create an empty git repository you control, then run the CLI on each machine:

```sh
aitrack init
aitrack sync
```

Use the same remote and a different, stable machine name for each computer. Your normal
git credentials handle authentication. The desktop app reads the same configured repo,
can pull history automatically, and pushes local usage when you press Sync.

You can use both apps locally without setting up a repo.

## Your data and cost estimates

Claude Code and Codex usage comes from local session logs. opentrack also
requests live limits from each provider using the credentials that provider's tool saved.
Credentials are never written to your usage repo. Synced files do hold your machine name,
timezone, and daily usage by model and project (`owner/repo`, which can name a private
repository), so keep the repo private or turn on
[`encryptData`](docs/cli.md#encrypting-the-synced-files). [Security & privacy](SECURITY.md)
lists everything that leaves your machine.

Costs are **API-equivalent estimates**, based on model pricing and token/cache counts.
They show the pay-as-you-go value of your usage, not your subscription bill.

## Documentation

- [CLI guide](docs/cli.md) — commands, reports, configuration, sync and data format.
- [Desktop guide](docs/opentrack.md) — live limits, credentials and desktop behaviour.
- [Architecture](docs/architecture.md) — how the data flows and how the apps fit together.
- [Security & privacy](SECURITY.md) — what leaves your machine and what stays local.
- [Contributing](CONTRIBUTING.md) — development setup, project layout, checks and releases.
- [Changelog](CHANGELOG.md) — changes across both apps.

## Acknowledgements

opentrack's provider research and pacing model build on [OpenQuota](https://github.com/deviffyy/OpenQuota) (MIT).

## License

[MIT](LICENSE)
