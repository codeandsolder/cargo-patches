import { execFileSync } from 'node:child_process';

export function indexPath(name) {
  if (!/^[a-zA-Z0-9_-]+$/.test(name)) throw new Error('Invalid registry crate name');
  const n = name.toLowerCase();
  if (n.length <= 2) return n.length + '/' + n;
  if (n.length === 3) return '3/' + n[0] + '/' + n;
  return n.slice(0, 2) + '/' + n.slice(2, 4) + '/' + n;
}

export function selectChecksum(index, name, version) {
  const matches = index.trim().split('\n').map(line => JSON.parse(line))
    .filter(entry => entry.name === name && entry.vers === version);
  if (matches.length !== 1 || !/^[a-f0-9]{64}$/.test(matches[0].cksum)) {
    throw new Error('Cannot resolve authoritative registry checksum: ' + name + '@' + version);
  }
  return matches[0].cksum;
}

export function registryChecksum(name, version) {
  const index = execFileSync('curl', ['--fail', '--silent', '--show-error', '--retry', '3',
    '--connect-timeout', '15', '--max-time', '60', '--proto', '=https',
    'https://index.crates.io/' + indexPath(name)], {encoding:'utf8', maxBuffer: 64 * 1024 * 1024});
  return selectChecksum(index, name, version);
}
