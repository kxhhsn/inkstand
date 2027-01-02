// The website on this computer, before anything goes to Cloudflare:
//
//     python3 website/build.py && node website/preview.mjs [--packages FOLDER] [--port 8790] [--lan]
//
// The Worker is the real one; the storage is a folder (.preview) that has nothing to do with the real one. FOLDER holds all files of a release,
// with SHA256SUMS.txt; without it there is nothing to download. With --lan, phones in the same network can open it.
import {execFileSync} from 'node:child_process';
import {existsSync, mkdtempSync, openAsBlob, readFileSync, rmSync, statSync} from 'node:fs';
import {createServer} from 'node:http';
import {networkInterfaces, tmpdir} from 'node:os';
import {basename, join} from 'node:path';
import {Readable} from 'node:stream';
import {assets, kv, r2} from './local.mjs';
import {collect} from './src/collect.js';
import {list, publish} from './src/store.js';
import worker from './src/worker.js';

const here = import.meta.dirname, dist = join(here, 'dist'), given = process.argv;
const option = (name, usual) => given.includes(name) ? given[given.indexOf(name) + 1] : usual;
const port = Number(option('--port', 8790)), host = given.includes('--lan') ? '0.0.0.0' : '127.0.0.1';
if (!existsSync(dist)) throw new Error('Run build.py first.');

// Everybody may know this password: it opens the preview and nothing else.
const password = 'preview-of-inkstand', data = option('--data', join(here, '.preview')), env = {
  ASSETS: assets(dist), APPS: kv(data), FILES: r2(`${data}-files`), ADMIN_PASSWORD: password, PREVIEW_HINT: `这是本机预览，密码是 ${password}`,
};
const {assets: {run_worker_first: program}} = JSON.parse(readFileSync(join(here, 'wrangler.jsonc'), 'utf8').replace(/^\s*\/\/.*$/gm, ''));
const asks = path => program.some(rule => rule.endsWith('*') ? path.startsWith(rule.slice(0, -1)) : path === rule);

/** The applications of the repository are there from the beginning, unless --empty. */
async function begin() {
  if (given.includes('--empty') || (await list(env)).rev) return;
  const folder = mkdtempSync(join(tmpdir(), 'inkstand-preview-'));
  execFileSync('python3', [join(here, '../scripts/publish_apps.py'), '--to', folder]);
  for (const {id, file} of JSON.parse(readFileSync(join(folder, 'apps.json'), 'utf8')).apps) {
    const picture = join(dist, `img/page-${id}.png`), pictures = existsSync(picture) ? {papers3: new Uint8Array(readFileSync(picture))} : {};
    await publish(env, {rev: (await list(env)).rev, archive: new Uint8Array(readFileSync(join(folder, file))), pictures});
  }
  rmSync(folder, {recursive: true});
}

/** What GitHub would answer if the files of a folder were the newest release. */
const shelf = folder => async address => {
  const file = join(folder, basename(address));
  if (!existsSync(file)) return new Response(null, {status: 404});
  const {size, mtime} = statSync(file);
  return new Response((await openAsBlob(file)).stream(), {headers: {'Content-Length': String(size), 'Last-Modified': mtime.toUTCString()}});
};

async function answer(incoming, outgoing) {
  const url = new URL(incoming.url, `http://${incoming.headers.host}`);
  const body = ['GET', 'HEAD'].includes(incoming.method) ? undefined : Readable.toWeb(incoming);
  const request = new Request(url, {method: incoming.method, headers: incoming.headers, body, duplex: 'half', redirect: 'manual'});
  const response = asks(url.pathname) ? await worker.fetch(request, env) : await env.ASSETS.fetch(request);
  const headers = Object.fromEntries(response.headers);
  // Browsers would never come back to a preview without HTTPS.
  delete headers['strict-transport-security'];
  outgoing.writeHead(response.status, headers);
  if (!response.body || incoming.method === 'HEAD') return outgoing.end();
  return Readable.fromWeb(response.body).on('error', () => outgoing.destroy()).pipe(outgoing);
}

await begin();
// It takes two turns, as there.
if (given.includes('--packages')) for (const turn of [1, 2]) for (const news of await collect(env, shelf(option('--packages')))) console.log(turn, news);
createServer((incoming, outgoing) => answer(incoming, outgoing).catch(e => {
  console.error(e);
  outgoing.headersSent ? outgoing.destroy() : outgoing.writeHead(500).end();
})).listen(port, host, () => {
  console.log(`http://127.0.0.1:${port}/`);
  if (host === '0.0.0.0') for (const {address, family, internal} of Object.values(networkInterfaces()).flat()) {
    if (family === 'IPv4' && !internal) console.log(`http://${address}:${port}/`);
  }
});
