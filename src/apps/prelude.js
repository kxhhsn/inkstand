// What an application sees of the program. `host` holds the functions of the
// program; an application only gets what is made of them here.
(host => {
  'use strict';
  const shade = (color, usual) => color === undefined || color === null ? usual
    : color === 'black' ? 0 : color === 'white' ? 1 : color === 'gray' ? .5 : Math.min(1, Math.max(0, Number(color) || 0));
  const across = {left: 0, center: 1, right: 2}, down = {top: 0, middle: 1, baseline: 2};
  const said = error => error instanceof Error ? `${error.name}: ${error.message}\n${error.stack || ''}`.trim() : String(error);
  const words = parts => parts.map(part => typeof part === 'string' ? part : part instanceof Error ? said(part) : JSON.stringify(part) ?? String(part)).join(' ');

  class Graphics {
    constructor(width, height) { this.width = width; this.height = height; Object.freeze(this); }
    clear(color) { host.clear(shade(color, 1)); }
    text(text, x, y, {size = 32, bold = false, align = 'left', valign = 'top', color, width = 0} = {}) {
      return host.text(String(text), [x, y, size, bold ? 1 : 0, across[align] ?? 0, down[valign] ?? 0, shade(color, 0), width]);
    }
    measure(text, {size = 32, bold = false} = {}) { return host.measure(String(text), size, bold); }
    /** Text in lines; returns where the next one would begin. */
    paragraph(text, x, y, {width = this.width - x, size = 32, bold = false, align = 'left', color, line = Math.round(size * 1.4), limit = 50} = {}) {
      const at = align === 'center' ? x + width / 2 : align === 'right' ? x + width : x;
      for (const part of host.wrap(String(text), size, bold, width, limit)) { this.text(part, at, y, {size, bold, align, color}); y += line; }
      return y;
    }
    rect(x, y, width, height, {fill, stroke, line = 3, radius = 0} = {}) {
      if (fill !== undefined || stroke === undefined) host.rect([x, y, width, height, radius, 0, shade(fill, 0)]);
      if (stroke !== undefined) host.rect([x, y, width, height, radius, line, shade(stroke, 0)]);
    }
    circle(x, y, radius, {fill, stroke, line = 3} = {}) {
      if (fill !== undefined || stroke === undefined) host.circle([x, y, radius, 0, shade(fill, 0)]);
      if (stroke !== undefined) host.circle([x, y, radius, line, shade(stroke, 0)]);
    }
    line(points, {width = 3, color} = {}) { host.line(points.flat().map(Number), width, shade(color, 0)); }
    polygon(points, {fill} = {}) { host.polygon(points.flat().map(Number), shade(fill, 0)); }
    path(d, {x = 0, y = 0, scale = 1, fill} = {}) {
      if (!host.path(String(d), [x, y, scale, shade(fill, 0)])) throw new Error('path: this is not the d of an SVG path');
    }
    /** `gray` keeps the shades of a picture on a panel that has some. It refreshes slowly then. */
    image(name, x, y, {width = 0, height = 0, invert = false, gray = false} = {}) {
      if (!host.image(String(name), [x, y, width, height, invert ? 1 : 0, gray ? 1 : 0])) throw new Error(`image: cannot read ${name}`);
    }
    /** One bit for each pixel, 1 is black, and every row begins with a new byte. */
    bitmap(bytes, x, y, width, height, {scale = 1, offset = 0, transparent = false} = {}) {
      host.bitmap(bytes, [x, y, width, height, scale, offset, transparent ? 1 : 0]);
    }
  }

  let main, screens = Object.freeze([]), conversation = null, settings = Object.freeze({}), kept = {}, next = 0;
  /** What the application shows, for each kind of screens. */
  const views = new Map(), timers = new Map(), waiting = new Map();
  const copy = value => value === undefined ? undefined : JSON.parse(JSON.stringify(value));
  const keep = () => host.keep(JSON.stringify(kept));
  const timer = (ms, work, again) => { const id = ++next; timers.set(id, {work, again}); host.timer(id, Math.max(20, Number(ms) || 0), again); return id; };

  const app = Object.freeze({
    /** The kinds of screens that show it now, such as ['papers3']; empty while nobody sees it. */
    get screens() { return screens; },
    get settings() { return settings; },
    storage: Object.freeze({
      get: (key, fallback) => Object.hasOwn(kept, key) ? copy(kept[key]) : fallback,
      set: (key, value) => { kept[key] = copy(value); keep(); },
      remove: key => { delete kept[key]; keep(); },
      clear: () => { kept = {}; keep(); },
    }),
    files: Object.freeze({
      /** What the user has given to it: name and size. */
      list: () => host.uploads().map(([name, size]) => ({name, size})),
      text: name => host.read(String(name)),
      json: name => JSON.parse(host.read(String(name))),
      bytes: name => host.bytes(String(name)),
      size: name => { const size = host.size(String(name)); return size && {width: size[0], height: size[1]}; },
    }),
    every: (ms, work) => timer(ms, work, true),
    after: (ms, work) => timer(ms, work, false),
    stop: id => { timers.delete(id); host.stop(id); },
    fetch: (url, {method = 'GET', headers = {}, body} = {}) => new Promise((resolve, reject) => {
      const id = ++next; waiting.set(id, {resolve, reject});
      host.fetch(id, String(url), String(method).toUpperCase(), JSON.stringify(headers), body === undefined ? null : typeof body === 'string' ? body : JSON.stringify(body));
    }),
    /** The time where the user lives, whatever the clock of the computer says. */
    time: () => { const [year, month, day, weekday, hour, minute, second] = host.time(); return {year, month, day, weekday, hour, minute, second}; },
    /** What the dashboard shows of the things in `uses` of app.json: weather, music and quotes. */
    dashboard: () => JSON.parse(host.facts()),
    /** The conversation with the assistant if `talk` in app.json is true: title, user and reply, or null. */
    get talk() { return conversation; },
    /** The assistant says it, on the speakers and on the screen. */
    say: text => host.say(String(text)),
    /** Leave it, as with the key back. */
    exit: () => host.exit(),
  });
  const log = level => (...parts) => host.log(level, words(parts));
  globalThis.console = Object.freeze({log: log('log'), info: log('log'), warn: log('warn'), error: log('error')});

  const call = (part, name, ...values) => typeof part?.[name] === 'function' ? part[name](...values) : undefined;
  const take = text => { settings = Object.freeze(JSON.parse(text)); };

  return Object.freeze({
    start(exported, stored, chosen) {
      kept = JSON.parse(stored); take(chosen);
      main = typeof exported === 'function' ? new exported(app) : exported;
      if (typeof main !== 'object' || !main) throw new Error('main.js has to export an object or a class');
      main.app = app;
      call(main, 'start', app);
    },
    /** What the file of a kind of screens exports. */
    view(name, exported) {
      const view = typeof exported === 'function' ? new exported(main, app) : exported;
      if (typeof view?.draw !== 'function') throw new Error(`${name}.js has to export an object with a function draw(g)`);
      view.main = main; view.app = app;
      views.set(name, view);
    },
    seen(now) {
      const before = screens;
      screens = Object.freeze(now);
      for (const name of before) if (!now.includes(name)) call(views.get(name), 'close');
      if (before.length && !now.length) call(main, 'close');
      if (now.length && !before.length) call(main, 'open');
      for (const name of now) if (!before.includes(name)) call(views.get(name), 'open');
    },
    draw(name, width, height) { views.get(name).draw(new Graphics(width, height)); },
    card(name, width, height) {
      const view = views.get(name);
      if (typeof view?.card !== 'function') return false;
      view.card(new Graphics(width, height));
      return true;
    },
    key: (name, key) => call(views.get(name), 'key', key) === true,
    touch: (name, x, y) => void call(views.get(name), 'touch', x, y),
    swipe: (name, direction) => void call(views.get(name), 'swipe', direction),
    minute: () => void call(main, 'minute'),
    talk(words) { conversation = words && Object.freeze({title: words[0], user: words[1], reply: words[2]}); call(main, 'talk'); },
    changed: chosen => { take(chosen); call(main, 'changed'); },
    fire(id) { const timer = timers.get(id); if (!timer) return; if (!timer.again) timers.delete(id); timer.work(); },
    fetched(id, status, body, trouble) {
      const {resolve, reject} = waiting.get(id) || {}; waiting.delete(id);
      if (trouble) reject?.(new Error(trouble));
      else resolve?.({ok: status >= 200 && status < 300, status, text: () => body, json: () => JSON.parse(body)});
    },
    tool(id, name, values) {
      const run = main.tools?.[name], done = (good, text) => host.answer(id, good, text);
      if (typeof run !== 'function') return done(false, `main.js has no tools.${name}`);
      const told = value => typeof value === 'string' ? value : JSON.stringify(value ?? null);
      // Not an async function, so that most answers are there at once.
      let result; try { result = run.call(main, JSON.parse(values)); } catch (error) { return done(false, error?.message || String(error)); }
      if (typeof result?.then !== 'function') return done(true, told(result));
      result.then(value => done(true, told(value)), error => done(false, error?.message || String(error)));
    },
    status() { const text = call(main, 'status'); return typeof text === 'string' ? text : ''; },
  });
})
