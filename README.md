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

The macOS app is signed with a Developer ID and notarized by Apple, so it opens like any other app: open the
`.dmg` and drag PlanDeck to Applications.

The Windows build isn't code-signed yet: if SmartScreen says "Windows protected your PC", click
**More info → Run anyway**.

## Build from source

Install [Rust](https://rustup.rs), then:

```sh
cargo run --release              # start the app
cargo run --release -- plan.mpp  # open a file
mise run test                    # or: cargo test
```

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
and tagged; otherwise it stays a draft. Building the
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

## Credits

See [CREDITS.md](CREDITS.md). PlanDeck isn't affiliated with or endorsed by Microsoft; Microsoft Project is a
trademark of Microsoft Corporation.
