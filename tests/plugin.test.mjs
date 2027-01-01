import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import plugin from '../flydigi-cooler/dist/index.mjs';

const read = file => JSON.parse(readFileSync(new URL('../flydigi-cooler/' + file, import.meta.url)));

test('v3 package targets the first Windows host with v3 support', () => {
  const manifest = read('plugin.json');
  assert.deepEqual([manifest.id, manifest.version, manifest.minHost, manifest.apiVersion],
    ['flydigi.bs2-pro', '0.1.1', '0.1.11', 3]);
  assert.deepEqual(manifest.platforms, ['windows']);
  assert.equal(manifest.runtime.entry, 'dist/index.mjs');
  for (const method of ['setup', 'renderDetail', 'onCardAction', 'onBlockAction'])
    assert.equal(typeof plugin[method], 'function');
});

test('missing paired devices stay disconnected and cannot receive writes', async () => {
  const updates = [];
  let registered;
  await plugin.setup({
    storage: {get: async () => null},
    devices: {
      register: item => {registered = item;},
      publishState: (id, state) => updates.push([id, state.connection]),
    },
    capabilities: {has: () => false},
    ble: {scan: async options => {assert.equal(options.includeUnpaired, false);return [];}},
  });
  assert.equal(registered.deviceId, 'bs2-pro');
  assert.deepEqual(updates, [['bs2-pro', 'disconnected']]);
  await assert.rejects(plugin.onCardAction({deviceId: 'bs2-pro', action:'setGear', value:2}), /未连接/);
  await assert.rejects(plugin.onCardAction({deviceId: 'other', action:'cycleGear'}), /Unknown device/);
});

test('preset requires ACK and a still-current bank, and rejects invalid speeds without I/O', async () => {
  const writes = [];
  const replies = read('fixtures/offline-full.fixture.json').mock;
  const disposable = { dispose() {} };
  let onNotify, close, changedBank=false;
  const emit = hex => onNotify(Buffer.from(hex, 'hex'));
  const connection = {
    onNotify: async (_, __, fn) => {
      onNotify = fn;
      emit(replies.bleInitialNotifications[0].payloadHex);
      return disposable;
    },
    write: async (_, __, bytes) => {
      const hex = Buffer.from(bytes).toString('hex');
      writes.push(hex);
      const rule = replies.bleWriteRules.find(r => hex.startsWith(r.matchPrefixHex));
      assert.ok(rule, hex);
      if (hex.startsWith('5aa526')) emit(changedBank ? '5aa5ef094400006009b80b68' : '5aa5ef09420000600960090c');
      for (const item of rule.emitNotifications) emit(item.payloadHex);
    },
    close: async () => {},
  };
  await plugin.setup({
    storage: {get: async () => null, set: async () => {}},
    devices: {register() {}, publishState() {}},
    capabilities: {has: () => false},
    ble: {scan: async () => replies.bleDevices, connect: async () => connection},
    scheduler: {setTimeout: () => disposable, setInterval: () => disposable},
    onDispose: fn => {close = fn;},
    log: {warn: error => {throw Error(error);}},
  });
  try {
    const action = (action, value) => plugin.onBlockAction({deviceId:'bs2-pro', action, value});
    assert.deepEqual(writes, ['5aa509020b', '5aa5450247']);
    await assert.rejects(action('setTargetRpm', 1821));
    await assert.rejects(action('setGear', 5));
    assert.equal(writes.length, 2);
    await assert.rejects(action('setGear', 1), /拒绝/);
    await action('setGearSpeed', 2700);
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(writes.slice(2, 5), ['5aa50803010c', '5aa52605018c0ac2', '5aa50803020d']);
    await assert.rejects(action('setGear', 4));
    changedBank=true;
    await assert.rejects(action('setGearSpeed', 2700), /档位或供电已变化/);
    assert.equal(writes.filter(value=>value==='5aa50803020d').length,1);
  } finally {close();}
});
