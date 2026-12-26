# aitrack CLI guide

[Back to the overview](../README.md) · [Desktop app](opentrack.md)

## Reports

A live terminal table (`aitrack show --tui`) — same data also renders to a PNG heatmap via `aitrack show`:

```text
┌─────────────┬──────┬────────┬────────┬────────┬───────────┬─────────┬────────────┐
│ Provider    │ Days │  Input │ Output │  Total │ Est. cost │  Streak │ Peak month │
├─────────────┼──────┼────────┼────────┼────────┼───────────┼─────────┼────────────┤
│ Claude Code │   28 │ 184.2M │   1.4M │ 185.6M │   $142.80 │ 12 / 12 │ May 2026   │
│ Codex       │   64 │ 612.0M │   3.1M │ 615.1M │   $318.40 │   0 / 9 │ Apr 2026   │
├─────────────┼──────┼────────┼────────┼────────┼───────────┼─────────┼────────────┤
│ TOTAL       │   92 │ 796.2M │   4.5M │ 800.7M │   $461.20 │       — │ —          │
└─────────────┴──────┴────────┴────────┴────────┴───────────┴─────────┴────────────┘
```

Today at a glance (`aitrack usage today`):

```text
┌─────────────┬────────┬─────────────┬────────┐
│ Provider    │ Tokens │ Model       │  Price │
├─────────────┼────────┼─────────────┼────────┤
│ Claude Code │  31.5M │ Opus 4.8    │ $25.38 │
│ Claude Code │ 827.0K │ Sonnet 4.6  │  $0.47 │
│ Codex       │  12.4M │ GPT-5 Codex │  $6.40 │
├─────────────┼────────┼─────────────┼────────┤
│ TOTAL       │  44.7M │             │ $32.25 │
└─────────────┴────────┴─────────────┴────────┘
```

---

## Quick start

**Preview instantly — no setup required:**

```sh
npx aitrack show --tui     # stats table from local Claude/Codex
npx aitrack usage today    # today's usage, per provider + model
npx aitrack show           # heatmap PNG from the same local-first read
```

Your local data is staged at `~/.config/aitrack/pending/data/` so a later `init` can adopt it into your repo.

**Then, to sync across machines:**

```sh
# 1. Create an EMPTY git repo (no README/license) — e.g. github.com/new → "aitrack-data"
# 2. Configure + clone it locally:
npx aitrack init

# 3. Push this machine's data:
npx aitrack sync

# 4. View everything, from any machine:
npx aitrack show
```

`init` asks for your repo's remote URL (SSH or HTTPS — whatever you normally use) and a stable machine name, then clones the repo to `~/.config/aitrack/repo/`. An existing clone whose `origin` differs from the URL you enter is replaced only after you confirm, and the prompt says if any of its commits are on no remote, and how many; if the new clone fails, the old clone and config stay. Declining a prompt or pressing Ctrl-C exits 1 with nothing changed. A config file that cannot be read is reported, and `init` asks before overwriting it; `config list`, `get` and `set` refuse to run on it, and reports warn once on stderr and run without it.

Without a terminal, pass `aitrack init --repo <url> --machine <name>`. `--machine` may be left out when the config already has one. A missing answer exits 2 before anything changes, and so does anything that needs a confirmation: replacing a clone or overwriting an unreadable config.

The machine name defaults to the short hostname (the part before the first dot) and becomes `data/{machineId}.json`. `show` always reads **fresh local** Claude/Codex data, so you never need to `sync` first just to preview.

### Multiple machines

Run `aitrack init` once per machine with the **same** repo URL, choose a unique, stable, filename-safe machine name for each one, then run `aitrack sync`. Distinct `data/{machineId}.json` files avoid merge conflicts. Changing the ID through `aitrack config set machineId ...` or by rerunning `init` migrates that machine's pending and synced file; a conflicting target is rejected rather than overwritten.

---

## Commands

| Command                                | What it does                                                                                                                                                                                                                                                    |
| -------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `aitrack init`                         | Configure a remote and stable machine ID, then clone the data repo                                                                                                                                                                                              |
| `aitrack sync`                         | Read local data, write it to the cloned repo, and push (`--dry-run` previews, `--verify` fails if commits remain unpushed, `--json` for scripts)                                                                                                                |
| `aitrack show`                         | Merge all sources and render a heatmap PNG (add `--tui` for a terminal table)                                                                                                                                                                                   |
| `aitrack usage <window>`               | Usage by provider and model for a rolling, calendar, or custom window (`--watch [seconds]` redraws it in place)                                                                                                                                                 |
| `aitrack statusline` | Print a status line for Claude Code: what this session and today cost, and how much of the 5-hour and weekly limits is used |
| `aitrack export [window] [...]`        | Export the same windows as an itemized PDF, or `--csv` (defaults to `month`)                                                                                                                                                                                    |
| `aitrack top [days\|models\|projects]` | Rank busiest days, most-used models or projects by cost (or `--sort tokens`)                                                                                                                                                                                    |
| `aitrack wrapped` | Recap a calendar year: tokens, estimated cost, active days, streak, busiest day, months and top models |
| `aitrack machines`                     | Per-machine totals, timezone, and last sync time, marked `(stale)` after three days without a sync and `not synced` before the first one, including before `init` (this machine includes fresh local logs; costs match `usage`, and a known zero shows `$0.00`) |
| `aitrack recompute-costs`              | Refresh costs: re-read local JSONL; reprice other machines from stored cache. `--replace-local` rebuilds this machine from the logs and drops synced days they no longer cover; see [How it works](#how-it-works)                                               |
| `aitrack doctor`                       | Check git, config, source paths, sync health, and pricing                                                                                                                                                                                                       |
| `aitrack completion <shell>`           | Print a `bash`, `zsh` or `fish` completion script, e.g. `eval "$(aitrack completion zsh)"` (zsh registers it only after `compinit` has run)                                                                                                                     |
| `aitrack config list\|get\|set`        | Inspect or update supported configuration keys                                                                                                                                                                                                                  |
| `aitrack install-opentrack`            | Download the latest opentrack desktop app, verify its release signature and install it (`--dir` picks the macOS or Linux folder)                                                                                                                                |

**Usage and export windows:** `today`, `yesterday`, `date <YYYY-MM-DD>`, `range <from> <to>`, `thisweek`, `lastweek`, `week` (rolling 7 days), `thismonth`, `lastmonth`, `month` (rolling 30 days), `last <n>` (at most 36500), `year`, and `all`.

**Provider selection:** `--providers <list>` accepts comma-separated `claude` and `codex` values and works with `show`, every `usage` window, `export`, `top` and `wrapped`. Both are selected by default. Filtered reports read only selected local providers. `show` and sync still read complete local-machine data when staging requires it.

**`show` flags:** `--tui` (terminal table instead of PNG), `--all` (single merged heatmap), `--dark` (dark mode), `--no-open` (don't auto-open the PNG), `-o <path>` (output path, default `aitrack.png` in the current directory; ignored with `--tui`, with a note on stderr), and `--year <year>` (filter to one calendar year). When no day matches, it writes and opens nothing, so an earlier PNG stays.

**JSON output:** add `--json` to `sync`, `show`, `usage`, `export`, `top`, `wrapped`, `machines`, `recompute-costs`, `doctor`, `config list`, `config get` or `install-opentrack` for scripting. Stdout then holds exactly one document shaped `{ "command": "...", ... }`; progress lines go to stderr. A failure keeps its non-zero exit code and prints `{ "command": "...", "error": "..." }` on stdout instead. That includes a bad option or argument, where the usage hint goes to stderr; `command` is `aitrack` for an unknown command.

| Command                      | Fields besides `command`                                                                             |
| ---------------------------- | ---------------------------------------------------------------------------------------------------- |
| `sync`                       | `message`, `pushed`, `days`, `dryRun`                                                                |
| `show --tui`                 | `mode: "tui"`, `providers` (numeric stats per provider), `total` (or `null`), `year` (with `--year`) |
| `show`                       | `mode: "png"`, `path` (the PNG is still opened unless `--no-open`)                                   |
| `export`                     | `path` (as given), `format`, `rowCount`, `windowLabel`                                               |
| `recompute-costs`            | `changed` (files rewritten), `pushed`                                                                |
| `config list` / `config get` | `action`, `values` and `resolvedMachineId` / `key` and `value` (`null` when unset)                   |
| `install-opentrack`          | `version`, `path` (`null` on Windows)                                                                |
| `usage`, `top`, `wrapped`, `machines` | the report; `doctor` adds `checks` and `hasFailures`                                                 |

An empty result keeps these keys at their empty values and adds `message`: `show` has `path: null`, or `providers: []` and `total: null` with `--tui`; `export` has `path: null`, `rowCount: 0` and `windowLabel` (`null` when there is no usage at all); `machines` has `machines: []`; `usage --compare` has `comparison: null`.

`aitrack usage <window> --short` prints one line (`$12.34 · 44.7M tokens`, nothing for an empty window) for status bars and prompts. `--json` wins over it, and it wins over `--compare`; either way a note on stderr says which flag was ignored.

`aitrack statusline` reads the JSON Claude Code pipes to its status line and prints `$0.42 session · $12.34 today · 5h 24% · 7d 41%`. Add it to `~/.claude/settings.json`:

```json
{ "statusLine": { "type": "command", "command": "aitrack statusline" } }
```

The session cost and the limits are Claude Code's own numbers; limits show only on a Claude subscription, after the first reply. Today's cost is the one `aitrack usage today` reports, with every synced machine and provider. What is not known is left out.

**Exit codes:**

| Code | Meaning                                                                                                                                                                                                                                                             |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `0`  | Success (also `--help`, `--version`, and `doctor` with only `ok` and `warn` checks)                                                                                                                                                                                 |
| `1`  | Runtime failure: no config, network or repository errors, unreadable data, a declined `init`, or a `doctor` check reporting `fail`                                                                                                                                  |
| `2`  | Usage error: unknown command, option or config key, an invalid value, `usage --watch --json`, `usage all --compare`, `--watch` without a terminal, `init` without a terminal and the flags it needs, or `config set repoUrl` that differs from the clone's `origin` |

**Colour:** a non-empty `NO_COLOR` turns colour off unless `FORCE_COLOR` is set.

**Watching:** `aitrack usage <window> --watch [seconds]` redraws the report in place every 30 seconds by default (minimum 5). It needs an interactive terminal and cannot be combined with `--json`. Ctrl-C stops it; the interrupt ends the process, so a shell reports 130 on macOS and Linux, not one of the codes above.

**`export` flags:** `-o <path>` (output path, default `aitrack-receipt.pdf`) and `--csv` (write a spreadsheet-friendly CSV — raw token counts, one row per provider+model plus a `TOTAL` row — instead of the PDF receipt; the default path becomes `aitrack-receipt.csv`, an explicit `-o` is used as given). `-o -` is rejected as a usage error, since neither `show` nor `export` writes to stdout; pass `./-` for a file of that name. With `--json`, `show` reports the absolute path and `export` the path as given.

Relative windows (`today`, `thisweek`, and the other windows anchored on today) are evaluated in each machine's recorded timezone. `date` and `range` use the stored date keys as written. A heatmap still draws those keys on one grid; `show` says so when the machines are not in the same zone.

**Period comparison:** add `--compare` to any finite `usage` window to compare tokens, estimated
cost, and per-model movement with the equivalent previous period. Calendar-to-date windows compare
the same elapsed days—for example, `aitrack usage thisweek --compare` compares this week so far with
the same weekdays last week. Comparison data is also included with `--json`.

**`top` flags:** `[days|models|projects]` (default `days`), `-n, --limit <n>` (default 10), `--sort tokens|cost` (default `cost`), `--year <year>`, and `--since <YYYY-MM-DD>` / `--until <YYYY-MM-DD>` for an explicit inclusive date range.

### Wrapped

`aitrack wrapped` recaps the current calendar year so far, or `--year <year>`. Models, months and the
busiest day are ranked by tokens, and the year is compared with the same days of the year before
when those have usage. Costs add up the same model rows as `aitrack usage`. Only the number of
projects is shown, since names can give away private repositories: `--projects` lists the top five.
`--no-cost` leaves out every cost, `--providers` limits the recap, and `--json` prints it for scripts.

### Usage by project

A project is the git `origin` of the folder the work happened in, written `owner/repo`: SSH, scp-style and HTTPS remotes, with or without `.git`, all give the same name, lower-cased. Only that name is stored. Never the host, credentials, a local path or a branch.

- **Codex** sessions record the repository URL; when one is missing, or for **Claude Code**, aitrack runs `git -C <cwd> remote get-url origin` on the directory recorded in the transcript (once per directory per run). A directory that is gone, is not a repository or has no `origin` counts as `(no remote)`.
- `aitrack usage <window> --dir [path]` filters the report to the project of that folder (default: the current directory) and includes every session of that repository, whatever subfolder it ran in. It works with `--json`, `--compare`, `--short` and `--watch`. A project has no model split, so each provider is one `(all models)` row. The output names the project and states what it cannot see: other machines (only the days they synced with project data) and tokens that were never attributed.
- A folder without an `origin` is matched by working-directory prefix on this machine only, with a note saying so. Those paths stay in this machine's local cache and are never synced; other machines' work in the same folder is not found.
- `aitrack top projects` ranks projects like the other kinds (`--limit`, `--sort`, `--since`, `--until`, `--year`, `--json`). Work no project explains shows up as `(unattributed)`.

**Encryption and repricing.** With `encryptData` on, `byProject` is encrypted with the rest of the file. A project has no per-model split to reprice from, so `recompute-costs` rescales a day's project costs by the same factor as the day's total, but only when the projects cover every token of that day; otherwise it leaves them as stored. Days re-read from the local logs get freshly priced project costs. Compacted days are never repriced, so their project costs do not change either. A malformed `byProject` is ignored with a warning (the day and the file still load).

**Backfill.** Synced files gain an optional per-day, per-provider `byProject` map (`{ "owner/repo": tokens and cost }`), written by `sync` without a schema bump: older aitrack versions ignore it, and files without it still load. The next `sync` adds it for every day the local logs still cover, including days already compacted. Days whose logs were pruned before this version, and other machines' days until they sync with a new version, stay unattributed: there is no way to derive their projects afterwards. The unattributed part of a day is its total minus its `byProject`, and reports show it as `(unattributed)` where it matters. Parse caches rebuild once because they now store the project.

**`doctor` checks** include warnings for a clone whose `origin` differs from `repoUrl`, for an interrupted rebase and for machine files left out of reports because they cannot be read.

**`doctor` and pricing.** `doctor` reports the pricing cache: model counts, refresh outcome and the rates' `updatedAt`.

---

## How it works

```text
~/.config/aitrack/
├── config.json          # remote, machine, and source-root settings
├── cache/               # parse caches, rebuildable at any time
│   ├── claude-<key>.json
│   ├── claude-merged-<key>.json
│   ├── codex-<key>.json
│   └── codex-merged-<key>.json
├── pending/
│   └── data/            # staged machine JSON before init
│       └── my-pc.json
├── pricing/             # downloaded rate pack, refreshed at most daily
├── repo.lock            # locked while a process changes the clone
└── repo/                # local clone of your data repo
    └── data/
        ├── my-pc.json
        └── work-laptop.json
```

- **Sync** uses a local git clone at `~/.config/aitrack/repo/` with your existing git credentials. Non-fast-forward pushes are rebased and retried up to three times. A conflict in a machine file in a `sync` commit, on pull or on a retry, is merged per day: every day from both sides is kept, the side with more tokens wins a shared day, and the result is encrypted if either side was. Anything it cannot merge (another file, a side that is unreadable here or from a newer schema, a modify/delete, or a `recompute-costs` commit, since a merge would bring back the days it lowered or dropped) aborts the rebase, leaves the commits unpushed and names the recovery. A rebase a dead process left behind is aborted on the next pull. Only one aitrack or opentrack process newer than 5.2 changes the clone at a time: another waits up to 30 seconds for the lock on `~/.config/aitrack/repo.lock`, then fails with "Another aitrack process is using the data repo". The lock goes with its process, so a crash cannot leave it behind, and where the filesystem has no file locks aitrack runs without one. `sync` refuses to overwrite this machine's file when it cannot read it, and says what to do for that kind of failure.
- **The clone can drift from the config.** When the clone's `origin` is a different repository from `repoUrl`, `sync` and `recompute-costs` warn on stderr, naming both URLs, and carry on against `origin`, so a scheduled sync keeps working after a remote move, and your usage goes to the remote the clone names. To move to `repoUrl`, run `aitrack init --repo <url>`, which replaces the clone after asking. To stay on the clone's remote, run `aitrack config set repoUrl <url>` with its URL.
- **`recompute-costs`** commits only the files it wrote, applies `compactAfterDays` as `sync` does once a day is repriced, and keeps each other machine's encryption mode. If this machine's file is corrupt it is restored from its last commit with the logs merged in; if that commit is unusable or missing it is rebuilt from the logs, with a warning that days they no longer cover remain only in git history. A file from a newer schema, or one this passphrase cannot open, is left alone with a warning, since it is only unreadable here. `--replace-local` is the way past a file no passphrase can open any more. It still refuses a newer schema, and it logs how many synced days it drops.
- **`show` (PNG or `--tui`) always reads fresh local Claude/Codex JSONL** on the current machine and merges in other machines' synced files. No `sync` needed to preview.
- Before `init`, `show` stages local usage in `~/.config/aitrack/pending/data/`, and the next `init` adopts it. Each run lays the logs over what is already staged, as `sync` does over the synced file, so days a tool has since pruned from its logs stay. A staged file that cannot be decrypted here or was written by a newer aitrack is left as it is, with a warning.
- **Pricing** starts from the rate tables bundled with aitrack. `sync`, `doctor` and `recompute-costs` overlay them with a rate pack downloaded from `https://raw.githubusercontent.com/bircni/aitrack/pricing/` (`AITRACK_PRICING_URL` for a mirror) into `~/.config/aitrack/pricing/`, at most once a day, without sending usage data or credentials. Each file's SHA-256 is listed in the pack's manifest and checked on download; a pack whose content does not match is rejected, the current rates stay, and `doctor` reports the failure. A pack published without checksums is still accepted, and `doctor` warns that its content was not verified. This guards against corruption, not a hostile mirror, since the manifest is not signed. A failed download keeps the current rates and is retried after 30 minutes. Set `AITRACK_NO_PRICING_REFRESH=1` to skip it.
- **Heatmap intensity** anchors on the 90th-percentile day rather than the absolute max, so one huge day doesn't flatten the rest of the year.
- **Parsed transcripts are cached** per file in `~/.config/aitrack/cache/`, keyed by path, size, and modification time, and invalidated when the timezone changes. Each app version and pricing fingerprint gets its own `claude-<key>.json` / `codex-<key>.json`, so the CLI and the desktop app do not invalidate each other; on save, only the newest other key is kept. A `<provider>-merged-<key>.json` snapshot holds the merged result for an exact list of source files, so an unchanged corpus skips the per-file cache. The parse cache is not rewritten when only files changed in the last 10 minutes differ and rewriting would cost more than rescanning them; a crash then costs a rescan of those files. Claude caches retain per-message contributions and aggregated unkeyed usage so overlapping transcripts can be deduplicated without reopening files. Derived-cache upgrades rebuild from logs; synced machine files need no schema migration and existing stored historical costs retain their meaning. Deleting the directory only costs one slower run. Set `AITRACK_NO_CACHE=1` to bypass it entirely.
- **Machine files carry a `schemaVersion` and the producing machine's `timezone`.** Day keys are still that machine's local calendar day (unchanged from 1.x); relative windows use the recorded timezone, as described under [Commands](#commands). A machine whose zone has no IANA name (`TZ=AEST-10`) records `unknown`: its own reports use its local day, and other machines read its days on their own calendar. Both fields are tolerated rather than required: a file written by an older aitrack is read normally, and a machine's own file moves to the current version the next time its usage changes. `recompute-costs` keeps the version of every other machine's file, so it does not lock out one that is still to be upgraded. A file written by a _newer_ aitrack than the one reading it is skipped with a clear message so the rest of the fleet still loads.
- **After a timezone change, usage near midnight can count twice.** The logs put those messages on a neighbouring day, and the per-day merge keeps both the stored day and the new one. Until the next `sync`, reports on this machine correct for it: days the logs fully explain replace the stored ones, and older history stays. That correction is display only and is not persisted. `sync` writes the per-day merge and records the new timezone, so from then on the pushed file, other machines and this machine's own reports can show those messages on two days, with totals to match. `recompute-costs --replace-local` rebuilds the file from the logs and removes the duplicates, but also drops any synced days the logs no longer cover.

### Cost handling

Claude Code and Codex costs are API-equivalent estimates from per-model list pricing, not subscription charges. Claude Code messages in fast mode, and Haiku 5.5 prompts over 100,000 tokens, have their own rates and appear as their own model rows. Rates live in `crates/pricing/tables/*.json` so a price change is a JSON edit. Claude estimates account for regular input, cache reads, cache creation, and output. Cache creation uses the 5-minute write rate (1.25× input) unless the transcript splits out 1-hour writes, which are 2× input. Claude 4.6 and later list prices cover the full context window at those base rates, so there is no separate long-context surcharge to apply. Codex estimates use the cached-input count recorded by newer sessions and apply the prompt-cache discount (10% of the input rate, or the published cache rate where it differs, as for GPT-6.1 and later); older records without that field are treated as uncached input. A long Astra or Fable session is mostly cache hits, so a multi-million-token day can still be a few dollars. No table carries a long-context rate tier: a context-length surcharge is decided per request, but usage is stored as per-day, per-model sums, and Claude transcripts do not record whether an extended-context mode was on. The tables hold no sourced tier rates (the Claude 4.6+ and Codex rows are flat), so a tier would have to be invented rather than read from a source; none is applied. Claude or Codex model IDs missing from the tables are priced from the LiteLLM and models.dev catalogs: the downloaded pricing pack, or the snapshot built into the release while there is none. IDs the catalogs do not list either, but that name a known family, use the rates of the newest older model in that family, or the family's default rates if there is none, and emit a warning from `sync`, `show`, `usage`, `top`, and `export`. An id that matches no family stays unpriced. When priced and unpriced usage are combined, desktop and terminal totals are marked as partial estimates. JSON includes `hasUnpricedTokens` and `totals.unpricedModels`; `top --json` adds `unpricedModels`; CSV adds `pricing_status` (`complete`, `partial` or `unpriced`) and `unpriced_models`; terminals print an `Unpriced models:` footnote and PDF receipts name them. If stored Claude or Codex estimates are missing or pricing changed, run `aitrack recompute-costs`.

---

## Configuration

Stored at `~/.config/aitrack/config.json`:

```json
{
  "repoUrl": "git@github.com:your-username/aitrack-data.git",
  "machineId": "work-laptop",
  "claudeProjectsDir": "/custom/claude/projects",
  "codexSessionsDir": "/custom/codex/sessions-a,/custom/codex/sessions-b",
  "budget": {
    "monthlyUSD": 200
  },
  "encryptData": true,
  "compactAfterDays": 365
}
```

`repoUrl` is the git remote used by `init` and `sync`. `machineId` becomes the `data/{machineId}.json` filename; `init` asks for it and defaults to the short hostname. Keep it unique, stable, and valid as a filename on every machine you use. Changing it through the CLI migrates the old pending and synced file without overwriting an existing target.

`claudeProjectsDir` and `codexSessionsDir` are optional comma-separated **additional** source roots. They do not replace the standard locations; aitrack recursively scans the configured, environment, and default roots and deduplicates identical paths. You can also add roots with `AITRACK_CLAUDE_PROJECTS_DIRS` or `AITRACK_CODEX_SESSION_DIRS`.

`aitrack config list`, `get`, and `set` cover every key shown above, using dotted names for nested settings. The one name that differs is `budget.monthly`, stored as `budget.monthlyUSD`.

The same repository in another form counts as a match: `.git`, a trailing slash, SSH or HTTPS, an embedded credential and the host's case make no difference. `aitrack config set repoUrl` refuses a different repository from an existing clone's `origin`, exits 2 and changes nothing, because the clone would keep pushing to the old remote; an empty value is allowed. Either run `aitrack init --repo <url>` to replace the clone after confirming, or run `git -C ~/.config/aitrack/repo remote set-url origin <url>` to keep its history, then set `repoUrl` again.

`budget.monthly` (set with `aitrack config set budget.monthly 200`, cleared with `off`) is an estimated-cost ceiling in USD for the calendar month. When it is set, `aitrack usage thismonth` prints a line showing month-to-date estimated spend against it, warning at 80% and flagging the overage once it is exceeded. It is advisory only—nothing is blocked—and it is ignored by the rolling `usage month` window.

### Encrypting the synced files

`aitrack config set encryptData true` encrypts this machine's `data/{machineId}.json` before it is committed. It is off by default. The key comes from the `AITRACK_ENCRYPTION_PASSPHRASE` environment variable, which is never written to the config or the repo; every machine and the desktop app must have it set to read the encrypted files. Use the same passphrase on all machines, or each machine's file will be unreadable to the others.

- `sync` fails with a clear message when `encryptData` is on and the variable is missing, and so does `recompute-costs` when it has a file to write. `recompute-costs` leaves this machine's file alone, with a warning, when it cannot decrypt it, and rewrites other machines' files in the mode they were already in. Turning the setting on or off rewrites the file on the next `sync` even if no usage changed.
- Files use scrypt (N=2^15) and AES-256-GCM, with a random salt and IV per file. The file is a small JSON envelope (`"encrypted": "aitrack-aes-256-gcm-scrypt-v1"`, base64 `salt`, `iv`, `tag`, `data`); any change to it or a wrong passphrase fails authentication.
- opentrack's shared `opentrack/settings.json` is encrypted the same way when the machine that pushes it has `encryptData` on, and stays encrypted once it is.
- Plain and encrypted files can sit side by side in one repo. A reader without the right passphrase skips an encrypted file with a warning that names the file and the variable to set; the rest of the fleet still loads. An aitrack version that predates encryption skips it with an "upgrade aitrack" message.
- Threat model: this hides token counts, models, project names and costs from whoever hosts or can read the data repo. It does not hide metadata: file names (so machine IDs), commit times and sizes, and the fact that you use aitrack. A weak passphrase can be brute-forced offline from any clone, and history committed before you enabled encryption stays readable in git. The GUI launches with its own environment, so export the variable where the desktop app starts or it will skip encrypted machines.

### Compacting old history

`aitrack config set compactAfterDays 365` (a positive whole number, digits only; `off` clears it) shrinks long-lived repos. When `sync` or `recompute-costs` writes this machine's file, each day older than that many local calendar days keeps its per-provider totals (tokens and cost) but loses its per-model breakdown, which is replaced by a single `(compacted)` entry mirroring the totals. Report totals and costs for those days do not change, and older aitrack versions still read the file.

A compacted day keeps its `byProject` map (it is small, and not part of the totals consistency rules), so project history survives compaction. The tradeoff is that per-model history for old days is gone: model tables show those days as `(compacted)`, and `recompute-costs` cannot reprice them and leaves the stored cost as it is. It is irreversible once pushed, because earlier commits are the only copy of the detail and the local logs are not used to restore a compacted day whose totals have not changed. Only this machine's file is compacted; other machines compact their own.

---

## Where data comes from

| Provider              | Source                                                                                                                  |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Claude Code           | `projects/**/*.jsonl` under each of `$CLAUDE_CONFIG_DIR`, `$XDG_CONFIG_HOME/claude`, `~/.config/claude` and `~/.claude` |
| Codex                 | `sessions/**/*.jsonl` under each of `$CODEX_HOME`, `~/.codex` and `~/.config/codex`                                     |

These roots are additive, along with the configured ones: setting `CODEX_HOME` or `CLAUDE_CONFIG_DIR` adds a folder and does not replace the defaults, and a file counted under several roots is deduplicated by path. To separate two accounts, keep one out of those folders.

---

## Data format

Each machine's file in the repo:

```json
{
  "schemaVersion": 3,
  "hostname": "my-pc",
  "timezone": "Europe/Berlin",
  "dayBucket": "local",
  "lastUpdated": "2026-04-12T10:00:00.000Z",
  "machineTag": { "name": "work", "updatedAt": "2026-04-12T10:00:00Z" },
  "days": {
    "2026-04-12": {
      "claude_code": {
        "byModel": {
          "claude-sonnet-4-6": { "inputTokens": 45000, "outputTokens": 3200, "costUSD": 0.183 }
        },
        "totals": { "inputTokens": 45000, "outputTokens": 3200, "costUSD": 0.183 }
      },
      "codex": {
        "byProject": {
          "owner/repo": { "inputTokens": 12000, "outputTokens": 800, "costUSD": 0.0185 }
        },
        "byModel": {
          "gpt-5.1-codex": {
            "inputTokens": 12000,
            "cachedInputTokens": 4000,
            "outputTokens": 800,
            "costUSD": 0.0185
          }
        },
        "totals": {
          "inputTokens": 12000,
          "cachedInputTokens": 4000,
          "outputTokens": 800,
          "costUSD": 0.0185
        }
      }
    }
  }
}
```

`machineTag` is there only once a machine was tagged; a cleared tag has `"name": null`. A day's `totals.costUSD` is the sum of its models', with `hasUnpricedTokens` when some of them have no rate.

Claude Code entries can also carry `rawInputTokens`, `cacheCreationInputTokens` and `cacheCreation1hInputTokens`. [`data/types.rs`](../crates/core/src/data/types.rs) has the full shape.

The repo can also hold `opentrack/settings.json`, which opentrack writes when its **Sync settings** is on (see the [desktop guide](opentrack.md#where-data-comes-from)). It is one file for all machines, where the newest `updatedAt` wins:

```json
{
  "schemaVersion": 1,
  "updatedAt": "2026-04-12T10:00:00.000Z",
  "settings": { "theme": "dark", "display": "used" }
}
```

`aitrack` reads only `data/*.json`, as every earlier version does, so the file changes no report.

---

## Upgrading from 4.x

aitrack 5 is a native binary instead of a Node.js program; `npm install -g aitrack` and `npx aitrack`
fetch the binary for your platform. An upgrade keeps your machine files, `config.json`, encrypted
files and opentrack's settings. 4.x gets no further updates and new releases are not kept
compatible with it, so upgrade every machine that syncs into the repo. Visible differences:

- The PNG heatmap uses an embedded DejaVu Sans font instead of the system's Arial, so labels are
  slightly wider.
- Error messages for an unknown command, option or value use clap's wording; the exit code (2) and
  the `--json` error document stay the same.
- `aitrack completion <shell>` prints different, equivalent completion scripts.
- `doctor` no longer reports the Node.js version.
- The first run after the upgrade re-reads the logs once, since the parse cache format changed.
- Cursor is no longer tracked: `--providers cursor` is rejected and a `cursor` entry in settings or
  caches is ignored.
- `aitrack-lib` is discontinued; see the [library note](library.md).
