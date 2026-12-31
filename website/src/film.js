// The film of the start page. The user sends it from the admin page, and it is kept in Workers KV in parts: Safari and the iPhone only play a
// film that they can ask for piece by piece, KV only gives out whole values, and the Worker has too little time for a large file at once.
import SAFE from './headers.json' with {type: 'json'};
import {PART, PARTS} from './mp4.js';
import {picture, refuse} from './package.js';
import {day} from './store.js';

const NOW = 'film', COVER = 1024 * 1024;
const place = (name, what) => `film/${name}/${typeof what === 'number' ? String(what).padStart(3, '0') : what}`;

/**
 * The film that everybody sees, null if there is none. `name` is the beginning of its checksum, `before` that of the last one, and `cover`
 * says whether there is a picture for the time before it plays.
 */
export const current = env => env.APPS.get(NOW, {type: 'json', cacheTtl: 30});

/** Keep one part of a film. Nobody sees it yet. */
export async function receive(env, name, number, data) {
  const fits = /^[0-9a-f]{10}$/.test(name) && Number.isInteger(number) && number >= 0 && number < PARTS;
  if (!fits || !data.byteLength || data.byteLength > PART) refuse('短片没有传对，请重新选择文件。');
  await env.APPS.put(place(name, number), data, {metadata: {size: data.byteLength}});
}

/** Show a film from now on. All of its parts have to be there, but not every browser can take the picture. */
export async function show(env, {name, size, seconds, cover}, time = Date.now()) {
  const count = Math.ceil(size / PART);
  if (!(count > 0 && count <= PARTS && seconds > 0)) refuse('短片没有传对，请重新选择文件。');
  if (cover && (picture(cover)?.type !== 'jpeg' || cover.length > COVER)) refuse('短片的封面没有传对，请重新选择文件。');
  const sizes = await Promise.all(Array.from({length: count}, async (_, number) => {
    const {value, metadata} = await env.APPS.getWithMetadata(place(name, number), {type: 'stream'});
    await value?.cancel();
    return value && metadata.size;
  }));
  if (sizes.some((length, number) => length !== Math.min(PART, size - number * PART))) refuse('短片没有传完整，请再试一次。', 409);
  const last = await current(env), before = last?.name === name ? last.before : last?.name;
  const film = {name, size, seconds, published: day(time), cover: !!cover, before};
  if (cover) await env.APPS.put(place(name, 'cover'), cover.slice().buffer);
  await env.APPS.put(NOW, JSON.stringify(film));
  // For a minute some still see the one before. What is older, or was never finished, can go.
  const {keys} = await env.APPS.list({prefix: 'film/'});
  const late = keys.map(key => key.name).filter(key => ![name, before].includes(key.split('/')[1]));
  await Promise.all(late.map(key => env.APPS.delete(key)));
  return film;
}

/** `bytes=…` as first and last place; null for all of it, false if there is no such part. */
export function range(header, size) {
  const [, from, to] = header?.match(/^bytes=(\d*)-(\d*)$/) ?? [];
  if (from === undefined || from === '' && to === '') return null;
  const first = from === '' ? Math.max(0, size - to) : Number(from), last = from === '' || to === '' ? size - 1 : Math.min(Number(to), size - 1);
  return first <= last && first < size ? [first, last] : false;
}

/** The parts from the first to the last byte, one after the other, as fast as the visitor takes them. */
function pieces(env, {name, size}, first, last) {
  const total = last - first + 1;
  // On Cloudflare only this kind of stream tells the browser how long it is.
  const {readable, writable} = globalThis.FixedLengthStream ? new FixedLengthStream(total) : new TransformStream();
  const send = async () => {
    for (let n = Math.floor(first / PART); n * PART <= last; n++) {
      const body = await env.APPS.get(place(name, n), {type: 'stream'});
      const [from, to] = [Math.max(first - n * PART, 0), Math.min(last - n * PART + 1, PART)];
      const whole = from === 0 && (to === PART || last === size - 1);
      const piece = whole ? body : new Response((await new Response(body).arrayBuffer()).slice(from, to)).body;
      await piece.pipeTo(writable, {preventClose: true});
    }
    await writable.close();
  };
  // Whoever closes the page does not want the rest. If a part is missing, the browser has to notice that the answer ends too early.
  send().catch(e => writable.abort(e).catch(() => {}));
  return readable;
}

/** What visitors ask for: the film or the picture that is there before it plays. */
export async function film(request, env) {
  const {pathname: path} = new URL(request.url), found = await current(env);
  if (!found || path !== '/film/inkstand.mp4' && !(path === '/film/cover.jpg' && found.cover)) return null;
  // The address stays the same with another film, so that the start page can be a plain file.
  const {name, size} = found, tag = `"${name}"`, headers = {...SAFE, ETag: tag, 'Cache-Control': 'public, max-age=60'};
  if (request.headers.get('If-None-Match')?.includes(tag)) return new Response(null, {status: 304, headers});
  if (path.endsWith('.jpg')) {
    headers['Content-Type'] = 'image/jpeg';
    return new Response(await env.APPS.get(place(name, 'cover'), {type: 'stream'}), {headers});
  }
  Object.assign(headers, {'Content-Type': 'video/mp4', 'Accept-Ranges': 'bytes'});
  // Of another film nobody wants the rest.
  const wanted = [null, tag].includes(request.headers.get('If-Range')) ? range(request.headers.get('Range'), size) : null;
  if (wanted === false) return new Response(null, {status: 416, headers: {...headers, 'Content-Range': `bytes */${size}`}});
  const [first, last] = wanted ?? [0, size - 1], status = wanted ? 206 : 200, length = {'Content-Length': String(last - first + 1)};
  if (wanted) headers['Content-Range'] = `bytes ${first}-${last}/${size}`;
  if (request.method === 'HEAD') return new Response(null, {status, headers: {...headers, ...length}});
  return new Response(pieces(env, found, first, last), {status, headers: globalThis.FixedLengthStream ? headers : {...headers, ...length}});
}
