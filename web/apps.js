'use strict';
// Applications: which are used and in which order, how to get more of them,
// and what belongs to each of them.

/** Built-in ones that have settings of their own. */
const ownPages = {assets: 'quotes', weather: 'weather', music: 'music'};
/** What can be installed, once it was read, or why that did not work. */
let offers = null, offersError = '';
/** What the program knows about the application that is shown. */
let details = null, detailsOf = '';

const appOf = id => state.apps.find(app => app.id === id);
const appImage = (id, stamp) => `/api/apps/${encodeURIComponent(id)}/icon?v=${encodeURIComponent(stamp ?? appOf(id)?.stamp ?? '')}`;
const appIcon = (id, kind = 'icon') => `<img class="${kind}" src="${appImage(id)}" alt="" draggable="false">`;

const usedApps = () => state.apps.filter(app => app.on);
/** Those that were installed and are made for a kind of screens, as [card or page, name]. */
const installedApps = panel => usedApps().filter(app => !app.own && suits(app, panel)).map(app => ['app:' + app.id, app.name]);
const newerOffer = id => offers?.find(offer => offer.id === id && offer.newer);
const size = bytes => bytes < 1024 ? `${bytes} B` : bytes < 2 ** 20 ? `${Math.round(bytes / 1024)} KB` : `${(bytes / 2 ** 20).toFixed(1)} MB`;
const manage = (operation, id, more = {}) => post('/api/apps', {operation, id, ...more});

/** Send a file as it is. */
async function sendFile(path, data) {
  const response = await fetch(path, {method: 'POST', headers: {'Content-Type': 'application/octet-stream'}, body: data});
  const result = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(result.error || (response.status === 413 ? '文件超过 64 MB。' : '上传没有成功。'));
  return result;
}
async function loadOffers(again = false) {
  try { offers = (await get('/api/apps/store' + (again ? '?again' : ''))).apps; offersError = ''; }
  catch (error) { offersError = error.message; }
  if (['apps', 'app', 'store'].includes(current)) drawPage();
}

// ------------------------------------------------------------- all of them

pages.apps = {
  title: '应用', subtitle: '屏幕上能打开的所有内容，点击应用进入设置',
  actions: () => button(icon('Plus') + '添加应用', 'go', 'data-to="store"', 'primary'),
  draw: () => '<div id="apps"></div><p class="note">拖动可以调整顺序，屏幕上“应用”页的顺序与这里相同。</p>',
  enter() { if (!offers) loadOffers(); },
  update() {
    const about = app => app.trouble || unfit(app) ? `<span class="bad">${esc(app.trouble || unfit(app))}</span>`
      : esc(app.own ? this.now(app) || app.about : app.about);
    const mark = app => newerOffer(app.id) ? '<span class="badge on">可更新</span>'
      : `<small>${app.own ? '内置' : app.draft ? '开发中' : esc(app.version)}</small>`;
    put('#apps', `<div class="apps">${state.apps.map((app, i) => `<div class="card app ${app.on ? '' : 'off'}" data-carry="app" data-i="${i}">
      ${grip('app-grip-' + app.id)}<button class="open" data-act="app-open" data-id="${esc(app.id)}" data-key="app-${esc(app.id)}">
        ${appIcon(app.id, 'app-icon')}<span class="grow"><strong>${esc(app.name)}${app.own ? '' : panelBadges(app)}</strong>
          <small>${about(app)}</small></span></button>
      ${mark(app)}<input type="checkbox" role="switch" data-change="app-on" value="${esc(app.id)}" ${app.on ? 'checked' : ''}
        aria-label="启用${esc(app.name)}">${icon('ChevronRight')}</div>`).join('')}</div>`);
  },
  /** What a built-in one is about at the moment. */
  now({id}) {
    const c = state.config;
    if (id === 'weather') return c.cities.slice(0, 3).join('、');
    if (id === 'assets') return c.quotes.slice(0, 3).map(q => q.name).join('、');
    return '';
  },
};
carriers.app = {
  // Most of a card is the button that opens it.
  controls: 'input',
  begin(h) {
    h.apps = [...h.from.parentElement.children];
    h.boxes = h.apps.map(el => el.getBoundingClientRect());
    h.at = h.to = +h.from.dataset.i;
    h.top = scrollY;
    h.from.classList.add('lifted');
  },
  over(h, x, y) {
    const own = h.boxes[h.at], [left, top] = [own.left + x, own.top + y];
    const far = h.boxes.map(box => Math.hypot(box.left - left, box.top - top));
    h.to = far.indexOf(Math.min(...far));
    // The others make room for it.
    h.apps.forEach((el, i) => {
      const place = h.boxes[i === h.at ? i : i > h.at && i <= h.to ? i - 1 : i < h.at && i >= h.to ? i + 1 : i];
      const [right, down] = i === h.at ? [x, y] : [place.left - h.boxes[i].left, place.top - h.boxes[i].top];
      el.style.transform = right || down ? `translate(${right}px, ${down}px)` : '';
    });
  },
  async drop(h, done) {
    if (done && h.to !== h.at && await arrangeApps(moved(state.apps, h.at, h.to))) return;
    h.from.classList.remove('lifted');
    for (const el of h.apps) el.style.transform = '';
    drawPage();
  },
  step(from, [right, down]) {
    const to = +from.dataset.i + right + down;
    if (to >= 0 && to < state.apps.length) arrangeApps(moved(state.apps, +from.dataset.i, to));
  },
};
const arrangeApps = (list, message = '') => save({apps: list.map(({id, on}) => ({id, on}))}, message);

// ------------------------------------------------------------- the store

/** The kind of screens whose applications are shown. */
let shelfShown = '';

pages.store = {
  parent: 'apps', title: '添加应用', subtitle: '选择屏幕，查看适配它的应用',
  actions: () => '<label class="file">从文件安装<input type="file" accept=".zip" data-change="app-file"></label>',
  draw: () => `<div class="shelves" id="store-panels" role="tablist" aria-label="屏幕"></div><div id="offers"></div>
    <p class="note">应用来自<a href="https://github.com/kxhhsn/inkstand/tree/main/apps" target="_blank" rel="noopener">砚屏在 GitHub 上的应用列表</a>。
      制作自己的应用请参阅<a href="https://github.com/kxhhsn/inkstand/blob/main/docs/apps.md" target="_blank" rel="noopener">开发文档</a>。</p>`,
  enter() { shelfShown = ''; loadOffers(); },
  update() {
    const shown = shelfShown || panelsInUse()[0], on = panel => offers.filter(offer => suits(offer, panel));
    const {name, also} = panelNamed(shown);
    put('#store-panels', panelShelves(state.panels.map(panel => panel.id), shown, 'store-panel',
      panel => !offers ? '' : on(panel).length ? `${on(panel).length} 个应用` : '暂无应用'));
    const hint = !panelsInUse().includes(shown) ? `您还没有添加 ${name}。可以先安装，添加屏幕后即可使用。` : also ? `${also}使用 ${name} 的应用。` : '';
    put('#offers', offersError ? `<section class="card"><p class="note bad">${esc(offersError)}</p>${button('重试', 'app-offers-again')}</section>`
      : !offers ? waiting : !on(shown).length ? `<section class="card">${empty(`暂时没有适配 ${name} 的应用。`)}</section>`
        : (hint ? `<p class="note">${hint}</p>` : '') + `<div class="apps">${on(shown).map(offer => this.offer(offer)).join('')}</div>`);
  },
  offer(offer) {
    const {needs, installed, newer} = offer, about = [offer.author, offer.version, size(offer.size)].filter(Boolean).join(' · ');
    const hosts = offer.network.length ? `<small>会访问 ${esc(offer.network.join('、'))}</small>` : '';
    const action = needs ? `<small class="bad">需要砚屏 ${esc(needs)}</small>` : installed && !newer ? '<span class="badge on">已安装</span>'
      : button(newer ? '更新' : '安装', 'app-install', `data-id="${esc(offer.id)}"`, 'primary');
    return `<div class="card app offer"><img class="app-icon" src="${esc(offer.icon)}" alt="">
      <span class="grow"><strong>${esc(offer.name)}${offer.screens.length > 1 ? panelBadges(offer) : ''}</strong><small>${esc(offer.about)}</small>
        <small>${esc(about)}</small>${hosts}</span>${action}</div>`;
  },
};

// ------------------------------------------------------------- one of them

pages.app = {
  parent: 'apps',
  get app() { return state && appOf(detailsOf); },
  get title() { return this.app?.name || '应用'; },
  get subtitle() { return this.app?.about || ''; },
  actions: () => button(icon('Tablet') + '在屏幕上打开', 'app-show'),
  draw: () => `<div class="layout"><div class="stack"><div id="app-trouble"></div><div id="app-settings"></div><div id="app-page"></div>
      <div id="app-files"></div></div>
    <div class="stack"><div id="app-places"></div><div id="app-about"></div></div></div>`,
  enter(id) {
    detailsOf = id;
    details = null;
    if (!offers) loadOffers();
    this.load();
  },
  leave() { details = null; },
  async load() {
    const id = detailsOf, app = state && appOf(id);
    // The page may be opened before the program has sent its state.
    if (!state) return setTimeout(() => this.load(), 100);
    if (!app) return void (location.hash = 'apps');
    $('#title').textContent = this.title;
    $('#subtitle').textContent = this.subtitle;
    document.title = `${this.title} · 砚屏`;
    if (!app.own) details = await get('/api/apps/' + encodeURIComponent(id)).catch(error => { toast(error.message, true); return null; });
    if (current === 'app' && detailsOf === id) drawPage(true);
  },
  update() {
    const {app} = this, d = details;
    if (!app) return void (state && (location.hash = 'apps'));
    put('#app-trouble', app.trouble ? `<section class="card alert"><div class="grow"><h2>应用已停止</h2><p>${esc(app.trouble)}</p></div>
      ${button('重新启动', 'app-restart')}</section>` : '');
    put('#app-settings', !d ? '' : d.settings.length ? card('设置', `<div class="settings">${d.settings.map(s => this.setting(s)).join('')}</div>`,
      {name: 'SlidersHorizontal', hint: '修改后立即生效'}) : d.page || d.uploads ? '' : card('设置', empty('这个应用没有需要设置的内容。'), {name: 'SlidersHorizontal'}));
    this.frame();
    this.files();
    this.places();
    this.about();
    // Some have nothing beside where they are shown.
    $('#page .layout').classList.toggle('single', app.own);
  },
  /** The page that the application brings itself. Whatever is drawn again, this one stays as somebody has left it. */
  frame() {
    const {app} = this, box = $('#app-page'), address = details?.page ? `/api/apps/${encodeURIComponent(app.id)}/page?v=${app.stamp}` : '';
    if (!details || box.dataset.shows === address) return;
    box.dataset.shows = address;
    box.innerHTML = address && `<section class="card"><iframe id="app-frame" title="${esc(app.name)}" sandbox="allow-scripts allow-downloads"
      src="${esc(address)}"></iframe></section>`;
  },
  setting({key, label, help, type, options: choices, min, max, step}) {
    const value = details.values[key], change = `data-change="app-setting" data-name="${esc(key)}" aria-label="${esc(label)}"`;
    const limit = (name, n) => n == null ? '' : ` ${name}="${n}"`;
    if (type === 'toggle') return toggle(esc(label), value, change, esc(help));
    const control = type === 'choice' ? `<select ${change}>${options(choices, value)}</select>`
      : type === 'number' ? `<input type="number" ${change} value="${value}"${limit('min', min)}${limit('max', max)} step="${step ?? 'any'}">`
        : type === 'secret' ? `<input class="secret" ${change} autocomplete="off" spellcheck="false"
            placeholder="${value.configured ? '已保存' : '未填写'}">`
          : `<input ${change} value="${esc(value)}" maxlength="2000">`;
    return setting(esc(label), control, esc(help));
  },
  files() {
    const u = details?.uploads;
    const row = f => `<li><span class="grow"><strong>${esc(f.name)}</strong><small>${size(f.size)}</small></span>
      ${small('Trash2', '删除', 'app-file-delete', `data-name="${esc(f.name)}"`)}</li>`;
    put('#app-files', !u ? '' : card(esc(u.label || '文件'), details.files.length ? `<ul class="rows long">${details.files.map(row).join('')}</ul>`
      : empty('还没有文件。'), {name: 'Folder', hint: esc(u.help),
      side: `<label class="file">${icon('Plus')}上传<input type="file" multiple accept="${esc(u.accept)}" data-change="app-upload"></label>`}));
  },
  places() {
    const {app} = this, kind = app.own ? app.id : 'app:' + app.id, mine = panelsInUse();
    const rows = mine.filter(panel => suits(app, panel)).map(panel => {
      const board = state.config.boards[panel], where = mine.length > 1 ? ` · ${panelName(panel)}` : '';
      const more = `data-kind="${esc(kind)}" data-panel="${panel}" ${app.on ? '' : 'disabled'}`;
      // The time stands on the start page anyway.
      return (app.id === 'clock' ? '' : toggle('放在首页' + where, board.home.some(tile => tile.type === kind), `data-change="app-home" ${more}`,
        app.own || app.cards.includes(panel) ? '在首页显示它的卡片' : '在首页放一个打开它的图标')) +
        (app.id === 'music' ? '' : toggle('待机时显示' + where, board.idle_page === kind, `data-change="app-idle" ${more}`,
          `无操作 ${board.idle_minutes} 分钟后自动打开，时间在<a href="#board">首页布局</a>中设置`));
    });
    put('#app-places', card('显示', `<div class="settings">${toggle('启用', app.on, `data-change="app-on" value="${esc(app.id)}"`,
      '停用后不在屏幕上出现，助手也不会使用它')}${rows.join('')}</div>${unfit(app) ? `<p class="note bad">${esc(unfit(app))}，因此不能放在首页。</p>` : ''}`,
    {name: 'Tablet'}));
  },
  about() {
    const {app} = this, d = details, newer = newerOffer(app.id);
    if (app.own || !d) return put('#app-about', '');
    const fact = (name, text) => text ? setting(name, `<span class="note">${text}</span>`) : '';
    const tools = d.tools.map(tool => esc(tool.example || tool.title)).join('<br>');
    put('#app-about', card('关于', `<div class="settings">
        ${setting(`版本 ${esc(app.version)}`, newer ? button(`更新到 ${esc(newer.version)}`, 'app-install', `data-id="${esc(app.id)}"`, 'primary')
        : app.draft ? '<span class="badge">开发中</span>' : '')}
        ${fact('作者', esc(app.author))}${fact('适配的屏幕', panelBadges(app))}
        ${fact('访问的网站', esc(d.network.join('、')))}${fact('可以对助手说', tools)}</div>
      <details class="more"><summary>运行记录</summary><pre id="app-log">${esc(d.lines.join('\n') || '没有记录。')}</pre></details>
      ${app.draft ? '' : `<div class="line">${button(icon('Trash2') + '删除应用', 'app-remove')}</div>`}`, {name: 'Database'}));
  },
};

/** Answers for the page that an application brings itself. */
const frameAnswers = {
  settings: () => details.values,
  save: values => manage('settings', detailsOf, {values}),
  files: () => details.files,
  read: async name => (await fetch(filePath(name))).arrayBuffer(),
  write: (name, data) => sendFile(filePath(name), data),
  remove: name => manage('delete_file', detailsOf, {name}),
  notify: text => toast(String(text).slice(0, 200)),
  height: height => { $('#app-frame').style.height = `${Math.min(Math.max(height, 40), 4000)}px`; },
};
const filePath = name => `/api/apps/${encodeURIComponent(detailsOf)}/files/${encodeURIComponent(name)}`;
addEventListener('message', async ({source, data}) => {
  const frame = $('#app-frame'), answer = frameAnswers[data?.what];
  if (!frame || source !== frame.contentWindow || !details || !Array.isArray(data.values) || !Object.hasOwn(frameAnswers, data.what)) return;
  const reply = {inkstand: data.inkstand};
  try {
    reply.result = await answer(...data.values);
    // What was changed has to be there when the page looks again.
    if (['save', 'write', 'remove'].includes(data.what)) await pages.app.load();
  } catch (error) { reply.error = error.message; }
  if (data.inkstand) source.postMessage(reply, '*');
});

const reloadApp = async (work, message) => { await work; await pages.app.load(); if (message) toast(message); };
Object.assign(acts, {
  'app-open': el => { location.hash = ownPages[el.dataset.id] || `app/${el.dataset.id}`; },
  'app-on': el => arrangeApps(state.apps.map(app => app.id === el.value ? {...app, on: el.checked} : app), el.checked ? '已启用' : '已停用'),
  'store-panel': el => { shelfShown = el.dataset.id; drawPage(); },
  'app-offers-again'() { offersError = ''; offers = null; drawPage(); return loadOffers(true); },
  'app-install': el => busy(el, async () => {
    const {id} = await manage('install', el.dataset.id);
    toast(`已安装“${offers.find(offer => offer.id === id).name}”`);
    await loadOffers();
    if (current === 'app') await pages.app.load();
  }, '安装中…'),
  async 'app-file'(el) {
    const [file] = el.files;
    el.value = '';
    if (!file) return;
    const {id} = await sendFile('/api/apps/install', file);
    toast('已安装');
    // The page needs to know about it before it can show it.
    for (let i = 0; i < 40 && !appOf(id); i++) await new Promise(done => setTimeout(done, 50));
    location.hash = `app/${id}`;
  },
  'app-show': async () => {
    const {app} = pages.app, action = app.own ? `open_${app.id}` : `app:${app.id}`;
    // On the main screen, or on another one that it was made for and that has pages of its own.
    const able = s => (s.main || s.show === 'own') && suits(app, panelOf(s));
    const screen = [...state.screens].sort((a, b) => b.main - a.main).find(able), other = screen && !screen.main;
    await post('/api/action', {action, screen: other ? screen.id : ''});
    toast(other ? `已在“${screenName(screen)}”上打开` : '已在主屏上打开');
  },
  'app-restart': () => reloadApp(manage('restart', detailsOf)),
  'app-setting'(el) {
    const value = el.type === 'checkbox' ? el.checked : el.type === 'number' ? el.valueAsNumber : el.value;
    // An empty field means that the secret stays as it is.
    if (el.matches('.secret') && !value) return;
    return reloadApp(manage('settings', detailsOf, {values: {[el.dataset.name]: value}}), '已保存').catch(refused);
  },
  async 'app-upload'(el) {
    const files = [...el.files];
    el.value = '';
    for (const [i, file] of files.entries()) {
      if (files.length > 1) toast(`正在上传 ${i + 1} / ${files.length}`);
      await sendFile(filePath(file.name), file);
    }
    await reloadApp(null, '已上传');
  },
  async 'app-file-delete'(el) {
    if (await ask(`删除“${el.dataset.name}”？`, '', '删除', true)) await reloadApp(manage('delete_file', detailsOf, {name: el.dataset.name}));
  },
  'app-home'(el) {
    const {kind, panel} = el.dataset, {home} = state.config.boards[panel], arrange = (home, text) => save({boards: {[panel]: {home}}}, text);
    if (el.checked) return arrange([...home, {type: kind}], home.length > 3 ? '已添加到首页的“更多”' : '已添加到首页');
    if (home.length === 1) { toast('首页至少保留一张卡片。', true); return drawPage(true); }
    return arrange(home.filter(tile => tile.type !== kind), '已从首页移除');
  },
  'app-idle': el => save({boards: {[el.dataset.panel]: {idle_page: el.checked ? el.dataset.kind : ''}}}),
  async 'app-remove'() {
    const {app} = pages.app, body = '<p>它会从屏幕上消失。</p><label class="check"><input type="checkbox" name="everything">同时删除它的设置、文件和记录</label>';
    const form = await question(`删除“${app.name}”？`, body, '删除', true);
    if (!form) return;
    const everything = form.elements.everything.checked;
    location.hash = 'apps';
    await manage('remove', app.id, {everything});
    toast('已删除');
  },
});
