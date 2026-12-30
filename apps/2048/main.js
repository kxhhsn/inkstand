// 2048: the game that is going on, and what the assistant can do with it. How
// it looks and is played is in papers3.js. It is not made for the NOTE4, whose
// three keys are too few for four directions.
import { Game } from './game.js';

export default class {
  start() { this.changed(); }

  /** The settings may have changed, and with them the board. */
  changed() {
    this.game = new Game(Number(this.app.settings.size), this.app.storage.get('game'));
    this.best = this.app.storage.get('best', 0);
  }

  keep() {
    this.best = Math.max(this.best, this.game.score);
    this.app.storage.set('game', this.game);
    this.app.storage.set('best', this.best);
  }

  move(direction) {
    const moved = this.game.move(direction);
    if (moved) this.keep();
    return moved;
  }

  restart() {
    this.game.begin();
    this.keep();
  }

  undo() {
    if (!this.game.before) return;
    this.game.undo();
    this.keep();
  }

  // ------------------------------------------------------------ assistant

  /** What the assistant knows about it. */
  status() { return `分数 ${this.game.score}，最大的方块是 ${this.game.largest}`; }

  report() {
    const {cells, size} = this.game;
    const rows = Array.from({length: size}, (_, i) => cells.slice(i * size, i * size + size));
    return {board: rows, score: this.game.score, over: this.game.over};
  }

  tools = {
    move: ({direction, times = 1}) => {
      let moved = 0;
      while (moved < times && this.move(direction)) moved++;
      return {moved, ...this.report()};
    },
    restart: () => {
      this.restart();
      return '好的，已重新开始一局 2048。';
    },
  };
}
