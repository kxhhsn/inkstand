// The page of an application stands in a frame of its own and reaches nothing
// but this: its settings and its files. `web/apps.js` answers.
window.inkstand = (() => {
  const waiting = new Map();
  let next = 0;
  const ask = (what, ...values) => new Promise((resolve, reject) => {
    waiting.set(++next, {resolve, reject});
    parent.postMessage({inkstand: next, what, values}, '*');
  });
  addEventListener('message', ({source, data}) => {
    const wait = source === parent && waiting.get(data?.inkstand);
    if (!wait) return;
    waiting.delete(data.inkstand);
    if (data.error === undefined) wait.resolve(data.result); else wait.reject(new Error(data.error));
  });
  // The frame is as high as what it shows.
  addEventListener('load', () => new ResizeObserver(() =>
    parent.postMessage({inkstand: 0, what: 'height', values: [document.documentElement.scrollHeight]}, '*'))
    .observe(document.body));
  return Object.freeze({
    settings: () => ask('settings'),
    /** Change some of the settings; the application learns about it at once. */
    save: values => ask('save', values),
    files: () => ask('files'),
    /** The content of a file as an ArrayBuffer. */
    read: name => ask('read', name),
    /** Give the application a file: a Blob, a typed array or a text. */
    write: async (name, data) => ask('write', name, await new Blob([data]).arrayBuffer()),
    remove: name => ask('remove', name),
    notify: text => ask('notify', text),
  });
})();
