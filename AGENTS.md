# PlanDeck

PlanDeck is a fast, native project planner in Rust (`egui` / `eframe`) for macOS, Windows, Linux, and the browser (WebAssembly) that opens, schedules, and saves Microsoft Project files—plus a CLI and MCP server built into the same binary.

## What makes PlanDeck special?

Here are the things we do not compromise on as we iterate on the product.

### 1. Faithful Microsoft Project files, never silent loss

PlanDeck opens `.mpp` (Project 2000 to current), `.mpt`, `.mpx`, Project XML (MSPDI), CSV/TSV, and `.plandeck`. Saving back to `.mpp` updates the original file in place or rebuilds from it so everything PlanDeck doesn't show (views, tables, filters, reports, custom fields, settings) carries over. Every saved `.mpp` is read back and compared—a save that would lose data is refused. Features PlanDeck adds (like best/worst-case ranges for forecasts) live in ordinary Microsoft Project fields so files stay portable.

### 2. Fast, native, zero-bloat

PlanDeck is a single small Rust binary with no runtime, no installer, and no account. The browser build targets WebAssembly with `opt-level = "s"`, LTO, and `glow` (WebGL) to keep the download small. Large plans with thousands of tasks must feel instant to open, schedule, edit, and pan—consider performance impact on every change.

### 3. Approachable without dumbing down

Full Microsoft Project scheduling fidelity lives under the hood (all eight constraint types, working-time calendars, effort-driven scheduling, baselines, critical path), while the UI stays approachable: Simple mode uses everyday words ("Comes after" instead of "Predecessors"), natural-language task entry, plain-English "Why these dates?" explanations, and one-click fixes in Needs attention. Keep user-facing copy plain and human—never leak internal jargon.

### 4. Multi-surface

PlanDeck ships three surfaces from one Rust crate:

**Desktop** is the primary app for macOS, Windows, and Linux—native file dialogs, auto-save, time machine, recent files, Finder/shell integration, self-updates, and the local Claude Code Assistant.

**Browser** is the same app compiled to WebAssembly (`mertmr.github.io/plandeck/`). Files stay on the user's machine; `#plan=` share links pack the whole plan into the URL fragment with nothing uploaded.

**CLI & MCP** (`plandeck <cmd>` and `plandeck mcp`) expose inspecting, editing, diffing, merging, forecasting, rescue, and reporting without opening a window, so scripts and AI assistants can work directly with `.mpp` files.

## Philosophy

Build ambitious ideas with simple systems and software that feels obvious. Do not preserve complexity just because it already exists, and do not introduce machinery because it looks architecturally impressive. Understand the real constraint first, then fight for the smallest model that makes the correct behavior unsurprising.

Channel both "measure twice, cut once" and YAGNI. Fight scope creep. Honor the developer's intent minimally and realistically.

Think of the rest of this document less as hard rules and more as good defaults—the developer's preferences override anything here.

## Ways to hurt yourself

1. **Breaking `wasm32-unknown-unknown`.** Desktop and browser share almost all of `src/`. Calling `std::fs` directly instead of `crate::storage`, adding a desktop-only crate outside `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`, or calling desktop-only OS APIs in shared code silently breaks the `pages.yml` build.
2. **Silently dropping `.mpp` data.** Never fall back from an original `.mpp` template to `Template::Seed` on a real write error (only on an unsupported template format)—that discards unmodeled views, custom fields, and settings. Keep readback verification, fingerprint conflict checks, and atomic `storage::write_replacing` intact.
3. **Panicking or hanging on untrusted files.** Every importer (`.mpp`, `.mpx`, XML, CSV, `.plandeck`, `#plan=` links) accepts damaged or hostile files, and `wasm32` builds with `panic = "abort"` (a panic kills the page). Never `.unwrap()` untrusted input; use bounds checks, checked/saturating arithmetic, and resource budgets (`copy_budget`, `MAX_PLAN_BYTES`, `UID_LIMIT`).
4. **Writing to live user data in tests.** Settings, time-machine history, and recovery copies live in the developer's real PlanDeck data directory. Tests that touch it must lock `history::TEST_DATA_DIR` and override `PLANDECK_DATA_DIR` to a temp folder.

## Hit every surface

The most common defect here is a change that works on the path you tested and is missing everywhere else. Before calling work done, walk this list and say which entries applied:

- **Views & modes.** All views (`View` in `app.rs`), Simple vs full mode, light & dark themes, and compact/touch layouts (`touch.rs`).
- **Entry points.** Toolbar and menus, Command palette (`Cmd/Ctrl+K`), keyboard shortcuts (`shell.rs`), context menus, and inline editors.
- **Platforms.** macOS (frameless titlebar / `SIDEBAR_MIN`, Finder open events), Windows (`windows_subsystem = "windows"`, `attach_console`, Scoop/MSIX), Linux (`rustls`), and WebAssembly (`storage.rs`, browser open/download, local storage).
- **File formats.** `.mpp` (both in-place `mppwrite.rs` and rebuild `mppbuild.rs`), `.mpx`, Project XML, CSV/TSV, `.ics`, `.plandeck`, and `#plan=` share links.
- **CLI & MCP.** Plan-level capabilities belong in core modules reachable by `cli.rs` and `mcp.rs`, not inline UI handler code.
- **Undo, scheduling & reverse states.** Edits push undo and call `Project::schedule()` (plus `normalize_levels()` on outline changes). Every way in needs a way out and a way to see it—a one-way door is a bug.

## Verifying

- **Tests:** Run `mise run test` (`cargo test --locked`, matching `.github/workflows/ci.yml`—unit tests, packaging checks, golden exports, short fuzz run). Iterate fast with `cargo test <filter>`.
- **Browser build:** Run `cargo check --target wasm32-unknown-unknown` (or `mise run web:build`) whenever touching shared code, `Cargo.toml`, `storage.rs`, or UI—matches `.github/workflows/pages.yml`.
- **Test keep bar:** Proof of a fix is not automatically a permanent test. Commit a new test only when it protects a real invariant or regression risk (zero new tests is valid); prefer adding a focused case to the owning module's `tests` over creating a new test file.
- **Visual pass for UI changes:** Give user-visible changes a real look using the built-in screenshot flags before handing back:
  ```sh
  cargo run -- --screenshot /tmp/shot.png --view gantt
  ```
  Useful env overrides: `PLANDECK_THEME=dark|light`, `PLANDECK_SIMPLE=0|1`, `PLANDECK_DIALOG=<name>`, and `PLANDECK_SHOT_FOREGROUND=1` (on macOS if a background window doesn't redraw). Inspect layout, hierarchy, both themes, and ergonomics and fix anything rough.
- **Golden exports:** `tests/fixtures/golden/` guards XML/MPX/CSV output. Only update them intentionally with `PLANDECK_UPDATE_GOLDEN=1 cargo test`, and inspect the diff.
- **Perf & deep fuzzing** (ignored by default; run when changing scheduling, painting, or parsers):
  - `cargo test --release perf -- --ignored --nocapture`
  - `FUZZ_ITERS=20000 cargo test --release fuzz::long -- --ignored --nocapture`

## Pull requests

- Never make a PR unless the developer explicitly asks you to.
- Plain-language titles and concise body: the problem in a sentence or two, then how you fixed it. List your proof under Verification (`Tests kept: none` is fine when a fix does not clear the keep bar).
- When a task has visual evidence (screenshots, recordings, before/after), include it in the PR. Never commit it or host it in the repo—upload with `gh` so GitHub hosts it:
  ```bash
  gh pr create --attach /tmp/shot.png
  gh pr edit <number> --attach /tmp/shot.png
  gh pr comment <number> --attach /tmp/demo.mp4
  ```
- One request is one PR. Split only when asked.

## Documentation

Most code changes do not need a documentation change. Agents can read the code.

- Don't create docs on the repo unless specifically asked.
- Don't enumerate fields, methods, constants, or file catalogs, or narrate control flow. Anything that can drift will drift; types, tests, and code already record the implementation.
- Put durable invariants and cross-cutting constraints in concise module-top `//!` comments right next to the code. Update `README.md` only when shipped user-facing behavior or build/release steps change.
- Do not commit implementation plans, research notes, or agent scratch files (keep temporary material outside the worktree).

## Where code lives

- `src/model.rs`, `src/calendar.rs` - Microsoft Project data model, scheduling engine, and working-time calendars.
- `src/files.rs`, `src/storage.rs`, `src/mpp*.rs` - format dispatch, desktop/WASM storage, and `.mpp` reading, in-place updating, and rebuilding (other formats sit alongside them in `src/`).
- `src/app.rs`, `src/shell.rs`, `src/modern.rs`, `src/theme.rs` - app state, undo, shortcuts, window chrome, and design tokens (individual views sit alongside them in `src/`).
- `src/cli.rs`, `src/mcp.rs`, `src/main.rs` - native/WASM entrypoints, CLI commands, and stdio MCP server.
- `web/`, `packaging/`, `mise-tasks/`, `tests/` - browser shell (`Trunk.toml`), cross-platform release scripts, Scoop/Store packaging, and golden/packaging tests.

## Taste

- Complexity belongs at the format and platform boundaries (`mpp*`, `xmlio`, `storage`, `macos_open`, `sysproxy`). Keep `model.rs` faithful to Microsoft Project and keep views thin over derived state.
- All colors come from `th()` in `src/theme.rs`; never hardcode colors that break light or dark mode.
- Keep `Cargo.toml` lean—don't add a crate for something a small, clear function handles cleanly, especially anything that bloats the `wasm32` bundle.
- Default to no comment. Write one only for a constraint, MS Project format quirk, OS behavior, or invariant the code can't show (1–4 lines, plain English).
- Cache expensive per-frame derivations keyed by what they read (like `net_key` in `views.rs`), and don't request continuous repaints when nothing is changing.
- If a rule here fights the task in front of you, say so loudly and get a human sign-off before breaking it.
