# PlanDeck

A fast desktop project planner for Windows, macOS and Linux that opens and saves Microsoft Project files.
It also runs in the browser: [mertmr.github.io/plandeck](https://mertmr.github.io/plandeck/).

![PlanDeck showing a sample project in the grid view](docs/screenshot.png)

## Features

### Microsoft Project files

- Opens `.mpp` (Project 2000 to the current version), `.mpt`, `.mpx` and Project XML (MSPDI) files, plus CSV
  or TSV task lists from a spreadsheet, and saves
  `.mpp` (Project 2010 format, which every current version opens), `.mpt`, `.mpx`, Project XML, CSV and its own
  `.plandeck` format
- Exports tasks and milestones as a calendar (`.ics`) for Apple Calendar, Outlook, Google Calendar and other
  apps, with people, notes and deadlines; importing a newer copy updates its events instead of duplicating them
- Saving back to a `.mpp` file keeps what PlanDeck doesn't show (views, tables, filters, reports, custom
  fields, settings): the original file is updated, or rebuilt from it when the plan's structure changed. Each
  saved `.mpp` file is read back and compared with the plan, and a save that would lose something is refused
- Reads and writes the project calendar's holidays, currency, status date, hours per day, custom fields
  (Text, Number) and notes, so dates match Microsoft Project's
- Open a file by dropping it on the window; recent files are in the main menu

### Easy to pick up

- A welcome screen with ready-made plans (birthday party, moving house, school project, website launch), a
  larger sample project, or an empty plan
- **Simple mode**: fewer tools and everyday words ("Comes after" instead of "Predecessors"), with Microsoft
  Project's terms one hover away
- Type a task as a sentence: `Bake cake 2 days after Buy flour @Sam` becomes a 2-day task linked after
  "Buy flour" and assigned to Sam. Plain names are left alone
- Friendly dates ("tomorrow", "in 2 weeks"), with a calendar or quick lengths under the cell you're editing
- **Why these dates?** Task details explain in plain words what decides a task's dates, like Microsoft
  Project's Task Inspector
- **Needs attention**: overdue tasks, missed deadlines, people with two tasks at once and links that go round
  in a circle, each with a one-click fix ("Mark done", "Do B after A")
- First-run tips, and a little celebration when tasks are done

### Views

- **Grid**: a clean task list with people, links and due dates (late in red, due soon in yellow); drag
  columns to reorder them, drag a column's edge to resize it, or double-click the edge to fit its
  contents; show or hide any column, including custom fields; sort by one or more columns, filter by
  status, due date, person or flag, group by phase, person or status, and save the combination as a
  named view
- **Board**: cards in Not started / In progress / Completed; drag a card to change its progress, and
  show only one person's cards
- **Gantt** with a timeline strip, **Tracking Gantt** (against the baseline), **Task Sheet**, **Calendar**,
  **Network Diagram** and **Resource Sheet**
- **Workload**: what each person is booked for, week by week, against the hours they are available,
  with weeks when someone is overbooked in red
- In the Gantt chart, drag a bar to move a task, drag its end to change its length, and drag from one bar
  to another to link them; zoom the timescale and jump to today
- Search tasks by name, people, notes or custom fields; hide completed tasks; project summary cards

### Scheduling

Dates are computed the way Microsoft Project computes them:

- Links (finish-to-start, start-to-start, finish-to-finish, start-to-finish) with lag or lead, including
  percentage and elapsed lags
- Summary tasks and outlines, milestones, automatically and manually scheduled tasks
- All eight constraint types, deadlines, priority, task types (fixed units, duration or work), effort-driven
  scheduling, actual dates and % complete
- Working-time calendars for the project, resources and tasks: work weeks, holidays and other exceptions
  (Change Working Time), inherited from base calendars
- Work and material resources with rates and availability; assignments with units and work; costs,
  baselines and the critical path

### Everyday use

- **Share link**: the plan packed into a link to the browser version, so anyone can open it with nothing
  to install. The plan is inside the link itself; nothing is uploaded
- Command palette (Cmd/Ctrl+K) to find any command or task, keyboard shortcuts that follow Microsoft Project
  (F1 lists them), start typing on a row to rename it, undo and redo
- Select tasks with Shift or Cmd/Ctrl-click, then copy, cut, paste or duplicate them (⌘C / ⌘X / ⌘V / ⌘D);
  pasting into another plan keeps their people, notes, custom values and the links between them
- Auto save after every change or every few minutes; an untitled plan with unsaved changes is kept and
  offered again next time, so closing the window or a crash doesn't lose it
- Light and dark themes that follow the system, adjustable text size
- A single native app with no installer and no account; it goes online only to check GitHub for updates

### Insights and working together

Everything here is stored in fields Microsoft Project already has, so the files still open there.

- **Odds of finishing on time**: runs the plan thousands of times with each unfinished task taking a little
  more or less time, then gives the chance of making the planned date, the 50/80/95% dates, the tasks that
  drive the risk and the odds for each deadline. Per-task ranges go in "Best case (days)" and
  "Worst case (days)" columns, which are ordinary custom Number fields
- **Get back on track**: when the plan is late for a deadline or the baseline, PlanDeck follows the tasks
  that decide the date and tries what a project manager would: start a task before the one it waits for is
  done, drop a wait, free a pinned date, or add someone who is free then. It offers a few ranked options,
  each with its new date, its odds of making it, any extra cost and what to watch out for, and a
  before/after timeline. One click makes the changes (undo takes them back). Also `plandeck rescue` and
  the MCP tool `get_back_on_track`
- **Time machine**: a copy is kept each time the plan is saved. See what changed since any version, see how
  the finish date moved, name versions, go back to one, or use its dates as the baseline
- **Compare and merge**: compare with another copy of the plan task by task, then take their changes. When
  PlanDeck kept the version both copies started from, it takes changes from each side and flags only the
  places where you both changed the same thing
- **Status report**: what's done, what slipped, what needs attention and what's coming up, as text to paste
  or a one-page PDF with a timeline
- **Command line and AI agents**: `plandeck help` lists commands to read, convert, compare, merge,
  forecast, report on and edit plans, e.g. `plandeck set plan.mpp 12 percent=50`.
  `plandeck mcp` runs an MCP server, so AI assistants can read and edit .mpp files

## Download

Get the latest build from the [Releases](../../releases/latest) page:

| System | File |
|---|---|
| Windows 10/11 (64-bit) | `PlanDeck-<version>-windows-x64.zip` (or the single `.exe`) |
| macOS 11+ (Apple silicon and Intel) | `PlanDeck-<version>-macos-universal.dmg` |
| Linux (x86-64) | `PlanDeck-<version>-linux-x64.tar.gz` |

The macOS app is signed with a Developer ID and notarized by Apple, so it opens like any other app: open the
`.dmg` and drag PlanDeck to Applications.

On Windows you can also install it with [Scoop](https://scoop.sh):

```powershell
scoop bucket add plandeck https://github.com/mertmr/plandeck
scoop install plandeck
```

`scoop update plandeck` updates it; a copy installed with Scoop leaves updates to Scoop.

The Windows build isn't code-signed yet: if SmartScreen says "Windows protected your PC", click
**More info → Run anyway**.

### In your browser

PlanDeck also runs in the browser, with nothing to install: **https://mertmr.github.io/plandeck/**

It is the same app built for WebAssembly. Your files stay on your computer: **Open** reads a file into the
page, and **Save** downloads the project (saving a `.mpp` you opened updates a copy of it, as on the desktop).
Settings and the copy of an unsaved plan are kept in the browser. The browser asks before you close a page
with unsaved changes. The desktop app is needed for the Assistant (it runs Claude Code on your computer), the
time machine, auto save, recent files and the command line.

### Updates

PlanDeck checks this page for a newer version a few seconds after it starts and every six hours. It downloads
the build for your system, checks it against the release's `SHA256SUMS.txt` (on macOS, also that Apple accepts
its signature and that it's signed by the same developer), puts it in place and offers to restart. To be asked
before anything is downloaded instead, turn off **Settings → Install updates automatically**. If PlanDeck
can't replace its own files (a folder you can't write to, or the app run straight from the disk image), it
only tells you about the new version. Copies installed from the Microsoft Store or with Scoop are updated by
the Store or Scoop.

`PLANDECK_NO_UPDATES=1` turns update checks off (for managed computers), and `plandeck --self-update` updates
without opening a window.

## Build from source

Install [Rust](https://rustup.rs), then:

```sh
cargo run --release              # start the app
cargo run --release -- plan.mpp  # open a file
mise run test                    # or: cargo test
```

The browser version needs [trunk](https://trunkrs.dev) and the WebAssembly target
(`rustup target add wasm32-unknown-unknown`). `mise run web` serves it locally; pushes to `main` publish it on
GitHub Pages (`.github/workflows/pages.yml`).

## Releasing

Releases are built on a Mac with [mise](https://mise.jdx.dev), which installs the pinned tools
([zig](https://ziglang.org), [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild),
[cargo-xwin](https://github.com/rust-cross/cargo-xwin), [gh](https://cli.github.com)) and runs the tasks in
[`mise.toml`](mise.toml) and [`mise-tasks/`](mise-tasks):

```sh
mise install          # once
mise run dist         # build everything into dist/ without publishing
mise run release      # build everything and publish the release
```

`mise run release` publishes the version in `Cargo.toml`: bump it, commit and push to `main`, then run it. It
builds the three platforms in parallel (Windows and Linux are cross-compiled), signs, notarizes and staples the
macOS app and disk image, and writes `SHA256SUMS.txt`. It then uploads everything as a draft release and starts
the [Verify release](.github/workflows/verify-release.yml) workflow, which downloads those exact files and runs
them on GitHub's Windows, Linux (current Ubuntu, Debian 10, and with a window on a virtual display) and macOS
machines ([`packaging/smoke-test.sh`](packaging/smoke-test.sh)). Only when that passes is the release published
and tagged; otherwise it stays a draft. After publishing it rewrites the Scoop manifest
([`bucket/plandeck.json`](bucket/plandeck.json)) for the new version and pushes it to `main`. Building the
Windows version downloads Microsoft's C runtime and Windows SDK libraries through cargo-xwin, under Microsoft's
license.

One-time setup on the Mac that makes releases:

- A **Developer ID Application** certificate in the login keychain.
- A notarytool profile named `plandeck-notary`:
  `xcrun notarytool store-credentials plandeck-notary --key AuthKey_XXXX.p8 --key-id XXXX --issuer <issuer-id>`

The [Release workflow](.github/workflows/release.yml) runs the same `mise run release` on a GitHub macOS runner
as a fallback (`gh workflow run release.yml --ref vX.Y.Z` after pushing the tag). Its signing certificate and
notarization key are secrets in the repository's `release` environment, which only `v*` tags can use:

| Secret | Contents |
|---|---|
| `MACOS_CERT_P12_BASE64` | Developer ID Application certificate and private key, as a base64-encoded `.p12` |
| `MACOS_CERT_PASSWORD` | Password of that `.p12` |
| `APPLE_API_KEY_P8` | App Store Connect API key (`.p8` contents) |
| `APPLE_API_KEY_ID` | Its key ID |
| `APPLE_API_ISSUER_ID` | Its issuer ID |

### Microsoft Store

The Store signs the Windows app, so Windows installs it without a SmartScreen warning. The Verify release
workflow also builds the Store package (`.msix`) from the release's `PlanDeck.exe` with
[`packaging/windows/make-msix.ps1`](packaging/windows/make-msix.ps1), installs it on Windows and runs the
installed app. `mise run release` then downloads it to `dist/store/`, to upload in
[Partner Center](https://partner.microsoft.com/dashboard) as a new submission. The package isn't attached to the
GitHub release, because until the Store has signed it, Windows won't install it.

After the first submission (made by hand in Partner Center), `mise run release` submits each new version to the
Store itself with the [Microsoft Store Developer CLI](https://github.com/microsoft/msstore-cli) (`msstore`,
installed by mise). Set it up once on the Mac that makes releases:

1. In Partner Center → Account settings → User management → Microsoft Entra applications, add an application
   with the **Manager** role and make a client secret for it.
2. Run `mise x -- msstore reconfigure` and give it the tenant ID, seller ID, client ID and client secret. The
   secret is kept in the macOS keychain.
3. Optionally, `mise x -- msstore settings --enableTelemetry false` turns off the CLI's usage data.

Until it's set up, the release only tells you where the package is. `SKIP_STORE=1 mise run release` leaves the
Store out.

[`packaging/windows/store.json`](packaging/windows/store.json) holds the app's Store identity, copied from
Partner Center → PlanDeck → Product management → Product identity (`Package/Identity/Name`,
`Package/Identity/Publisher` and `Package/Properties/PublisherDisplayName`). Its icons are made from
[`assets/icon/plandeck-icon.png`](assets/icon/plandeck-icon.png) by `mise run icons`.

## Credits

See [CREDITS.md](CREDITS.md). PlanDeck isn't affiliated with or endorsed by Microsoft; Microsoft Project is a
trademark of Microsoft Corporation.
