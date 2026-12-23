// Parity harness for the Rust port of electron/scanMetadata.cjs.
//
// Runs the exact Electron code path, `extract(p, await mm.parseFile(p))`, and
// prints JSON with cover bytes as base64 (Rust's parity test decodes its own
// output the same way). Usage, from the repo root:
//
//   node src-tauri/tests/fixtures/library/dump.cjs --golden
//       regenerate golden.json from every fixture in this folder
//   node src-tauri/tests/fixtures/library/dump.cjs --list files.txt --out node.json
//       dump arbitrary files (one path per line), e.g. a real music library
//   node src-tauri/tests/fixtures/library/dump.cjs --diff node.json rust.json
//       compare two dumps field by field (rust.json from the ignored
//       `library::parity::dump` test)
const fs = require('fs');
const path = require('path');

const root = path.resolve(__dirname, '../../../..');
const mm = require(path.join(root, 'node_modules/music-metadata'));
const { extract } = require(path.join(root, 'electron/scanMetadata.cjs'));

// golden.json stores numbers as { num: String(n) }: serde_json's default float
// parser isn't correctly rounded, so the Rust test compares the text instead.
const norm = (m, numbersAsText = false) => {
  const out = {};
  for (const [k, v] of Object.entries(m)) {
    if (v === undefined) continue;
    if (typeof v === 'number' && !Number.isFinite(v)) continue; // JSON can't carry NaN
    if (k === 'cover') out.cover = { format: v.format, hash: v.hash, data: Buffer.from(v.data).toString('base64') };
    else if (typeof v === 'number' && numbersAsText) out[k] = { num: String(v) };
    else out[k] = v;
  }
  return out;
};

async function dump(files, numbersAsText = false) {
  const res = [];
  for (const f of files) {
    try {
      res.push(norm(extract(f, await mm.parseFile(f)), numbersAsText));
    } catch (e) {
      res.push({ path: f, error: String((e && e.message) || e) });
    }
  }
  return res;
}

function diff(aFile, bFile) {
  const a = JSON.parse(fs.readFileSync(aFile, 'utf8'));
  const b = JSON.parse(fs.readFileSync(bFile, 'utf8'));
  let bad = 0;
  a.forEach((x, i) => {
    const y = b[i] || {};
    const keys = [...new Set([...Object.keys(x), ...Object.keys(y)])].sort();
    const canon = (v) => (v && typeof v === 'object' ? JSON.stringify(v, Object.keys(v).sort()) : JSON.stringify(v));
    const d = keys.filter((k) => canon(x[k]) !== canon(y[k]));
    if (d.length) {
      bad++;
      console.log(path.basename(String(x.path)));
      for (const k of d) {
        const s = (v) => (v === undefined ? '(absent)' : JSON.stringify(v).slice(0, 100));
        console.log(`  ${k}: node=${s(x[k])} rust=${s(y[k])}`);
      }
    }
  });
  console.log(`${a.length - bad}/${a.length} identical`);
}

(async () => {
  const args = process.argv.slice(2);
  if (args[0] === '--golden') {
    const names = fs
      .readdirSync(__dirname)
      .filter((n) => !n.startsWith('.') && !/\.(cjs|json)$/.test(n))
      .sort();
    const res = await dump(names.map((n) => path.join(__dirname, n)), true);
    res.forEach((r, i) => {
      r.path = names[i];
    });
    fs.writeFileSync(path.join(__dirname, 'golden.json'), JSON.stringify(res, null, 1) + '\n');
    console.log(`golden.json: ${res.length} entries`);
  } else if (args[0] === '--list') {
    const files = fs.readFileSync(args[1], 'utf8').split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
    const out = args[args.indexOf('--out') + 1];
    fs.writeFileSync(out, JSON.stringify(await dump(files), null, 1));
  } else if (args[0] === '--diff') {
    diff(args[1], args[2]);
  } else {
    console.log(JSON.stringify(await dump(args), null, 1));
  }
})();
