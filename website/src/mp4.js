// What the film of the start page has to be like. The admin page checks the whole file before anything is sent, because the Worker only gets
// it in parts.
import {refuse} from './package.js';

/** A film is sent and kept in parts of this many bytes, see film.js. */
export const PART = 1024 * 1024, PARTS = 50;

/** The boxes that an MP4 file consists of, by name: where their contents begin and end. */
function boxes(data) {
  const view = new DataView(data.buffer, data.byteOffset, data.length), found = new Map();
  for (let at = 0; at + 8 <= data.length;) {
    let size = view.getUint32(at), head = 8;
    if (size === 1 && at + 16 <= data.length) [size, head] = [Number(view.getBigUint64(at + 8)), 16];
    if (size === 0) size = data.length - at;
    if (size < head) break;
    found.set(String.fromCharCode(...data.subarray(at + 4, at + 8)), [at + head, at + size]);
    at += size;
  }
  return found;
}

/** Refuse what some of the visitors could not see: every browser and phone plays H.264, and nothing newer is played by all of them. */
export function check(data) {
  if (data.length > PART * PARTS) refuse(`短片不能超过 ${PARTS} MB。`);
  const found = boxes(data), whole = name => found.has(name) && found.get(name)[1] <= data.length;
  // Films of the Mac and the iPhone begin in the same way, but are not MP4 files.
  if (!whole('ftyp') || String.fromCharCode(...data.subarray(8, 12)) === 'qt  ') refuse('请选择 MP4 格式的短片。');
  if (!whole('moov') || !whole('mdat')) refuse('这个短片不完整，请重新导出或复制一次。');
  if (!/avc[13]/.test(new TextDecoder('latin1').decode(data.subarray(...found.get('moov')))))
    refuse('这个短片不是 H.264 格式，有些手机和浏览器放不了。请在导出时选择 H.264。');
}
