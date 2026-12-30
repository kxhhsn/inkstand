// The game on a PaperS3, a tablet or a phone: swipe, or press the arrow keys of
// a remote. Everything is drawn anew after each move; there is no animation,
// because e-paper would only blur it.

// The picture is 960×456: the board on the left, points and buttons beside it.
const SIDE = 432, BOARD = [28, 12], LEFT = 508, HALF = 206;
const buttons = {
  undo: {x: LEFT, y: 368, width: HALF, height: 72},
  restart: {x: LEFT + HALF + 12, y: 368, width: HALF, height: 72},
};

/** The larger the number, the darker the tile. */
function tile(g, value, x, y, side) {
  const radius = side * 0.12, dark = value >= 128, digits = String(value).length;
  const size = Math.round(side * [0.5, 0.5, 0.46, 0.38, 0.31, 0.26][Math.min(digits, 5)]);
  const fill = value < 8 ? 'white' : value < 32 ? 0.86 : value < 128 ? 0.62 : 'black';
  g.rect(x, y, side, side, {fill, radius});
  g.rect(x, y, side, side, {stroke: 'black', line: value === 4 ? 5 : 2, radius});
  const middle = {size, bold: true, align: 'center', valign: 'middle', color: dark ? 'white' : 'black'};
  if (!dark && value >= 8) {
    // Figures need a plain ground.
    const width = g.measure(value, middle) + size * 0.4, height = size * 1.2;
    g.rect(x + (side - width) / 2, y + (side - height) / 2, width, height, {fill: 'white', radius: size * 0.25});
  }
  if (value >= 2048) g.rect(x + 6, y + 6, side - 12, side - 12, {stroke: 'white', line: 3, radius: radius * 0.8});
  g.text(value, x + side / 2, y + side / 2, middle);
}

function board(g, game, x, y, side) {
  const gap = Math.max(2, Math.round(side * 0.018)), step = (side - gap) / game.size;
  g.rect(x, y, side, side, {stroke: 'black', line: 2, radius: side * 0.035});
  game.cells.forEach((value, i) => {
    const column = i % game.size, row = Math.floor(i / game.size);
    const [left, top, width] = [x + gap + column * step, y + gap + row * step, step - gap].map(Math.round);
    if (value) tile(g, value, left, top, width);
    else g.rect(left, top, width, width, {fill: 0.94, radius: width * 0.12});
  });
}

export default {
  swipe(direction) { this.main.move(direction); },

  key(name) {
    if (this.main.game.over && name === 'ok') this.main.restart();
    else if (['up', 'down', 'left', 'right'].includes(name)) this.main.move(name);
    else return false;
    return true;
  },

  touch(x, y) {
    const hit = Object.keys(buttons).find(name => {
      const b = buttons[name];
      return x >= b.x && x < b.x + b.width && y >= b.y && y < b.y + b.height;
    });
    if (hit) this.main[hit]();
  },

  draw(g) {
    const {game, best} = this.main;
    board(g, game, ...BOARD, SIDE);
    [['分数', game.score], ['最高', Math.max(best, game.score)]].forEach(([name, value], i) => {
      const x = LEFT + i * (HALF + 12);
      g.text(name, x, 22, {size: 28});
      g.text(value, x, 60, {size: 54, bold: true, width: HALF});
    });
    const text = game.over ? '没有可以移动的方块了。' : game.largest >= 2048 ? '已经到达 2048，还可以继续。'
      : '滑动屏幕或按方向键移动方块，相同的数字会合在一起。';
    g.paragraph(text, LEFT, 172, {width: 424, size: 28});
    const names = {undo: '撤销', restart: game.over ? '再来一局' : '重新开始'};
    for (const [name, b] of Object.entries(buttons)) {
      if (name === 'undo' && !game.before) continue;
      const strong = name === 'restart' && game.over;
      g.rect(b.x, b.y, b.width, b.height, strong ? {fill: 'black', radius: 14} : {stroke: 'black', line: 2, radius: 14});
      const place = {size: 30, bold: true, align: 'center', valign: 'middle', color: strong ? 'white' : 'black'};
      g.text(names[name], b.x + b.width / 2, b.y + b.height / 2, place);
    }
  },

  /** On the start page, whose cards have several sizes: the board and the points. */
  card(g) {
    const {game} = this.main, wide = g.width > g.height * 1.35, below = g.height < 200 ? 0 : 60;
    const side = (wide ? Math.min(g.height, g.width * 0.6) : Math.min(g.height - below, g.width)) - 12;
    const x = wide ? 6 : (g.width - side) / 2;
    board(g, game, x, wide ? (g.height - side) / 2 : 6, side);
    if (wide) {
      const place = {bold: true, align: 'center', valign: 'middle', width: g.width - side - 28};
      g.text('2048', (x + side + g.width) / 2, g.height * 0.3, {...place, size: 32});
      g.text(game.score, (x + side + g.width) / 2, g.height * 0.62, {...place, size: 40});
    } else if (below) {
      g.text(`分数 ${game.score}`, g.width / 2, (side + 6 + g.height) / 2, {size: 32, bold: true, align: 'center', valign: 'middle'});
    }
  },
};
