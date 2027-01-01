/**
 * 飞智 BS2 Pro — Plugin API v3 完整版（纯标准 ESM，零依赖）。
 *
 * 严格遵循经验证的 Flydigi BS2 Pro BLE GATT 0x5A 0xA5 协议与原生卡片及详情页 UI 规范：
 * - Service: 0000fff0-0000-1000-8000-00805f9b34fb
 * - Notify : 0000fff1-0000-1000-8000-00805f9b34fb
 * - Write  : 0000fff2-0000-1000-8000-00805f9b34fb (WriteWithResponse)
 *
 * 关键安全与一致性约束：
 * 1. 仅确认 `variant === '标准版'` 后才允许任何写入指令；
 * 2. 所有控制写入均走串行请求-应答 ACK 队列（带超时与 onDispose 清理），绝不盲写；
 * 3. 未获硬件确认前绝不覆写已确认读数状态（`state.*` 仅由底座通知或 ACK 后更新）；
 * 4. 切档 / 预设转速 / 目标转速获 ACK 后触发短周期 `0x22` 实时转速收敛查询；
 * 5. 大卡片通过 `maxProp: 'supplyCap'` 绑定 5V(2700) / 9V(3300) / 20V(4000) 真实动态上限；
 * 6. 首页与桌面卡片无软电源快捷按钮，副标题仅展示连接态与实时转速（`已连接 | 1200 rpm`）。
 */

const SERVICE_UUID = '0000fff0-0000-1000-8000-00805f9b34fb';
const CHAR_NOTIFY = '0000fff1-0000-1000-8000-00805f9b34fb';
const CHAR_WRITE = '0000fff2-0000-1000-8000-00805f9b34fb';
const DEVICE_ID = 'bs2-pro';
const ACK_TIMEOUT_MS = 1500;
const CONVERGENCE_INTERVAL_MS = 600;
const CONVERGENCE_MAX_ATTEMPTS = 6;

const GEAR_PRESETS = [
  [1300, 1700, 1900],
  [2100, 2400, 2700],
  [2800, 3000, 3300],
  [3500, 3700, 4000],
];

const THERMAL_TEMPS = [30, 40, 50, 60, 70, 80, 90, 100];
const DEFAULT_CUSTOM_CURVE = [1300, 1700, 1950, 2150, 2350, 2500, 2600, 2700];

const DEFAULT_RGB_COLOR = '#4477ff';
const DEFAULT_RGB_PALETTE = ['#4477ff', '#ff5599', '#00bb88'];

// Verified thermal profile curves for Flydigi BS2 Pro standard edition.
// [mode 0=静音/1=性能][supplyBand 0=2700/1=3300/2=4000][sensor 0=CPU/1=GPU][point 0..7]
const THERMAL_PROFILES = [
  [
    [
      [1300, 1300, 1700, 2100, 2400, 2700, 2700, 2700],
      [1300, 1300, 1700, 2100, 2400, 2700, 2700, 2700],
    ],
    [
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3300],
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3300],
    ],
    [
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3500],
      [1300, 1300, 1700, 2100, 2700, 3000, 3300, 3500],
    ],
  ],
  [
    [
      [1300, 1700, 2100, 2400, 2700, 2700, 2700, 2700],
      [1300, 1700, 2100, 2400, 2700, 2700, 2700, 2700],
    ],
    [
      [1700, 1700, 2100, 2700, 3300, 3300, 3300, 3300],
      [1700, 1700, 2100, 2700, 3300, 3300, 3300, 3300],
    ],
    [
      [1700, 1700, 2100, 2700, 3300, 3500, 4000, 4000],
      [1700, 1700, 2100, 2700, 3300, 3500, 4000, 4000],
    ],
  ],
];

function formatThousands(n) {
  if (typeof n !== 'number' || !Number.isFinite(n)) return '—';
  return String(Math.round(n)).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

function buildFrame(command, data = []) {
  const frame = new Uint8Array(5 + data.length);
  frame[0] = 0x5a;
  frame[1] = 0xa5;
  frame[2] = command & 0xff;
  frame[3] = (data.length + 2) & 0xff;
  for (let i = 0; i < data.length; i++) {
    frame[4 + i] = data[i] & 0xff;
  }
  let sum = 0;
  for (let i = 2; i < frame.length - 1; i++) {
    sum = (sum + frame[i]) & 0xff;
  }
  frame[frame.length - 1] = sum;
  return frame;
}

function parseFrame(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.length < 5) return null;
  if (bytes[0] !== 0x5a || bytes[1] !== 0xa5) return null;
  const command = bytes[2];
  const length = bytes[3];
  if (length < 2) return null;
  const checksumIndex = length + 2;
  // Native Windows BLE notifications may carry trailing zero padding up to 255 bytes.
  if (bytes.length < checksumIndex + 1) return null;
  let sum = 0;
  for (let i = 2; i < checksumIndex; i++) {
    sum = (sum + bytes[i]) & 0xff;
  }
  if (bytes[checksumIndex] !== sum) return null;
  return { command, payload: bytes.subarray(4, checksumIndex) };
}

function decodeSupplyCap(byte0) {
  const cls = (byte0 >> 5) & 3;
  if (cls === 1) return 2700;
  if (cls === 2) return 3300;
  if (cls === 3) return 4000;
  return null;
}

function supplyVoltageForCap(cap) {
  if (cap === 2700) return '5 V';
  if (cap === 3300) return '9 V';
  if (cap === 4000) return '20 V';
  return '—';
}

function supplyBandForCap(cap) {
  if (cap === 2700) return 0;
  if (cap === 3300) return 1;
  if (cap === 4000) return 2;
  return null;
}

function maxGearForCap(cap) {
  if (cap === 2700) return 2;
  if (cap === 3300) return 3;
  if (cap === 4000) return 4;
  return 2;
}

function parseHexColor(hex) {
  if (typeof hex !== 'string' || !/^#[0-9a-fA-F]{6}$/.test(hex)) return null;
  return [
    parseInt(hex.slice(1, 3), 16),
    parseInt(hex.slice(3, 5), 16),
    parseInt(hex.slice(5, 7), 16),
  ];
}

function normalizePalette(raw, minLen, maxLen, fallback) {
  if (!Array.isArray(raw)) return [...fallback];
  const valid = raw.filter((c) => parseHexColor(c) !== null).slice(0, maxLen);
  if (valid.length < minLen) return [...fallback];
  return valid;
}

/**
 * Byte-for-byte compatible 306-byte RGB lighting table encoder matching
 * `plugins/flydigi-cooler/src/lights.rs#encode`.
 */
function encodeRgb306({
  effect,
  brightness,
  speed,
  color,
  colorsMulti,
  rotateColors,
  breatheColors,
}) {
  const bright = Math.max(0, Math.min(100, Math.round(Number(brightness) || 0)));
  const spd = speed === 5 || speed === 10 || speed === 15 ? speed : 10;
  const mode = Number.isInteger(effect) && effect >= 0 && effect <= 4 ? effect : 0;

  let colors;
  if (mode === 0) {
    colors = [parseHexColor(color) ?? [0x44, 0x77, 0xff]];
  } else if (mode === 1) {
    colors = normalizePalette(colorsMulti, 1, 3, DEFAULT_RGB_PALETTE).map(parseHexColor);
  } else if (mode === 2) {
    colors = normalizePalette(rotateColors, 1, 6, DEFAULT_RGB_PALETTE).map(parseHexColor);
  } else if (mode === 3) {
    colors = normalizePalette(breatheColors, 1, 5, DEFAULT_RGB_PALETTE).map(parseHexColor);
  } else {
    colors = [
      [0, 0, 255],
      [0, 127, 127],
      [0, 255, 0],
      [127, 127, 0],
      [255, 0, 0],
      [127, 0, 127],
    ];
  }

  const loopEnd =
    mode === 0 || mode === 1 ? 0 : mode === 2 || mode === 4 ? 5 : colors.length * 2 - 1;
  const data = new Uint8Array(306);
  data[0] = 0;
  data[1] = 2;
  data[2] = 0;
  data[3] = loopEnd;
  data[4] = spd;
  data[5] = bright;

  for (let led = 0; led < 6; led++) {
    for (let index = 0; index <= loopEnd; index++) {
      let rgb = [0, 0, 0];
      if (mode === 0) {
        rgb = colors[0];
      } else if (mode === 1) {
        rgb = colors[led % colors.length];
      } else if (mode === 2) {
        rgb = colors[(led + index) % 6] ?? [0, 0, 0];
      } else if (mode === 3) {
        rgb = index % 2 === 1 ? colors[Math.floor(index / 2)] : [0, 0, 0];
      } else if (mode === 4) {
        rgb = colors[(index + (led % 3)) % 6];
      }
      const offset = 6 + (led * 10 + index) * 3;
      data[offset] = rgb[0];
      data[offset + 1] = rgb[1];
      data[offset + 2] = rgb[2];
    }
  }
  return data;
}

function clampRpm(rpm, cap) {
  const ceiling = cap ?? 4000;
  const stepped = Math.floor(Number(rpm) / 50) * 50;
  return Math.max(1300, Math.min(ceiling, stepped));
}

function normalizeCustomCurve(raw) {
  if (!Array.isArray(raw) || raw.length !== 8) {
    return [...DEFAULT_CUSTOM_CURVE];
  }
  return raw.map((v, i) => {
    const n = Number(v);
    if (!Number.isFinite(n)) return DEFAULT_CUSTOM_CURVE[i];
    return Math.max(1300, Math.min(4000, Math.round(n / 50) * 50));
  });
}

let hostCtx = null;
let bleConn = null;
let notifyHandle = null;
let telemetryTimer = null;
let convergenceTimer = null;
let convergenceRemaining = 0;
let convergenceEpoch = 0;
let speedPollInFlight = false;
let lastSpeedPollMs = -Infinity;
let disposed = false;

// Serialized request-response exchange queue + single active waiter
let commandChain = Promise.resolve();
let pendingWaiter = null;

let state = createInitialState();

function createInitialState() {
  return {
    connected: false,
    variant: null,
    running: false,
    smart: false,
    gear: 1,
    supplyCap: null,
    actualRpm: null,
    targetRpm: null,
    autoStart: null,
    smartStopMode: null,
    gearLight: null,
    rgbEnabled: null,
    smartLightLevel: 0,
    cpuTemp: null,
    gpuTemp: null,
    thermalMode: 1,
    thermalCurve: [...DEFAULT_CUSTOM_CURVE],
    // 0=单色常亮, 1=多色分区, 2=流光旋转, 3=呼吸灯, 4=幻彩律动, 5=温度联动
    rgbEffect: 0,
    rgbBrightness: 60,
    // Verified BS2 Pro speed byte order: 15=慢, 10=标准, 5=快
    rgbSpeed: 10,
    rgbColor: DEFAULT_RGB_COLOR,
    rgbColors: [...DEFAULT_RGB_PALETTE],
    rgbRotateColors: [...DEFAULT_RGB_PALETTE],
    rgbBreatheColors: [...DEFAULT_RGB_PALETTE],
  };
}

function clearConvergenceTimer() {
  ++convergenceEpoch;
  if (convergenceTimer) {
    convergenceTimer.dispose();
    convergenceTimer = null;
  }
  convergenceRemaining = 0;
}

function cancelPendingWaiter(reason) {
  if (!pendingWaiter) return;
  const waiter = pendingWaiter;
  pendingWaiter = null;
  if (waiter.timer) waiter.timer.dispose();
  waiter.reject(new Error(reason));
}

function assertWritable() {
  if (disposed || !bleConn || !state.connected) {
    throw new Error('飞智 BS2 Pro 未连接。');
  }
  if (state.variant !== '标准版') {
    throw new Error(
      state.variant === null
        ? '尚未确认设备版本，暂不可写入。'
        : '仅 BS2 Pro 标准版支持写入控制。'
    );
  }
}

/**
 * Serialized BLE command request-response exchange matching `plugins/flydigi-cooler/src/lib.rs`.
 * Registers the waiter BEFORE writing so fast/synchronous notifications are never missed.
 */
function sendAndAwaitReply(command, data = [], timeoutMs = ACK_TIMEOUT_MS) {
  const run = async () => {
    if (disposed || !bleConn) {
      throw new Error('飞智 BS2 Pro 未连接。');
    }
    const replyPromise = new Promise((resolve, reject) => {
      const timer = hostCtx
        ? hostCtx.scheduler.setTimeout(() => {
            if (pendingWaiter && pendingWaiter.command === command) {
              pendingWaiter = null;
              reject(new Error(`设备命令 0x${command.toString(16)} 应答超时。`));
            }
          }, timeoutMs)
        : null;
      pendingWaiter = { command, resolve, reject, timer };
    });

    try {
      await bleConn.write(SERVICE_UUID, CHAR_WRITE, buildFrame(command, data));
    } catch (err) {
      if (pendingWaiter && pendingWaiter.command === command) {
        if (pendingWaiter.timer) pendingWaiter.timer.dispose();
        pendingWaiter = null;
      }
      replyPromise.catch(() => {});
      throw err;
    }
    return await replyPromise;
  };

  const next = commandChain.then(run, run);
  commandChain = next.catch(() => {});
  return next;
}

/** Sends a command and requires a non-zero first payload byte ACK (`lib.rs#ack`). */
async function sendAndExpectAck(command, data = [], label = '') {
  const payload = await sendAndAwaitReply(command, data);
  if (!payload || payload.length === 0 || payload[0] === 0) {
    throw new Error(label ? `${label}被设备拒绝。` : `设备命令 0x${command.toString(16)} 未确认。`);
  }
  return payload;
}

async function queryRgbStatus() {
  const payload = await sendAndAwaitReply(0x45, []);
  if (!payload || payload.length < 1 || (payload[0] !== 0 && payload[0] !== 1)) {
    throw new Error('无法读取 RGB 开关状态。');
  }
  state.rgbEnabled = payload[0] === 1;
  if (state.connected) publishCurrentState('connected');
  return state.rgbEnabled;
}

async function queryLiveSpeed(force = false) {
  if (disposed || !bleConn || state.variant !== '标准版' || speedPollInFlight) return;
  const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
  if (!force && now - lastSpeedPollMs < 400) return;
  speedPollInFlight = true;
  lastSpeedPollMs = now;
  try {
    await sendAndAwaitReply(0x22, []);
  } catch {
    // Live speed poll failures are silent; confirmed state stays intact.
  } finally {
    speedPollInFlight = false;
  }
}

/**
 * Triggers a bounded short-period `0x22` live RPM convergence poll after speed/gear ACK
 * so downward gear changes converge promptly without waiting for slow heartbeats.
 */
function scheduleSpeedConvergencePoll(immediate = true) {
  if (disposed || !bleConn || !hostCtx) return;
  clearConvergenceTimer();
  convergenceRemaining = CONVERGENCE_MAX_ATTEMPTS;

  const epoch = convergenceEpoch;
  const scheduleNext = () => {
    if (epoch !== convergenceEpoch) return;
    if (disposed || !bleConn || !hostCtx || convergenceRemaining <= 0) {
      clearConvergenceTimer();
      return;
    }
    if (
      state.actualRpm > 0 &&
      state.targetRpm !== null &&
      Math.abs(state.actualRpm - state.targetRpm) <= 100
    ) {
      clearConvergenceTimer();
      return;
    }
    convergenceTimer = hostCtx.scheduler.setTimeout(() => {
      convergenceTimer = null;
      if (disposed || !bleConn || convergenceRemaining <= 0) return;
      convergenceRemaining -= 1;
      void queryLiveSpeed(false).finally(() => {
        scheduleNext();
      });
    }, CONVERGENCE_INTERVAL_MS);
  };

  if (immediate) {
    // A newer gear change supersedes any pending query cycle.
    convergenceRemaining -= 1;
    void queryLiveSpeed(true).finally(() => {
      scheduleNext();
    });
  } else {
    scheduleNext();
  }
}

function publishCurrentState(connection = state.connected ? 'connected' : 'disconnected') {
  if (!hostCtx) return;
  const props = {
    gear: state.gear,
    smart: state.smart,
    actualRpm: state.actualRpm,
    targetRpm: state.targetRpm,
  };
  if (state.supplyCap !== null) props.supplyCap = state.supplyCap;
  if (state.autoStart !== null) props.autoStart = state.autoStart;
  if (state.smartStopMode !== null) props.smartStopMode = state.smartStopMode;
  if (state.gearLight !== null) props.gearLight = state.gearLight;
  if (state.rgbEnabled !== null) props.rgbEnabled = state.rgbEnabled;
  if (state.cpuTemp !== null) props.cpuTemp = state.cpuTemp;
  if (state.gpuTemp !== null) props.gpuTemp = state.gpuTemp;
  hostCtx.devices.publishState(DEVICE_ID, {
    connection,
    properties: props,
  });
}

function handleNotifyFrame(bytes) {
  const parsed = parseFrame(bytes);
  if (!parsed) return;
  const { command, payload } = parsed;

  if (command === 0x07 && payload.length >= 1) {
    if (payload[0] === 1) state.supplyCap = 2700;
    else if (payload[0] === 2) state.supplyCap = 3300;
    else if (payload[0] === 3) state.supplyCap = 4000;
    if (state.connected) publishCurrentState('connected');
  } else if (command === 0x09 && payload.length >= 1) {
    if (payload[0] === 0xff) state.variant = '标准版';
    else if (payload[0] === 0x02) state.variant = 'EVA';
  } else if (command === 0x45 && payload.length >= 1) {
    if (payload[0] === 0) state.rgbEnabled = false;
    else if (payload[0] === 1) state.rgbEnabled = true;
    if (state.connected) publishCurrentState('connected');
  } else if (command === 0x22 && payload.length >= 4) {
    state.actualRpm = payload[0] | (payload[1] << 8);
    state.targetRpm = payload[2] | (payload[3] << 8);
    state.connected = true;
    publishCurrentState('connected');
    if (!state.running || (state.actualRpm > 0 && Math.abs(state.actualRpm - state.targetRpm) <= 100)) {
      clearConvergenceTimer();
    }
  } else if (command === 0xef && payload.length >= 7) {
    state.connected = true;
    state.running = (payload[0] & 1) === 0;
    state.gear = ((payload[0] >> 1) & 3) + 1;
    state.supplyCap = decodeSupplyCap(payload[0]);
    state.smart = (payload[1] & 1) !== 0;
    state.autoStart = (payload[1] & 2) !== 0;
    const stopBits = (payload[1] >> 2) & 3;
    if (stopBits <= 2) state.smartStopMode = stopBits;
    state.gearLight = (payload[2] & 1) !== 0;
    state.actualRpm = payload[3] | (payload[4] << 8);
    state.targetRpm = payload[5] | (payload[6] << 8);
    publishCurrentState('connected');
    if (state.running && state.variant === '标准版' && (!state.actualRpm || Math.abs(state.actualRpm - state.targetRpm) > 100)) {
      if (!convergenceTimer && !speedPollInFlight) {
        scheduleSpeedConvergencePoll(true);
      }
    } else {
      clearConvergenceTimer();
    }
  }

  // Deliver matching command reply to the serialized ACK waiter.
  if (pendingWaiter && pendingWaiter.command === command) {
    const waiter = pendingWaiter;
    pendingWaiter = null;
    if (waiter.timer) waiter.timer.dispose();
    waiter.resolve(new Uint8Array(payload));
  }
}

function hottestSensor() {
  const candidates = [];
  if (typeof state.cpuTemp === 'number' && state.cpuTemp >= 1 && state.cpuTemp <= 125) {
    candidates.push([0, state.cpuTemp]);
  }
  if (typeof state.gpuTemp === 'number' && state.gpuTemp >= 1 && state.gpuTemp <= 125) {
    candidates.push([1, state.gpuTemp]);
  }
  if (candidates.length === 0) return null;
  candidates.sort((a, b) => (b[1] !== a[1] ? b[1] - a[1] : b[0] - a[0]));
  return candidates[0];
}

function computeThermalRpm(temp, sensorIndex) {
  const cap = state.supplyCap;
  const band = supplyBandForCap(cap);
  if (cap === null || band === null) return null;
  const pos = Math.max(0, Math.min(7, Math.floor((temp - 30) / 10)));
  let raw;
  if (state.thermalMode === 2) {
    raw = state.thermalCurve[pos];
  } else {
    const profile = THERMAL_PROFILES[state.thermalMode];
    if (!profile) return null;
    raw = profile[band][sensorIndex][pos];
  }
  return clampRpm(raw, cap);
}

/** Verified temperature-linked light bands mirrored from `plugins/flydigi-cooler/src/lib.rs`. */
function computeTemperatureLightLevel() {
  if (state.rgbEnabled !== true) return null;
  if (!state.smart) return 0;
  const hot = hottestSensor();
  if (!hot) return null;
  const [sensor, degrees] = hot;
  const [high, upper] = sensor === 1 ? [80, 76] : [90, 85];
  if (degrees >= high) return 4;
  if (degrees >= upper) return 3;
  if (degrees >= 60) return 2;
  return 1;
}

async function writeSmartLightLevel(level) {
  assertWritable();
  const lv = Math.trunc(Number(level));
  if (!Number.isInteger(lv) || lv < 0 || lv > 4) {
    throw new Error('温度联动灯效档位无效。');
  }
  const rgbOn = await queryRgbStatus();
  if (!rgbOn) {
    throw new Error('请先开启 RGB 氛围灯。');
  }
  if (lv !== 0 && !state.smart) {
    throw new Error('仅智能变频模式下可开启温度联动灯效。');
  }
  await sendAndExpectAck(0x44, [lv], '温度联动灯效');
  state.smartLightLevel = lv;
}

async function applyTemperatureLightTick() {
  if (
    disposed ||
    !bleConn ||
    !state.connected ||
    state.variant !== '标准版' ||
    state.rgbEffect !== 5 ||
    state.rgbEnabled !== true
  ) {
    return;
  }
  const level = computeTemperatureLightLevel();
  if (level === null || level === state.smartLightLevel) return;
  try {
    await writeSmartLightLevel(level);
  } catch {
    // Background tick fails silently and preserves confirmed level.
  }
}

async function applyThermalAutoTick() {
  if (
    disposed ||
    !bleConn ||
    !state.connected ||
    state.variant !== '标准版' ||
    !state.smart ||
    !state.running ||
    !(state.actualRpm > 0) ||
    state.supplyCap === null
  ) {
    return;
  }
  const hot = hottestSensor();
  if (!hot) return;
  const [sensorIndex, temp] = hot;
  const target = computeThermalRpm(temp, sensorIndex);
  if (target === null) return;
  const current = state.targetRpm;
  if (current !== null && target === current) return;
  // Verified 2°C hysteresis when ramping down to avoid fan hunting.
  if (current !== null && target < current && current <= state.supplyCap) {
    const hold = computeThermalRpm(temp + 2, sensorIndex);
    if (hold !== null && hold >= current) return;
  }
  try {
    await sendAndExpectAck(0x21, [target & 0xff, (target >> 8) & 0xff], '温控调速');
    scheduleSpeedConvergencePoll(true);
  } catch {
    // Background thermal tick failure never corrupts confirmed state.
  }
}

async function sampleTelemetry() {
  if (disposed || !hostCtx || !hostCtx.capabilities.has('telemetry')) return;
  try {
    const samples = await hostCtx.telemetry.read(['cpuTemperature', 'gpuTemperature']);
    let updated = false;
    if (disposed) return;
    state.cpuTemp = state.gpuTemp = null;
    if (Number.isFinite(samples?.cpuTemperature?.value)) {
      state.cpuTemp = samples.cpuTemperature.value;
      updated = true;
    }
    if (Number.isFinite(samples?.gpuTemperature?.value)) {
      state.gpuTemp = samples.gpuTemperature.value;
      updated = true;
    }
    if (updated && state.connected && state.actualRpm !== null) {
      publishCurrentState('connected');
      await applyThermalAutoTick();
      await applyTemperatureLightTick();
    }
  } catch (err) {
    if (disposed) return;
    state.cpuTemp = state.gpuTemp = null;
    hostCtx.log.warn('Telemetry sample skipped', { error: String(err) });
  }
}

async function exitSmartModeIfActive() {
  if (!state.smart) return;
  const reply = await sendAndAwaitReply(0x24, []);
  if (!reply || reply.length === 0 || reply[0] === 3) {
    throw new Error('退出智能变频模式失败。');
  }
  state.smart = false;
  publishCurrentState('connected');
}

async function enterSmartModeIfInactive() {
  if (state.smart) return;
  const reply = await sendAndAwaitReply(0x23, []);
  if (!reply || reply.length === 0 || (reply[0] !== 1 && reply[0] !== 3)) {
    throw new Error('进入智能变频模式失败。');
  }
  state.smart = true;
  publishCurrentState('connected');
}

async function writeManualGear(gear) {
  assertWritable();
  const maxGear = maxGearForCap(state.supplyCap);
  if (!Number.isInteger(gear) || gear < 1 || gear > maxGear || state.supplyCap === null) {
    throw new Error('当前供电不支持此档位。');
  }
  await exitSmartModeIfActive();
  await sendAndExpectAck(0x08, [gear], '切换档位');
  if (hostCtx) {
    await hostCtx.storage.set('lastGear', gear);
  }
  scheduleSpeedConvergencePoll(true);
}

async function writeGearPresetSpeed(rpm) {
  assertWritable();
  const cap = state.supplyCap;
  const gear = state.gear;
  const presets = GEAR_PRESETS[gear - 1] ?? [];
  const target = Number(rpm);
  if (state.smart || cap === null || target > cap || !presets.includes(target)) {
    throw new Error('所选预设转速超出当前档位或供电上限。');
  }
  await sendAndExpectAck(
    0x26,
    [gear - 1, target & 0xff, (target >> 8) & 0xff],
    '设置档位预设转速'
  );
  // Firmware only loads the edited preset after the current bank is selected.
  assertWritable();
  if (state.smart || state.gear !== gear || state.supplyCap === null || target > state.supplyCap) {
    throw new Error('设备档位或供电已变化。');
  }
  await sendAndExpectAck(0x08, [gear], '应用档位预设转速');
  scheduleSpeedConvergencePoll(true);
}

async function writeCoolingMode(mode) {
  assertWritable();
  const smartTarget = mode === 1 || mode === '1' || mode === 'smart';
  if (!smartTarget) {
    await exitSmartModeIfActive();
    if (state.rgbEffect === 5 && state.rgbEnabled === true) {
      await applyTemperatureLightTick();
    }
    return;
  }
  if (!state.running || !(state.actualRpm > 0) || state.supplyCap === null) {
    throw new Error('风扇运行中且已识别供电上限时才可开启智能变频。');
  }
  await enterSmartModeIfInactive();
  await applyThermalAutoTick();
  if (state.rgbEffect === 5 && state.rgbEnabled === true) {
    await applyTemperatureLightTick();
  }
}

async function writeSmartTargetRpm(rawRpm) {
  assertWritable();
  if (!state.running || !(state.actualRpm > 0) || state.supplyCap === null) {
    throw new Error('风扇运行中且已识别供电上限时才可设置目标转速。');
  }
  if (!Number.isFinite(rawRpm) || rawRpm < 1300 || rawRpm > state.supplyCap || rawRpm % 50 !== 0) {
    throw new Error('目标转速无效。');
  }
  const rpm = rawRpm;
  await enterSmartModeIfInactive();
  await sendAndExpectAck(0x21, [rpm & 0xff, (rpm >> 8) & 0xff], '设置目标转速');
  scheduleSpeedConvergencePoll(true);
}

async function writeRgbEnabled(enabled) {
  assertWritable();
  const next = Boolean(enabled);
  // A 0x46 reply byte of 0 can indicate light off; follow up with 0x45 to confirm hardware state.
  await sendAndAwaitReply(0x46, [next ? 1 : 0]);
  await queryRgbStatus();
  if (state.rgbEnabled === true && state.rgbEffect === 5) {
    await applyTemperatureLightTick();
  }
}

async function applyRgbLighting(overrides = {}) {
  assertWritable();
  const rgbOn = await queryRgbStatus();
  if (!rgbOn) {
    throw new Error('请先开启 RGB 氛围灯开关。');
  }
  const cfg = {
    effect: overrides.effect ?? state.rgbEffect,
    brightness: overrides.brightness ?? state.rgbBrightness,
    speed: overrides.speed ?? state.rgbSpeed,
    color: overrides.color ?? state.rgbColor,
    colorsMulti: overrides.colorsMulti ?? state.rgbColors,
    rotateColors: overrides.rotateColors ?? state.rgbRotateColors,
    breatheColors: overrides.breatheColors ?? state.rgbBreatheColors,
  };
  if (cfg.effect === 5) {
    const level = computeTemperatureLightLevel();
    if (level === null) {
      throw new Error('等待温度读数后才可开启温度联动灯效。');
    }
    await sendAndExpectAck(0x44, [level], '温度联动灯效');
    state.smartLightLevel = level;
    return;
  }
  const payload306 = encodeRgb306(cfg);
  await sendAndExpectAck(0x41, [], '准备 RGB 灯效');
  for (let chunkIndex = 0; chunkIndex < 31; chunkIndex++) {
    const start = chunkIndex * 10;
    const chunk = new Uint8Array(11);
    chunk[0] = chunkIndex;
    const slice = payload306.subarray(start, Math.min(start + 10, payload306.length));
    chunk.set(slice, 1);
    await sendAndExpectAck(0x47, chunk, `传输 RGB 分片 ${chunkIndex + 1}/31`);
  }
  await sendAndExpectAck(0x43, [], '完成 RGB 灯效应用');
}

function activeCurvePoints() {
  const cap = state.supplyCap ?? 4000;
  const band = supplyBandForCap(state.supplyCap) ?? 2;
  const values =
    state.thermalMode === 2
      ? state.thermalCurve
      : THERMAL_PROFILES[state.thermalMode]?.[band]?.[0] ?? DEFAULT_CUSTOM_CURVE;
  return THERMAL_TEMPS.map((temp, index) => ({
    x: temp,
    y: Math.min(cap, values[index] ?? 1300),
  }));
}

function buildDetailBlocks() {
  const cap = state.supplyCap ?? 4000;
  const maxGear = maxGearForCap(state.supplyCap);
  const writable = state.connected && state.variant === '标准版';
  const smartAllowed =
    writable &&
    (state.smart || (state.running && (state.actualRpm ?? 0) > 0 && state.supplyCap !== null));

  const nodes = [
    {
      type: 'header',
      blockId: 'bs2-header',
      title: '飞智 BS2 Pro',
      artwork: 'assets/bs2-pro.webp',
      connection: {
        label: state.connected ? '已连接' : '设备未连接',
        online: state.connected,
        transport: '蓝牙',
      },
      metrics: [
        {
          label: 'CPU 温度',
          value: state.cpuTemp !== null ? `${Math.round(state.cpuTemp)} °C` : '—',
        },
        {
          label: 'GPU 温度',
          value: state.gpuTemp !== null ? `${Math.round(state.gpuTemp)} °C` : '—',
        },
      ],
      status: [
        {
          label: '实际转速',
          value: state.actualRpm !== null ? `${formatThousands(state.actualRpm)} rpm` : '—',
          icon: 'fan',
        },
        {
          label: '输入电压',
          value: supplyVoltageForCap(state.supplyCap),
          icon: 'bolt',
        },
      ],
    },
  ];

  if (!state.connected) {
    nodes.push({
      type: 'banner',
      blockId: 'bs2-notice',
      tone: 'warning',
      title: '设备未连接',
      message: '请确认飞智 BS2 Pro 已通电并在系统蓝牙中完成配对。',
    });
    return nodes;
  }

  if (state.variant === 'EVA') {
    nodes.push(
      {
        type: 'banner',
        blockId: 'bs2-notice',
        tone: 'info',
        title: 'EVA 版只读模式',
        message: '当前已识别为 EVA 版本，仅展示实时读数，不开放写入控制。',
      },
      {
        type: 'readings',
        blockId: 'bs2-eva-readings',
        title: '目标转速',
        items: [
          {
            id: 'target-rpm',
            label: '目标转速',
            value: state.targetRpm !== null ? formatThousands(state.targetRpm) : '—',
            unit: 'rpm',
          },
        ],
      }
    );
    return nodes;
  }

  if (state.variant === null) {
    nodes.push({
      type: 'banner',
      blockId: 'bs2-notice',
      tone: 'info',
      title: '正在确认设备版本',
      message: '确认标准版身份后将展示完整控制项。',
    });
    return nodes;
  }

  // 1. Core cooling mode (conditional manual vs smart view — zero visual clutter)
  nodes.push({
    type: 'mode-card',
    blockId: 'bs2-cooling-mode',
    title: '散热模式',
    prop: 'smart',
    selected: state.smart ? 1 : 0,
    options: [
      { value: 0, label: '手动档位', icon: 'fan' },
      { value: 1, label: '智能变频', icon: 'thermometer', disabled: !smartAllowed },
    ],
    disabled: !writable,
    action: 'setCoolingMode',
  });

  if (!state.smart) {
    nodes.push(
      {
        type: 'mode-card',
        blockId: 'bs2-manual-gear',
        title: '手动档位',
        prop: 'gear',
        selected: state.gear,
        options: [
          { value: 1, label: '静音', icon: 'moon', disabled: 1 > maxGear },
          { value: 2, label: '标准', icon: 'fan', disabled: 2 > maxGear },
          { value: 3, label: '超频', icon: 'wind', disabled: 3 > maxGear },
          { value: 4, label: '狂暴', icon: 'bolt', disabled: 4 > maxGear },
        ],
        disabled: !writable || state.supplyCap === null,
        action: 'setGear',
      },
      {
        type: 'mode-card',
        blockId: 'bs2-gear-speed',
        title: '当前档位转速',
        variant: 'segments',
        selected: state.targetRpm ?? (GEAR_PRESETS[state.gear - 1]?.[0] ?? 1300),
        options: (GEAR_PRESETS[state.gear - 1] ?? GEAR_PRESETS[0]).map((rpm) => ({
          value: rpm,
          label: `${formatThousands(rpm)} rpm`,
          disabled: state.supplyCap !== null && rpm > state.supplyCap,
        })),
        disabled: !writable || state.supplyCap === null,
        action: 'setGearSpeed',
      }
    );
  } else {
    nodes.push({
      type: 'mode-card',
      blockId: 'bs2-thermal-mode',
      title: '温控策略',
      selected: state.thermalMode,
      options: [
        { value: 0, label: '静音', icon: 'moon' },
        { value: 1, label: '性能', icon: 'gauge' },
        { value: 2, label: '自定义', icon: 'sliders' },
      ],
      disabled: !writable,
      action: 'setThermalMode',
    });

    const isCustomCurve = state.thermalMode === 2;
    const curveTitle =
      state.thermalMode === 0
        ? '静音温控曲线'
        : state.thermalMode === 1
          ? '性能温控曲线'
          : '8 点温控曲线';
    nodes.push({
      type: 'curve',
      blockId: 'bs2-thermal-curve',
      title: curveTitle,
      points: activeCurvePoints(),
      xLabel: '°C',
      yLabel: 'rpm',
      xMin: 30,
      xMax: 100,
      yMin: 1300,
      yMax: cap,
      disabled: !isCustomCurve || !writable,
      action: isCustomCurve ? 'setThermalCurve' : undefined,
    });
  }

  // 2. Section: RGB 灯光 (embedded headerSwitch + 6-choice 3x2 grid + dynamic controls)
  const rgbOn = state.rgbEnabled === true;
  nodes.push(
    {
      type: 'section',
      blockId: 'bs2-sec-rgb',
      title: 'RGB 灯光',
    },
    {
      type: 'mode-card',
      blockId: 'bs2-rgb-effect',
      title: '灯效模式',
      selected: state.rgbEffect,
      headerSwitch: {
        id: 'rgb-enabled',
        label: '灯光开关',
        checked: rgbOn,
        disabled: !writable,
        action: 'setRgbEnabled',
      },
      options: [
        { value: 0, label: '单色常亮', icon: 'color-circle' },
        { value: 1, label: '多色分区', icon: 'palette' },
        { value: 2, label: '流光旋转', icon: 'rotate-cw' },
        { value: 3, label: '呼吸灯', icon: 'wind' },
        { value: 4, label: '幻彩律动', icon: 'waves' },
        { value: 5, label: '温度联动', icon: 'sparkles' },
      ],
      disabled: !writable || !rgbOn,
      action: 'setRgbEffect',
    }
  );

  if (rgbOn) {
    if (state.rgbEffect >= 0 && state.rgbEffect <= 4) {
      nodes.push({
        type: 'brightness',
        blockId: 'bs2-rgb-brightness',
        title: '亮度',
        value: state.rgbBrightness,
        min: 0,
        max: 100,
        step: 1,
        disabled: !writable,
        action: 'setRgbBrightness',
      });
    }

    if (state.rgbEffect === 0) {
      nodes.push({
        type: 'color',
        blockId: 'bs2-rgb-color',
        title: '颜色',
        hex: state.rgbColor,
        disabled: !writable,
        action: 'setRgbColor',
      });
    } else if (state.rgbEffect === 1) {
      nodes.push({
        type: 'color',
        blockId: 'bs2-rgb-colors',
        title: '颜色',
        colors: state.rgbColors,
        minColors: 1,
        maxColors: 3,
        disabled: !writable,
        action: 'setRgbColors',
      });
    } else if (state.rgbEffect === 2) {
      nodes.push({
        type: 'color',
        blockId: 'bs2-rgb-rotate-colors',
        title: '颜色',
        colors: state.rgbRotateColors,
        minColors: 1,
        maxColors: 6,
        disabled: !writable,
        action: 'setRgbRotateColors',
      });
    } else if (state.rgbEffect === 3) {
      nodes.push({
        type: 'color',
        blockId: 'bs2-rgb-breathe-colors',
        title: '颜色',
        colors: state.rgbBreatheColors,
        minColors: 1,
        maxColors: 5,
        disabled: !writable,
        action: 'setRgbBreatheColors',
      });
    }

    if (state.rgbEffect === 2 || state.rgbEffect === 3 || state.rgbEffect === 4) {
      nodes.push({
        type: 'mode-card',
        blockId: 'bs2-rgb-speed',
        title: '变化速度',
        selected: state.rgbSpeed,
        options: [
          { value: 15, label: '慢', icon: 'gauge' },
          { value: 10, label: '标准', icon: 'gauge' },
          { value: 5, label: '快', icon: 'gauge' },
        ],
        disabled: !writable,
        action: 'setRgbSpeed',
      });
    }
  }

  // 3. Section: 底座设置 (native divider switch list + 3-icon smart stop mode card)
  nodes.push(
    {
      type: 'section',
      blockId: 'bs2-sec-base',
      title: '底座设置',
    },
    {
      type: 'switches',
      blockId: 'bs2-base-switches',
      items: [
        {
          id: 'gear-light',
          label: '档位指示灯',
          prop: 'gearLight',
          checked: state.gearLight === true,
          disabled: !writable,
          action: 'setGearLight',
        },
        {
          id: 'auto-start',
          label: '通电自启',
          prop: 'autoStart',
          checked: state.autoStart === true,
          disabled: !writable,
          action: 'setAutoStart',
        },
      ],
    },
    {
      type: 'mode-card',
      blockId: 'bs2-smart-stop',
      title: '智能启停',
      prop: 'smartStopMode',
      selected: state.smartStopMode ?? 0,
      options: [
        { value: 0, label: '关闭', icon: 'circle-off' },
        { value: 1, label: '常规停转', icon: 'bolt' },
        { value: 2, label: '抬起停转', icon: 'clock' },
      ],
      disabled: !writable,
      action: 'setSmartStopMode',
    }
  );

  return nodes;
}

export default {
  async setup(ctx) {
    hostCtx = ctx;
    disposed = false;
    commandChain = Promise.resolve();
    pendingWaiter = null;
    clearConvergenceTimer();
    speedPollInFlight = false;
    lastSpeedPollMs = -Infinity;
    state = createInitialState();

    // Restore persisted curve & RGB settings (safe defaults on cold start).
    try {
      const savedMode = await ctx.storage.get('thermalMode');
      if (savedMode === 0 || savedMode === 1 || savedMode === 2) state.thermalMode = savedMode;
      const savedCurve = await ctx.storage.get('thermalCurve');
      if (savedCurve) state.thermalCurve = normalizeCustomCurve(savedCurve);
      const savedEffect = await ctx.storage.get('rgbEffect');
      if (Number.isInteger(savedEffect) && savedEffect >= 0 && savedEffect <= 5) {
        state.rgbEffect = savedEffect;
      }
      const savedBright = await ctx.storage.get('rgbBrightness');
      if (typeof savedBright === 'number' && savedBright >= 0 && savedBright <= 100) {
        state.rgbBrightness = savedBright;
      }
      const savedSpeed = await ctx.storage.get('rgbSpeed');
      if (savedSpeed === 5 || savedSpeed === 10 || savedSpeed === 15) {
        state.rgbSpeed = savedSpeed;
      }
      const savedColor = await ctx.storage.get('rgbColor');
      if (parseHexColor(savedColor)) state.rgbColor = savedColor;
      const savedColors = await ctx.storage.get('rgbColors');
      if (savedColors) state.rgbColors = normalizePalette(savedColors, 1, 3, DEFAULT_RGB_PALETTE);
      const savedRotate = await ctx.storage.get('rgbRotateColors');
      if (savedRotate) {
        state.rgbRotateColors = normalizePalette(savedRotate, 1, 6, DEFAULT_RGB_PALETTE);
      }
      const savedBreathe = await ctx.storage.get('rgbBreatheColors');
      if (savedBreathe) {
        state.rgbBreatheColors = normalizePalette(savedBreathe, 1, 5, DEFAULT_RGB_PALETTE);
      }
    } catch {
      // Keep default settings on storage read error.
    }

    ctx.devices.register({
      deviceId: DEVICE_ID,
      name: '飞智 BS2 Pro',
      category: 'cooler',
      riskTier: 'L1',
      properties: {
        gear: {
          label: '散热档位',
          valueType: 'enum',
          enumValues: [
            { value: 1, label: '静音' },
            { value: 2, label: '标准' },
            { value: 3, label: '超频' },
            { value: 4, label: '狂暴' },
          ],
          readable: true,
          writable: true,
        },
        smart: {
          label: '智能变频',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        actualRpm: {
          label: '实时转速',
          valueType: 'integer',
          unit: 'rpm',
          min: 0,
          max: 5000,
          step: 10,
          readable: true,
          writable: false,
        },
        targetRpm: {
          label: '目标转速',
          valueType: 'integer',
          unit: 'rpm',
          min: 0,
          max: 5000,
          step: 50,
          readable: true,
          writable: true,
        },
        supplyCap: {
          label: '供电上限',
          valueType: 'integer',
          unit: 'rpm',
          min: 0,
          max: 4000,
          readable: true,
          writable: false,
        },
        autoStart: {
          label: '通电自启',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        smartStopMode: {
          label: '智能启停',
          valueType: 'enum',
          enumValues: [
            { value: 0, label: '关闭' },
            { value: 1, label: '常规停转' },
            { value: 2, label: '抬起停转' },
          ],
          readable: true,
          writable: true,
        },
        gearLight: {
          label: '档位指示灯',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        rgbEnabled: {
          label: 'RGB 氛围灯',
          valueType: 'boolean',
          readable: true,
          writable: true,
        },
        cpuTemp: {
          label: '主机 CPU 温度',
          valueType: 'integer',
          unit: '°C',
          min: 0,
          max: 130,
          readable: true,
          writable: false,
        },
        gpuTemp: {
          label: '主机 GPU 温度',
          valueType: 'integer',
          unit: '°C',
          min: 0,
          max: 130,
          readable: true,
          writable: false,
        },
      },
      actions: {
        cycleGear: {
          label: '切换散热档位',
          description: '在当前供电上限允许的档位间顺序切换。',
          inputSchema: {
            type: 'object',
            additionalProperties: false,
            properties: {},
          },
          riskTier: 'L1',
          idempotent: false,
        },
        setGear: {
          label: '指定散热档位',
          description: '切换到指定手动档位（1-4）。',
          inputSchema: {
            type: 'object',
            additionalProperties: false,
            properties: {
              gear: { type: 'integer', minimum: 1, maximum: 4 },
            },
            required: ['gear'],
          },
          riskTier: 'L1',
          idempotent: true,
        },
        setTargetRpm: {
          label: '设置目标转速',
          description: '开启智能变频并设置目标转速（1300-4000 rpm，步长 50）。',
          inputSchema: {
            type: 'object',
            additionalProperties: false,
            properties: {
              rpm: { type: 'integer', minimum: 1300, maximum: 4000 },
            },
            required: ['rpm'],
          },
          riskTier: 'L1',
          idempotent: true,
        },
      },
      card: {
        artwork: 'assets/bs2-pro.webp',
        subtitle: [
          { literal: '已连接' },
          { prop: 'actualRpm', suffix: ' rpm' },
        ],
        activeProp: 'actualRpm',
        largePresentation: {
          kind: 'slider',
          prop: 'targetRpm',
          action: 'setTargetRpm',
          label: '目标转速',
          unit: ' rpm',
          min: 1300,
          max: 4000,
          maxProp: 'supplyCap',
          step: 50,
        },
      },
    });

    await sampleTelemetry();

    const devices = await ctx.ble.scan({ includeUnpaired: false });
    const target = devices.find(
      (d) => typeof d.name === 'string' && d.name.toLowerCase().includes('bs2pro')
    );
    if (!target) {
      state.connected = false;
      ctx.devices.publishState(DEVICE_ID, { connection: 'disconnected' });
      return;
    }

    bleConn = await ctx.ble.connect(target.id);
    notifyHandle = await bleConn.onNotify(SERVICE_UUID, CHAR_NOTIFY, handleNotifyFrame);

    ctx.onDispose(() => {
      disposed = true;
      clearConvergenceTimer();
      cancelPendingWaiter('插件已停止，取消等待设备应答。');
      if (telemetryTimer) {
        telemetryTimer.dispose();
        telemetryTimer = null;
      }
      if (notifyHandle) {
        notifyHandle.dispose();
        notifyHandle = null;
      }
      if (bleConn) {
        const conn = bleConn;
        bleConn = null;
        void conn.close().catch(() => {});
      }
    });

    // Startup hardware identity & RGB state handshake (0x09 -> 0x45)
    try {
      await sendAndAwaitReply(0x09, []);
      if (state.variant === '标准版') {
        await queryRgbStatus();
        if (state.running && state.actualRpm !== null && (!state.actualRpm || Math.abs(state.actualRpm - state.targetRpm) > 100)) {
          scheduleSpeedConvergencePoll(true);
        }
      }
    } catch (err) {
      ctx.log.warn('Startup handshake incomplete', { error: String(err) });
    }

    telemetryTimer = ctx.scheduler.setInterval(() => {
      void sampleTelemetry();
    }, 5000);
  },

  renderDetail(deviceId) {
    if (deviceId !== DEVICE_ID) return [];
    return buildDetailBlocks();
  },

  async onCardAction(event) {
    if (event.deviceId !== DEVICE_ID) {
      throw new Error(`Unknown deviceId: ${event.deviceId}`);
    }
    if (!bleConn) {
      throw new Error('设备未连接。');
    }
    if (event.action === 'cycleGear') {
      const maxGear = maxGearForCap(state.supplyCap);
      const nextGear = state.gear >= maxGear ? 1 : state.gear + 1;
      await writeManualGear(nextGear);
      return;
    }
    if (event.action === 'setGear' || event.action === 'gear') {
      const gearVal =
        typeof event.value === 'number'
          ? event.value
          : event.value && typeof event.value.gear === 'number'
            ? event.value.gear
            : null;
      if (gearVal === null) throw new Error('缺少有效档位值。');
      await writeManualGear(gearVal);
      return;
    }
    if (event.action === 'smart') {
      await writeCoolingMode(Boolean(event.value) ? 'smart' : 'manual');
      return;
    }
    if (event.action === 'setTargetRpm' || event.action === 'targetRpm') {
      const rpmVal =
        typeof event.value === 'number'
          ? event.value
          : event.value && typeof event.value.rpm === 'number'
            ? event.value.rpm
            : null;
      if (rpmVal === null) throw new Error('缺少有效目标转速。');
      await writeSmartTargetRpm(rpmVal);
      return;
    }
    if (event.action === 'autoStart') {
      await this.onBlockAction({
        deviceId: DEVICE_ID,
        blockId: 'bs2-base-switches',
        action: 'setAutoStart',
        value: Boolean(event.value),
      });
      return;
    }
    if (event.action === 'smartStopMode') {
      await this.onBlockAction({
        deviceId: DEVICE_ID,
        blockId: 'bs2-smart-stop',
        action: 'setSmartStopMode',
        value: Number(event.value),
      });
      return;
    }
    if (event.action === 'gearLight') {
      await this.onBlockAction({
        deviceId: DEVICE_ID,
        blockId: 'bs2-base-switches',
        action: 'setGearLight',
        value: Boolean(event.value),
      });
      return;
    }
    if (event.action === 'rgbEnabled') {
      await writeRgbEnabled(Boolean(event.value));
      return;
    }
    throw new Error(`Unknown BS2 Pro card action: ${event.action}`);
  },

  async onBlockAction(event) {
    if (event.deviceId !== DEVICE_ID) return;
    const { action, value } = event;

    if (action === 'setCoolingMode') {
      await writeCoolingMode(value);
      return;
    }
    if (action === 'setGear') {
      await writeManualGear(Number(value));
      return;
    }
    if (action === 'setGearSpeed') {
      await writeGearPresetSpeed(Number(value));
      return;
    }
    if (action === 'setTargetRpm') {
      await writeSmartTargetRpm(Number(value));
      return;
    }
    if (action === 'setThermalMode') {
      const mode = Number(value);
      if (mode === 0 || mode === 1 || mode === 2) {
        state.thermalMode = mode;
        if (hostCtx) await hostCtx.storage.set('thermalMode', mode);
        await applyThermalAutoTick();
      }
      return;
    }
    if (action === 'setThermalCurve') {
      if (state.thermalMode !== 2) return;
      const points = Array.isArray(value) ? value : [];
      if (points.length === 8) {
        const nextCurve = points.map((pt, i) => {
          const y = typeof pt === 'number' ? pt : Number(pt?.y);
          return Number.isFinite(y) ? clampRpm(y, 4000) : state.thermalCurve[i];
        });
        state.thermalCurve = nextCurve;
        if (hostCtx) {
          await hostCtx.storage.set('thermalCurve', nextCurve);
        }
        await applyThermalAutoTick();
      }
      return;
    }
    if (action === 'setRgbEnabled') {
      await writeRgbEnabled(Boolean(value));
      return;
    }
    if (action === 'setRgbEffect') {
      const eff = Number(value);
      if (!Number.isInteger(eff) || eff < 0 || eff > 5) return;
      if (state.rgbEnabled === true) {
        if (eff === 5) {
          const level = computeTemperatureLightLevel();
          if (level === null) {
            throw new Error('等待温度读数后才可开启温度联动灯效。');
          }
          await writeSmartLightLevel(level);
        } else {
          if (state.rgbEffect === 5 && state.smartLightLevel !== 0) {
            await writeSmartLightLevel(0);
          }
          await applyRgbLighting({ effect: eff });
        }
      }
      state.rgbEffect = eff;
      if (hostCtx) await hostCtx.storage.set('rgbEffect', eff);
      return;
    }
    if (action === 'setRgbBrightness') {
      const b = Math.max(0, Math.min(100, Math.round(Number(value) || 0)));
      if (state.rgbEnabled === true && state.rgbEffect !== 5) {
        await applyRgbLighting({ brightness: b });
      }
      state.rgbBrightness = b;
      if (hostCtx) await hostCtx.storage.set('rgbBrightness', b);
      return;
    }
    if (action === 'setRgbSpeed') {
      const spd = Number(value);
      if (spd !== 5 && spd !== 10 && spd !== 15) return;
      if (state.rgbEnabled === true && state.rgbEffect !== 5) {
        await applyRgbLighting({ speed: spd });
      }
      state.rgbSpeed = spd;
      if (hostCtx) await hostCtx.storage.set('rgbSpeed', spd);
      return;
    }
    if (action === 'setRgbColor') {
      if (!parseHexColor(value)) return;
      if (state.rgbEnabled === true && state.rgbEffect === 0) {
        await applyRgbLighting({ color: value });
      }
      state.rgbColor = value;
      if (hostCtx) await hostCtx.storage.set('rgbColor', value);
      return;
    }
    if (action === 'setRgbColors') {
      const next = normalizePalette(value, 1, 3, []);
      if (next.length === 0) return;
      if (state.rgbEnabled === true && state.rgbEffect === 1) {
        await applyRgbLighting({ colorsMulti: next });
      }
      state.rgbColors = next;
      if (hostCtx) await hostCtx.storage.set('rgbColors', next);
      return;
    }
    if (action === 'setRgbRotateColors') {
      const next = normalizePalette(value, 1, 6, []);
      if (next.length === 0) return;
      if (state.rgbEnabled === true && state.rgbEffect === 2) {
        await applyRgbLighting({ rotateColors: next });
      }
      state.rgbRotateColors = next;
      if (hostCtx) await hostCtx.storage.set('rgbRotateColors', next);
      return;
    }
    if (action === 'setRgbBreatheColors') {
      const next = normalizePalette(value, 1, 5, []);
      if (next.length === 0) return;
      if (state.rgbEnabled === true && state.rgbEffect === 3) {
        await applyRgbLighting({ breatheColors: next });
      }
      state.rgbBreatheColors = next;
      if (hostCtx) await hostCtx.storage.set('rgbBreatheColors', next);
      return;
    }
    if (action === 'applyRgb') {
      await applyRgbLighting();
      return;
    }
    if (action === 'setSmartLightLevel') {
      await writeSmartLightLevel(Number(value));
      return;
    }
    if (action === 'setAutoStart') {
      assertWritable();
      const on = Boolean(value);
      await sendAndExpectAck(0x0c, [on ? 1 : 2], '通电自启');
      state.autoStart = on;
      publishCurrentState('connected');
      return;
    }
    if (action === 'setGearLight') {
      assertWritable();
      const on = Boolean(value);
      await sendAndExpectAck(0x48, [on ? 1 : 0], '档位指示灯');
      state.gearLight = on;
      publishCurrentState('connected');
      return;
    }
    if (action === 'setSmartStopMode') {
      assertWritable();
      const mode = Number(value);
      if (mode === 0 || mode === 1 || mode === 2) {
        await sendAndExpectAck(0x0d, [mode], '智能启停');
        state.smartStopMode = mode;
        publishCurrentState('connected');
      }
    }
  },
};
