# PlanDeck

A fast desktop project planner for Windows, macOS and Linux that opens and saves Microsoft Project files.

![PlanDeck showing a sample project in the grid view](docs/screenshot.png)

## Features

- Opens `.mpp` files and Project XML (MSPDI), saves edits back into the `.mpp`, and saves Project XML, CSV and its own `.plandeck` format
- Grid, board, Gantt/timeline, tracking Gantt, task sheet, calendar, network diagram and resource sheet views
- Scheduling with dependencies (FS/SS/FF/SF with lag), summary tasks, milestones, working time and holidays
- Resources, costs, baselines and critical path
- Command palette (Cmd/Ctrl+K), keyboard shortcuts, undo, light/dark theme that follows the system
- A single native app with no installer, no account and no network access

## Download

Get the latest build from the [Releases](../../releases/latest) page:

| System | File |
|---|---|
| Windows 10/11 (64-bit) | `PlanDeck-<version>-windows-x64.zip` (or the single `.exe`) |
| macOS 11+ (Apple silicon and Intel) | `PlanDeck-<version>-macos-universal.dmg` |
| Linux (x86-64) | `PlanDeck-<version>-linux-x64.tar.gz` |

The builds aren't signed with a paid certificate yet, so the first launch needs one extra step:

- **Windows:** if SmartScreen says "Windows protected your PC", click **More info → Run anyway**.
- **macOS:** PlanDeck isn't notarized by Apple yet, so macOS refuses to open the download ("This Mac could not
  verify the app"). After downloading, run this once in Terminal, then open the `.dmg` and drag PlanDeck to
  Applications:

  ```sh
  xattr -d com.apple.quarantine ~/Downloads/PlanDeck-*-macos-universal.dmg
  ```

  If you already copied the app to Applications, run `xattr -dr com.apple.quarantine /Applications/PlanDeck.app`.

## Build from source

Install [Rust](https://rustup.rs), then:

```sh
cargo run --release              # start the app
cargo run --release -- plan.mpp  # open a file
cargo test
```

## Releasing

Bump `version` in `Cargo.toml`, commit, then push a matching tag:

```sh
git tag v0.1.0
git push origin v0.1.0
```

The [Release workflow](.github/workflows/release.yml) builds Windows, macOS (universal) and Linux packages and
publishes them, with SHA-256 checksums, as a GitHub release.

## Credits

See [CREDITS.md](CREDITS.md). PlanDeck isn't affiliated with or endorsed by Microsoft; Microsoft Project is a
trademark of Microsoft Corporation.
