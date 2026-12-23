# Tauri port — swarm brief

BRUTAL is moving from Electron to Tauri 2. **Scope chosen by the user:** replace
Electron and its Node backend (`electron/*.cjs`, ~3,200 lines) with Rust. The
React UI and the Web Audio engine (`src/`, ~29,000 lines) stay as they are.

The renderer keeps calling `window.electronAPI` exactly as before.
`src/platform/tauri/*.ts` rebuilds that surface (see `electron/preload.cjs`)
on top of Tauri commands and events, and `src/platform/installBridge.ts`
installs it before anything else loads. Renderer files outside `src/platform/`
should need no changes, apart from the few named below.

## The contract (frozen by the integrator)

- `src-tauri/src/lib.rs` registers every command and calls each module's
  `setup`/`shutdown`. Each module is a port of one Electron file or a small group.
- A command name is the Electron IPC channel in snake_case
  (`read-audio-file` → `read_audio_file`, `player:publish` → `player_publish`).
  JS passes camelCase argument keys; Tauri maps them to snake_case Rust params.
- Event names are byte-for-byte the Electron ones (`import-progress`,
  `folders-changed`, `player:snapshot`, `viz:demand`, `window:list`, …).
- `src-tauri/src/paths.rs::resolve_existing_path` is the one shared helper
  (the port of `resolveExistingPath`). Use it, don't copy it.
- `src/platform/tauri/core.ts`: `call` (invoke; turns any rejection into
  `Error(message)`), `fire` (fire-and-forget, like `ipcRenderer.send`), and `on`
  (listen, with a synchronous unsubscribe).

## Rules for every agent

1. **Your workspace is your own worktree** (named in your prompt), on branch
   `swarm/<you>`. Use absolute paths. Never touch
   `C:\Users\ADMIN\Downloads\brutal-player(2)` (the user's live Electron app on
   `main`), the integration worktree `brutal-player-tauri`, or another agent's
   worktree. Don't switch branches, rebase, push or merge.
2. **Ownership.** Edit only your module file(s) (you may split into
   `src-tauri/src/<module>/…`), your marked section of `Cargo.toml`, single
   lines in its `[dev]` section, your `// [name]` block in `lib.rs` (only to
   add or rename commands), your `src/platform/tauri/<file>.ts`, and the extras
   your section lists. For anything else, work around it and say in your report
   what you need changed.
3. **Parity with Electron.** Match the JS you port: return shapes (field
   names, `null` vs `[]` vs throwing), events and payloads, edge cases, error
   messages the renderer might match on. Grep `src/` for how each result is
   consumed before deciding a shape. Where Electron used `evt.sender.send`,
   emit to the calling window only. Where it used `broadcast`, emit to all.
4. **Robustness.** Return `Err(String)` where the JS threw. Don't panic on bad
   input and don't `unwrap` I/O. Don't block the async runtime: walks, parsing
   and big reads go to `spawn_blocking` or tokio fs. Never log tokens or secrets.
5. **Build and test.** Rust is at `C:\Users\ADMIN\.cargo\bin` and the MSVC
   tools are installed. **Always** set
   `CARGO_TARGET_DIR=C:/Users/ADMIN/Downloads/brutal-swarm-target`. It's shared
   and warm, so "Blocking waiting for file lock" just means wait. From
   `<worktree>/src-tauri`, run:
   - `cargo check`, then `cargo test --lib <module>::` for your tests
   - `cargo clippy --lib` must show no warnings from your module (the stubs
     of other modules have `#![allow(unused)]`)
   - port the module's `electron/*.test.cjs` checks to `#[cfg(test)]`, and add
     tests for the edge cases the JS handles. Where you can, run the JS with
     `node` on the same input and compare it to the Rust output.
     (`node_modules` is a junction to the integration worktree's.)
   - `npx tsc --noEmit` from the worktree root must stay clean
   - don't start `tauri dev`, vite, or anything on port 3042. The integrator
     runs the real app after merging.
6. **Done.** `git add` only your files, then commit with message
   `tauri: port <module>`, ending with
   `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Your report should
   cover what you ported, test counts, any behaviour you couldn't match and why,
   changes you need outside your files, and exactly what the integrator should
   click or check in the live app.

Background notes on each feature are in
`C:\Users\ADMIN\.claude\projects\C--Users-ADMIN-Downloads-brutal-player-2-\memory\`
(read the ones your section names; they explain why the JS does what it does).

---

## [media] — `media.rs`, `src/platform/tauri/media.ts`, `src/platform/mediaUrl.ts`
Port `electron/localMediaProtocol.cjs` (+ its test), the `read-audio-file`,
`warm-audio-file` and `check-paths-exist` handlers in `electron/main.cjs`, and
`electron/cloudMounts.cjs`.
- `register_protocol`: `register_asynchronous_uri_scheme_protocol("local-media", …)`.
  Implement Range (206/416), HEAD, correct MIME (audio + video types),
  CORS, and stream the requested range from disk (never the whole file into
  RAM). WebView2 serves it as `http://local-media.localhost/C:/Music/x.flac`
  (percent-encoded). Decode it to the same path the Electron handler derived
  from `local-media:///C:/Music/x.flac`, then go through `resolve_existing_path`.
  Video seeking relies on correct Range handling.
- `read_audio_file` returns `tauri::ipc::Response::new(bytes)`, so JS receives an
  ArrayBuffer.
- Renderer wiring (the only renderer edits you may make): find every place a
  `local-media:` URL reaches the platform (`<audio>`/`<video>` src, fetches in
  `trackMetadata.ts`, images, the video player) and pass it through
  `playableUrl()` from `src/platform/mediaUrl.ts`. Keep the edits minimal.
  `playableUrl()` is identity in Electron. List every call site in your report.
  `npx tsx src/audio/playbackSource.test.ts` must still pass.
- Notes: video-layer.md, playback-latency.md, cloud-sources-layer.md.

## [library] — `library.rs`, `src/platform/tauri/library.ts`
Port the three open-dialog handlers in `electron/main.cjs`,
`electron/folderWatcher.cjs` and `electron/scanMetadata.cjs`.
- Dialogs use `tauri-plugin-dialog` (already registered), without blocking the
  runtime: multi-select folders, `defaultPath`, the same titles and filters.
- File collection: same extension sets, case-insensitive dedupe, inaccessible
  entries skipped, same walk order.
- Watcher (`notify`): the same debounce semantics. `watch_folders` replaces the
  set, and a change emits `folders-changed` with the root's full audio list to
  the window that last called `watch_folders`. `shutdown` closes everything.
- `scan_metadata` (`lofty`): every result object must match `extract()`
  field-for-field: types, cover-art encoding, explicit/clean detection
  (iTunes advisory + "[Explicit]" title), multi-artist handling, duration, plus
  `import-progress` with the same payload and cadence. **Parity test:** run
  the JS `extract` with node and your Rust on the same files, then diff the
  JSON. Use small tagged fixtures you generate (mp3/flac/m4a/ogg; commit them
  under `src-tauri/tests/fixtures/` only if they're tiny), and you may also
  *read* a few real files under `C:\Users\ADMIN\Music` if they exist. Never
  modify or commit those.
- Notes: content-rating-layer.md, cover-art-memory-cost.md, playback-latency.md,
  artist-profile-layer.md.

## [net] — `net.rs`, `src/platform/tauri/net.ts`
Port `electron/httpGet.cjs` and `electron/icyMetadata.cjs`.
- Use `reqwest` (in [core]). Keep the same host allowlist and per-host config,
  User-Agent, per-host throttle/serialisation, and `{ bearer }` only for the
  host that needs it. Error messages must match exactly (`Invalid URL`,
  `Host not allowed: …`, `Missing token for …`, `HTTP <status>`).
- ICY: send `Icy-MetaData: 1`, read `icy-metaint`, parse `StreamTitle`, get the
  station name and favicon, and keep the same timeouts and playlist handling.
  Return `null` when the stream is unreachable.
- Tests cover the allowlist, throttle timing, and the ICY parser against a local
  tokio TCP fixture server.
- Notes: lyrics-layer.md, radio-stations-layer.md, genius-annotations.md,
  artist-profile-layer.md.

## [drive] — `drive.rs`, `src/platform/tauri/drive.ts`
Port `electron/googleAuth.cjs` and `electron/googleDrive.cjs` (+ test).
- Loopback OAuth in the user's real browser, with the same scopes and flow. To
  open the browser, add a small crate in your section (e.g. `open`). Don't
  register new plugins.
- Store tokens encrypted with Windows DPAPI (CurrentUser) in
  `app_data_dir()`, and report `encryptionAvailable` the same way. The Electron
  safeStorage file can't be decrypted from Rust, so users reconnect once. Say so
  in the report.
- Listing and downloads behave as in the JS, including the download folder and
  the `drive-list-progress`/`drive-download-progress` events.
- Notes: google-drive-api-layer.md, cloud-sources-layer.md.

## [remote] — `remote.rs`, `src/platform/tauri/remote.ts`
Port `electron/remoteServer.cjs`, `electron/remotePage.cjs`, the remote-*
handlers in `electron/main.cjs`, and its PIN and device persistence.
- Use `axum` (add it in your section) with the same routes, auth cookie, PIN,
  trust gating, `/events` SSE, art, Range streaming through
  `resolve_existing_path`, port fallback list and LAN-IP detection. Reuse the
  phone page from `remotePage.cjs` faithfully (embed it).
- Persist the PIN and devices in `app_data_dir()`. On first run, import them
  from Electron's userData (`%APPDATA%\BRUTAL\` then `%APPDATA%\react-example\`:
  `remote-pin`, `remote-devices.json`) so paired phones stay paired.
- `remote-command` goes to the window labelled `main` only.
- Tests (against a real bound port or the router directly) cover auth, trust
  gating, library listing and range streaming.
- Notes: lan-remote.md.

## [bus] — `bus.rs`, `src/platform/tauri/bus.ts`
Port the cross-window hub in `electron/main.cjs`: `broadcast`, the player bus
(snapshot cache plus the progress merge, keeping the two channels separate),
viz demand and frames, the drag session, and popped-out windows.
- Popped-out windows: `WebviewWindowBuilder`, loading the app with `?window=<id>`
  in both dev and prod. Use 520×640, title `BRUTAL // <ID>`, a black background
  and `dragDropEnabled(false)`, plus **the same `additional_browser_args` as
  the main window in tauri.conf.json** (WebView2 refuses mismatched args). Ids
  like `folder:C:\x` aren't valid labels, so sanitise them and keep an
  id↔label map. Focus a window that's already open. Broadcast `window:list` on
  open and close. Dock emits `window:dock` to `main`, then closes.
- Viz subscribers are tracked per webview and dropped when a window is
  destroyed, so demand can't stick on. Frames arrive at ~30 fps. Replace the
  JSON-number-array stopgap in bus.ts with something binary (raw-body invoke
  and/or `tauri::ipc::Channel`). The `electronAPI` method signatures must not
  change.
- External links: Electron opened `window.open`/`target=_blank` in a new
  Electron window. Make external http(s) links open in the system browser
  instead, from every webview. To do that you may move the main window's
  creation from `tauri.conf.json` `app.windows` into `bus::setup`, keeping every
  option. That is your one allowed edit to tauri.conf.json.
- Notes: window-isolation-effort.md, cross-window-drop-gap.md,
  animate-presence-wait.md.

## [ship] — `update.rs`, `src/platform/tauri/update.ts`, bundling
Port `electron/autoUpdate.cjs` to `tauri-plugin-updater` and
`tauri-plugin-process`, registered in the `[ship]` blocks of `lib.rs`.
- `update:status` has the same states and fields the Electron version emitted
  (read the renderer consumer). It's a no-op in debug builds, as Electron was
  when unpackaged.
- `tauri.conf.json` `plugins.updater`: endpoint
  `https://github.com/kuroyagi6/BRUTAL-PLAY/releases/latest/download/latest.json`.
  **Do not generate a signing key**, because the user creates and keeps it. Use
  a clearly marked placeholder pubkey, and make sure the app still starts with
  it. Set `bundle.createUpdaterArtifacts: true`.
- Bundle: NSIS per-user install, desktop and start-menu shortcuts, icons from
  `npx tauri icon build/icon.png` (commit `src-tauri/icons/`).
- `package.json`: add release scripts and keep the Electron scripts for now.
  Write `RELEASING-TAURI.md` covering the key, the build, uploading the
  installer and `latest.json`, and the one-time reinstall for existing Electron
  users. Don't publish anything.
- Allowed extras: `tauri.conf.json` `bundle` + `plugins`, `src-tauri/icons/`,
  `package.json` scripts, new docs/scripts.
- Verify that `npx tauri build` produces an installer.
- Notes: packaging-updates-layer.md.

## [migrate] — renderer backup layer
Tauri's WebView2 has a different origin and profile from Electron, so
IndexedDB (`brutal-player-db`, video, thumb, wallpaper stores) and localStorage
start empty. Build a contained export/import layer:
- Export every app IndexedDB database and store, plus BRUTAL's localStorage
  keys, into one backup file. Binary values must round-trip and RAM must stay
  bounded (check how big covers and stored blobs get). Import restores it.
- It works in both Electron and Tauri. Use `showSaveFilePicker` /
  `showOpenFilePicker`, falling back to `<a download>` / `<input type=file>`.
- Add a Settings entry (minimal edit to `SettingsView.tsx`). In Tauri only,
  when the library is empty, show a one-time hint pointing to import.
- Owns new files under `src/backup/`, that Settings edit, and tests runnable
  with `npx tsx`.
- Notes: extending-safely.md, architecture.md.
