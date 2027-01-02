// Every new version is compiled and signed on GitHub. This looks there every few minutes and brings what is new into the storage of the
// website, so that nobody has to do anything here after a release, and everybody can download from here, whether GitHub can be reached or not.
import KEY from './publisher.json' with {type: 'json'};
import {SIGNATURE, SUMS, announce, place, release} from './files.js';
import {newer} from './package.js';
import {day} from './store.js';

const GITHUB = 'https://github.com/kxhhsn/inkstand/releases', FIRMWARE = `${GITHUB}/download/papers3-firmware`, INDEX = 'firmware.json', LICENSES = 'firmware-licenses.txt';
// A run may ask fifty times. Every file needs three of them: the address, the one it leads to, and the storage.
const AT_ONCE = 8;
/** So many versions stay, for everybody whose program has read an older list. */
const KEPT = 3;
/** The only version from before there were signatures. */
const UNSIGNED = '1.0.0';
const TYPES = {txt: 'text/plain; charset=utf-8', sh: 'text/x-shellscript; charset=utf-8', json: 'application/json'};
const kind = name => ({httpMetadata: {contentType: TYPES[name.split('.').at(-1)] ?? 'application/octet-stream'}});

/** A small file, null if there is none. */
async function small(ask, address) {
  const answer = await ask(address, {headers: {'User-Agent': 'Inkstand website'}});
  if (answer.ok) return answer;
  await answer.body?.cancel();
  if (answer.status === 404) return null;
  throw new Error(`${address}: ${answer.status}`);
}

/** Bring one file into the storage, which refuses it if the checksum is another one. It is never held here as a whole. */
async function bring(env, ask, address, key, name, sha256) {
  const answer = await small(ask, address);
  if (!answer) throw new Error(`${address} is not there`);
  const length = Number(answer.headers.get('Content-Length'));
  let body = answer.body;
  if (globalThis.FixedLengthStream) {
    // The storage wants to know before how much will come.
    const known = new FixedLengthStream(length);
    answer.body.pipeTo(known.writable).catch(() => {});
    body = known.readable;
  }
  await env.FILES.put(key, body, {...kind(name), sha256});
}

const bytes = text => Uint8Array.from(atob(text), sign => sign.charCodeAt(0));

/** Whether the publisher has signed this. */
export async function genuine(data, signature, key = KEY.key) {
  const how = {name: 'RSASSA-PKCS1-v1_5', hash: 'SHA-256'};
  return crypto.subtle.verify(how, await crypto.subtle.importKey('spki', bytes(key), how, false, ['verify']), signature, data);
}

/** The names and checksums of a version, and its number, which the installer for Windows tells. */
export function read(text) {
  const rows = text.split('\n').map(line => line.match(/^([0-9a-f]{64}) {2}([\w.+-]{1,120})$/)).filter(Boolean).map(([, sha256, name]) => [name, sha256]);
  const version = rows.map(([name]) => name.match(/^inkstand-(\d+(?:\.\d+)+)-windows-x86_64-setup\.exe$/)?.[1]).find(Boolean);
  return {rows, version};
}

/** All names in a folder of the storage, with their sizes. */
async function there(env, prefix) {
  const {objects} = await env.FILES.list({prefix});
  return new Map(objects.map(({key, size}) => [key.slice(prefix.length), size]));
}

async function packages(env, ask, key) {
  const [list, signed] = await Promise.all([SUMS, SIGNATURE].map(name => small(ask, `${GITHUB}/latest/download/${name}`)));
  if (!list) return null;
  const data = await list.arrayBuffer(), signature = signed && await signed.arrayBuffer(), {rows, version} = read(new TextDecoder().decode(data));
  const now = await release(env);
  if (!version || now?.version === version || now && newer(now.version, version)) return null;
  if (version !== UNSIGNED && !(signature && await genuine(data, signature, key))) throw new Error(`${version} is not signed by the publisher`);
  const before = await there(env, place(version, '')), missing = rows.filter(([name]) => !before.has(name));
  for (const [name, sha256] of missing.slice(0, AT_ONCE)) await bring(env, ask, `${GITHUB}/download/v${version}/${name}`, place(version, name), name, sha256);
  // The rest comes with the next run. Nobody is told of a version before all of it is there.
  if (missing.length > AT_ONCE) return `${version}: ${missing.length - AT_ONCE} files to come`;
  await env.FILES.put(place(version, SUMS), data, kind(SUMS));
  if (signature) await env.FILES.put(place(version, SIGNATURE), signature, kind(SIGNATURE));
  const sizes = await there(env, place(version, '')), all = [version, ...now?.kept ?? []];
  const date = day(Date.parse(list.headers.get('Last-Modified')) || Date.now());
  await announce(env, {version, date, files: rows.map(([name, sha256]) => [name, sizes.get(name), sha256]), kept: all.slice(0, KEPT)});
  for (const old of all.slice(KEPT)) await env.FILES.delete([...(await there(env, place(old, ''))).keys()].map(name => place(old, name)));
  return `${version} is there`;
}

/** The firmware has versions of its own. All of them are in one list, and their signatures are for the screens. */
async function firmware(env, ask) {
  const list = await small(ask, `${FIRMWARE}/${INDEX}`);
  if (!list) return null;
  const text = await list.text(), known = await env.FILES.get(`firmware/${INDEX}`);
  if (known && await known.text() === text) return null;
  const before = await there(env, 'firmware/'), {versions} = JSON.parse(text);
  const missing = versions.filter(({file}) => /^[\w.+-]{1,120}\.bin$/.test(file) && !before.has(file));
  for (const {file, sha256} of missing.slice(0, 2)) await bring(env, ask, `${FIRMWARE}/${file}`, `firmware/${file}`, file, sha256);
  if (missing.length > 2) return 'more firmware to come';
  const licenses = await small(ask, `${FIRMWARE}/${LICENSES}`);
  if (licenses) await env.FILES.put(`firmware/${LICENSES}`, await licenses.text(), kind(LICENSES));
  await env.FILES.put(`firmware/${INDEX}`, text, kind(INDEX));
  return `firmware ${versions[0]?.version} is there`;
}

/** Look for something new. One of both may fail without the other. */
export async function collect(env, ask = (...what) => fetch(...what), key = KEY.key) {
  const said = [];
  for (const part of [packages, firmware]) {
    try {
      const news = await part(env, ask, key);
      if (news) said.push(news);
    } catch (e) {
      console.error(e);
      said.push(`failed: ${e.message}`);
    }
  }
  return said;
}
