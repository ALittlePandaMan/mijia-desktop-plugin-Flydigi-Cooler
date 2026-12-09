import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';

const [file] = process.argv.slice(2);
assert.ok(file, 'Supply the plugin ZIP to check');
const read = member => execFileSync(process.platform === 'win32' ? 'python' : 'python3', [
  '-c', 'import sys, zipfile; sys.stdout.buffer.write(zipfile.ZipFile(sys.argv[1]).read(sys.argv[2]))',
  file, member,
]);

const manifest = JSON.parse(read('manifest.json'));
assert.equal(manifest.id, 'flydigi-cooler');
assert.equal(manifest.host, '>=0.1.5');
assert.equal(manifest.pluginApi, 2);
assert.equal(manifest.extensions.icon, 'assets/icon.png');
const view = manifest.extensions.views['bs2-pro'];
const header = view.headerLayout;
assert.deepEqual(header.metrics, ['cpu-temperature', 'gpu-temperature']);
assert.deepEqual(header.status, ['actual-rpm', 'supply-voltage']);
const supplyLimit = 'supply-cap';
assert.ok(!view.summary.includes(supplyLimit));
assert.deepEqual(
  view.sections.flatMap(section => section.items)
    .filter(item => item.controls.includes(supplyLimit))
    .map(item => item.kind),
  ['hidden'],
);

const { instance: { exports: wasm } } = await WebAssembly.instantiate(read('adapter.wasm'));
const encoder = new TextEncoder();
const decoder = new TextDecoder();
function invoke(entry, message) {
  const bytes = encoder.encode(JSON.stringify(message));
  const pointer = wasm.plugin_buffer_v1();
  new Uint8Array(wasm.memory.buffer, pointer, bytes.length).set(bytes);
  const length = wasm[entry](bytes.length);
  return JSON.parse(decoder.decode(new Uint8Array(wasm.memory.buffer, pointer, length)));
}

function frame(code, value) {
  const body = [code, value.length + 2, ...value];
  return [0x5a, 0xa5, ...body, body.reduce((sum, byte) => (sum + byte) & 0xff, 0)];
}

function step(controlId, replies, options) {
  return invoke('plugin_step_v1', { modelId: 'bs2-pro', operation: 'read', controlId, replies, ...options });
}

const standard = [[], frame(9, [255])];
const pulse = frame(0xef, [0x44, 0, 0, 0xf0, 0x0a, 0xf0, 0x0a]);
const savedTarget = step('gear-3-speed', [pulse]);
assert.deepEqual(savedTarget, { type: 'value', value: 2800, options: [2800, 3000, 3300] });
const setTarget = step('gear-3-speed', [...standard, pulse], { operation: 'write', value: 3300 });
assert.deepEqual(setTarget, {
  type: 'gattExchange', channel: 'gear-speed-send', data: frame(0x26, [2, 0xe4, 0x0c]), afterWrite: false,
});
assert.equal(step('actual-rpm', [pulse]).value, 2800);
assert.equal(step('cooling-mode', [...standard, pulse, [], frame(0x23, [1]), [], frame(0x21, [1])],
  { operation: 'write', value: 1 }).type, 'submitted');

const model = manifest.devices.find(device => device.id === 'bs2-pro');
assert.equal(model.controls.find(control => control.id === 'fan-target').maximumControl, supplyLimit);
assert.equal(model.controls.find(control => control.id === 'thermal-curve').curve.maximumControl, supplyLimit);
assert.ok(model.tick.reads.includes(supplyLimit));
const configuration = Object.fromEntries(model.controls
  .filter(control => Object.hasOwn(control, 'localDefault'))
  .map(control => [control.id, control.localDefault]));
const rgbReplies = [...standard, [], frame(0x45, [1]), [], frame(0x41, [1])];
for (let chunk = 0; chunk < 31; chunk++) rgbReplies.push([], frame(0x47, [1]));
rgbReplies.push([], frame(0x43, [1]));
for (const effect of [0, 1]) {
  assert.equal(step('rgb-apply', rgbReplies, {
    operation: 'write', configuration: { ...configuration, 'rgb-effect': effect },
  }).type, 'submitted');
}

const tick = invoke('plugin_tick_v2', {
  modelId: 'bs2-pro', taskId: 'default',
  readings: {
    variant: '标准版', 'cooling-smart': true, 'supply-cap': 2700, 'fan-target': 2400,
    'thermal-mode': 2, 'thermal-curve': [1300, 1700, 2100, 2400, 2700, 3000, 3300, 4000],
  },
  telemetry: { cpuTemperature: { value: 90, sampledAt: 0, unit: '°C', source: 'mock' } },
});
assert.deepEqual(tick, { controlId: 'fan-target', value: 2700 });
assert.equal(step('variant', [[], frame(9, [2])]).value, 'EVA');
assert.equal(step('fan-target', [[], frame(9, [2])], { operation: 'write', value: 2300 }).type, 'unavailable');
assert.equal(step('running', [pulse], { modelId: 'bs1' }).value, '转动中');
assert.equal(step('fan-target', [], { modelId: 'bs1', operation: 'write', value: 2300 }).type, 'unavailable');

console.log('Packaged WASM passed offline checks for fixed speed, smart mode and curve, RGB, EVA, and BS1.');
