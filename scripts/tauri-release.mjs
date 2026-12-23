#!/usr/bin/env node
// Build a SIGNED Tauri release of BRUTAL and write the updater manifest
// (latest.json) next to the installer. Nothing is uploaded: the script prints
// the files to attach to a GitHub Release. See RELEASING-TAURI.md.
//
//   npm run tauri:release                     build + sign + latest.json
//   npm run tauri:release -- --notes "Fixes"  release notes shown to updaters
//   npm run tauri:release -- --skip-build     only (re)write latest.json
//
// Needs the updater private key in the environment (never in the repo):
//   TAURI_SIGNING_PRIVATE_KEY=<path to brutal-updater.key, or its contents>
//   TAURI_SIGNING_PRIVATE_KEY_PASSWORD=<its password>   (if it has one)

import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = 'kuroyagi6/BRUTAL-PLAY';
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const tauriDir = join(root, 'src-tauri');

function fail(msg) {
  console.error(`\n[tauri-release] ${msg}\n`);
  process.exit(1);
}

function argValue(name) {
  const i = process.argv.indexOf(name);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

const skipBuild = process.argv.includes('--skip-build');
const notes = argValue('--notes') ?? '';

const pkg = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const version = String(pkg.version || '').replace(/^v/, '');
if (!/^\d+\.\d+\.\d+/.test(version)) fail(`package.json version "${pkg.version}" is not semver`);

const conf = JSON.parse(readFileSync(join(tauriDir, 'tauri.conf.json'), 'utf8'));
const pubkey = String(conf?.plugins?.updater?.pubkey ?? '');
if (!pubkey.trim() || pubkey.includes('PLACEHOLDER')) {
  fail(
    'plugins.updater.pubkey in src-tauri/tauri.conf.json is still the placeholder.\n' +
      'Generate your key first (RELEASING-TAURI.md, step 1) and paste the .pub contents there.',
  );
}

if (!skipBuild) {
  if (!process.env.TAURI_SIGNING_PRIVATE_KEY) {
    fail(
      'Set TAURI_SIGNING_PRIVATE_KEY to the path of brutal-updater.key (or its contents),\n' +
        'plus TAURI_SIGNING_PRIVATE_KEY_PASSWORD if the key has one.\n' +
        'Without it the installer cannot be signed for the updater.',
    );
  }
  // tauri.release.conf.json switches on bundle.createUpdaterArtifacts, which
  // makes the bundler write <installer>.sig with the key above.
  const r = spawnSync('npx', ['tauri', 'build', '--config', 'src-tauri/tauri.release.conf.json'], {
    cwd: root,
    stdio: 'inherit',
    shell: true,
  });
  if (r.status !== 0) fail(`tauri build failed (exit ${r.status})`);
}

// Where cargo puts the build (honours CARGO_TARGET_DIR).
const meta = spawnSync(
  'cargo',
  ['metadata', '--no-deps', '--format-version', '1', '--manifest-path', join(tauriDir, 'Cargo.toml')],
  { cwd: root, encoding: 'utf8', shell: true, maxBuffer: 64 * 1024 * 1024 },
);
if (meta.status !== 0) fail(`cargo metadata failed:\n${meta.stderr}`);
const targetDir = JSON.parse(meta.stdout).target_directory;

const nsisDir = join(targetDir, 'release', 'bundle', 'nsis');
const installerName = `${conf.productName}_${version}_x64-setup.exe`;
const installer = join(nsisDir, installerName);
const sigPath = `${installer}.sig`;
if (!existsSync(installer)) fail(`installer not found: ${installer}`);
if (!existsSync(sigPath)) {
  fail(`signature not found: ${sigPath}\nThe build ran without the updater key, so this installer cannot be offered to the updater.`);
}

const url = `https://github.com/${REPO}/releases/download/v${version}/${encodeURIComponent(installerName)}`;
const entry = { signature: readFileSync(sigPath, 'utf8').trim(), url };
const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString().replace(/\.\d{3}Z$/, 'Z'),
  // The updater looks for "<os>-<arch>-<installer>" first, then "<os>-<arch>".
  platforms: { 'windows-x86_64-nsis': entry, 'windows-x86_64': entry },
};
const manifestPath = join(nsisDir, 'latest.json');
writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + '\n');

console.log(`
[tauri-release] v${version} is ready to upload (nothing was published).
  ${installer}
  ${manifestPath}

Attach BOTH to a GitHub Release tagged v${version} on ${REPO}, and make it the
latest release. Installed apps read:
  https://github.com/${REPO}/releases/latest/download/latest.json
`);
