// What moves on the pages. Without it, all of them can still be read and every link works.
import './https.js';

const $ = selector => document.querySelector(selector), $$ = selector => [...document.querySelectorAll(selector)];

/** The start page: the display in the photograph turns to another page. */
function display() {
  const live = $('#live'), buttons = $$('[data-page]'), picture = page => `/img/hero-${page}.jpg`;
  if (!live) return;
  for (const button of buttons) {
    button.addEventListener('click', () => {
      live.src = picture(button.dataset.page);
      live.alt = `屏幕显示：${button.textContent}`;
      buttons.forEach(other => other.setAttribute('aria-pressed', other === button));
    });
  }
  // The other pages are fetched once there is nothing else to do, so that they appear at once.
  const later = window.requestIdleCallback ?? (work => setTimeout(work, 1500));
  addEventListener('load', () => later(() => buttons.forEach(button => { new Image().src = picture(button.dataset.page); })));
}

/** Nothing of the film is fetched before somebody wants to see it. */
function film() {
  const dialog = $('#film'), video = $('#film video');
  if (!dialog?.showModal) return;
  const failed = yes => { [video.hidden, $('#film p').hidden] = [yes, !yes]; };
  $('#play').addEventListener('click', event => {
    event.preventDefault();
    failed(false);
    if (!video.src || video.error) Object.assign(video, {poster: '/film/cover.jpg', src: event.currentTarget.href});
    dialog.showModal();
    video.play().catch(() => {});
  });
  video.addEventListener('error', () => failed(true));
  dialog.addEventListener('close', () => video.pause());
  dialog.addEventListener('click', event => event.target === dialog && dialog.close());
}

/** The download page: what fits this computer comes first. */
function system() {
  const agent = navigator.userAgent, key = /Android|iPhone|iPad/.test(agent) ? '' : agent.match(/Windows|Mac|Linux/)?.[0].toLowerCase();
  const card = key && $(`[data-system="${key}"]`);
  // An iPad says that it is a Mac, but no Mac has a touch screen.
  if (!card || key === 'mac' && navigator.maxTouchPoints > 1) return;
  card.classList.add('mine');
  card.querySelector('h2').insertAdjacentHTML('afterend', '<span class="yours">你正在用的系统</span>');
  // Linux has several files. Most browsers tell the processor, and some the distribution.
  const linux = key === 'linux', at = (linux && /Fedora|SUSE|Red Hat/i.test(agent) ? 2 : 0) + (linux && /aarch64|arm64/i.test(agent) ? 1 : 0);
  card.querySelectorAll('.btn')[at].classList.add('main');
}

function copying() {
  for (const block of $$('pre[data-kind]:not([data-kind=""])')) {
    const button = Object.assign(document.createElement('button'), {type: 'button', className: 'copy', textContent: '复制'});
    button.addEventListener('click', async () => {
      const done = await navigator.clipboard?.writeText(block.querySelector('code').textContent).then(() => true, () => false);
      button.textContent = done ? '已复制' : '请手动复制';
      setTimeout(() => { button.textContent = '复制'; }, 2000);
    });
    block.append(button);
  }
}

/** On a phone the contents of a document start closed. */
function contents() {
  if ($('.contents') && matchMedia('(max-width: 900px)').matches) $('.contents').open = false;
}

[display, film, system, copying, contents].forEach(part => part());
