# PlanDeck

A fast desktop project planner for Windows, macOS and Linux that opens and saves Microsoft Project files.

![PlanDeck showing a sample project in the grid view](docs/screenshot.png)

## Features

- Opens `.mpp`, `.mpt`, `.mpx` and Project XML (MSPDI) files, and saves `.mpp` (Project 2010 format), `.mpt`, `.mpx`, Project XML, CSV and its own `.plandeck` format
- Start from a template or an empty plan; Simple mode shows just the basics in everyday words, and auto save keeps your work
- Grid, board, Gantt/timeline, tracking Gantt, task sheet, calendar, network diagram and resource sheet views
- Scheduling with dependencies (FS/SS/FF/SF with lag), summary tasks, milestones, working time and holidays
- Resources, costs, baselines and critical path
- Command palette (Cmd/Ctrl+K), keyboard shortcuts, undo, light/dark theme that follows the system
- A single native app with no installer and no account; it goes online only to check GitHub for updates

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
