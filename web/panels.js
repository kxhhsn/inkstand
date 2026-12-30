'use strict';
// The kinds of screens. Each has a start page, an idle page and applications
// of its own. What there is to know about them comes from the program, so that
// a new kind appears on every page without more work.

const panelNamed = id => state.panels.find(panel => panel.id === id);
const panelOf = screen => screen?.panel || state.panels[0].id;
const screensOn = panel => state.screens.filter(screen => screen.panel === panel);
/** Those that the user has, that of the main screen first. Without any screen it is the first of all. */
function panelsInUse() {
  const all = [...state.screens].sort((a, b) => b.main - a.main).map(panelOf);
  return all.length ? [...new Set(all)] : [state.panels[0].id];
}
/** Whoever only has tablets has never heard of a PaperS3. */
function panelName(id) {
  const {name, also} = panelNamed(id), mine = screensOn(id);
  return also && mine.length && mine.every(screen => screen.kind === 'browser') ? also : name;
}
/** A row in which one of them is chosen. `about` tells what stands below the name. */
function panelShelves(list, chosen, act, about) {
  const shelf = id => {
    const [width, height] = panelNamed(id).size;
    return `<button role="tab" data-act="${act}" data-id="${esc(id)}" data-key="${act}-${esc(id)}" aria-selected="${id === chosen}">
      <span class="row-icon"><i class="panel-sign" style="aspect-ratio:${width}/${height}"></i></span>
      <span><strong>${esc(panelName(id))}</strong><small>${esc(about(id))}</small></span></button>`;
  };
  return list.map(shelf).join('');
}
/** Give the frame around a picture the shape of a screen. */
function shapeLike(frame, id) {
  const [width, height] = panelNamed(id).size;
  frame.style.setProperty('--w', width);
  frame.style.setProperty('--h', height);
  // A small picture is shown larger than it is.
  frame.classList.toggle('small', width < 600);
  frame.classList.toggle('touch', panelNamed(id).touch);
}

/** The built-in applications are made for all of them; others name them. */
const suits = (app, panel) => app.own || app.screens.includes(panel);
/** Names of the screens that an application was made for, as badges. */
const panelBadges = app => state.panels.filter(panel => app.screens.includes(panel.id))
  .map(panel => `<span class="badge">${esc(panel.name)}</span>`).join('');
/** Said about an application that no screen of the user can show. */
const unfit = app => panelsInUse().some(panel => suits(app, panel)) ? '' : `没有适配您的 ${panelsInUse().map(panelName).join(' 和 ')}`;
