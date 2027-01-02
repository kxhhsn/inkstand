// The applications in R2: the list under one name, every file under its own.
import {send} from './files.js';
import {LARGEST, PANELS, entry, inspect, newer, picture, refuse, sha256} from './package.js';

const LIST = 'apps/list.json', FILE = 'apps/', PICTURE = 2 * 1024 * 1024, DAY = 86_400_000;

/** The date in China, where the visitors are. */
export const day = time => new Date(time + 8 * 3_600_000).toISOString().slice(0, 10);

/**
 * `apps` is what everybody sees, as in apps.json of scripts/publish_apps.py; the website adds `pictures` and `published`. `hidden` was taken
 * down. `old` are files nobody needs any more, with the time since when. `rev` counts the changes.
 */
export async function list(env) {
  const found = await env.FILES.get(LIST);
  return {rev: 0, apps: [], hidden: [], old: [], ...found ? await found.json() : await moved(env)};
}

const put = (env, name, type, data) => env.FILES.put(FILE + name, data, {httpMetadata: {contentType: type}});

/** Until January 2027 they were in Workers KV. What is there comes along when somebody asks for the first time. */
async function moved(env) {
  const before = await env.APPS.get('list', 'json');
  if (!before) return null;
  for (const name of [...before.apps, ...before.hidden].flatMap(names)) {
    const {value, metadata} = await env.APPS.getWithMetadata(`file/${name}`, {type: 'arrayBuffer'});
    if (value) await put(env, name, metadata?.type ?? 'application/zip', value);
  }
  const now = {...before, old: []};
  await env.FILES.put(LIST, JSON.stringify(now));
  return now;
}

/** What the program reads. Applications that are signed one day keep their `signature` here. */
export const index = ({apps}) => JSON.stringify({apps});

/** Two pages may be open at once. Then nothing is changed, instead of losing something. */
async function current(env, rev) {
  const now = await list(env);
  if (now.rev !== rev) refuse('列表刚在别处改过，请重新打开这一页。', 409);
  return now;
}

const names = row => [row.file, ...Object.values(row.pictures ?? {})];

/** Write the list, and take away files that have not been in it for a day. */
async function save(env, before, after, time) {
  const used = new Set([...after.apps, ...after.hidden].flatMap(names)), known = new Set(before.old.map(({name}) => name));
  const dropped = [...before.apps, ...before.hidden].flatMap(names).filter(name => !known.has(name));
  const old = [...before.old, ...dropped.map(name => ({name, since: time}))].filter(({name}) => !used.has(name));
  const late = old.filter(({since}) => time - since > DAY);
  const next = {rev: before.rev + 1, apps: after.apps, hidden: after.hidden, old: old.filter(one => !late.includes(one))};
  await env.FILES.put(LIST, JSON.stringify(next));
  if (late.length) await env.FILES.delete(late.map(({name}) => FILE + name));
  return next;
}

async function drawing(id, panel, data) {
  const {name, width, height} = PANELS[panel], found = picture(data);
  if (!found || data.length > PICTURE) refuse(`${name} 的图片须为 PNG、JPEG 或 WebP，不超过 2 MB。`);
  if (Math.abs(found.width * height - found.height * width) > found.width * 4) refuse(`${name} 的图片比例须为 ${width} × ${height}。`);
  return {name: `${id}-${panel}-${(await sha256(data)).slice(0, 10)}.${found.type}`, type: `image/${found.type}`, data};
}

/** Take in a version of an application, or only new pictures for one that is there: `pictures` by kind of screen. */
export async function publish(env, {rev, id, archive, pictures = {}}, time = Date.now()) {
  const before = await current(env, rev), files = [];
  let row;
  if (archive) {
    const {app, files: inside} = await inspect(archive);
    row = await entry(app, inside, archive);
    files.push({name: row.file, type: 'application/zip', data: archive});
  }
  id = row?.id ?? id;
  const old = [...before.apps, ...before.hidden].find(app => app.id === id);
  if (!row && !old) refuse('没有这个应用，请先选择安装包。');
  if (row && old && row.version === old.version && row.sha256 !== old.sha256)
    refuse(`${row.version} 已经发布过，内容却不一样。请提高 app.json 里的 version，再重新打包。`);
  if (row && old && newer(old.version, row.version)) refuse(`已经发布的是更新的 ${old.version}，不能换回 ${row.version}。`);
  const drawn = {...old?.pictures};
  for (const [panel, data] of Object.entries(pictures)) {
    if (!(panel in PANELS)) refuse('没有这种屏幕。');
    const file = await drawing(id, panel, data);
    files.push(file);
    drawn[panel] = file.name;
  }
  row = row && !(old && row.version === old.version) ? {...row, published: day(time)} : old;
  row = {...row, pictures: Object.fromEntries(Object.entries(drawn).filter(([panel]) => row.screens.includes(panel)))};
  // The list comes last, so that it never names a file that is not there.
  await Promise.all(files.map(({name, type, data}) => put(env, name, type, data)));
  const place = before.apps.findIndex(app => app.id === id);
  const apps = place < 0 ? [...before.apps, row] : before.apps.with(place, row);
  return save(env, before, {apps, hidden: before.hidden.filter(app => app.id !== id)}, time);
}

/** `hide` takes an application down, `show` brings it back, `remove` forgets one that was taken down. */
export async function move(env, {rev, id, to}, time = Date.now()) {
  const before = await current(env, rev), [from, into] = to === 'hide' ? ['apps', 'hidden'] : ['hidden', 'apps'];
  const row = before[from].find(app => app.id === id);
  if (!row) refuse('没有这个应用，请重新打开这一页。', 404);
  const after = {apps: before.apps, hidden: before.hidden, [from]: before[from].filter(app => app.id !== id)};
  if (to !== 'remove') after[into] = [...before[into], row];
  return save(env, before, after, time);
}

/** One of the files. Its name changes with its contents, so it may be kept for good. */
export async function file(request, env, name) {
  if (!/^[a-z0-9][a-z0-9.-]{0,90}\.(zip|png|jpeg|webp)$/.test(name)) return null;
  const headers = {'Cache-Control': 'public, max-age=31536000, immutable'};
  if (name.endsWith('.zip')) headers['Content-Disposition'] = `attachment; filename="${name}"`;
  return send(request, env, FILE + name, headers);
}

export const ROOM = LARGEST + 4 * PICTURE;
