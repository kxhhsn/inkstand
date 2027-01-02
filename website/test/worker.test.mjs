// node --test website/test
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {createHash, createSign, generateKeyPairSync} from 'node:crypto';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {after, before, test} from 'node:test';
import {deflateRawSync, crc32} from 'node:zlib';
import {assets, kv, r2} from '../local.mjs';
import {collect, genuine, read} from '../src/collect.js';
import {range, release as newest} from '../src/files.js';
import {PART, PARTS, check} from '../src/mp4.js';
import {entry, inspect, manifest, newer, wants} from '../src/package.js';
import {stock} from '../src/shelf.js';
import {day} from '../src/store.js';
import worker from '../src/worker.js';

const HERE = 'https://inkstand.example', PASSWORD = 'only for tests, long';
const root = join(import.meta.dirname, '..', '..'), folder = mkdtempSync(join(tmpdir(), 'inkstand-website-'));
let real, icon;

before(() => {
  execFileSync('python3', [join(root, 'scripts/publish_apps.py'), '--to', join(folder, 'apps')]);
  real = JSON.parse(readFileSync(join(folder, 'apps/apps.json'), 'utf8')).apps;
  icon = readFileSync(join(root, 'apps/2048/icon.png'));
  const site = join(folder, 'site');
  mkdirSync(join(site, 'apps'), {recursive: true});
  writeFileSync(join(site, 'index.html'), '<h2>下载砚屏 @version@</h2>@date@发布。<!--files--><a href="/download/inkstand_@version@_amd64.deb">@size inkstand_@version@_amd64.deb@</a>@sums@<!--/files-->');
  writeFileSync(join(site, '404.html'), 'nothing here');
  writeFileSync(join(site, 'apps/index.html'), '<main><!--shelf papers3-->|<!--shelf note4--></main>');
  writeFileSync(join(site, '_headers'), '/*\n  X-Test: yes\n');
});
after(() => rmSync(folder, {recursive: true}));

/** A zip archive of some files, packed or not. */
function zip(files, pack = true) {
  const parts = [], rows = [];
  let at = 0;
  for (const [name, content] of files) {
    const data = Buffer.from(content), body = pack ? deflateRawSync(data) : data, title = Buffer.from(name), head = Buffer.alloc(26);
    [20, 0x800, pack ? 8 : 0, 0, 0x21].forEach((value, i) => head.writeUInt16LE(value, i * 2));
    [crc32(data), body.length, data.length].forEach((value, i) => head.writeUInt32LE(value, 10 + i * 4));
    head.writeUInt16LE(title.length, 22);
    parts.push(Buffer.from('PK\x03\x04'), head, title, body);
    const more = Buffer.alloc(14);
    more.writeUInt32LE(at, 10);
    rows.push(Buffer.from('PK\x01\x02\x14\x00', 'latin1'), head, more, title);
    at += 30 + title.length + body.length;
  }
  const list = Buffer.concat(rows), end = Buffer.alloc(22);
  end.write('PK\x05\x06', 'latin1');
  [files.length, files.length].forEach((value, i) => end.writeUInt16LE(value, 8 + i * 2));
  end.writeUInt32LE(list.length, 12);
  end.writeUInt32LE(at, 16);
  return new Uint8Array(Buffer.concat([...parts, list, end]));
}

const APP = {id: 'a-1', name: '样例', version: '1.0', screens: {papers3: {}}};
const files = (change = {}) => {
  const app = {...APP, ...change};
  return [['app.json', JSON.stringify(app)], ['main.js', '1'], ['icon.png', icon], ...Object.keys(app.screens).map(panel => [`${panel}.js`, '1'])];
};
const PNG = (width, height) => {
  const data = Buffer.alloc(40);
  data.write('\x89PNG\r\n\x1a\n', 'latin1');
  data.writeUInt32BE(width, 16);
  data.writeUInt32BE(height, 20);
  return new Uint8Array(data);
};
const refused = async (work, words) => assert.rejects(async () => work(), e => e.message.includes(words) || assert.fail(`${e.message} | ${words}`));

test('an archive gives the same row as the script of the repository', async () => {
  const data = new Uint8Array(readFileSync(join(folder, 'apps', real[0].file))), {app, files: inside} = await inspect(data, true);
  const {features, ...row} = await entry(app, inside, data);
  assert.deepEqual([row, Object.keys(row)], [real[0], Object.keys(real[0])]);
  // Only the website tells this, for programs after 1.0.0.
  assert.deepEqual(features, await wants(app, inside));
});

test('what the program refuses is refused, and a few things more', async () => {
  for (const pack of [true, false]) assert.equal((await inspect(zip(files(), pack), true)).app.id, 'a-1');
  const inside = files().map(([name, data]) => [`my app/${name}`, data]);
  assert.equal((await inspect(zip([['my app/', ''], ...inside, ['__MACOSX/x', '1']]))).app.id, 'a-1');
  const without = name => zip(files().filter(([n]) => n !== name));
  for (const name of ['app.json', 'main.js', 'icon.png', 'papers3.js']) await refused(() => inspect(without(name)), name);
  await refused(() => inspect(new Uint8Array(3)), '不是可以安装的应用');
  await refused(() => inspect(zip([...files(), ['../x', '1']])), '不是可以安装的应用');
  await refused(() => inspect(zip([...files(), ['main.js', '2']])), '两个 main.js');
  await refused(() => inspect(zip([...files(), ['note4.js', '2']])), 'screens 中没有 note4');
  const broken = zip(files()), at = Buffer.from(broken).indexOf('main.js') + 8;
  broken[at] ^= 0xff;
  await refused(() => inspect(broken, true), 'main.js');
  const small = PNG(96, 96);
  await refused(() => inspect(zip(files().map(([name, data]) => [name, name === 'icon.png' ? small : data]))), '192');
});

test('app.json follows the rules of the program', () => {
  const read = change => manifest(JSON.stringify({...APP, ...change}));
  read({later: 1, network: ['api.example.com', '*.example.org'], page: 'a/b.html', uploads: null});
  read({settings: [{key: 'a', label: 'x', type: 'choice', options: [['4', '4 × 4']], min: null}], tools: [{name: 'x', description: 'y'}]});
  read({tools: [{name: 'x', description: 'y', title: '清空', changes: true, confirm: true}]});
  for (const bad of [
    {id: '../a'}, {id: 'weather'}, {id: 'A'}, {id: 'a-'}, {id: 1}, {name: ' '}, {name: '长'.repeat(17)}, {version: '1.x'}, {version: ''},
    {version: 1}, {description: '长'.repeat(81)}, {screens: {paper9: {}}}, {screens: {}}, {screens: ['papers3']}, {uses: ['memory']},
    {screens: {papers3: {card: 1}}}, {network: ['https://a.example']}, {network: 'a.example'}, {screens: {note4: {keys: [['', '选择']]}}},
    {page: '../x.html'}, {page: 'main.js'},
    {screens: {note4: {keys: [['确认', '说明写得太长所以放不下']]}}}, {settings: [{key: 'a b', label: 'x', type: 'text'}]}, {settings: 'none'},
    {settings: [{key: 'a', label: 'x', type: 'date'}]}, {settings: [{key: 'a', label: 'x', type: 'choice'}]}, {tools: [{name: 'x'}]},
    {tools: [{name: 'x', description: 'y', parameters: {type: 'string'}}]}, {tools: [{name: 'x', description: 'y', confirm: 'yes'}]},
  ]) assert.throws(() => read(bad), /app\.json/, JSON.stringify(bad));
  // An application that asks this computer itself could use Inkstand like its owner.
  const here = ['localhost', 'LOCALHOST:8765', '*.localhost', '127.0.0.1', '127.1', '2130706433', '0x7f.1', '0.0.0.0', '[::1]', '[::ffff:127.0.0.1]'];
  for (const host of here) assert.throws(() => read({network: [host]}), /不能上架/, host);
  read({network: ['192.168.1.20', 'localhost.example.com', '1270.example']});
  // Version 1.0 did not know of features.
  const think = {think: '写回信'};
  for (const bad of [{features: think}, {features: think, inkstand: '1.0.0'}, {features: ['think'], inkstand: '1.1.0'}, {features: {fly: ''}, inkstand: '1.1.0'},
    {features: {think: '说'.repeat(25)}, inkstand: '1.1.0'}, {features: {network: ''}, inkstand: '1.1.0'}, {features: {voice: ''}, inkstand: '1.1.0'}])
    assert.throws(() => read(bad), JSON.stringify(bad));
  read({features: think, inkstand: '1.1.0'});
});

test('what an application uses is told as in the program', async () => {
  const told = async (change, main = '1') => {
    const {app, files: inside} = await inspect(zip(files(change).map(([name, data]) => [name, name === 'main.js' ? main : data])));
    return wants(app, inside);
  };
  const tools = [{name: 'turn', description: 'd', example: '“翻页”'}, {name: 'write', description: 'd', example: '“写信”'}];
  // One for version 1.0 does not tell that it speaks.
  assert.deepEqual(await told({uses: ['weather'], background: true, tools, network: ['a.example']}, "app.say('x')"),
    {speak: '', voice: '“翻页”“写信”', weather: '', network: 'a.example', background: ''});
  assert.deepEqual(await told({features: {see: '看懂您写的字', network: '查汇率'}, network: ['a.example'], inkstand: '1.1.0'}, "app.say('x')"),
    {see: '看懂您写的字', network: '查汇率：a.example'});
});

test('versions are compared as in the program', () => {
  const pairs = [['1.1', '1.0'], ['1.10', '1.9'], ['2', '1.9.9'], ['1.0.0', '1.0']];
  for (const [a, b] of pairs) assert.deepEqual([newer(a, b), newer(b, a)], [true, false], a);
  assert.equal(newer('1.0', '1.0'), false);
});

test('a day begins when it does for the visitors', () => {
  assert.deepEqual([Date.UTC(2026, 11, 30, 15, 59), Date.UTC(2026, 11, 30, 16)].map(day), ['2026-12-30', '2026-12-31']);
});

const world = (more = {}) => ({ASSETS: assets(join(folder, 'site')), APPS: kv(), FILES: r2(), ADMIN_PASSWORD: PASSWORD, ...more});
const ask = (env, path, {origin = HERE, ...init} = {}) => {
  const headers = new Headers(init.headers);
  if (init.method === 'POST' && origin) headers.set('Origin', origin);
  return worker.fetch(new Request(HERE + path, {...init, headers}), env);
};
const post = (env, path, body, cookie, more = {}) => ask(env, path, {
  method: 'POST', body: body instanceof FormData ? body : JSON.stringify(body),
  // A browser always says how much it sends.
  headers: {'Content-Length': '1000', ...cookie && {Cookie: cookie}}, ...more,
});

async function enter(env) {
  const response = await post(env, '/api/login', {password: PASSWORD});
  assert.equal(response.status, 200);
  const cookie = response.headers.get('Set-Cookie');
  for (const word of ['HttpOnly', 'Secure', 'SameSite=Strict']) assert.ok(cookie.includes(word), word);
  return cookie.split(';')[0];
}

function form(rev, archive, pictures = {}, id) {
  const all = new FormData();
  all.set('rev', String(rev));
  if (id) all.set('id', id);
  if (archive) all.set('archive', new Blob([archive]), 'a.zip');
  for (const [panel, data] of Object.entries(pictures)) all.set(`picture-${panel}`, new Blob([data]), 'a.png');
  return all;
}

test('only the user gets in', async () => {
  const env = world(), cookie = await enter(env);
  assert.equal((await ask(env, '/api/apps', {headers: {Cookie: cookie}})).status, 200);
  for (const wrong of [undefined, 'inkstand-admin=1.00', cookie.replace(/.$/, c => c === '0' ? '1' : '0'), cookie.replace(/=\d/, '=9')])
    assert.equal((await ask(env, '/api/apps', {headers: wrong ? {Cookie: wrong} : {}})).status, 401, wrong);
  assert.equal((await post(env, '/api/login', {password: 'wrong'})).status, 403);
  assert.equal((await post(env, '/api/login', {})).status, 403);
  // Another password ends every session, and a short or missing one opens nothing.
  assert.equal((await ask({...env, ADMIN_PASSWORD: `${PASSWORD}!`}, '/api/apps', {headers: {Cookie: cookie}})).status, 401);
  for (const none of [undefined, '', 'short']) assert.equal((await post({...env, ADMIN_PASSWORD: none}, '/api/login', {password: none})).status, 503);
  // Requests that other websites make are refused even with the cookie.
  assert.equal((await post(env, '/api/move', {rev: 0, id: 'a-1', to: 'hide'}, cookie, {origin: 'https://evil.example'})).status, 403);
  assert.equal((await post(env, '/api/move', {rev: 0, id: 'a-1', to: 'hide'}, cookie, {origin: null})).status, 403);
  assert.equal((await post(env, '/api/apps', form(0, zip(files())))).status, 401);
  const tired = world({LOGIN_LIMIT: {limit: async () => ({success: false})}});
  assert.equal((await post(tired, '/api/login', {password: PASSWORD})).status, 429);
});

test('a connection that others can read leads to nothing', async () => {
  const env = world(), there = 'http://inkstand.example';
  const at = (path, init, more = {}) => worker.fetch(new Request(there + path, init), {...env, ...more});
  const page = await at('/apps/?a=1');
  assert.deepEqual([page.status, page.headers.get('Location')], [301, `${HERE}/apps/?a=1`]);
  const login = {method: 'POST', body: JSON.stringify({password: PASSWORD}), headers: {Origin: there}};
  const answer = await at('/api/login', login);
  assert.deepEqual([answer.status, answer.headers.has('Set-Cookie')], [403, false]);
  // The preview has no other connection.
  assert.equal((await at('/api/login', login, {PREVIEW_HINT: 'here'})).status, 200);
});

test('an application is published, updated, taken down and forgotten', async () => {
  const env = world(), cookie = await enter(env), index = async () => (await (await ask(env, '/apps/apps.json')).json()).apps;
  const both = async response => [response.status, await response.json()];
  const send = async (...parts) => both(await post(env, '/api/apps', form(...parts), cookie));
  const move = async (rev, to, id = 'a-1') => both(await post(env, '/api/move', {rev, id, to}, cookie));
  assert.deepEqual(await index(), []);
  let [status, now] = await send(0, zip(files()), {papers3: PNG(960, 540), note4: PNG(400, 300)});
  assert.equal(status, 200);
  const [row] = await index();
  assert.deepEqual([row.id, row.file, Object.keys(row.pictures)], ['a-1', 'a-1-1.0.zip', ['papers3']], 'a picture of a screen it was not made for');
  const got = await ask(env, `/apps/${row.file}`);
  assert.deepEqual(new Uint8Array(await got.arrayBuffer()), zip(files()));
  assert.equal((await ask(env, `/apps/${row.pictures.papers3}`)).headers.get('Content-Type'), 'image/png');
  // What was published under a version never changes, and versions only grow.
  assert.match((await send(now.rev, zip(files({description: '另一个'}))))[1].error, /已经发布过/);
  assert.match((await send(now.rev, zip(files({version: '0.9'}))))[1].error, /不能换回/);
  assert.equal((await send(now.rev - 1, zip(files({version: '1.1'}))))[0], 409, 'somebody else changed the list');
  assert.match((await send(now.rev, null, {papers3: PNG(300, 300)}, 'a-1'))[1].error, /比例/);
  [status, now] = await send(now.rev, zip(files({version: '1.1', screens: {papers3: {}, note4: {}}})), {note4: PNG(800, 600)});
  assert.deepEqual([status, now.apps.length, Object.keys(now.apps[0].pictures)], [200, 1, ['papers3', 'note4']]);
  assert.equal((await ask(env, '/apps/a-1-1.0.zip')).status, 200, 'some still have the old list');
  [status, now] = await move(now.rev, 'hide');
  assert.deepEqual([(await index()).length, now.hidden.length], [0, 1]);
  assert.equal((await move(now.rev, 'hide'))[0], 404);
  [, now] = await move(now.rev, 'show');
  [, now] = await move(now.rev, 'hide');
  [status, now] = await move(now.rev, 'remove');
  assert.deepEqual([status, now.apps, now.hidden], [200, [], []]);
  const later = await (await env.FILES.get('apps/list.json')).json();
  await env.FILES.put('apps/list.json', JSON.stringify({...later, old: later.old.map(one => ({...one, since: 0}))}));
  [status, now] = await send(now.rev, zip(files({id: 'b', version: '3'})));
  assert.deepEqual([status, (await ask(env, '/apps/a-1-1.0.zip')).status, (await ask(env, '/apps/b-3.zip')).status], [200, 404, 200]);
});

test('the shelves show the list and nothing that somebody hides in it', async () => {
  const env = world(), cookie = await enter(env), name = '<b>"x"</b>';
  await post(env, '/api/apps', form(0, zip(files({name, network: ['api.example.com'], features: {think: '写回信', network: '查汇率'}, inkstand: '1.1.0'}))), cookie);
  const page = await ask(env, '/apps/'), html = await page.text();
  assert.ok(html.includes('&lt;b&gt;&quot;x&quot;&lt;/b&gt;') && !html.includes('<b>'), html);
  assert.ok(html.includes('会访问 api.example.com') && html.includes('用到理解') && html.includes('还没有另外的应用适配 NOTE4'));
  assert.ok(page.headers.get('Content-Security-Policy').includes("script-src 'self'") && !page.headers.has('ETag'));
  assert.equal(stock('<!--shelf papers3-->', {apps: real}).match(/<article/g).length, real.length);
  assert.equal((await ask(env, '/apps/nothing.zip')).status, 404);
  assert.equal((await ask(env, '/apps/', {method: 'DELETE'})).status, 405);
});

test('what was in the old storage comes along', async () => {
  const env = world(), row = {...real[0], published: '2026-12-31', pictures: {papers3: `${real[0].id}-papers3-0123456789.png`}};
  const zipped = readFileSync(join(folder, 'apps', row.file));
  await env.APPS.put('list', JSON.stringify({rev: 3, apps: [row], hidden: [], old: [{name: 'gone.zip', since: 0}]}));
  await env.APPS.put(`file/${row.file}`, zipped, {metadata: {type: 'application/zip'}});
  await env.APPS.put(`file/${row.pictures.papers3}`, PNG(960, 540), {metadata: {type: 'image/png'}});
  for (const turn of ['the first time', 'later']) {
    assert.deepEqual((await (await ask(env, '/apps/apps.json')).json()).apps, [row], turn);
    const file = await ask(env, `/apps/${row.file}`), picture = await ask(env, `/apps/${row.pictures.papers3}`);
    assert.deepEqual([Buffer.from(await file.arrayBuffer()), picture.headers.get('Content-Type')], [zipped, 'image/png']);
    // Nothing there is asked again.
    env.APPS = null;
  }
  const cookie = await enter(env);
  assert.equal((await post(env, '/api/move', {rev: 3, id: row.id, to: 'hide'}, cookie)).status, 200);
});

const own = generateKeyPairSync('rsa', {modulusLength: 2048}), KEY = own.publicKey.export({type: 'spki', format: 'der'}).toString('base64');
const sign = data => createSign('SHA256').update(data).sign(own.privateKey), hash = data => createHash('sha256').update(data).digest('hex');
const ENDINGS = ['-1.aarch64.rpm', '-1.x86_64.rpm', '-linux-aarch64.tar.gz', '-linux-x86_64.tar.gz', '-macos-arm64.dmg', '-windows-x86_64-setup.exe'];
/** GitHub with a release, by the path below /releases/. What is asked is counted. */
function github(version, more = {}) {
  const names = [...ENDINGS.map(end => `inkstand-${version}${end}`), `inkstand_${version}_amd64.deb`, `inkstand_${version}_arm64.deb`, 'install-server.sh',
    `inkstand-server-${version}-x86_64.tar.gz`];
  const files = new Map(names.map(name => [`download/v${version}/${name}`, Buffer.from(`${name} `.repeat(50))]));
  const sums = Buffer.from(names.map(name => `${hash(files.get(`download/v${version}/${name}`))}  ${name}\n`).join(''));
  files.set('latest/download/SHA256SUMS.txt', sums).set('latest/download/SHA256SUMS.txt.sig', sign(sums));
  for (const [path, data] of Object.entries(more)) data === null ? files.delete(path) : files.set(path, data);
  const asked = [];
  return {names, files, asked, async ask(address) {
    const path = address.replace('https://github.com/kxhhsn/inkstand/releases/', ''), data = files.get(path);
    asked.push(path);
    if (!data) return new Response('Not Found', {status: 404});
    return new Response(data, {headers: {'Content-Length': String(data.length), 'Last-Modified': 'Fri, 01 Jan 2027 20:00:00 GMT'}});
  }};
}

test('the key is that of the publisher', async () => {
  const {key} = JSON.parse(readFileSync(join(root, 'website/src/publisher.json'), 'utf8')), pem = readFileSync(join(root, 'firmware/publisher.pem'), 'utf8');
  assert.equal(key, pem.split('\n').filter(line => !line.includes('-----')).join(''));
  const data = Buffer.from('something');
  assert.deepEqual([await genuine(data, sign(data), KEY), await genuine(data, sign(data)), await genuine(Buffer.from('else'), sign(data), KEY)], [true, false, false]);
  assert.deepEqual(read(`${'ab'.repeat(32)}  ../x\nnothing\n`), {rows: [], version: undefined});
});

test('a new version is there without anybody doing anything', async () => {
  const env = world(), there = github('1.1.0'), get = (path, headers) => ask(env, path, {headers});
  // Before the first one, the page says so instead of leading nowhere.
  let page = await (await ask(env, '/')).text();
  assert.ok(page.includes('<h2>下载砚屏</h2>') && page.includes('文件正在准备') && !page.includes('@'), page);
  assert.equal((await get('/download/inkstand_1.1.0_amd64.deb')).status, 404);
  // Nobody hears of a version before all of it has arrived, and that takes two turns.
  assert.deepEqual(await collect(env, there.ask, KEY), ['1.1.0: 2 files to come']);
  assert.deepEqual([await newest(env), there.asked.length < 20], [null, true]);
  assert.deepEqual(await collect(env, there.ask, KEY), ['1.1.0 is there']);
  const now = await newest(env), name = 'inkstand_1.1.0_amd64.deb', data = there.files.get(`download/v1.1.0/${name}`);
  assert.deepEqual([now.version, now.date, now.files.length, now.kept], ['1.1.0', '2027-01-02', there.names.length, ['1.1.0']]);
  assert.deepEqual(now.files.find(([other]) => other === name), [name, data.length, hash(data)]);
  page = await (await ask(env, '/')).text();
  assert.ok(page.includes('<h2>下载砚屏 1.1.0</h2>2027 年 1 月 2 日发布。') && page.includes(`<a href="/download/${name}">0.0 MB</a>`) && page.includes(hash(data)), page);
  // From then on, a turn only reads the list.
  there.asked.length = 0;
  assert.deepEqual(await collect(env, there.ask, KEY), []);
  assert.deepEqual(there.asked, ['latest/download/SHA256SUMS.txt', 'latest/download/SHA256SUMS.txt.sig', 'download/papers3-firmware/firmware.json']);
  // A download can go on where it has stopped.
  const whole = await get(`/download/${name}`), tag = whole.headers.get('ETag'), end = data.length - 1;
  assert.deepEqual([whole.status, whole.headers.get('Accept-Ranges'), whole.headers.get('Cache-Control').includes('immutable')], [200, 'bytes', true]);
  assert.deepEqual(Buffer.from(await whole.arrayBuffer()), data);
  const part = await get(`/download/${name}`, {Range: 'bytes=100-', 'If-Range': tag});
  assert.deepEqual([part.status, part.headers.get('Content-Range')], [206, `bytes 100-${end}/${data.length}`]);
  assert.deepEqual(Buffer.from(await part.arrayBuffer()), data.subarray(100));
  assert.equal((await get(`/download/${name}`, {Range: 'bytes=100-', 'If-Range': '"another"'})).status, 200);
  assert.equal((await get(`/download/${name}`, {Range: `bytes=${end + 1}-`})).status, 416);
  assert.equal((await get(`/download/${name}`, {'If-None-Match': tag})).status, 304);
  const head = await ask(env, `/download/${name}`, {method: 'HEAD'});
  assert.deepEqual([head.status, head.headers.get('Content-Length'), await head.text()], [200, String(data.length), '']);
  for (const [path, type] of [['SHA256SUMS.txt', 'text/plain'], ['SHA256SUMS.txt.sig', 'application/octet-stream'], ['install-server.sh', 'text/x-shellscript']]) {
    const answer = await get(`/download/${path}`);
    assert.deepEqual([answer.status, answer.headers.get('Content-Type').split(';')[0], answer.headers.get('Cache-Control')], [200, type, 'public, max-age=60'], path);
  }
  for (const path of ['now.json', '..%2Fapps%2Flist.json', '.x', '1.1.0/install-server.sh']) assert.equal((await get(`/download/${path}`)).status, 404, path);
});

test('the last three versions stay, and an older one never comes back', async () => {
  const env = world(), turn = async there => { await collect(env, there.ask, KEY); return collect(env, there.ask, KEY); };
  for (const version of ['1.0.9', '1.1.0', '1.1.1', '1.2.0']) await turn(github(version));
  assert.deepEqual((await newest(env)).kept, ['1.2.0', '1.1.1', '1.1.0']);
  const status = async version => (await ask(env, `/download/inkstand_${version}_amd64.deb`)).status;
  assert.deepEqual(await Promise.all(['1.2.0', '1.1.1', '1.1.0', '1.0.9'].map(status)), [200, 200, 200, 404]);
  await turn(github('1.1.5'));
  assert.equal((await newest(env)).version, '1.2.0');
});

test('only what the publisher has signed is taken, and only as it was signed', async () => {
  const sum = 'latest/download/SHA256SUMS.txt', file = 'download/v1.1.0/inkstand_1.1.0_amd64.deb';
  const error = console.error, quiet = async (env, there) => { console.error = () => {}; try { return await collect(env, there.ask, KEY); } finally { console.error = error; } };
  for (const [change, words] of [[{[`${sum}.sig`]: null}, 'not signed'], [{[`${sum}.sig`]: sign('else')}, 'not signed'], [{[file]: Buffer.from('else')}, 'did not match']]) {
    const env = world(), there = github('1.1.0', change);
    for (const turn of [1, 2]) assert.ok((await quiet(env, there))[0].includes(words), `${words} ${turn}`);
    assert.equal(await newest(env), null);
  }
  // The first version has no signature, and nothing else is missing if there is no firmware.
  const env = world(), first = github('1.0.0', {[`${sum}.sig`]: null});
  await collect(env, first.ask, KEY);
  assert.deepEqual(await collect(env, first.ask, KEY), ['1.0.0 is there']);
});

test('the firmware comes along, and its list comes last', async () => {
  const env = world(), at = 'download/papers3-firmware/', bin = version => `inkstand-firmware-papers3-${version}.bin`;
  const list = (...versions) => JSON.stringify({versions: versions.map(version => ({version, file: bin(version), sha256: hash(version)}))});
  const files = Object.fromEntries(['1.0', '1.1', '1.2'].map(version => [at + bin(version), Buffer.from(version)]));
  const there = github('1.1.0', {...files, [`${at}firmware.json`]: Buffer.from(list('1.2', '1.1', '1.0')), [`${at}firmware-licenses.txt`]: Buffer.from('MIT')});
  const index = async () => (await ask(env, '/firmware/firmware.json')).status;
  assert.deepEqual([(await collect(env, there.ask, KEY))[1], await index()], ['more firmware to come', 404]);
  assert.deepEqual([(await collect(env, there.ask, KEY))[1], await index()], ['firmware 1.2 is there', 200]);
  assert.equal(await (await ask(env, `/firmware/${bin('1.1')}`)).text(), '1.1');
  assert.equal(await (await ask(env, '/firmware/firmware-licenses.txt')).text(), 'MIT');
  assert.deepEqual(await collect(env, there.ask, KEY), []);
  // One of both may fail without the other.
  const error = console.error;
  console.error = () => {};
  const other = github('1.3.0', {'latest/download/SHA256SUMS.txt.sig': null, [`${at}firmware.json`]: Buffer.from(list('1.2'))});
  assert.deepEqual((await collect(env, other.ask, KEY)).map(said => said.split(':')[0]), ['failed', 'firmware 1.2 is there']);
  console.error = error;
});

/** A film as far as the website looks into it: the boxes of an MP4 file. */
const box = (name, ...inside) => {
  const data = Buffer.concat(inside.map(part => Buffer.from(part))), head = Buffer.alloc(8);
  head.writeUInt32BE(8 + data.length);
  head.write(name, 4, 'latin1');
  return Buffer.concat([head, data]);
};
function movie(seed = 7, {brand = 'isom', codec = 'avc1', size = 2.5 * PART} = {}) {
  const begin = Buffer.concat([box('ftyp', brand), box('moov', 'trak', codec)]), picture = Buffer.alloc(size - begin.length - 8);
  for (let i = 0; i < picture.length; i++) picture[i] = i * seed % 251;
  return new Uint8Array(Buffer.concat([begin, box('mdat', picture)]));
}
const JPEG = Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 2, 208, 5, 0]), Buffer.alloc(30)]);
const nameOf = data => createHash('sha256').update(data).digest('hex').slice(0, 10);
const sendPart = (env, cookie, data, n, name = nameOf(data), body = data.subarray(n * PART, (n + 1) * PART)) =>
  ask(env, `/api/film-part?film=${name}&part=${n}`, {method: 'POST', body, headers: {'Content-Length': String(body.length), Cookie: cookie}});
function premiere(env, cookie, data, change = {}) {
  const all = new FormData(), given = {film: nameOf(data), size: data.length, seconds: 56.03, ...change};
  for (const key of ['film', 'size', 'seconds']) all.set(key, String(given[key]));
  if (change.cover !== null) all.set('cover', new Blob([change.cover ?? JPEG]), 'cover.jpg');
  return post(env, '/api/film', all, cookie);
}
async function screen(env, cookie, data) {
  for (let n = 0; n * PART < data.length; n++) assert.equal((await sendPart(env, cookie, data, n)).status, 200);
  const answer = await premiere(env, cookie, data);
  assert.equal(answer.status, 200);
  return (await answer.json()).film;
}

test('a film that some could not see is not taken', () => {
  check(movie());
  // A box may say its length with more digits, or that it goes on to the end.
  const long = box('mdat', [0, 0, 0, 0, 0, 0, 0, 20, 1, 2, 3, 4]), open = box('mdat', [1, 2, 3]), begin = movie(7, {size: 100}).subarray(0, 28);
  long.writeUInt32BE(1);
  open.writeUInt32BE(0);
  for (const end of [long, open]) check(new Uint8Array(Buffer.concat([begin, end])));
  for (const [film, words] of [
    [movie(7, {brand: 'qt  '}), 'MP4'], [PNG(960, 540), 'MP4'], [new Uint8Array(3), 'MP4'], [movie(7, {codec: 'hvc1'}), 'H.264'],
    [movie().subarray(0, 2 * PART), '不完整'], [new Uint8Array(begin), '不完整'], [new Uint8Array(PARTS * PART + 1), '50 MB'],
  ]) assert.throws(() => check(film), e => e.message.includes(words) || assert.fail(`${e.message} | ${words}`));
});

test('a film is shown once all of its parts have arrived', async () => {
  const env = world(), cookie = await enter(env), film = movie();
  const now = async () => (await (await ask(env, '/api/film', {headers: {Cookie: cookie}})).json()).film;
  const there = async data => (await env.APPS.list({prefix: `film/${nameOf(data)}/`})).keys.length;
  assert.equal(await now(), null);
  for (const path of ['/film/inkstand.mp4', '/film/cover.jpg']) assert.equal((await ask(env, path)).status, 404);
  assert.equal((await sendPart(env, 'none', film, 0)).status, 401);
  assert.equal((await premiere(env, 'none', film)).status, 401);
  for (const n of [0, 2]) assert.equal((await sendPart(env, cookie, film, n)).status, 200);
  assert.equal((await premiere(env, cookie, film)).status, 409, 'the second part is missing');
  assert.equal(await now(), null);
  assert.equal((await sendPart(env, cookie, film, 1, nameOf(film), film.subarray(0, 10))).status, 200);
  assert.equal((await premiere(env, cookie, film)).status, 409, 'the second part is too short');
  for (const [n, name, body] of [[0, '../x'], [0, 'ABCDEF0123'], [PARTS, undefined, film.subarray(0, 9)], [0, undefined, film.subarray(0, 0)]])
    assert.equal((await sendPart(env, cookie, film, n, name, body)).status, 400, `${n} ${name}`);
  assert.equal((await sendPart(env, cookie, film, 0, undefined, film)).status, 413);
  for (const wrong of [{size: 0}, {size: 'x'}, {seconds: 'NaN'}, {size: PART * PARTS + 1}, {cover: PNG(1280, 720)}])
    assert.equal((await premiere(env, cookie, film, wrong)).status, 400, JSON.stringify(wrong));
  const shown = await screen(env, cookie, film);
  assert.deepEqual([shown.name, shown.size, shown.seconds, shown.cover], [nameOf(film), film.length, 56.03, true]);
  assert.deepEqual(await now(), shown);
  assert.deepEqual(new Uint8Array(await (await ask(env, '/film/inkstand.mp4')).arrayBuffer()), film);
  const cover = await ask(env, '/film/cover.jpg');
  assert.deepEqual([cover.headers.get('Content-Type'), Buffer.from(await cover.arrayBuffer())], ['image/jpeg', JPEG]);
  // Without a picture the film is shown all the same.
  assert.equal((await (await premiere(env, cookie, film, {cover: null})).json()).film.cover, false);
  assert.deepEqual([(await ask(env, '/film/cover.jpg')).status, (await ask(env, '/film/inkstand.mp4')).status], [404, 200]);
  // The one before stays for whoever still sees it; older and unfinished ones do not.
  const [second, third, never] = [movie(3), movie(5, {size: 100}), movie(9)];
  await sendPart(env, cookie, never, 0);
  await screen(env, cookie, second);
  assert.deepEqual([await there(film), await there(second), await there(never)], [4, 4, 0]);
  await screen(env, cookie, third);
  await premiere(env, cookie, third);
  assert.deepEqual([await there(film), await there(second), await there(third)], [0, 4, 2]);
  assert.deepEqual(new Uint8Array(await (await ask(env, '/film/inkstand.mp4')).arrayBuffer()), third);
});

test('a film is played piece by piece', async () => {
  assert.deepEqual([range(null, 10), range('bytes=0-1', 10), range('bytes=4-', 10), range('bytes=-3', 10), range('bytes=8-99', 10)],
    [null, [0, 1], [4, 9], [7, 9], [8, 9]]);
  assert.deepEqual([range('bytes=10-', 10), range('bytes=5-2', 10), range('bytes=0-1,3-4', 10), range('bytes=-', 10)], [false, false, null, null]);
  const env = world(), data = movie(), end = data.length - 1, path = '/film/inkstand.mp4', tag = `"${nameOf(data)}"`;
  await screen(env, await enter(env), data);
  const get = (Range, more = {}) => ask(env, path, {headers: {...Range && {Range}, ...more}});
  const whole = await get();
  const said = ['Content-Type', 'Accept-Ranges', 'Content-Length', 'ETag'].map(name => whole.headers.get(name));
  assert.deepEqual([whole.status, ...said], [200, 'video/mp4', 'bytes', String(data.length), tag]);
  assert.deepEqual(new Uint8Array(await whole.arrayBuffer()), data);
  for (const [asked, from, to] of [
    ['0-1', 0, 1], ['0-', 0, end], [`${PART - 5}-${PART + 5}`, PART - 5, PART + 5], [`${PART}-${2 * PART - 1}`, PART, 2 * PART - 1],
    ['-700', end - 699, end], [`${end}-`, end, end], [`5-${2 * PART + 3}`, 5, 2 * PART + 3],
  ]) {
    const part = await get(`bytes=${asked}`);
    assert.deepEqual([part.status, part.headers.get('Content-Range')], [206, `bytes ${from}-${to}/${data.length}`]);
    assert.deepEqual(new Uint8Array(await part.arrayBuffer()), data.slice(from, to + 1), asked);
  }
  assert.equal((await get(`bytes=${end + 1}-`)).status, 416);
  assert.equal((await get('bytes=0-1', {'If-Range': '"another"'})).status, 200);
  assert.equal((await get('bytes=0-1', {'If-Range': tag})).status, 206);
  assert.equal((await get(null, {'If-None-Match': `W/${tag}`})).status, 304);
  const head = await ask(env, path, {method: 'HEAD', headers: {Range: 'bytes=0-99'}});
  assert.deepEqual([head.status, head.headers.get('Content-Length'), await head.text()], [206, '100', '']);
  assert.equal((await ask(env, '/film/another.mp4')).status, 404);
  // Better an error than a film that seems to end there.
  await env.APPS.delete(`film/${nameOf(data)}/001`);
  await assert.rejects(async () => (await get()).arrayBuffer());
});
