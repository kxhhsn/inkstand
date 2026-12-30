'use strict';
// A browser as a screen. It asks for the next picture like a PaperS3 does and
// waits until there is one. Written for old tablets as well.
(function () {
  var picture = document.querySelector('img'), note = document.querySelector('p'), button = document.querySelector('button');
  var version = -1, address = '', id = '';
  try { id = localStorage.getItem('screen') || ''; } catch (e) { /* private mode */ }
  if (!/^web-[0-9a-f]{8}$/.test(id)) {
    id = 'web-' + ('0000000' + Math.floor(Math.random() * 4294967296).toString(16)).slice(-8);
    try { localStorage.setItem('screen', id); } catch (e) { /* a new one next time */ }
  }
  // On the computer itself a page can stand in for one of the screens. Whoever
  // writes an application for a NOTE4 sees it that way.
  if (/^(127\.0\.0\.1|localhost)$/.test(location.hostname) && location.hash.length > 1) id = location.hash.slice(1);
  // Somebody at the computer has to agree to every screen, and may remove it.
  function next(again) {
    var request = new XMLHttpRequest();
    request.open('GET', '/api/screen.png?wait=10&after=' + version);
    request.responseType = 'blob';
    request.timeout = 20000;
    request.setRequestHeader('X-Paper-Id', id);
    request.setRequestHeader('X-Paper-Model', 'Browser');
    if (again) request.setRequestHeader('X-Paper-Ask', '1');
    request.onload = function () {
      var state = request.getResponseHeader('X-Screen'), shown = request.status === 200 || request.status === 304;
      if (request.status === 200) {
        version = request.getResponseHeader('X-Frame-Version');
        var old = address;
        address = URL.createObjectURL(request.response);
        picture.src = address;
        if (old) URL.revokeObjectURL(old);
      }
      if (state) { version = -1; picture.removeAttribute('src'); }
      note.textContent = shown ? '' : state === 'waiting' ? '等待添加：请在电脑上的砚屏“屏幕”页中点击“添加”。'
        : state === 'refused' ? '这块屏幕已从砚屏中移除。' : '电脑上的局域网访问没有启用。';
      button.hidden = state !== 'refused';
      if (state !== 'refused') setTimeout(next, shown ? 0 : state === 'waiting' ? 2000 : 5000);
    };
    request.onerror = request.ontimeout = function () {
      note.textContent = '连接不上电脑，正在重试…';
      setTimeout(next, 3000);
    };
    request.send();
  }
  // Another kind of screen has another shape.
  picture.onload = function () {
    var shape = picture.naturalWidth / picture.naturalHeight;
    if (Math.abs(shape - 16 / 9) < .01) return;
    picture.style.width = 'min(100vw, ' + 100 * shape + 'vh)';
    picture.style.height = 'min(' + 100 / shape + 'vw, 100vh)';
    picture.style.imageRendering = 'pixelated';
  };
  button.onclick = function () { button.hidden = true; note.textContent = '正在申请…'; next(true); };
  function send(path, data) {
    var request = new XMLHttpRequest();
    request.open('POST', path);
    request.setRequestHeader('Content-Type', 'application/json');
    request.setRequestHeader('X-Paper-Id', id);
    request.send(JSON.stringify(data));
  }
  /** `to` is where the finger was lifted, if that was somewhere else. */
  function touch(x, y, to) {
    var box = picture.getBoundingClientRect(), wide = picture.naturalWidth, high = picture.naturalHeight, at = function (x, y) {
      return [Math.min(wide - 1, Math.max(0, Math.round((x - box.left) * wide / box.width))),
        Math.min(high - 1, Math.max(0, Math.round((y - box.top) * high / box.height)))];
    }, from = at(x, y);
    send('/api/touch', {x: from[0], y: from[1], to: to && at(to[0], to[1])});
  }
  // A longer way over the picture is a swipe, with a finger or with a mouse.
  var begun = null, swiped = 0;
  function begin(event) { begun = event.touches ? event.touches[0] : event; begun = [begun.clientX, begun.clientY]; }
  function end(event) {
    var point = event.changedTouches ? event.changedTouches[0] : event, from = begun;
    begun = null;
    if (!from || Math.abs(point.clientX - from[0]) + Math.abs(point.clientY - from[1]) < 40) return;
    swiped = Date.now();
    touch(from[0], from[1], [point.clientX, point.clientY]);
  }
  picture.addEventListener('touchstart', begin);
  picture.addEventListener('touchend', end);
  picture.addEventListener('mousedown', begin);
  picture.addEventListener('mouseup', end);
  // On the computer itself the keyboard is a remote.
  var keys = {
    ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'confirm', Escape: 'back', Backspace: 'back',
    m: 'menu', h: 'home'
  };
  document.addEventListener('keydown', function (event) {
    if (!keys[event.key] || event.ctrlKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    send('/api/action', {action: keys[event.key], screen: id});
  });
  // The first touch only fills the screen, so that it does not open a page as
  // well. Where that is not possible, every touch counts.
  var root = document.documentElement, fill = !navigator.standalone && (root.requestFullscreen || root.webkitRequestFullscreen);
  function isFull() { return document.fullscreenElement || document.webkitFullscreenElement; }
  picture.onclick = function (event) {
    var x = event.clientX, y = event.clientY;
    if (Date.now() - swiped < 400) return;
    if (!fill || isFull()) return touch(x, y);
    function refused() { fill = null; touch(x, y); }
    var asked = fill.call(root);
    if (asked && asked.catch) asked.catch(refused);
    else setTimeout(function () { if (!isFull()) refused(); }, 800);
  };
  // Keep a tablet awake where the browser allows it.
  function awake() { if (navigator.wakeLock && !document.hidden) navigator.wakeLock.request('screen').catch(function () {}); }
  document.addEventListener('visibilitychange', awake);
  awake();
  next();
})();
