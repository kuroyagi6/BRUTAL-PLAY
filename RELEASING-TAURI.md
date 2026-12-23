# Releasing BRUTAL (Tauri)

How to build the Windows installer for the Tauri version of BRUTAL and ship it
to installed copies through the auto-updater. The Electron flow
(`npm run dist` / `npm run publish`, `electron-builder.yml`) still works until
the Electron files are removed.

## How updates work

- The installed app reads
  `https://github.com/kuroyagi6/BRUTAL-PLAY/releases/latest/download/latest.json`
  about 4 s after launch. That URL always points at the newest non-draft,
  non-prerelease GitHub Release.
- If `latest.json` names a newer version, the app downloads that installer in
  the background and checks its signature against the public key built into
  the app. Then it installs silently **the next time you quit BRUTAL**, with no
  relaunch. The renderer can also ask it to install and relaunch right away
  (`electronAPI.updateInstall()`).
- Progress goes out to every window on `update:status`
  (`checking`, `available`, `current`, `downloading`, `ready`, `error`), using
  the same payloads as the Electron version. No UI uses them yet.
- Debug builds (`npm run tauri:dev`) never check for updates.

The updater only installs packages signed with **your** key. The repo ships a
placeholder public key, so update checks stay off until you finish step 1.
While the placeholder is in place the app runs normally and makes no update
requests.

## 1. Create the updater key (once)

```powershell
npx tauri signer generate -w "$env:USERPROFILE\.tauri\brutal-updater.key"
```

- It asks for a password. Use one and keep it somewhere safe.
- It writes two files: `brutal-updater.key` (private) and
  `brutal-updater.key.pub` (public).
- Open `brutal-updater.key.pub` and paste its whole contents (one base64
  line) into `src-tauri/tauri.conf.json`, replacing the placeholder:

  ```json
  "plugins": { "updater": { "pubkey": "<paste here>", ... } }
  ```

  Commit that change. The public key is meant to be public.
- **Never commit the private key**, and back it up off this PC (for example
  in a password manager). If you lose it, installed copies can't take any more
  updates. You'd have to make a new key, ship a release with it, and every
  user would have to reinstall by hand once.

The public key is compiled into the app. Installers built before you set it
(including every local build made with the placeholder) never auto-update.
Reinstall those by hand once.

## 2. Build a signed release

1. Bump `version` in `package.json`. `tauri.conf.json` reads the version from
   there, so there's nothing to change in `Cargo.toml`.
2. In PowerShell, point the build at your key:

   ```powershell
   $env:TAURI_SIGNING_PRIVATE_KEY = "$env:USERPROFILE\.tauri\brutal-updater.key"
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "<your key password>"
   npm run tauri:release -- --notes "What changed in this version"
   ```

`npm run tauri:release` (`scripts/tauri-release.mjs`) does four things:

- It refuses to run while the placeholder key is still in place or the key
  variable is unset.
- It runs `tauri build --config src-tauri/tauri.release.conf.json`. That
  overlay turns on `bundle.createUpdaterArtifacts`, so the bundler signs the
  installer and writes `<installer>.sig`.
- It writes `latest.json` next to the installer, pointing at
  `https://github.com/kuroyagi6/BRUTAL-PLAY/releases/download/v<version>/BRUTAL_<version>_x64-setup.exe`.
- It prints the two files to upload. It uploads nothing itself.

The output folder is `<cargo target dir>/release/bundle/nsis/` (by default
`src-tauri/target/release/bundle/nsis/`, or under `CARGO_TARGET_DIR` if you
set it):

- `BRUTAL_<version>_x64-setup.exe`: the installer
- `BRUTAL_<version>_x64-setup.exe.sig`: its updater signature (already copied
  into `latest.json`)
- `latest.json`: the update manifest

To rewrite only `latest.json` (for example to change the notes), run
`npm run tauri:release -- --skip-build --notes "..."`.

### Unsigned local builds

`npm run tauri:build` (or `npx tauri build`) works with no key. It builds the
same installer without updater artifacts, which is fine for testing. Installs
from a build like that don't auto-update. Updater artifacts are off in
`tauri.conf.json` on purpose: when they're on and `TAURI_SIGNING_PRIVATE_KEY`
is unset, `tauri build` fails after making the installer
("A public key has been found, but no private key").

## 3. Publish the release

Create a GitHub Release tagged `v<version>` on `kuroyagi6/BRUTAL-PLAY`, and
attach **both** `BRUTAL_<version>_x64-setup.exe` and `latest.json`. The tag
has to match the URL inside `latest.json`, so keep the `v` prefix. With the
`gh` CLI:

```powershell
$dir = "src-tauri\target\release\bundle\nsis"   # or your CARGO_TARGET_DIR\release\bundle\nsis
gh release create v0.2.0 "$dir\BRUTAL_0.2.0_x64-setup.exe" "$dir\latest.json" `
  --repo kuroyagi6/BRUTAL-PLAY --title "BRUTAL 0.2.0" --notes "What changed"
```

Don't mark it as a draft or a pre-release: `releases/latest` skips both, and
installed apps would never see it. The repo has to stay public, because the
updater fetches anonymously.

## 4. Moving existing Electron installs to Tauri (once)

The Electron app's updater only reads `latest.yml`, which Tauri releases don't
include. So Electron installs **won't** update themselves into the Tauri app.
Once a Tauri release is the latest one, their update check just fails quietly.
Also, the Tauri app keeps its data (IndexedDB, localStorage, the WebView
profile) apart from Electron's, so the library starts empty. Do this once on
each PC:

1. **In the Electron app**, open Settings and export a backup (the backup
   layer saves the library, playlists and settings to one file).
2. **Uninstall the Electron BRUTAL** from Windows Settings → Apps. Do this
   *before* installing the Tauri version. Both versions name their shortcuts
   `BRUTAL.lnk`, so uninstalling Electron afterwards would delete the new
   app's shortcuts. Electron's data in `%APPDATA%\BRUTAL` stays where it is.
3. **Run `BRUTAL_<version>_x64-setup.exe`.** It installs for the current user
   only, with no admin prompt, into `%LOCALAPPDATA%\BRUTAL` by default. It
   adds a Start-menu shortcut and a desktop shortcut (a checkbox on the last
   page, ticked by default).
4. **In the Tauri app**, open Settings and import the backup.
5. Paired phones for the LAN remote carry over, because the PIN and devices
   are imported from `%APPDATA%\BRUTAL`. Google Drive has to be connected
   again once, since Electron's encrypted token can't be read outside Electron.

From then on, Tauri releases arrive through the auto-updater.

When you uninstall the Tauri app later, leave "Delete the application data"
unticked unless you mean it. That option deletes
`%LOCALAPPDATA%\com.brutal.player`, which holds the library database.

## Notes

- **Windows code signing (Authenticode)** is still off, the same as with
  Electron, so SmartScreen shows "unknown publisher" on first install.
  The updater key from step 1 is separate and doesn't affect SmartScreen.
  To sign later, set `bundle.windows.certificateThumbprint` (or
  `signCommand`) in `tauri.conf.json`.
- **Silent updates:** `plugins.updater.windows.installMode` is `quiet`, so
  the installer runs with `/S` when you quit (no window). Change it to
  `passive` to show a small progress bar instead.
- **Icons:** `src-tauri/icons/` is generated with `npx tauri icon build/icon.png`.
  Run it again if the logo changes. Delete the `android/` and `ios/` folders
  it creates; they aren't used.
- A local build needs the Rust toolchain and the MSVC build tools. The first
  `tauri build` downloads NSIS into `%LOCALAPPDATA%\tauri`. If that download
  times out, run the build again.
