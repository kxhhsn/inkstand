// The part of the website that is a program: the applications, the packages and the firmware, the admin page's requests and the film.
// Everything else is a file that build.py has put into dist, and is sent by Cloudflare without asking here.
import SAFE from './headers.json' with {type: 'json'};
import {collect} from './collect.js';
import {download, fill, release} from './files.js';
import {enter, isReady, knows, leave} from './login.js';
import {current, film, receive, show} from './film.js';
import {PART} from './mp4.js';
import {PANELS, Problem, refuse} from './package.js';
import {stock} from './shelf.js';
import {ROOM, file, index, list, move, publish} from './store.js';

const json = (value, status = 200, headers = {}) => Response.json(value, {status, headers: {...SAFE, 'Cache-Control': 'no-store', ...headers}});

/** What the admin page may know. */
const shown = ({rev, apps, hidden}) => ({rev, apps, hidden});

async function upload(request, env) {
  if (Number(request.headers.get('Content-Length') ?? Infinity) > ROOM) refuse('文件太大，安装包不能超过 25 MB。', 413);
  const form = await request.formData(), given = {rev: Number(form.get('rev')), id: form.get('id') ?? undefined, pictures: {}};
  const bytes = async name => form.get(name)?.size ? new Uint8Array(await form.get(name).arrayBuffer()) : null;
  given.archive = await bytes('archive');
  for (const panel of Object.keys(PANELS)) {
    const picture = await bytes(`picture-${panel}`);
    if (picture) given.pictures[panel] = picture;
  }
  return shown(await publish(env, given));
}

/** A part of a film comes as it is: the Worker has little time, and taking a form apart costs some of it. */
async function part(request, env) {
  if (Number(request.headers.get('Content-Length') ?? Infinity) > PART) refuse('短片没有传对，请重新选择文件。', 413);
  const {searchParams: about} = new URL(request.url);
  await receive(env, about.get('film'), Number(about.get('part')), await request.arrayBuffer());
  return {};
}

async function premiere(request, env) {
  const form = await request.formData(), [size, seconds] = ['size', 'seconds'].map(name => Number(form.get(name)));
  const cover = form.has('cover') ? new Uint8Array(await new Response(form.get('cover')).arrayBuffer()) : null;
  return {film: await show(env, {name: form.get('film'), size, seconds, cover})};
}

async function api(request, env, path) {
  // Another website cannot speak for the user: the cookie stays with this one, and so does whoever asks.
  if (request.method === 'POST' && request.headers.get('Origin') !== new URL(request.url).origin) refuse('请从管理页操作。', 403);
  const order = `${request.method} ${path}`;
  if (order === 'POST /api/login') return json({}, 200, {'Set-Cookie': await enter(request, env, (await request.json()).password)});
  if (order === 'POST /api/logout') return json({}, 200, {'Set-Cookie': leave(request)});
  if (!await knows(request, env)) return json({error: '请先登录。', ready: isReady(env), hint: env.PREVIEW_HINT}, 401);
  if (order === 'GET /api/apps') return json(shown(await list(env)));
  if (order === 'POST /api/apps') return json(await upload(request, env));
  if (order === 'POST /api/move') return json(shown(await move(env, await request.json())));
  if (order === 'GET /api/film') return json({film: await current(env)});
  if (order === 'POST /api/film-part') return json(await part(request, env));
  if (order === 'POST /api/film') return json(await premiere(request, env));
  return refuse('没有这个功能。', 404);
}

/** Cloudflare adds the headers of dist/_headers only to files that it sends without asking here. */
function dressed(response, more = {}) {
  const all = new Response(response.body, response);
  for (const [name, value] of Object.entries({...SAFE, ...more})) all.headers.set(name, value);
  return all;
}

/** Pages that are files with empty places. What belongs there is in the storage. */
const PAGES = {
  '/': async (page, env) => fill(page, await release(env)), '/download/': async (page, env) => fill(page, await release(env)),
  '/apps/': async (page, env) => stock(page, await list(env)),
};
async function filled(path, request, env) {
  // A conditional request would get the page as it was.
  const page = dressed(await env.ASSETS.fetch(new Request(request.url)), {'Cache-Control': 'public, max-age=60'}), {headers} = page;
  if (!page.ok) return page;
  ['ETag', 'Content-Length'].forEach(name => headers.delete(name));
  return new Response(await PAGES[path](await page.text(), env), {headers});
}

/** Nobody sends a password over a connection that others can read. Only a preview has no other. */
function secure(request, env) {
  const url = new URL(request.url);
  if (url.protocol === 'https:' || env.PREVIEW_HINT) return null;
  url.protocol = 'https:';
  return ['GET', 'HEAD'].includes(request.method) ? Response.redirect(url, 301) : refuse('请用 https:// 开头的网址打开这一页。', 403);
}

async function answer(request, env) {
  const elsewhere = secure(request, env), {pathname: path} = new URL(request.url);
  if (elsewhere) return elsewhere;
  if (path.startsWith('/api/')) return api(request, env, path);
  if (!['GET', 'HEAD'].includes(request.method)) return new Response(null, {status: 405, headers: {Allow: 'GET, HEAD'}});
  if (path === '/apps/apps.json') {
    const headers = {...SAFE, 'Content-Type': 'application/json', 'Cache-Control': 'public, max-age=60', 'Access-Control-Allow-Origin': '*'};
    return new Response(index(await list(env)), {headers});
  }
  if (path in PAGES) return filled(path, request, env);
  const found = path.startsWith('/film/') ? await film(request, env) : path.startsWith('/apps/') ? await file(request, env, path.slice(6))
    : await download(request, env, path);
  return found ?? dressed(await env.ASSETS.fetch(request));
}

export default {
  async fetch(request, env) {
    try {
      return await answer(request, env);
    } catch (e) {
      if (!(e instanceof Problem)) console.error(e);
      return e instanceof Problem ? json({error: e.message}, e.status ?? 400) : json({error: '网站出错了，请稍后再试。'}, 500);
    }
  },
  /** Every few minutes, see `triggers` in wrangler.jsonc. */
  async scheduled(event, env) {
    for (const news of await collect(env)) console.log(news);
  },
};
