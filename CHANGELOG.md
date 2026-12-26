# Changelog

All notable changes to this project will be documented in this file.

## [v7.0.0] - 2026-12-26


### ⚠ Breaking Changes

- **data:** Aitrack 6 and older skip files that 7.0 wrote, so upgrade every machine that syncs
into the repo. Files from every older version are still read.
- JSON output and files write whole amounts as 5.0 instead of 5, and names that differ
only in case sort upper case first.


### Bug Fixes

- **data:** Make every report agree on a day's cost
- **data:** Let project costs follow the cost of their day
- **opentrack:** Keep budgets, tags and trends right in edge cases
- **opentrack:** Let Escape drop a half-typed shortcut and say once that no provider is on
- **opentrack:** Give the windows the app's icon
- **opentrack:** Make the way from the popup to the dashboard a button that stays in sight

### Build

- Bump rust-toolchain from 1.100.1 to 1.101.0
- **opentrack:** Fix the Linux build on edition 2024

### Documentation

- Describe 7.0

### Features

- **opentrack,cli:** Recap a calendar year with aitrack wrapped and in the app
- **opentrack:** Add a dashboard window
- **opentrack:** Redesign the popup
- **opentrack:** Tag machines and filter by tag
- **opentrack:** Show trends and a month forecast
- **opentrack:** Show and edit the monthly budget
- **opentrack:** Keep a history of limits
- **opentrack:** Split projects by model, chart trends by model and tell Wrapped as a story

### Refactoring

- **opentrack:** Build usage views on demand
- Share the cost, budget and notes paths that 7.0 had twice
- Drop the hand-written number formatter and leftover duplicates

## [v6.1.1] - 2026-12-21



### Bug Fixes

- **pricing:** Add the latest Claude and GPT rates and catch missing models (#194)

## [v6.1.0] - 2026-12-21



### Build

- **deps:** Update dependencies, actions and the Rust toolchain (#189)

### Features

- **opentrack:** Opt-in renewal of an expired Claude Code login (#188)
- **opentrack:** Show limits as plain bars and costs before activity (#191)
- **cli:** Add a status line for Claude Code (#192)

### Performance

- **readers:** Move cached parses instead of copying them (#190)
- **readers:** Cut the time and memory of reading changed logs (#193)

## [v6.0.2] - 2026-12-04



### Build

- **deps:** Update jiff to 1.1.0 (#181)

### CI

- Stop syncing the winget fork before the pull request (#175)
- Bump the actions group across 1 directory with 2 updates (#176)
- **publish:** Seed an executable AppRun for the AppImage

### Features

- **pricing:** Publish the pricing as the aitrack-pricing crate (#180)

## [v6.0.1] - 2026-11-26



### CI

- Bump taiki-e/install-action from 2.90.2 to 2.90.3 in the actions group across 1 directory (#171)
- Publish each opentrack release to winget (#174)

## [v6.0.0] - 2026-11-20


### ⚠ Breaking Changes

- Remove Cursor support (#151)
- Drop the 4.x .deb updater entry and doctor --pricing-check (#158)


### Bug Fixes

- **opentrack:** Prefer a valid Claude login over an expired credentials file (#154)
- Keep machine files, shared settings and alerts correct in seven edge cases (#155)
- Correct a set of smaller opentrack, sync and CLI bugs (#156)
- **opentrack:** Open Settings when the first launch is given --settings (#160)
- **aitrack:** Keep staged days the local logs no longer cover (#163)
- **opentrack:** Stop asking for a denied Claude Keychain login every minute (#165)
- **sync:** Keep remote credentials out of git error messages (#162)
- **opentrack:** Skip providers turned off in Settings when syncing (#166)
- Serialise data repo operations across processes (#164)
- **opentrack:** Tell a .deb install of a new version without an install action (#161)

### Documentation

- Bring the docs back in line with the 5.x code (#159)

### Features

- **opentrack:** Log what a bug report needs (#167)
- **opentrack:** Show what's new after an update (#168)
- **opentrack:** Fold Settings into compact sections (#169)

### Tests

- **xtask:** Expect two providers in the packaged app's smoke check (#170)

## [v5.2.0] - 2026-11-16



### Features

- **opentrack:** Add a log export to settings (#153)
- **opentrack:** Sync portable settings through the data repo (#150)

### Tests

- **opentrack:** Keep git from rewriting line endings in the settings sync test

## [v5.1.0] - 2026-11-15



### Features

- **opentrack:** Add a configurable alert threshold and an unused-limit alert (#148)
- **opentrack:** Redesign the popup (#152)

## [v5.0.0] - 2026-11-09


### ⚠ Breaking Changes

- Node is no longer needed or used, and `aitrack-lib` is
discontinued. The heatmap PNG uses an embedded font, completion scripts
and argument-error wording change, and `doctor` no longer reports Node.
Synced data, config, caches and opentrack settings stay compatible with
4.x, so 4.x and 5.0 machines can share one data repo.


## [v4.2.1] - 2026-11-08



### Bug Fixes

- **opentrack:** Restore the tray popup and round its corners (#143)

## [v4.2.0] - 2026-11-07



### Bug Fixes

- **aitrack-lib:** Protect synced data and warn on a moved origin
- **aitrack-lib:** Correct PDF and PNG output
- **aitrack:** Make errors, exit codes and non-interactive use dependable
- **opentrack-ui:** Show empty, stale and error states
- **opentrack:** Fix the sidecar deadlock and hide the window on close

### Build

- **deps:** Update dependencies to latest

### CI

- Isolate publishing and gate on Rust advisories
- Install Linux desktop libraries without the apt cache

### Documentation

- Match the documentation to current behaviour

### Features

- **pricing:** Price Claude fast mode and long Haiku 5.5 prompts
- **opentrack:** Normal window controls, compact view per chosen providers (#137)

### Performance

- **aitrack-lib:** Reduce reader time, memory and import cost

### Tests

- **opentrack:** Wait for a busy sidecar instead of a fixed sleep

## [v4.1.0] - 2026-10-31



### Bug Fixes

- **aitrack-lib:** Show Claude Max 20x as Ultra and Max 5x as Max (#135)

### Build

- Switch package manager from pnpm to bun (#134)

### CI

- Check out the shared release helpers in the release jobs (#127)
- Pass the tarball as a file path to npm publish

### Performance

- Parse only the log lines that count, scan cold reads on worker threads (#136)

## [v4.0.0] - 2026-10-17


### ⚠ Breaking Changes

- **aitrack-lib:** Add optional encryption and compaction and name unpriced models
- **aitrack:** Add completion, --short, --watch and --json everywhere


### Bug Fixes

- **aitrack-lib:** Compile case-insensitive Codex fallback patterns
- **aitrack-lib:** Re-parse a transcript that grew while it was being parsed
- **aitrack:** Keep the year in the top title alongside --since/--until
- **opentrack:** Alert for the next quota window right after a reset

### CI

- Bump nrwl/nx-set-shas from 5.0.1 to 5.1.0 in the actions group across 1 directory (#121)
- Lint workflows, review dependencies and attach SBOMs (#124)

### Documentation

- Add an architecture overview and trim CONTRIBUTING
- Describe usage by project

### Features

- **opentrack:** Add a History tab, locale-aware formatting and accessibility
- **aitrack-lib:** Attribute usage to projects and sync it as byProject
- **aitrack:** Add usage --dir and top projects
- **opentrack:** Add a Projects tab
- **aitrack-lib:** Attribute removed agent worktrees to their repository
- **opentrack:** Add Linux support (#123)

### Refactoring

- **aitrack-lib:** Share duplicated helpers and trim comments
- **aitrack:** Share prompt and table cell helpers and trim comments
- **opentrack:** Share the spend reading and the all-time window
- **scripts:** Share the pricing table check and merge script tests
- **scripts:** Share the release tool helpers

### Tests

- **aitrack-lib:** Consolidate library tests
- **aitrack:** Consolidate CLI tests
- **opentrack:** Consolidate sidecar and renderer tests
- Add provider contract tests and a mutation testing target
- Keep the unit tests away from the real ~/.config/aitrack (#125)

## [v3.2.0] - 2026-10-14



### Bug Fixes

- **opentrack:** Fit the window to the full content height
- **aitrack-lib:** Fix calendar edge cases, share the parse cache safely and trim the library
- **aitrack:** Refuse to overwrite an invalid config and simplify argument parsing
- **opentrack:** Start faster on Windows and report start-at-login failures
- **opentrack:** Give the winget package a moniker that the head tracker doesn't share (#114)

### Build

- **opentrack:** Prepare the winget package
- **deps:** Update dependencies (#109)

### CI

- Run native checks in parallel and skip Rust on Linux
- Build releases without the remote cache and keep the signing key out of the JS build
- Retry removing the bundle smoke directory on Windows
- Bump the actions group across 1 directory with 2 updates (#111)
- Keep history on the pricing branch (#116)
- Bump the actions group across 1 directory with 3 updates (#118)

### Documentation

- List every request that leaves the machine

### Features

- **opentrack:** Show the version and update status in settings
- **opentrack:** Show usage per machine (#115)

## [v3.1.0] - 2026-10-06



### Bug Fixes

- **opentrack:** Make sync commits without signing (#104)
- Avoid shell interpretation when opening files on Windows (#101)

### Features

- Install and update opentrack from the CLI, in-app and Homebrew (#105)

## [v3.0.1] - 2026-10-05



### Bug Fixes

- Use one clock for usage reports and desktop charts
- Identify and deduplicate Cursor credential variants
- Invalidate transcript caches when effective pricing changes
- Mark mixed priced usage totals as partial estimates
- Scope cached Cursor exports to the verified account
- Stop Cursor credential probing on transient failures
- Retain pull warnings and retry failed pulls promptly
- Persist successful quota and usage update timestamps
- Surface desktop command failures with retry controls
- Migrate desktop cache versions
- Clear stale pricing markers, unblock forced Cursor refreshes, and isolate startup load errors

### CI

- Treat Clippy warnings as errors for all targets

### Performance

- Read only selected providers for filtered reports
- Reuse cached Claude contributions for transcript deduplication
- Resolve transcript paths with bounded concurrency

### Tests

- Cover Svelte components and the desktop API bridge
- Enforce 80 percent coverage for every measured file

## [v3.0.0] - 2026-10-03



### Features

- **pricing:** Refresh pricing data from external sources at runtime (#100)
- **opentrack:** Add new opentrack app (#98)

## [v2.3.2] - 2026-09-29



### Bug Fixes

- **pricing:** Add Claude Sonnet 5.5 and GPT-6.1 Sol (#97)

## [v2.3.1] - 2026-09-28



### Bug Fixes

- **pricing:** Read complete Claude pricing rows (#96)

## [v2.3.0] - 2026-09-23



### Bug Fixes

- **pricing:** Leave unmatched Claude models unpriced
- **sync:** Let recompute-costs trust the local logs
- **codex:** Ignore cache-only drops when detecting a reset
- **pricing:** Bill Claude one-hour cache writes at twice input
- **usage:** Apply relative windows in each machine's timezone
- **machines:** Show this machine's fresh logs and its timezone
- **cursor:** Log a failed live fetch and snapshot state with sqlite backup
- **init:** Default the machine name to the short hostname
- **claude:** Keep the fullest usage for a message, including cache-only turns
- **readers:** De-duplicate transcript paths through symlinks

### Features

- **pricing:** Add Opus 5.5, GPT-6 Sol/Luna, and Grok 4.7 (#88)

## [v2.2.0] - 2026-09-13



### CI

- Run on workflow dispatch

### Features

- **pricing:** Add Cursor cost estimates and centralize rate tables (#85)

## [v2.1.0] - 2026-09-13



### Bug Fixes

- **init:** Keep extra config keys when re-running setup
- **show:** Let Windows open heatmap paths that contain spaces
- **cache:** Drop parse caches written in another timezone
- **recompute:** Pull the data repo before rewriting costs
- **cursor:** Abort stalled usage-export fetches
- **git:** Treat clone URLs as operands and skip bad pending files
- **export:** Prefix formula-like CSV cells
- **display:** Share Claude families and Cursor cost heading
- **pricing:** Drop Cursor list-price estimates and show cache hits (#83)

### CI

- Only build on main on tag push (#81)

### Refactoring

- Add exhaustive defaults to union switches

## [v2.0.1] - 2026-09-12



### Build

- **deps:** Update dependencies (#76)

### CI

- Set up nx-cloud workspace (#78)

### Refactoring

- **store:** Write machine files through one store helper
- **usage:** Put previous windows and arg parsing on the period registry
- **providers:** Own doctor results and labels on the registry
- **data:** Add token counts through one helper
- **data:** Split usage loading into composable sources

## [v2.0.0] - 2026-09-09


### ⚠ Breaking Changes

- The `aitrack daemon` command is gone, and `daemon.port`,
`daemon.interval` and `daemon.sync` are no longer supported config keys, so
`aitrack config get`/`set` reject them.


### Build

- **release:** Let the version loop run on its own dirty tree
- **deps:** Force a patched smol-toml under nx

### Refactoring

- **repo:** Split into aitrack and aitrack-lib under nx

## [v1.6.0] - 2026-09-05



### Bug Fixes

- **store:** Validate a pending filename before joining it
- **release:** Pin the package manager used to preview a version bump

### Build

- **deps:** Update dependencies to latest

### Documentation

- Document Cursor CSV caching, --refresh, and schema v2 migration

### Features

- **cursor:** Cache the CSV export and memoise the working auth shape
- **data:** Record a machine-file schema version and timezone
- **pricing:** Add Fable 5.1, Mythos 5.1 and gpt-6-astra

### Refactoring

- **providers:** Make each provider a self-contained module

### Tests

- Make the suite pass on Windows

## [v1.5.0] - 2026-08-30



### Bug Fixes

- **doctor:** Align the status column when color is enabled

### Build

- Make the quality gates able to fail

### CI

- Read the Node version from .node-version
- Add Dependabot config

### Features

- **top:** Add --since and --until for an explicit date range
- **export:** Add --csv for a spreadsheet-friendly receipt
- **usage:** Warn about the monthly budget on the thismonth window
- **cursor:** Estimate cost for rows that map to a tracked list price

### Performance

- **cli:** Load the show and export commands on demand

### Refactoring

- **core:** Centralize paths, errors, output and shared messages
- **pricing:** Replace the global fallback sets with a per-run collector
- **data:** Make machine-file validation pure and return diagnostics
- **data:** Give each usage period one definition and fix type placement
- **git:** Split the data-repo module by concern
- **providers:** Describe each provider once
- **commands:** Move aggregation out of the command layer
- **errors:** Finish consolidating the error-message helper
- **cursor:** Split the auth module and cover what it does
- **cli:** Stop re-declaring each command's options
- **pricing-check:** Separate drift comparison from fetching and output
- **scripts:** Migrate remaining .mjs config and scripts to TypeScript
- **usage-periods:** Split calendar math into its own module

### Tests

- Cover the untested heatmap modules and share the jsonl writer
- Cover the rollback and recovery paths
- Cover calendar arithmetic and the codex bad-timestamp fallback
- Cover the error and edge branches in the git store and parse cache
- **display:** Assert golden heatmap PNG dimensions

## [v1.4.1] - 2026-08-25



### Bug Fixes

- **pricing:** Apply the 2026-08-21 gpt-5.6 Sol price cut (#68)

## [v1.4.0] - 2026-08-15



### Bug Fixes

- **security:** Update dependencies
- **sync:** Report family-fallback pricing however the push turns out

### CI

- Run the test suite once instead of twice

### Documentation

- **pricing:** Describe the live case in the overrides comment

### Performance

- **machines:** Skip the local JSONL parse
- **readers:** Parse session files with bounded concurrency
- **readers:** Cache parsed transcripts by mtime and size

### Refactoring

- **data:** Share the structural type guards
- **readers:** Keep a single JSONL directory walker
- **sync:** Extract the push, message and logging helpers
- **recompute:** Split the repricing pass out of the command
- **pricing:** Share the family-fallback warning
- **cli:** Name the abbreviated exports at their definition
- **display:** Put usage-period arithmetic on one clock
- **display:** Share the provider stat figures
- Let the linter enforce the numeric template style

### Tests

- Share the duplicated day fixtures and console capture
- Make the date fixtures independent of the machine timezone

## [v1.3.1] - 2026-08-03



### Bug Fixes

- **pricing:** Apply the 2026-07-30 gpt-5.6 price cut by usage date (#60)

## [v1.3.0] - 2026-08-02



### Bug Fixes

- **sync:** Keep synced history that pruned local logs no longer cover
- **recompute:** Only rewrite machine files that actually changed
- **sync:** Push commits stranded by an earlier failed push
- **init:** Stop a stale staged data file from bricking init
- **tui:** Count calendar days once in the TOTAL row
- **display:** Humanize single-version and version-first Claude model IDs
- **format:** Promote to the next unit instead of rounding past it
- **readers:** Drop Claude entries with an unparseable timestamp
- **pricing:** Price the Claude 3 generation from its own rates
- **cursor:** Degrade instead of crashing when the CSV body fails
- **heatmap:** Use a nearest-rank percentile for the intensity ceiling
- **heatmap:** Size the grid for years that need 54 week columns
- **heatmap:** Let the current streak survive a day that has not started
- **cursor:** Keep rows whose token breakdown is populated
- **data:** Keep day cost consistent with the per-model costs
- **git:** Commit a staged deletion instead of crashing on the missing file
- **daemon:** Cap the refresh interval below the timer overflow
- Keep persisted machine data from being under-reported or overwritten

### Performance

- **daemon:** Parse the local logs once per refresh, and overlap Cursor
- **pricing:** Memoize Claude model-id canonicalization

### Refactoring

- **data:** Share one DayMap merge instead of two drifted copies
- Drop dead fields and reuse existing helpers
- **tui:** Build the TOTAL row from merged day maps
- **git:** Delete the dead tryPull helper
- **init:** Remove a conditional that could never be false
- **display:** Keep provider names and keys in one place each
- **heatmap:** Drop two pure alias functions
- **scripts:** Share the pricing drift report between providers
- Collapse three rolling-window cases and the codex gpt-5 special case
- Write the model-id suffix rules down once

## [v1.2.0] - 2026-07-24



### Bug Fixes

- **pricing:** Add Claude Opus 5 rates

### CI

- Add cross-platform CLI smoke coverage
- Delay fresh dependency updates

### Features

- **usage:** Compare with previous periods
- **sync:** Harden concurrent daemon refreshes
- **release:** Publish GitHub releases from changelog (#53)

### Tests

- Cover operational edge cases

## [v1.1.1] - 2026-07-22



### Bug Fixes

- **pricing:** Keep unknown Fable/Mythos models on the top tier
- **data:** Derive machine identity from the short hostname

## [v1.1.0] - 2026-07-12



### Bug Fixes

- **pricing:** Detect new codex models and verify fable/mythos pricing (#42)
- **cli:** Keep empty JSON responses machine-readable
- **cli:** Align option and help contracts
- **codex:** Preserve session day and model attribution
- **pricing:** Use exact and cache-aware model costs
- **data:** Validate and repair aggregate totals
- **cursor:** Preserve legacy aggregate token rows
- **release:** Preview versions and push exact tags
- **build:** Make dist cleanup cross-platform
- **release:** Allow remote-free dry-run previews
- **cursor:** Require secure export endpoints
- **pricing:** Detect and price current vendor models
- **ci:** Run vendor pricing checks weekly
- **security:** Constrain machine data filenames
- **data:** Migrate machine identities safely
- **data:** Preserve persisted machine history
- **config:** Expose typed daemon defaults

### Build

- Migrate from eslint/prettier to oxc (oxlint + oxfmt) (#38)

### Documentation

- Align commands privacy and publishing behavior

## [v1.0.0] - 2026-07-07



### Bug Fixes

- Harden release readiness checks

### Features

- Support custom usage source directories
- Add doctor command
- Add sync dry run
- Expand export periods
- Add json output modes

### Refactoring

- **readers:** Centralize JSONL walking and source root resolution
- **pricing:** Move Claude cost estimation into pricing layer
- **cli:** Unify usage period parsing and command registration
- **data:** Centralize empty states, sorting, and provider policy
- **git:** Run git via spawnSync with argv arrays
- **display:** Share heatmap layout and simplify render entrypoints
- **commands:** Normalize JSON output and improve doctor diagnostics

### Tests

- Cover doctor command
- Improve command branch coverage

## [v0.6.0] - 2026-07-05


### ⚠ Breaking Changes

- The `--no-cursor` flag is removed. Use
`--providers claude,codex` to exclude Cursor.


## [v0.5.1] - 2026-07-03



### Features

- **pricing:** Update Claude pricing for sonnet-5 and add introductory pricing details

## [v0.5.0] - 2026-06-28



### Features

- **heatmap:** Split stat token amounts onto a lighter second line

## [v0.4.1] - 2026-06-22



### CI

- Enhance CI output

### Features

- Disable auto pulling on usage computation (#26)

### Refactoring

- **deps:** Replace better-sqlite3 with node:sqlite

## [v0.4.0] - 2026-06-15



### Bug Fixes

- **config:** Validate config JSON before trusting it

### Features

- **export:** Add itemized PDF usage receipt
- **config:** Add config get/set/list command

### Refactoring

- Project hygiene — shell injection fix, sumDayMap utility, new unit tests
- **heatmap:** Name magic-number constants
- **cli:** Extract buildProgram and DRY error handling

## [v0.3.3] - 2026-06-11



### Bug Fixes

- Add new claude model pricings

## [v0.3.2] - 2026-06-10



### Documentation

- Document top and machines commands in README

### Features

- Render html in daemon mode (#7)
- Show locale-formatted date and time in usage today label (#8)
- Add 'aitrack top' command
- Add 'aitrack machines' command

### Refactoring

- **cli:** Extract shared option helper for usage subcommands
- Modularize src layout

### Tests

- Expand coverage and extract cli helpers

## [v0.3.0] - 2026-06-04



### Features

- **usage:** Add flexible time filters to the usage command

## [v0.2.0] - 2026-06-01



### Refactoring

- **cli:** Consolidate commands into show --tui and usage group

### Tests

- **usage:** Add coverage for usage command and show --tui

## [v0.1.3] - 2026-05-31



### Documentation

- Update project description and enhance usage details

### Features

- **cli:** Add `today` command and quiet benign Cursor warning

## [v0.1.2] - 2026-05-28



### Bug Fixes

- **pricing:** Add Claude Opus 4.8 at $5/$25

### CI

- Fix drift check to detect new models on pricing page

## [v0.1.1] - 2026-05-27



### Bug Fixes

- **init:** Re-clone when repo URL changes
- **recompute:** Store cache breakdown and reprice without inflating costs

### CI

- Update release process

### Features

- **validate:** Skip corrupt machine JSON with warnings
- **config:** Add optional machineId for sync file naming
- **show:** Add longest streak, peak month, and --year filter
- **tui:** Add terminal stats table command
- Enhance README and CLI for local data handling

### Tests

- Cover summary, recompute, dayMap, claude pricing; enable CI coverage
- **validate:** Cover cache breakdown fields and fix lint for recompute

## [v0.1.0] - 2026-05-27



### CI

- Lint, typecheck, test, and daily pricing drift check

### Documentation

- Readme, contributing, and security policy

### Features

- Interactive init wizard to set up the data repo
- Track claude code usage with per-model cost estimates
- Track codex usage with per-model cost estimates
- Track cursor usage locally (never synced to repo)
- Render yearly heatmap PNG with per-provider rows
- Sync, show, summary, and recompute-costs commands
