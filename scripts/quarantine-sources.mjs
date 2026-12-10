// Feed exact patch-source inventories through the shared Cargo quarantine,
// including its OSV security exception. No resolved dependency graph or
// independently maintained lockfile is needed for these upstream imports.
import {execFileSync} from 'node:child_process';
import {mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {tmpdir} from 'node:os';

const [provider, base] = process.argv.slice(2);
if (!provider || !/^[a-f0-9]{40}$/.test(base ?? '')) throw new Error('usage: quarantine-sources.mjs PROVIDER BASE_SHA');
const root = mkdtempSync(join(tmpdir(), 'patch-source-quarantine-'));
const git = (cwd,...args) => execFileSync('git', args, {cwd, encoding:'utf8'}).trim();
const before = JSON.parse(git(process.cwd(),'show', base + ':packages.json'));
const after = JSON.parse(readFileSync('packages.json','utf8'));
const policy = resolve(provider,'policy-wasm','quarantine.mjs');
const module = resolve(provider,'policy-wasm','module.json');
const families = new Set([...Object.keys(before),...Object.keys(after)]);
function lock(pkgs) {
  return 'version = 4\n' + pkgs.filter(p => p.version !== undefined).map(p => {
    if (!/^[a-zA-Z0-9_-]+$/.test(p.name) || !/^\d+\.\d+\.\d+(?:-[a-zA-Z0-9.-]+)?$/.test(p.version)) {
      throw new Error('Invalid registry source inventory');
    }
    return '\n[[package]]\nname = ' + JSON.stringify(p.name) + '\nversion = ' + JSON.stringify(p.version)
      + '\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n';
  }).sort().join('');
}
try {
  git(root,'init','--quiet');
  git(root,'config','user.name','Patch source quarantine');
  git(root,'config','user.email','quarantine@example.invalid');
  for (const family of families) {
    if (!/^[a-z][a-z0-9-]*$/.test(family)) throw new Error('Invalid family');
    mkdirSync(join(root,family));
    writeFileSync(join(root,family,'Cargo.lock'),lock(before[family] ?? []));
  }
  git(root,'add','--all');
  git(root,'commit','--quiet','-m','Baseline registry source inventory');
  for (const family of families) writeFileSync(join(root,family,'Cargo.lock'),lock(after[family] ?? []));
  execFileSync(process.execPath,[policy,module,'HEAD','72','auto'],{cwd:root,stdio:'inherit'});
} finally {
  rmSync(root,{recursive:true,force:true});
}
