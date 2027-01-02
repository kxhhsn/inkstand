// What Cloudflare provides, imitated for the preview and the tests on this computer: the files of the website, Workers KV and R2.
import {createHash} from 'node:crypto';
import {existsSync, mkdirSync, openAsBlob, readFileSync, readdirSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {dirname, extname, join, normalize} from 'node:path';

const TYPES = {
  '.html': 'text/html; charset=utf-8', '.css': 'text/css; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.json': 'application/json',
  '.txt': 'text/plain; charset=utf-8', '.xml': 'application/xml', '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg',
  '.ico': 'image/x-icon', '.woff': 'font/woff', '.sh': 'application/x-sh', '.zip': 'application/zip', '.gz': 'application/gzip',
};
const isFile = path => existsSync(path) && statSync(path).isFile();

/** The rules of dist/_headers: a path that may end with *, and the lines below it. */
function rules(folder) {
  const found = [];
  if (!isFile(join(folder, '_headers'))) return found;
  for (const line of readFileSync(join(folder, '_headers'), 'utf8').split('\n')) {
    if (/^\S/.test(line)) found.push([line.trim(), []]);
    else if (line.trim()) found.at(-1)[1].push(line.trim().match(/^([^:]+): *(.*)$/).slice(1));
  }
  return found;
}

/** Workers static assets with `auto-trailing-slash` and `404-page`. Like the real ones they know no `Range`. */
export function assets(folder) {
  const all = rules(folder), fits = (rule, path) => rule.endsWith('*') ? path.startsWith(rule.slice(0, -1)) : rule === path;
  const away = to => new Response(null, {status: 307, headers: {Location: to}});
  return {
    async fetch(what, init) {
      const request = new Request(what, init), path = decodeURIComponent(new URL(request.url).pathname), at = join(folder, normalize(path));
      if (path.endsWith('/index.html')) return away(path.slice(0, -10));
      if (path.endsWith('.html') && isFile(at)) return away(path.slice(0, -5));
      if (!path.endsWith('/') && !isFile(at) && isFile(join(at, 'index.html'))) return away(`${path}/`);
      let [file, status] = [[path.endsWith('/') ? join(at, 'index.html') : at, `${at}.html`].find(isFile), 200];
      if (!file || path.startsWith('/_')) [file, status] = [join(folder, '404.html'), 404];
      const {size, mtimeMs} = statSync(file), tag = `"${createHash('sha1').update(`${file} ${size} ${mtimeMs}`).digest('hex')}"`;
      const headers = new Headers({'Content-Type': TYPES[extname(file)] ?? 'application/octet-stream', ETag: tag});
      headers.set('Cache-Control', 'public, max-age=0, must-revalidate');
      for (const [rule, lines] of all) if (fits(rule, path)) lines.forEach(([name, value]) => headers.set(name, value));
      if (request.headers.get('If-None-Match') === tag) return new Response(null, {status: 304, headers});
      headers.set('Content-Length', String(size));
      return new Response(request.method === 'HEAD' ? null : (await openAsBlob(file)).stream(), {status, headers});
    },
  };
}

/** One namespace of Workers KV, kept in a folder if there is one. */
export function kv(folder) {
  const memory = new Map(), place = key => join(folder, encodeURIComponent(key));
  const load = key => {
    if (!folder) return memory.get(key);
    return isFile(place(key)) ? {data: readFileSync(place(key)), metadata: JSON.parse(readFileSync(`${place(key)}.about`, 'utf8'))} : undefined;
  };
  const as = ({data}, options) => {
    const type = options?.type ?? options ?? 'text';
    if (type === 'arrayBuffer') return new Uint8Array(data).buffer;
    if (type === 'stream') return new Blob([data]).stream();
    return type === 'json' ? JSON.parse(data.toString()) : data.toString();
  };
  return {
    async get(key, options) { const found = load(key); return found ? as(found, options) : null; },
    async getWithMetadata(key, options) { return {value: await this.get(key, options), metadata: load(key)?.metadata ?? null}; },
    async put(key, value, {metadata = null} = {}) {
      const data = typeof value === 'string' ? Buffer.from(value) : Buffer.from(await new Response(value).arrayBuffer());
      if (data.length > 25 * 1024 * 1024) throw new Error('KV PUT failed: 413 Value length exceeds limit');
      if (!folder) return void memory.set(key, {data, metadata});
      mkdirSync(dirname(place(key)), {recursive: true});
      writeFileSync(place(key), data);
      writeFileSync(`${place(key)}.about`, JSON.stringify(metadata));
    },
    async list({prefix = ''} = {}) {
      const files = () => existsSync(folder) ? readdirSync(folder).filter(name => !name.endsWith('.about')).map(decodeURIComponent) : [];
      const names = (folder ? files() : [...memory.keys()]).filter(name => name.startsWith(prefix)).sort();
      return {keys: names.map(name => ({name, metadata: load(name).metadata})), list_complete: true};
    },
    async delete(key) {
      memory.delete(key);
      if (folder) [place(key), `${place(key)}.about`].forEach(path => rmSync(path, {force: true}));
    },
  };
}

/** A bucket of R2, kept in a folder if there is one. What is wrong is refused as there. */
export function r2(folder) {
  const memory = new Map(), place = key => join(folder, encodeURIComponent(key)), sha256 = data => createHash('sha256').update(data).digest('hex');
  const load = key => {
    if (!folder) return memory.get(key);
    return isFile(place(key)) ? {data: readFileSync(place(key)), ...JSON.parse(readFileSync(`${place(key)}.about`, 'utf8'))} : undefined;
  };
  const about = (key, {data, httpMetadata}) => ({key, size: data.length, httpEtag: `"${sha256(data).slice(0, 32)}"`, httpMetadata});
  return {
    async head(key) { const found = load(key); return found ? about(key, found) : null; },
    async get(key, {range} = {}) {
      const found = load(key);
      if (!found) return null;
      const data = range ? found.data.subarray(range.offset, range.offset + range.length) : found.data, whole = new Response(data);
      return {...about(key, found), body: whole.body, json: () => whole.json(), text: () => whole.text(), arrayBuffer: () => whole.arrayBuffer()};
    },
    async put(key, value, {httpMetadata = {}, sha256: wanted} = {}) {
      const data = typeof value === 'string' ? Buffer.from(value) : Buffer.from(await new Response(value).arrayBuffer());
      if (wanted && wanted !== sha256(data)) throw new Error('put: The SHA-256 checksum you specified did not match what we received. (10037)');
      if (!folder) return void memory.set(key, {data, httpMetadata});
      mkdirSync(folder, {recursive: true});
      writeFileSync(place(key), data);
      writeFileSync(`${place(key)}.about`, JSON.stringify({httpMetadata}));
    },
    async list({prefix = ''} = {}) {
      const files = () => existsSync(folder) ? readdirSync(folder).filter(name => !name.endsWith('.about')).map(decodeURIComponent) : [];
      const keys = (folder ? files() : [...memory.keys()]).filter(name => name.startsWith(prefix)).sort();
      return {objects: keys.map(key => about(key, load(key))), truncated: false};
    },
    async delete(keys) {
      for (const key of [keys].flat()) {
        memory.delete(key);
        if (folder) [place(key), `${place(key)}.about`].forEach(path => rmSync(path, {force: true}));
      }
    },
  };
}
