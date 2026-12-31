// The admin page. A file is checked here first, an application by the same rules as in the Worker, so that mistakes show before anything is
// sent.
import '../https.js';
import {PART, check as checkFilm} from './mp4.js';
import {PANELS, inspect, newer, picture, read, sha256} from './package.js';

const $ = selector => document.querySelector(selector);
let now = {rev: 0, apps: [], hidden: []}, film = null;

/** `h('p', {className: 'small'}, 'text', other)`: everything that comes from an application stays text. */
function h(tag, about = {}, ...inside) {
  const element = Object.assign(document.createElement(tag), about);
  element.append(...inside.filter(part => part !== null && part !== undefined && part !== false));
  return element;
}

function say(text, bad = false) {
  const toast = $('#toast');
  Object.assign(toast, {textContent: text, className: bad ? 'on bad' : 'on'});
  clearTimeout(say.timer);
  say.timer = setTimeout(() => { toast.className = bad ? 'bad' : ''; }, bad ? 7000 : 3500);
}

async function ask(path, options = {}) {
  const response = await fetch(path, options).catch(() => null);
  if (!response) throw new Error('连不上网站，请检查网络。');
  const answer = await response.json().catch(() => ({}));
  if (response.status === 401 && path !== '/api/login') login(answer);
  if (!response.ok) throw Object.assign(new Error(answer.error ?? '网站出错了，请稍后再试。'), {status: response.status});
  return answer;
}

const post = (path, value, more) => ask(path, {method: 'POST', body: value instanceof FormData ? value : JSON.stringify(value), ...more});

/** Ask before something that others notice. */
function sure(text, yes) {
  const dialog = $('#ask');
  dialog.querySelector('p').textContent = text;
  dialog.querySelector('[value=yes]').textContent = yes;
  dialog.returnValue = '';
  dialog.showModal();
  return new Promise(done => dialog.addEventListener('close', () => done(dialog.returnValue === 'yes'), {once: true}));
}

/** Run something for a button, which cannot be pressed again meanwhile. */
async function during(button, work) {
  button.disabled = true;
  try {
    await work();
  } catch (e) {
    say(e.message, true);
  } finally {
    button.disabled = false;
  }
}

// ---------------------------------------------------------------- in and out

function login({ready = true, hint = ''}) {
  $('#desk').hidden = true;
  $('#login').hidden = false;
  $('#hint').textContent = hint || (ready ? '' : '还没有设置管理密码，请先按说明在 Cloudflare 里设置。');
  $('#password').focus();
}

async function enter() {
  try {
    draw(await ask('/api/apps'));
    drawFilm(await ask('/api/film'));
  } catch (e) {
    if (e.status !== 401) say(e.message, true);
  }
}

// ---------------------------------------------------------------- the lists

const button = (text, work, main = false) => {
  const made = h('button', {type: 'button', className: main ? 'btn main' : 'btn', textContent: text});
  made.addEventListener('click', () => during(made, work));
  return made;
};

const screens = app => app.screens.map(panel => PANELS[panel]?.name ?? panel).join('、');

function row(app, down) {
  const change = (to, text, yes) => async () => {
    if (yes && !await sure(text, yes)) return;
    draw(await post('/api/move', {rev: now.rev, id: app.id, to}));
    say({hide: `“${app.name}”已下架`, show: `“${app.name}”已重新上架`, remove: `“${app.name}”已删除`}[to]);
  };
  const without = app.screens.filter(panel => !app.pictures?.[panel]).map(panel => PANELS[panel].name);
  const facts = [`版本 ${app.version}`, screens(app), app.published, without.length && `${without.join('、')} 没有图片`].filter(Boolean).join(' · ');
  const actions = down
    ? [button('重新上架', change('show')), button('删除', change('remove', `删除“${app.name}”？安装包也会删除，不能恢复。`, '删除'))]
    : [button('换图片', () => pictures(app)),
      button('下架', change('hide', `下架“${app.name}”？网站和砚屏的“添加应用”里不再显示它，已经安装的不受影响。`, '下架'))];
  const about = h('div', {}, h('b', {textContent: app.name}), h('p', {className: 'small', textContent: facts}));
  return h('div', {className: 'item'}, h('img', {src: app.icon, alt: ''}), about, h('div', {className: 'row'}, ...actions));
}

function draw(list) {
  now = list;
  $('#login').hidden = true;
  $('#desk').hidden = false;
  $('#apps').replaceChildren(...list.apps.map(app => row(app, false)));
  if (!list.apps.length) $('#apps').append(h('p', {className: 'item small', textContent: '还没有应用。'}));
  $('#hidden').replaceChildren(...list.hidden.map(app => row(app, true)));
  $('#down').hidden = !list.hidden.length;
}

/** How long a film is and how large. */
function facts(seconds, size) {
  const all = Math.round(seconds), minutes = Math.floor(all / 60);
  return `${minutes ? `${minutes} 分 ` : ''}${all % 60} 秒 · ${(size / 1e6).toFixed(1)} MB`;
}

function drawFilm(answer) {
  film = answer.film;
  const choose = h('label', {className: 'btn', htmlFor: 'archive', textContent: film ? '换短片' : '上传短片'});
  const [title, more] = film ? ['正在使用', `${facts(film.seconds, film.size)} · ${film.published}`] : ['还没有短片', '上传以后，首页的“看短片”才能播放。'];
  const about = h('div', {}, h('b', {textContent: title}), h('p', {className: 'small', textContent: more}));
  // The address of the picture has to change with the film, or the browser shows the one it knows.
  const cover = film?.cover && h('img', {className: 'cover', src: `/film/cover.jpg?${film.name}`, alt: ''});
  $('#clip').replaceChildren(h('div', {className: 'item'}, cover, about, h('div', {className: 'row'}, choose)));
}

// ---------------------------------------------------------------- a new version

/** What is being sent. It ends when its place on the page is taken. */
let sending = new AbortController();

function clear() {
  sending.abort();
  $('#found').hidden = true;
  $('#found').replaceChildren();
  $('#archive').value = '';
}

/** Places for a picture of every kind of screens. The files that are chosen end up in `chosen`. */
function slots(app, chosen) {
  return h('div', {className: 'slots'}, ...app.screens.map(panel => {
    const {name, width, height} = PANELS[panel], there = app.pictures?.[panel], id = `picture-${panel}`;
    const shown = there ? h('img', {src: `/apps/${there}`, alt: ''}) : h('span', {className: 'small', textContent: '还没有图片'});
    const view = h('div', {className: 'scr'}, shown);
    const input = h('input', {type: 'file', accept: 'image/png,image/jpeg,image/webp', className: 'away', id});
    input.addEventListener('change', async () => {
      const file = input.files[0], found = file && picture(new Uint8Array(await file.arrayBuffer()));
      if (!file) return;
      const fits = found && Math.abs(found.width * height - found.height * width) <= found.width * 4;
      if (!fits) return say(`${name} 的图片比例须为 ${width} × ${height}`, true);
      chosen[panel] = file;
      view.replaceChildren(h('img', {src: URL.createObjectURL(file), alt: ''}));
    });
    return h('div', {className: 'slot'}, view, h('p', {className: 'small', textContent: `${name}，${width} × ${height}`}),
      h('label', {className: 'btn', htmlFor: id, textContent: there ? '换一张' : '选择图片'}), input);
  }));
}

function send(app, archive, chosen) {
  const form = new FormData();
  form.set('rev', now.rev);
  form.set('id', app.id);
  if (archive) form.set('archive', archive, 'app.zip');
  for (const [panel, file] of Object.entries(chosen)) form.set(`picture-${panel}`, file, file.name);
  return post('/api/apps', form);
}

function show(...parts) {
  const place = $('#found');
  place.className = '';
  place.replaceChildren(...parts);
  place.hidden = false;
  place.scrollIntoView({block: 'nearest', behavior: 'smooth'});
}

const head = (app, icon, text) => h('div', {className: 'about'}, h('img', {src: icon, alt: ''}),
  h('div', {}, h('h2', {textContent: app.name}), h('p', {textContent: text})));

function pictures(app) {
  const chosen = {}, save = button('保存图片', async () => {
    if (!Object.keys(chosen).length) return say('还没有选择图片', true);
    draw(await send(app, null, chosen));
    clear();
    say('图片已更新');
  }, true);
  show(head(app, app.icon, `版本 ${app.version}`), slots(app, chosen), h('div', {className: 'row'}, save, button('取消', clear)));
}

/** What whoever publishes it should know. */
function remarks(app, old) {
  const list = [['', '安装包完整，内容符合要求'], ['', `适配 ${Object.keys(app.screens).map(panel => PANELS[panel].name).join('、')}`]];
  if (app.network?.length) list.push(['mind', `会访问 ${app.network.join('、')}`]);
  else list.push(['', '不联网']);
  if (app.background) list.push(['mind', '没有人看时也继续运行']);
  if (app.uses?.length) list.push(['', `使用看板的${app.uses.map(use => ({weather: '天气', quotes: '行情', music: '音乐'})[use]).join('、')}数据`]);
  if (app.inkstand) list.push(['', `需要砚屏 ${app.inkstand} 或更高版本`]);
  if (old) list.push(['', `已经安装 ${old.version} 的人会看到更新提示`]);
  return h('ul', {className: 'checks'}, ...list.map(([className, textContent]) => h('li', {className, textContent})));
}

async function check(file) {
  show(h('p', {textContent: '正在检查…'}));
  const data = new Uint8Array(await file.arrayBuffer()), {app, files} = await inspect(data, true);
  const old = [...now.apps, ...now.hidden].find(({id}) => id === app.id), same = old?.version === app.version;
  if (same && await sha256(data) !== old.sha256)
    throw new Error(`${app.version} 已经发布过，内容却不一样。请提高 app.json 里的 version，再重新打包。`);
  if (old && newer(old.version, app.version)) throw new Error(`已经发布的是更新的 ${old.version}，不能换回 ${app.version}。`);
  const icon = files.has('icon.svg') ? 'icon.svg' : 'icon.png';
  const drawn = URL.createObjectURL(new Blob([await read(files, icon)], {type: icon.endsWith('svg') ? 'image/svg+xml' : 'image/png'}));
  const chosen = {}, shown = {...app, screens: Object.keys(app.screens), pictures: old?.pictures};
  const text = `${old && !same ? `${old.version} → ` : '版本 '}${app.version} · ${Math.max(1, Math.round(data.length / 1000))} KB`;
  const publish = button(old ? '发布更新' : '发布', async () => {
    draw(await send(app, data.length && new Blob([data]), chosen));
    clear();
    say(`“${app.name}” ${app.version} 已发布，一分钟内在所有地方生效`);
  }, true);
  show(head(app, drawn, text), app.description ? h('p', {textContent: app.description}) : null, remarks(app, same ? null : old), slots(shown, chosen),
    h('div', {className: 'row'}, publish, button('取消', clear)));
}

/** Wait for something that a film does. A browser that cannot play it says so, or says nothing. */
const until = (video, kind) => new Promise((done, failed) => {
  const no = () => failed(new Error('这个浏览器放不了这个短片，请重新导出，或换一个浏览器再试。'));
  video.addEventListener(kind, done, {once: true});
  video.addEventListener('error', no, {once: true});
  setTimeout(no, 10_000);
});

/** The picture that is there before the film plays: what it shows after a tenth of its time. Not every browser can take it from a file. */
async function still(address) {
  const video = h('video', {muted: true, playsInline: true, preload: 'auto', src: address});
  try {
    await until(video, 'loadeddata');
    const there = until(video, 'seeked');
    video.currentTime = video.duration / 10;
    await there;
    const canvas = h('canvas', {width: 1280, height: Math.round(1280 * video.videoHeight / video.videoWidth)});
    canvas.getContext('2d').drawImage(video, 0, 0, canvas.width, canvas.height);
    return await new Promise(done => canvas.toBlob(done, 'image/jpeg', .84));
  } catch {
    return null;
  }
}

/** The way to Cloudflare may be long: what fails is tried again before anybody is told. */
async function patiently(work, signal, left = 3) {
  try {
    return await work();
  } catch (e) {
    if (signal.aborted || left === 1 || e.status && e.status < 500) throw e;
    await new Promise(done => setTimeout(done, 1500));
    return patiently(work, signal, left - 1);
  }
}

async function watch(file) {
  const {signal} = sending;
  show(h('p', {textContent: '正在检查…'}));
  const data = new Uint8Array(await file.arrayBuffer());
  checkFilm(data);
  const name = (await sha256(data)).slice(0, 10), parts = Math.ceil(data.length / PART);
  if (name === film?.name && film.cover) throw new Error('首页现在用的就是这个短片。');
  const address = URL.createObjectURL(file), video = h('video', {controls: true, playsInline: true, preload: 'metadata', src: address});
  await until(video, 'loadedmetadata');
  const cover = await still(address);
  if (signal.aborted) return;
  if (cover) video.poster = URL.createObjectURL(cover);
  let sent = 0;
  const publish = button('发布短片', async () => {
    try {
      for (; sent < parts; sent++) {
        publish.textContent = `正在上传 ${Math.round(100 * sent / parts)}%`;
        const body = data.subarray(sent * PART, (sent + 1) * PART);
        await patiently(() => ask(`/api/film-part?film=${name}&part=${sent}`, {method: 'POST', body, signal}), signal);
      }
      const form = new FormData();
      Object.entries({film: name, size: data.length, seconds: video.duration}).forEach(([key, value]) => form.set(key, value));
      if (cover) form.set('cover', cover, 'cover.jpg');
      drawFilm(await post('/api/film', form, {signal}));
      clear();
      say('短片已发布，一分钟内在所有地方生效');
    } catch (e) {
      if (signal.aborted) return;
      // A part may have been lost on the way. Everything else goes on where it stopped.
      if (e.status === 409) sent = 0;
      publish.textContent = '继续上传';
      throw e;
    }
  }, true);
  const about = `${facts(video.duration, data.length)} · ${video.videoWidth} × ${video.videoHeight}`;
  const small = `访客点“看短片”后才播放。${cover ? `封面取自第 ${Math.round(video.duration) / 10} 秒的画面。` : '这个浏览器取不出封面，不影响播放。'}`;
  show(h('h2', {textContent: '首页的短片'}), h('p', {textContent: about}), video, h('p', {className: 'small', textContent: small}),
    h('div', {className: 'row'}, publish, button('取消', clear)));
}

async function take(file) {
  sending.abort();
  sending = new AbortController();
  const {signal} = sending, isFilm = /\.(mp4|m4v|mov)$/i.test(file.name) || file.type.startsWith('video/');
  try {
    await (isFilm ? watch(file) : check(file));
  } catch (e) {
    // Another file has taken its place.
    if (signal.aborted) return;
    show(h('h2', {textContent: '不能发布'}), h('p', {textContent: e.message}), h('div', {className: 'row'}, button('知道了', clear)));
    $('#found').className = 'bad';
    $('#archive').value = '';
  }
}

// ---------------------------------------------------------------- begin

$('#login').addEventListener('submit', event => {
  event.preventDefault();
  during(event.submitter, async () => {
    await post('/api/login', {password: $('#password').value});
    $('#password').value = '';
    // What was said about a wrong password is over.
    $('#toast').className = '';
    await enter();
  });
});
$('#leave').addEventListener('click', () => post('/api/logout', {}).then(() => { clear(); login({}); }, e => say(e.message, true)));
$('#archive').addEventListener('change', event => event.target.files[0] && take(event.target.files[0]));
const drop = $('#drop');
for (const kind of ['dragover', 'dragleave', 'drop']) {
  drop.addEventListener(kind, event => {
    event.preventDefault();
    drop.classList.toggle('over', kind === 'dragover');
    if (kind === 'drop' && event.dataTransfer.files[0]) take(event.dataTransfer.files[0]);
  });
}
enter();
