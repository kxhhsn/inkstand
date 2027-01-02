// What an application is: a .zip file with app.json, main.js and an icon. The rules are those of src/apps/package.rs and
// src/apps/manifest.rs in the program. They run in the browser of the admin page and once more in the Worker.

/** The kinds of screens, as in `Panel` of src/render/mod.rs. */
export const PANELS = {
  papers3: {name: 'PaperS3', width: 960, height: 540},
  note4: {name: 'NOTE4', width: 400, height: 300},
};
/** What applications may use of the program, as in src/apps/features.json, with the names that users see. */
export const FEATURES = {
  think: '理解', see: '识图', speak: '朗读', voice: '语音操作', weather: '天气', quotes: '行情', music: '音乐', network: '访问网站', background: '后台运行',
};
const BUILT_IN = ['assets', 'weather', 'music', 'calendar', 'clock'];
/** The most that fits into one value of Workers KV. */
export const LARGEST = 25 * 1024 * 1024;
const UNPACKED = 48 * 1024 * 1024, MOST = 800;
/** Longer pictures inside of the list are left out by the program. */
const ICON = 100_000;

/** What the user can do something about. */
export class Problem extends Error {}
export const refuse = (text, status = 400) => { throw Object.assign(new Problem(text), {status}); };
const NO_ARCHIVE = '这不是可以安装的应用。应用是一个 .zip 文件，内含 app.json 与 main.js。';

const bytesOf = text => new TextEncoder().encode(text);
const chars = text => [...text].length;

/** Whether a text names a file inside a folder and nowhere else. */
const isName = name => name !== '' && bytesOf(name).length <= 200 && !/[\\:\0]/.test(name)
  && name.split('/').every(part => part !== '' && !part.startsWith('.') && part.trim() === part);

// ---------------------------------------------------------------- the archive

const TABLE = Uint32Array.from({length: 256}, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n >>> 0;
});

function crc(data) {
  let sum = 0xffffffff;
  for (let i = 0; i < data.length; i++) sum = TABLE[(sum ^ data[i]) & 0xff] ^ (sum >>> 8);
  return (sum ^ 0xffffffff) >>> 0;
}

/** Unpack one file. An archive that lies about its size is stopped early. */
async function inflate(packed, size) {
  const out = new Uint8Array(size), stream = new Blob([packed]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
  const reader = stream.getReader();
  for (let at = 0; ;) {
    const {done, value} = await reader.read();
    if (done) return at === size ? out : null;
    if (at + value.length > size) return reader.cancel().then(() => null, () => null);
    out.set(value, at);
    at += value.length;
  }
}

const hidden = name => name.split('/').some(part => part === '__MACOSX' || part === 'Thumbs.db' || /^\.(?!\.?$)/.test(part));

/** The files in a zip archive by name, still packed. Folders and what systems add are left out. */
export function open(data) {
  const view = new DataView(data.buffer, data.byteOffset, data.length), two = at => view.getUint16(at, true), four = at => view.getUint32(at, true);
  const files = new Map();
  try {
    let end = data.length - 22;
    while (four(end) !== 0x06054b50) if (--end < data.length - 22 - 65_535) refuse(NO_ARCHIVE);
    let at = four(end + 16), room = UNPACKED;
    const count = two(end + 10);
    if (count > MOST) refuse(`文件太多，最多 ${MOST} 个。`);
    for (let i = 0; i < count; i++) {
      if (four(at) !== 0x02014b50) refuse(NO_ARCHIVE);
      const [packed, size, length, start] = [four(at + 20), four(at + 24), two(at + 28), four(at + 42)];
      const name = new TextDecoder('utf-8', {fatal: true}).decode(data.subarray(at + 46, at + 46 + length));
      const file = {method: two(at + 10), sum: four(at + 16), size};
      at += 46 + length + two(at + 30) + two(at + 32);
      if (name.endsWith('/') || hidden(name)) continue;
      if ((room -= size) < 0) refuse('解开后太大，最多 48 MB。');
      if (!isName(name) || four(start) !== 0x04034b50 || ![0, 8].includes(file.method)) refuse(NO_ARCHIVE);
      // The program would check the first one and install the last one.
      if (files.has(name)) refuse(`安装包里有两个 ${name}。`);
      const begin = start + 30 + two(start + 26) + two(start + 28);
      if (begin + packed > data.length) refuse(NO_ARCHIVE);
      files.set(name, {...file, body: data.subarray(begin, begin + packed)});
    }
  } catch (e) {
    throw e instanceof Problem ? e : new Problem(NO_ARCHIVE);
  }
  // Whoever packs a folder has all of it in one.
  const folder = [...files.keys()][0]?.match(/^[^/]+\//)?.[0];
  if (!folder || ![...files.keys()].every(name => name.startsWith(folder))) return files;
  return new Map([...files].map(([name, file]) => [name.slice(folder.length), file]));
}

/** The contents of one of them. */
export async function read(files, name) {
  const file = files.get(name);
  if (!file) return null;
  const data = file.method ? await inflate(file.body, file.size).catch(() => null) : file.body;
  return data && data.length === file.size && crc(data) === file.sum ? data : refuse(`安装包已损坏：${name} 无法解开。`);
}

// ---------------------------------------------------------------- app.json

const isId = text => /^(?!-)[a-z0-9-]{1,32}$/.test(text) && !text.endsWith('-');
const isWord = text => /^\w{1,40}$/.test(text);
const text = value => typeof value === 'string', flag = value => typeof value === 'boolean';
const list = of => value => Array.isArray(value) && value.every(of);
const maybe = of => value => value === null || of(value);
const pair = value => list(text)(value) && value.length === 2;
/** An object whose known fields have the right type. Later versions may know more of them. */
const record = fields => value => typeof value === 'object' && value !== null && !Array.isArray(value)
  && Object.entries(fields).every(([key, of]) => !(key in value) || of(value[key]));
const each = of => value => record({})(value) && Object.values(value).every(of);

const amount = maybe(Number.isFinite);
const STAGE = record({fullscreen: flag, swipes: flag, card: flag, talk: flag, keys: list(pair)});
const SETTING = record({key: text, label: text, help: text, type: text, min: amount, max: amount, step: amount, options: list(pair)});
const TOOL = record({name: text, title: text, description: text, example: text, changes: flag, confirm: flag});
const FIELDS = {
  id: text, name: text, version: text, description: text, author: text, inkstand: text, screens: each(STAGE), background: flag,
  features: each(text), uses: list(text), network: list(text), settings: list(SETTING), uploads: maybe(record({label: text, help: text, accept: text})),
  page: maybe(text), tools: list(TOOL),
};

/** Addresses of the computer itself: an application that asks them could use Inkstand like its owner. */
function isHere(host) {
  let plain = host;
  try {
    // Writes 127.0.0.1 in one way only, whether it was 127.1 or 2130706433.
    plain = new URL(`http://${host}`).hostname;
  } catch { /* such as *.localhost */ }
  return [host, plain].some(name => /^(.*\.)?localhost\.?$|^127\.|^0\.0\.0\.0$|^\[?::(1|ffff:7f.*|ffff:127\..*)?\]?$/i.test(name));
}

const KINDS = ['text', 'number', 'toggle', 'choice', 'secret'];

/** Read app.json and check it, in the words of the program. */
export function manifest(source) {
  const no = what => refuse(`app.json：${what}`);
  let app;
  try {
    app = JSON.parse(source);
  } catch (e) {
    refuse(`app.json 无法解析：${e.message}`);
  }
  if (!record({})(app)) no('内容须为一个对象。');
  for (const [key, of] of Object.entries(FIELDS)) if (key in app && !of(app[key])) no(`${key} 的格式不对。`);
  const {id = '', name = '', version = '', description = '', screens = {}, features = {}, uses = [], network = [], settings = [], tools = [], page} = app;
  if (!isId(id)) no('id 只能包含小写字母、数字和连字符，最多 32 个字符。');
  if (BUILT_IN.includes(id)) no('这个 id 已由内置应用使用。');
  if (name.trim() === '' || chars(name) > 16) no('name 须为 1 到 16 个字。');
  if (version.length > 24 || !/^\d+(\.\d+)*$/.test(version)) no('version 须为数字，例如 1.0。');
  if (chars(description) > 80) no('description 最多 80 个字。');
  const panels = Object.keys(PANELS).join('、'), unknown = Object.keys(screens).find(panel => !(panel in PANELS));
  if (unknown) no(`没有名为 ${unknown} 的屏幕，可以是 ${panels}。`);
  if (!Object.keys(screens).length) no(`screens 须写明适配哪些屏幕，可以是 ${panels}，例如 {"papers3": {}}。`);
  if (uses.some(use => !['weather', 'quotes', 'music'].includes(use))) no('uses 只能包含 weather、quotes 与 music。');
  if (network.length > 20 || !network.every(host => host !== '' && bytesOf(host).length <= 200 && !/[/ @]/.test(host)))
    no('network 须为主机名，例如 api.example.com，不带 https://。');
  const named = Object.keys(features), strange = named.find(feature => !Object.hasOwn(FEATURES, feature));
  if (strange !== undefined) no(`features 中没有名为 ${strange} 的功能，可以是 ${Object.keys(FEATURES).join('、')}。`);
  if (Object.values(features).some(why => chars(why) > 24)) no('features 中的说明最多 24 个字，例如 {"think": "写回信"}。');
  if (named.length && (!app.inkstand || newer('1.1.0', app.inkstand))) no('使用 features 时，inkstand 至少要写 1.1.0，旧版本没有这个功能。');
  if ('network' in features && !network.length) no('features 中写了 network，还要在 network 中写明主机名。');
  if ('voice' in features && !tools.length) no('features 中写了 voice，还要在 tools 中写明助手能做什么。');
  const here = network.find(isHere);
  if (here) no(`network 中有指向电脑自己的地址 ${here}，这样的应用能控制安装它的砚屏，不能上架。`);
  if (Object.values(screens).some(({keys = []}) => keys.length > 4 || keys.some(([key, use]) => key === '' || chars(key + use) > 12)))
    no('keys 最多 4 组，每组写明按键与用途，例如 ["上下", "选择"]。');
  if (settings.length > 40 || tools.length > 12) no('最多 40 项 settings 和 12 项 tools。');
  for (const {key = '', label = '', type = '', options = []} of settings) {
    if (!isWord(key) || label === '') no('settings 的每一项都要有 key（字母、数字、下划线）和 label。');
    if (!KINDS.includes(type)) no('settings 的 type 须为 text、number、toggle、choice 或 secret。');
    if (type === 'choice' && !options.length) no('type 为 choice 时要写出 options，例如 [["4", "4 × 4"]]。');
  }
  for (const {name: called = '', description: use = '', parameters = null} of tools) {
    if (!isWord(called) || use === '') no('tools 的每一项都要有 name（字母、数字、下划线）和 description。');
    if (parameters !== null && parameters.type !== 'object') no('tools 的 parameters 须为 type 是 object 的 JSON Schema。');
  }
  if (page != null && !(isName(page) && page.endsWith('.html'))) no('page 须为应用文件夹中的 .html 文件。');
  return app;
}

// ---------------------------------------------------------------- all of it

/** Kind and size of a picture, from its first bytes. */
export function picture(data) {
  if (!data || data.length < 30) return null;
  const view = new DataView(data.buffer, data.byteOffset, data.length), word = (at, n) => String.fromCharCode(...data.subarray(at, at + n));
  if (view.getUint32(0) === 0x89504e47) return {type: 'png', width: view.getUint32(16), height: view.getUint32(20)};
  if (word(0, 4) === 'RIFF' && word(8, 4) === 'WEBP') {
    const kind = word(12, 4), three = at => data[at] | data[at + 1] << 8 | data[at + 2] << 16;
    if (kind === 'VP8X') return {type: 'webp', width: three(24) + 1, height: three(27) + 1};
    if (kind === 'VP8 ') return {type: 'webp', width: view.getUint16(26, true) & 0x3fff, height: view.getUint16(28, true) & 0x3fff};
    const bits = view.getUint32(21, true);
    return {type: 'webp', width: (bits & 0x3fff) + 1, height: (bits >>> 14 & 0x3fff) + 1};
  }
  if (view.getUint16(0) !== 0xffd8) return null;
  for (let at = 2; at + 9 < data.length && data[at] === 0xff; at += 2 + view.getUint16(at + 2)) {
    const mark = data[at + 1], frame = mark >= 0xc0 && mark <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(mark);
    if (frame) return {type: 'jpeg', width: view.getUint16(at + 7), height: view.getUint16(at + 5)};
  }
  return null;
}

/** Open an archive and check it. `whole` unpacks every file, which is work for a browser and not for the Worker. */
export async function inspect(data, whole = false) {
  if (data.length > LARGEST) refuse('安装包不能超过 25 MB。');
  const files = open(data), json = await read(files, 'app.json');
  if (!json) refuse('缺少 app.json。');
  const app = manifest(new TextDecoder().decode(json));
  if (!files.has('main.js')) refuse('缺少 main.js。');
  for (const [panel, {name}] of Object.entries(PANELS)) {
    const own = `${panel}.js`;
    if (panel in app.screens && !files.has(own)) refuse(`app.json 写明适配 ${name}，但缺少 ${own}。每种屏幕的画面与操作要单独编写。`);
    if (!(panel in app.screens) && files.has(own)) refuse(`有 ${own}，但 app.json 的 screens 中没有 ${panel}。`);
  }
  const icon = picture(await read(files, 'icon.png'));
  if (!icon) refuse('缺少 icon.png，或它不是图片。请提供正方形的黑白图标，边长 192 像素或更大。');
  if (icon.width !== icon.height || icon.width < 192) refuse('icon.png 须为正方形，边长 192 像素或更大。');
  if (app.page && !files.has(app.page)) refuse(`缺少 ${app.page}。`);
  if (whole) for (const name of files.keys()) await read(files, name);
  return {app, files};
}

export async function sha256(data) {
  const sum = new Uint8Array(await crypto.subtle.digest('SHA-256', data));
  return [...sum].map(b => b.toString(16).padStart(2, '0')).join('');
}

async function drawn(files) {
  for (const [name, type] of [['icon.svg', 'svg+xml'], ['icon.png', 'png']]) {
    const data = await read(files, name);
    if (!data) continue;
    let all = '';
    for (let i = 0; i < data.length; i += 0x8000) all += String.fromCharCode(...data.subarray(i, i + 0x8000));
    const found = `data:image/${type};base64,${btoa(all)}`;
    if (found.length < ICON) return found;
  }
  return refuse('图标太大，icon.svg 或 icon.png 要有一个小于 70 KB。');
}

/** Whether its program lets the assistant speak. Version 1.0 had no word for that in app.json. */
async function speaks(files) {
  for (const name of files.keys()) if (name.endsWith('.js') && new TextDecoder().decode(await read(files, name)).includes('.say(')) return true;
  return false;
}
/** Which features it uses, and what for. The program knows what to say about one without a reason. */
export async function wants({features = {}, uses = [], background, network = [], tools = []}, files) {
  const old = !Object.keys(features).length, more = {network: network.join('、'), voice: tools.map(({example = ''}) => example).join('')};
  const has = {network: network.length, voice: tools.length, background, speak: old && await speaks(files)};
  const why = id => [features[id], more[id]].filter(Boolean).join('：');
  return Object.fromEntries(Object.keys(FEATURES).filter(id => id in features || uses.includes(id) || has[id]).map(id => [id, why(id)]));
}

/** Its row in apps.json: what scripts/publish_apps.py writes as well, and the features for programs after 1.0.0. */
export async function entry(app, files, data) {
  const row = {};
  for (const key of ['id', 'name', 'version', 'description', 'author', 'inkstand', 'network']) if (key in app) row[key] = app[key];
  return {
    ...row, features: await wants(app, files), screens: Object.keys(app.screens).sort(), file: `${app.id}-${app.version}.zip`, size: data.length,
    sha256: await sha256(data), icon: await drawn(files),
  };
}

/** Whether a version is later than another one. */
export function newer(a, b) {
  const [x, y] = [a, b].map(version => version.split('.').map(Number));
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    // As in the program, 1.0.0 comes after 1.0.
    if (x[i] === undefined || y[i] === undefined) return y[i] === undefined;
    if (x[i] !== y[i]) return x[i] > y[i];
  }
  return false;
}
