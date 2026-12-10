import {test} from 'node:test';
import assert from 'node:assert/strict';
import {indexPath, selectChecksum} from './registry-source.mjs';
test('sparse registry paths follow Cargo index layout', () => {
  for (const [name, path] of [['a','1/a'],['ab','2/ab'],['Syn','3/s/syn'],['Fuser','fu/se/fuser']]) {
    assert.equal(indexPath(name), path);
  }
  assert.throws(() => indexPath('../foo'));
});
test('checksum comes only from the exact published registry entry', () => {
  const hash = 'a'.repeat(64);
  const index = JSON.stringify({name:'foo',vers:'1.0.0',cksum:hash});
  assert.equal(selectChecksum(index,'foo','1.0.0'),hash);
  assert.throws(() => selectChecksum(index,'foo','1.0.1'));
  assert.throws(() => selectChecksum(index,'bar','1.0.0'));
  assert.throws(() => selectChecksum(index+'\n'+index,'foo','1.0.0'));
});
