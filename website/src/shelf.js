// What the page of the applications shows of the list, one shelf for every kind of screens.
import {FEATURES, PANELS} from './package.js';

const SIGNS = {'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'};
/** Everything in the list was written by whoever made the application. */
const esc = text => String(text ?? '').replace(/[&<>"']/g, sign => SIGNS[sign]);

const size = bytes => bytes < 1e6 ? `${Math.max(1, Math.round(bytes / 1000))} KB` : `${(bytes / 1e6).toFixed(1)} MB`;

function card(app, panel) {
  const drawn = app.pictures?.[panel], icon = `<img class="sign" src="${esc(app.icon)}" alt="">`;
  const picture = drawn
    ? `<img src="/apps/${esc(drawn)}" alt="${esc(app.name)}在 ${PANELS[panel].name} 上的画面" loading="lazy">`
    : `<span class="blank">${icon}</span>`;
  const used = Object.keys(app.features ?? {}).filter(id => id !== 'network').map(id => FEATURES[id]).filter(Boolean);
  const facts = [
    `版本 ${esc(app.version)}`, app.published && esc(app.published), size(app.size), app.author && `作者 ${esc(app.author)}`,
    app.inkstand && `需要砚屏 ${esc(app.inkstand)}`, app.network?.length ? `会访问 ${esc(app.network.join('、'))}` : '不联网',
    used.length && `用到${used.join('、')}`,
  ].filter(Boolean);
  return `<article class="app"><div class="scr ${panel}">${picture}</div>
<div class="says">${drawn ? icon : ''}<h3>${esc(app.name)}</h3><p>${esc(app.description)}</p>
<p class="facts">${facts.map(fact => `<span>${fact}</span>`).join('')}</p>
<a class="btn" href="/apps/${esc(app.file)}" download>下载安装包</a></div></article>`;
}

/** The applications for one kind of screens. */
export function shelf({apps}, panel) {
  const found = apps.filter(app => app.screens.includes(panel));
  if (found.length) return `<div class="apps">${found.map(app => card(app, panel)).join('\n')}</div>`;
  return `<p class="none">还没有另外的应用适配 ${PANELS[panel].name}。<a href="/docs/apps/">自己写一个</a></p>`;
}

/** Fill the places that pages/apps.html leaves free. */
export const stock = (page, list) => page.replace(/<!--shelf (\w+)-->/g, (_, panel) => shelf(list, panel));
