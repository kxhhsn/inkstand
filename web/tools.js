'use strict';
// What the assistant can do besides talking: built-in functions by category,
// services of others (MCP), and the user's own addresses. Every one of them
// can be used freely, only with the consent of the user, or not at all.

const abilities = {
  weather: {name: '天气', symbol: 'CloudSun', tone: 'green', page: 'weather', about: '实况与未来 10 天预报'},
  music: {name: '音乐', symbol: 'Music4', tone: 'orange', page: 'music', about: '点歌与播放控制'},
  memory: {name: '记忆', symbol: 'BrainCircuit', tone: '', page: 'memory', about: '记住的事与以前的对话'},
  quotes: {name: '行情', symbol: 'ChartNoAxesCombined', tone: 'blue', page: 'quotes', about: '股票、基金、外汇、贵金属与加密货币'},
  device: {name: '屏幕与设备', symbol: 'Tablet', tone: 'teal', page: 'screens', about: '页面、按键、音量、日期与数据来源'},
  apps: {name: '应用', symbol: 'Apps', tone: '', page: 'apps', about: '已安装的应用提供的功能'},
};
const permissions = [['run', '直接执行'], ['ask', '先问我'], ['off', '停用']];
const permissionSelect = (value, label, act, more) =>
  `<select data-change="${act}" ${more} aria-label="${esc(label)}的权限">${options(permissions, value)}</select>`;
const kindOf = changes => changes ? '操作' : '查询';
let endpoints = null, mcp = null, toolInfo = null, openService = '';
let trying = null;
/** What the assistant has done with its tools, and what is shown of that. */
let calls = null, callsSeen = -1, callKind = '', allCalls = false, openCalls = new Set();
const ends = {done: ['on', '成功'], failed: ['bad', '失败'], asked: ['wait', '等您同意'], unsure: ['wait', '不确定']};
const outer = {name: 'MCP 与 HTTP', symbol: 'Plug'};
const kindOfCall = c => abilities[c.group] ? c.group : 'more';
/** The time of a call, with the day unless that is today. */
function callTime(at, exact) {
  const d = new Date(at * 1000), day = d.toDateString() === new Date().toDateString() ? {} : {month: 'numeric', day: 'numeric'};
  return d.toLocaleString('zh-CN', {...day, hour: '2-digit', minute: '2-digit', ...(exact ? {second: '2-digit'} : {}), hourCycle: 'h23'});
}
/** When a tool was used last, beside its name. */
function lastCall(group, title) {
  const last = calls?.find(c => c.group === group && c.title === title);
  if (!last) return '';
  const word = last.end === 'done' ? '' : ' ' + ends[last.end][1];
  return `<span class="last ${last.end === 'failed' ? 'bad' : ''}">上次 ${callTime(last.at)}${word}</span>`;
}

pages.tools = {
  title: '工具', subtitle: '模型可调用的功能与外部扩展',
  draw: () => `<div class="layout even" id="abilities"></div>
    <div class="layout even">
      ${card('MCP 服务', '<div id="services"></div>',
    {name: 'Plug', side: button(icon('Plus') + '添加', 'service-new'), hint: '通过 Model Context Protocol 接入第三方工具'})}
      ${card('HTTP 接口', '<div id="endpoints"></div>',
    {name: 'Webhook', side: button(icon('Plus') + '添加', 'endpoint-new'), hint: '将 REST 接口注册为工具，适用于没有 MCP 服务的设备或系统'})}
    </div>
    <div id="calls"></div>`,
  enter() { endpoints = mcp = toolInfo = calls = null; callsSeen = -1; allCalls = false; openCalls.clear(); this.load(); loadSources(); },
  async load() {
    const [a, b, c] = await Promise.allSettled([get('/api/endpoints'), get('/api/mcp'), get('/api/tools')]);
    if (a.value) endpoints = a.value.items;
    if (b.value) mcp = b.value; else mcp = {services: [], problem: b.reason?.message};
    if (c.value) toolInfo = c.value;
    if (current === 'tools') drawPage();
  },
  update() {
    const block = id => this.category(id);
    // Both columns are about equally high in this order.
    if (toolInfo) put('#abilities', `<div class="stack">${block('weather')}${block('quotes')}${block('memory')}</div>
      <div class="stack">${block('music')}${block('device')}
      ${toolInfo.tools.some(t => t.group === 'apps') ? block('apps') : ''}</div>`);
    if (endpoints) this.endpoints();
    this.list();
    if (callsSeen !== state.calls) this.loadCalls();
    if (calls) this.calls();
  },
  async loadCalls() {
    callsSeen = state.calls;
    calls = (await get('/api/calls').catch(() => null))?.calls || calls;
    if (current === 'tools') drawPage();
  },
  /** What the assistant has done lately. Each row opens for the details. */
  calls() {
    const found = calls.filter(c => !callKind || kindOfCall(c) === callKind), shown = allCalls ? found : found.slice(0, 5);
    const row = c => {
      const [tone, word] = ends[c.end], about = c.about ? ` · ${esc(c.about)}` : '';
      const took = c.end === 'asked' ? '' : c.ms < 100 ? '&lt;0.1 秒' : seconds(c.ms);
      return `<li><details class="call" ${openCalls.has(c.id) ? 'open' : ''}><summary data-act="call-open" data-id="${c.id}">
          <time>${callTime(c.at, true)}</time><span class="row-icon">${icon((abilities[c.group] || outer).symbol)}</span>
          <span class="grow"><strong>${esc(c.title)}${about}</strong><small>${esc(c.came)}</small></span>
          <span class="end"><span class="badge ${tone}">${word}</span><small>${took}</small></span></summary>
        <dl><dt>参数</dt><dd>${esc(JSON.stringify(c.arguments))}</dd><dt>返回</dt><dd>${esc(c.result)}</dd></dl></details></li>`;
    };
    const kinds = [['', '全部'], ...Object.entries(abilities).map(([id, a]) => [id, a.name]), ['more', outer.name]];
    const side = `<span class="line"><select data-change="call-kind" aria-label="工具类别">${options(kinds, callKind)}</select>
      ${button('清空', 'calls-clear', calls.length ? '' : 'disabled')}</span>`;
    const more = found.length > 5 ? button(allCalls ? '只显示最近 5 次' : `显示全部 ${found.length} 次`, 'calls-all', '', 'link') : '';
    put('#calls', card('调用情况', (found.length ? `<ul class="rows calls">${shown.map(row).join('')}</ul>`
      : empty(callKind ? '这类工具还没有被调用。' : '助手使用工具后，会显示在这里。')) + (more ? `<div class="line">${more}</div>` : ''),
    {name: 'Activity', hint: '助手最近调用的工具，点击一行查看详情。最多 100 次，仅保存在内存中，退出程序后清除', side}));
  },
  /** One category of built-in functions, and where its data comes from. */
  category(id) {
    const a = abilities[id], tools = toolInfo.tools.filter(t => t.group === id), of = t => state.config.permissions[t.name] || t.usual;
    const row = t => `<li><span class="grow"><strong>${esc(t.title)}</strong><small>${t.example ? `例如${esc(t.example)}` : ''}</small></span>
      ${lastCall(id, t.title)}
      ${permissionSelect(of(t), t.title, 'permission', `data-tool="${t.name}"`)}</li>`;
    const field = (label, kind) => `<label class="field"><span>${label}</span>${sourceSelect(kind)}</label>`;
    const data = {
      weather: () => field('数据源', 'weather'),
      quotes: () => field('股票与基金', 'shares') + field('外汇与贵金属', 'rates') + field('加密货币', 'coins'),
    }[id];
    const unused = id === 'memory' && !state.config.memory_enabled ? '<p class="note">记忆未启用，这些功能暂不提供给模型。</p>' : '';
    return card(a.name, `<ul class="rows">${tools.map(row).join('')}</ul>${unused}` + (data ? `<div class="adjust">${data()}</div>` : ''),
      {name: a.symbol, tone: a.tone, hint: a.about, side: `<span class="line">${button('管理', 'go', `data-to="${a.page}"`, 'link')}
        <input type="checkbox" role="switch" data-change="ability" value="${id}" ${tools.some(t => of(t) !== 'off') ? 'checked' : ''}
          aria-label="允许模型使用${a.name}"></span>`});
  },
  endpoints() {
    const row = (e, i) => {
      const n = `data-i="${i}"`, about = [kindOf(e.changes), e.description].filter(Boolean).join(' · ');
      return `<li><span class="grow"><strong>${esc(e.name)}</strong><small>${esc(about)}</small></span>${lastCall('http', e.name)}
        ${permissionSelect(e.permission, e.name, 'endpoint-permission', n)}
        <span class="source-tools">${button('测试', 'endpoint-run', n)}${small('Pencil', '编辑', 'endpoint-edit', n)}
          ${small('Trash2', '删除', 'endpoint-delete', n)}</span></li>`;
    };
    put('#endpoints', endpoints.length ? `<ul class="rows">${endpoints.map(row).join('')}</ul>`
      : empty('未添加。例如接入 Home Assistant 的传感器接口后，可直接询问室内温度。'));
  },
  /** The services of others, one of them with its tools. */
  list() {
    if (!mcp) return;
    if (mcp.problem) return put('#services', `<p class="note bad">${esc(mcp.problem)}</p>`);
    const row = s => {
      const open = openService === s.id, id = `data-id="${esc(s.id)}"`, on = s.tools.filter(t => t.permission !== 'off').length;
      const about = [s.place, s.tools.length ? `已启用 ${on} / ${s.tools.length} 个工具` : ''].filter(Boolean).join(' · ');
      return `<li class="source"><span class="grow"><strong>${esc(s.name)}</strong>
          <small class="${s.failed ? 'bad' : ''}">${esc(s.failed ? s.status : about)}</small></span>
        <span class="source-tools">${button(open ? '收起' : '工具', 'service-open', id)}${small('RefreshCw', '重新读取工具', 'service-load', id)}
          ${s.program ? '' : small('Pencil', '编辑', 'service-edit', id)}${small('Trash2', '删除', 'service-delete', id)}</span>
        <input type="checkbox" role="switch" data-change="service-on" value="${esc(s.id)}" ${s.enabled ? 'checked' : ''}
          aria-label="启用${esc(s.name)}">
        ${open ? `<div class="tool-list">${s.tools.map(t => this.tool(s, t)).join('') || empty('该服务没有提供工具。')}</div>` : ''}</li>`;
    };
    const cut = mcp.services.filter(s => s.enabled).flatMap(s => s.tools).filter(t => t.permission !== 'off' && !t.used).length;
    put('#services', (mcp.services.length ? `<ul class="rows">${mcp.services.map(row).join('')}</ul>`
      : empty('未添加。支持服务地址、启动命令，以及服务商提供的 JSON 配置。')) +
      (cut ? `<p class="note bad">启用的工具超出上限，有 ${cut} 个未提供给模型。请停用不需要的工具，最多 ${mcp.limit} 个。</p>` : ''));
  },
  tool(s, t) {
    const which = `data-id="${esc(s.id)}" data-tool="${esc(t.name)}"`;
    return `<div class="tool"><span class="grow"><strong>${esc(t.name)}</strong><small>${esc(t.description)}</small></span>${lastCall('mcp', t.name)}
      <select data-change="tool-kind" ${which} aria-label="${esc(t.name)}的类型">
        ${options([['false', '查询'], ['true', '操作']], String(t.changes))}</select>
      ${permissionSelect(t.permission, t.name, 'tool-permission', which)}</div>`;
  },
};

// ----------------------------------------------------------- own addresses

/** The names of what is to be filled in: {{city:城市名}}. */
const places = text => [...new Set([...String(text).matchAll(/\{\{\s*([A-Za-z_]\w{0,31})\s*(?::([^{}]*))?\}\}/g)].map(m => m[1]))];
const blanksOf = text => places(text).filter(name => name !== 'query');
const tryField = name => `<label class="field"><span>测试参数 ${esc(name)}</span><input data-try="${esc(name)}"></label>`;
const triedValues = () => Object.fromEntries($$('[data-try]').map(i => [i.dataset.try, i.value]));

function endpointForm(e) {
  trying = {item: e, result: undefined};
  const field = (label, name, more, help = '', kind = '') => `<label class="field ${kind}"><span>${label}</span>
    <input name="${name}" value="${esc(e[name])}" ${more}>${help ? `<small>${help}</small>` : ''}</label>`;
  const kept = e.secret_set ? '已保存，留空则不变' : '';
  openDialog(e.id ? '编辑 HTTP 接口' : '添加 HTTP 接口', `<form class="stack" data-submit="endpoint-save" data-input="endpoint-typed">
    ${field('名称', 'name', 'maxlength="80" required placeholder="例如：客厅温度"')}
    <div class="line top-align"><label class="field"><span>方法</span>
        <select name="method">${options([['GET', 'GET'], ['POST', 'POST']], e.method || 'GET')}</select></label>
      ${field('接口地址', 'url', 'required spellcheck="false" placeholder="http://192.168.1.20:8123/api/states/sensor.t"', '', 'grow')}</div>
    <label class="field" id="body-field" ${e.method === 'POST' ? '' : 'hidden'}><span>请求体（JSON）</span>
      <textarea name="body" rows="3" spellcheck="false" placeholder='{"entity_id": "light.living_room"}'>${esc(e.body)}</textarea></label>
    <p class="note">可变参数写作 <code>{{city:城市名}}</code>，由模型根据提问填写；<code>{{query}}</code> 代表完整提问。</p>
    <details ${e.header || e.secret_set ? 'open' : ''}><summary>身份验证</summary><div class="line top-align">
      ${field('请求头', 'header', 'placeholder="Authorization" spellcheck="false"')}
      <label class="field grow"><span>密钥</span>
        <input name="secret" class="secret" spellcheck="false" placeholder="${kept}" autocomplete="off"></label></div></details>
    <div id="try-values">${blanksOf(e.url + e.body).map(tryField).join('')}</div>
    <div class="line">${button(icon('Play') + '发送请求', 'endpoint-try')}<span class="note">查看返回数据，并点选需要播报的字段</span></div>
    <div id="try-result"></div><input type="hidden" name="path" value="${esc(e.path)}">
    ${field('播报模板', 'template', 'placeholder="{name}是 {value}" maxlength="500"',
    '<code>{value}</code> 代表所选字段的值。未选择字段时，由模型概括返回内容。')}
    ${field('功能说明', 'description', 'maxlength="300" placeholder="供模型判断何时调用，例如：查询客厅温湿度"')}
    <div class="columns"><label class="field"><span>类型</span><select name="changes">
        ${options([['false', '查询，只读取数据'], ['true', '操作，会改变状态']], String(!!e.changes))}</select></label>
      <label class="field"><span>权限</span><select name="permission">${options(permissions, e.permission || 'run')}</select></label></div>
    <footer class="line"><span class="grow"></span><button class="primary">保存</button></footer></form>`);
  drawTry();
}
function readForm() {
  const f = $('#dialog form').elements, item = {id: trying.item.id || '', changes: f.changes.value === 'true'};
  const names = ['name', 'method', 'url', 'body', 'path', 'template', 'description', 'permission', 'header', 'secret'];
  for (const name of names) item[name] = f[name].value.trim();
  return item;
}
/** The answer as a tree in which a value can be clicked. */
function tree(value, path, chosen, second = null) {
  if (value === null || typeof value !== 'object') {
    const text = String(value), id = path.join('.'), mark = id === chosen ? 'chosen' : id === second ? 'second' : '';
    return `<button type="button" class="leaf ${mark}" data-act="endpoint-pick" data-path="${esc(id)}">
      ${esc(text.length > 120 ? text.slice(0, 120) + '…' : text)}</button>`;
  }
  const entries = Object.entries(value), name = k => esc(Array.isArray(value) ? `第 ${+k + 1} 项` : k);
  const row = ([k, v]) => `<li><span class="name">${name(k)}</span> ${tree(v, [...path, k], chosen, second)}</li>`;
  return `<ul>${entries.slice(0, 60).map(row).join('')}${entries.length > 60 ? '<li>…</li>' : ''}</ul>`;
}
const spoken = sentence => `<p class="note">播报内容：<strong>${esc(sentence)}</strong></p>`;
function drawTry() {
  const el = $('#try-result');
  if (!el) return;
  const path = $('#dialog form').elements.path.value;
  if (trying.result === undefined) { el.innerHTML = path ? `<p class="note">当前字段：<code>${esc(path)}</code></p>` : ''; return; }
  el.innerHTML = `<div class="answer">${tree(trying.result, [], path)}</div>
    ${trying.sentence != null ? spoken(trying.sentence) : path ? '' : '<p class="note">未选择字段，由模型读取完整结果后回答。</p>'}
    ${path ? button('清除字段', 'endpoint-pick', 'data-path=""') : ''}`;
}
async function tryEndpoint(item, given) {
  const {result, sentence} = await post('/api/endpoints/test', {item, text: given.query || '测试', arguments: given});
  Object.assign(trying, {result, sentence});
}
/** Change the own addresses or the services of others, and draw them. */
const changeEndpoints = async change => { endpoints = (await post('/api/endpoints', change)).items; pages.tools.endpoints(); };
const changeServices = async change => { mcp = await post('/api/mcp', change); pages.tools.list(); };
const serviceOf = el => mcp.services.find(s => s.id === el.dataset.id);

Object.assign(acts, {
  ability(el) {
    const tools = toolInfo.tools.filter(t => t.group === el.value).map(t => [t.name, el.checked ? t.usual : 'off']);
    return save({permissions: Object.fromEntries(tools)}, el.checked ? '已启用' : '已停用');
  },
  permission: el => save({permissions: {[el.dataset.tool]: el.value}}),
  'call-kind': el => { callKind = el.value; pages.tools.calls(); },
  'calls-all': () => { allCalls = !allCalls; pages.tools.calls(); },
  // The browser opens it. This only remembers it for the next drawing.
  'call-open': el => { const id = +el.dataset.id; if (!openCalls.delete(id)) openCalls.add(id); },
  async 'calls-clear'() { calls = (await post('/api/calls', {})).calls; openCalls.clear(); pages.tools.update(); },

  'endpoint-new': () => endpointForm({method: 'GET', body: ''}),
  'endpoint-edit': el => endpointForm(endpoints[+el.dataset.i]),
  'endpoint-permission': el => changeEndpoints({operation: 'save', item: {...endpoints[+el.dataset.i], permission: el.value}}),
  'endpoint-typed'(form, event) {
    const f = form.elements, posts = f.method.value === 'POST';
    $('#body-field').hidden = !posts;
    // Whatever changes something should be asked for, unless the user finds that needless.
    if (event.target === f.method) f.changes.value = String(posts);
    if ([f.method, f.changes].includes(event.target)) f.permission.value = f.changes.value === 'true' ? 'ask' : 'run';
    if (!['url', 'body', 'method'].includes(event.target.name)) return;
    const known = triedValues();
    $('#try-values').innerHTML = blanksOf(f.url.value + (posts ? f.body.value : '')).map(tryField).join('');
    for (const i of $$('[data-try]')) i.value = known[i.dataset.try] || '';
  },
  'endpoint-try': el => busy(el, async () => { await tryEndpoint(readForm(), triedValues()); drawTry(); }, '查询中…'),
  'endpoint-pick'(el) {
    const {path, template, name} = $('#dialog form').elements;
    path.value = el.dataset.path;
    if (path.value && !template.value) template.value = '{name}是 {value}';
    let value = trying.result;
    for (const part of path.value ? path.value.split('.') : []) value = value?.[part];
    const sentence = () => (template.value || '{value}').replaceAll('{name}', name.value).replaceAll('{value}', value);
    trying.sentence = value !== null && typeof value !== 'object' ? sentence() : null;
    drawTry();
  },
  'endpoint-save': form => busy($('.primary', form), async () => {
    await changeEndpoints({operation: 'save', item: readForm()});
    closeDialog(); toast('已保存');
  }),
  'endpoint-run': el => busy(el, async () => {
    const e = endpoints[+el.dataset.i], blanks = blanksOf(e.url + e.body), given = blanks.length ? await askFor('填写测试参数', blanks, '测试') : {};
    if (!given) return;
    trying = {item: e};
    await tryEndpoint(e, given);
    openDialog(e.name, `<div class="answer">${tree(trying.result, [], e.path)}</div>
      ${trying.sentence != null ? spoken(trying.sentence) : '<p class="note">由模型读取结果后回答。</p>'}`);
    for (const leaf of $$('#dialog .leaf')) leaf.disabled = true;
  }, '查询中…'),
  async 'endpoint-delete'(el) {
    const e = endpoints[+el.dataset.i];
    if (await ask(`删除接口“${e.name}”？`, '', '删除', true)) return changeEndpoints({operation: 'delete', id: e.id});
  },

  'service-new'() {
    const examples = [['DeepWiki', 'https://mcp.deepwiki.com/mcp'], ['Microsoft Learn', 'https://learn.microsoft.com/api/mcp']];
    const hint = ['粘贴服务商提供的内容，例如：', 'https://mcp.example.com/mcp?key=…', 'npx -y @modelcontextprotocol/server-everything',
      '{&quot;mcpServers&quot;: { … }}'].join('&#10;');
    openDialog('添加 MCP 服务', `<form class="stack" data-submit="service-add">
      <label class="field"><span>服务地址、启动命令或 JSON 配置</span>
        <textarea name="text" rows="6" required spellcheck="false" placeholder="${hint}"></textarea></label>
      <div class="columns"><label class="field"><span>名称（可选）</span><input name="name" maxlength="48"></label>
        <label class="field"><span>密钥（可选）</span><input name="key" class="secret" spellcheck="false" autocomplete="off"></label></div>
      <div class="chips"><span class="note">免密钥示例</span>
        ${examples.map(([name, url]) => button(name, 'service-example', `data-name="${name}" data-url="${url}"`)).join('')}</div>
      <p class="note">启动命令会在本机运行第三方程序，请仅添加可信来源。${isLocal ? '' : '从其他设备访问时只能添加服务地址。'}</p>
      <footer class="line"><span class="grow"></span><button class="primary">添加</button></footer></form>`);
  },
  'service-example': el => { const f = $('#dialog form').elements; f.text.value = el.dataset.url; f.name.value = el.dataset.name; },
  'service-add': form => busy($('.primary', form), async () => {
    const {text, name, key} = form.elements, before = new Set(mcp.services?.map(s => s.id));
    mcp = await post('/api/mcp', {operation: 'add', text: text.value, name: name.value, key: key.value});
    closeDialog();
    const added = mcp.services.filter(s => !before.has(s.id)), failed = added.find(s => s.failed);
    openService = added[0]?.id || '';
    pages.tools.list();
    toast(failed ? `已添加，但还不能用：${failed.status}` : `已添加，可以使用 ${added.reduce((n, s) => n + s.tools.length, 0)} 个工具`, !!failed);
  }, '正在连接并读取工具…'),
  'service-open': el => { openService = openService === el.dataset.id ? '' : el.dataset.id; pages.tools.list(); },
  'service-load': el => busy(el, async () => {
    await changeServices({operation: 'load', id: el.dataset.id});
    const s = serviceOf(el);
    toast(s?.status || '', s?.failed);
  }, '读取中…'),
  'service-edit'(el) {
    const s = serviceOf(el), kept = s.keys?.length ? '已保存，留空则不变' : '';
    openDialog('编辑 MCP 服务', `<form class="stack" data-submit="service-save" data-id="${esc(s.id)}">
      <label class="field"><span>名称</span><input name="name" value="${esc(s.name)}" maxlength="48" required></label>
      <label class="field"><span>服务地址</span><input name="url" placeholder="${esc(s.place)}（留空则不变）" spellcheck="false"></label>
      <label class="field"><span>密钥</span><input name="key" class="secret" spellcheck="false" placeholder="${kept}" autocomplete="off"></label>
      ${kept ? '<label class="check"><input type="checkbox" name="clear">删除已保存的密钥</label>' : ''}
      <footer class="line"><span class="grow"></span><button class="primary">保存</button></footer></form>`);
  },
  'service-save': form => busy($('.primary', form), async () => {
    const {name, url, key, clear} = form.elements, {id} = form.dataset;
    await changeServices({operation: 'edit', id, name: name.value, url: url.value, key: key.value, clear_key: !!clear?.checked});
    closeDialog(); toast('已保存');
  }, '正在连接…'),
  'service-on': el => changeServices({operation: 'enable', id: el.value, on: el.checked}),
  'tool-kind': el => changeServices({operation: 'choose', id: el.dataset.id, tool: el.dataset.tool, changes: el.value === 'true'}),
  'tool-permission': el => changeServices({operation: 'choose', id: el.dataset.id, tool: el.dataset.tool, permission: el.value}),
  async 'service-delete'(el) {
    const s = serviceOf(el);
    if (await ask(`删除服务“${s.name}”？`, '', '删除', true)) return changeServices({operation: 'delete', id: s.id});
  },
});
