// The admin page has one user. The password is the secret ADMIN_PASSWORD of the Worker; it is typed in on the pages of Cloudflare and never
// stored here. Whoever knows it gets a signed cookie for some hours.
import {refuse} from './package.js';

const HOURS = 12, SHORTEST = 12, COOKIE = 'inkstand-admin';
const HMAC = {name: 'HMAC', hash: 'SHA-256'};
const bytesOf = text => new TextEncoder().encode(text);
const hex = data => [...new Uint8Array(data)].map(b => b.toString(16).padStart(2, '0')).join('');

/** Another password makes all cookies worthless. */
async function sign(env, what) {
  const key = await crypto.subtle.importKey('raw', bytesOf(`inkstand website\0${env.ADMIN_PASSWORD}`), HMAC, false, ['sign']);
  return hex(await crypto.subtle.sign('HMAC', key, bytesOf(what)));
}

/** Takes as long for a wrong text as for a right one. */
function same(a, b) {
  let differs = a.length ^ b.length;
  for (let i = 0; i < a.length; i++) differs |= a.charCodeAt(i) ^ b.charCodeAt(i % (b.length || 1));
  return !differs;
}

export const isReady = env => (env.ADMIN_PASSWORD ?? '').length >= SHORTEST;

function cookie(request, value, seconds) {
  // A preview on this computer has no HTTPS.
  const safe = new URL(request.url).protocol === 'https:' ? '; Secure' : '';
  return `${COOKIE}=${value}; Path=/; HttpOnly; SameSite=Strict; Max-Age=${seconds}${safe}`;
}

/** Check a password. The answer is the cookie. */
export async function enter(request, env, password) {
  if (!isReady(env)) refuse(`还没有设置管理密码，或密码少于 ${SHORTEST} 个字符。`, 503);
  const from = request.headers.get('CF-Connecting-IP') ?? 'here';
  const {success = true} = await env.LOGIN_LIMIT?.limit({key: from}) ?? {};
  if (!success) refuse('试得太快了，请过一分钟再试。', 429);
  const [given, right] = await Promise.all([sign(env, `password ${password}`), sign(env, `password ${env.ADMIN_PASSWORD}`)]);
  if (!same(given, right)) refuse('密码不对。', 403);
  const until = Math.floor(Date.now() / 1000) + HOURS * 3600;
  return cookie(request, `${until}.${await sign(env, `until ${until}`)}`, HOURS * 3600);
}

export const leave = request => cookie(request, '', 0);

/** Whether a request comes from the user. */
export async function knows(request, env) {
  if (!isReady(env)) return false;
  const [, until, proof] = (request.headers.get('Cookie') ?? '').match(new RegExp(`(?:^|; )${COOKIE}=(\\d+)\\.([0-9a-f]{64})(?:;|$)`)) ?? [];
  return !!until && Number(until) > Date.now() / 1000 && same(proof, await sign(env, `until ${until}`));
}
