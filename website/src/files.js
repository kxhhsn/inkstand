// What can be downloaded: the packages of the program and the firmware of the screens. All of it lies in R2, the storage of Cloudflare for
// files of any size, where collect.js puts every new version.
import SAFE from './headers.json' with {type: 'json'};

const NOW = 'download/now.json';
export const SUMS = 'SHA256SUMS.txt', SIGNATURE = `${SUMS}.sig`;

/** Where a file of a version lies. */
export const place = (version, name) => `download/${version}/${name}`;

/**
 * The version that can be downloaded: `version`, `date`, its `files` as [name, bytes, checksum], and `kept`, all versions whose files are
 * there, the newest first. Null before the first one has arrived.
 */
export async function release(env) {
  const found = await env.FILES.get(NOW);
  return found ? found.json() : null;
}

export const announce = (env, now) => env.FILES.put(NOW, JSON.stringify(now), {httpMetadata: {contentType: 'application/json'}});

/** `bytes=…` as first and last place; null for all of it, false if there is no such part. */
export function range(header, size) {
  const [, from, to] = header?.match(/^bytes=(\d*)-(\d*)$/) ?? [];
  if (from === undefined || from === '' && to === '') return null;
  const first = from === '' ? Math.max(0, size - to) : Number(from), last = from === '' || to === '' ? size - 1 : Math.min(Number(to), size - 1);
  return first <= last && first < size ? [first, last] : false;
}

// Cloudflare tells the length of what it sends by itself, others have to be told.
const sized = (headers, length) => globalThis.FixedLengthStream ? headers : {...headers, 'Content-Length': String(length)};

/** Something from the storage, or the part of it that was asked for, so that a download can go on where it has stopped. */
export async function send(request, env, key, more = {}) {
  const {headers: asked, method} = request, found = method === 'HEAD' ? await env.FILES.head(key) : await env.FILES.get(key);
  if (!found) return null;
  const tag = found.httpEtag, type = found.httpMetadata?.contentType ?? 'application/octet-stream';
  const headers = {...SAFE, 'Content-Type': type, 'Accept-Ranges': 'bytes', ETag: tag, ...more}, unused = () => found.body?.cancel();
  if (asked.get('If-None-Match')?.includes(tag)) {
    await unused();
    return new Response(null, {status: 304, headers});
  }
  // Of another file with the same name nobody wants the rest.
  const wanted = [null, tag].includes(asked.get('If-Range')) ? range(asked.get('Range'), found.size) : null;
  if (wanted === false) {
    await unused();
    return new Response(null, {status: 416, headers: {...headers, 'Content-Range': `bytes */${found.size}`}});
  }
  const [first, last] = wanted ?? [0, found.size - 1], length = last - first + 1, status = wanted ? 206 : 200;
  if (wanted) headers['Content-Range'] = `bytes ${first}-${last}/${found.size}`;
  if (method === 'HEAD') return new Response(null, {status, headers: {...headers, 'Content-Length': String(length)}});
  if (!wanted) return new Response(found.body, {status, headers: sized(headers, length)});
  await unused();
  const part = await env.FILES.get(key, {range: {offset: first, length}});
  return part && new Response(part.body, {status, headers: sized(headers, length)});
}

const FOREVER = {'Cache-Control': 'public, max-age=31536000, immutable'}, SHORT = {'Cache-Control': 'public, max-age=60'};

/** What stands below /download/ and /firmware/. */
export async function download(request, env, path) {
  const [, folder, name] = path.match(/^\/(download|firmware)\/([\w.+-]{1,120})$/) ?? [];
  if (!name || name.startsWith('.')) return null;
  if (folder === 'firmware') return send(request, env, `firmware/${name}`, name.endsWith('.bin') ? FOREVER : SHORT);
  const now = await release(env);
  if (!now) return null;
  // Somebody may still have the page of an older version. Files without a version in their names are those of the newest.
  const named = now.kept.find(version => name.includes(`-${version}-`) || name.includes(`_${version}_`));
  return send(request, env, place(named ?? now.version, name), named ? FOREVER : SHORT);
}

const size = bytes => `${(bytes / 1e6).toFixed(1)} MB`;
const LATER = '<p class="none">文件正在准备，请过几分钟再来。</p>';

/** Put the version and its files into a page. build.py leaves these places free, and marks the parts that need files. */
export function fill(page, now) {
  if (!now) return page.replace(/<!--files-->[^]*?<!--\/files-->/g, LATER).replaceAll(' @version@', '').replaceAll('@date@发布。', '');
  const files = new Map(now.files.map(([name, bytes]) => [name, bytes])), [year, month, day] = now.date.split('-').map(Number);
  const sums = () => now.files.map(([name, , checksum]) => `<div><dt>${name}</dt><dd>${checksum}</dd></div>`).join('\n');
  return page.replaceAll('@version@', now.version).replaceAll('@date@', `${year} 年 ${month} 月 ${day} 日`).replaceAll('@sums@', sums)
    .replace(/@size ([^@]+)@/g, (_, name) => files.has(name) ? size(files.get(name)) : '');
}
