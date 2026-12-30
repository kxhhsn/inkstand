/** The rules of the game. The board is one list, row after row; 0 is an empty place. */
export class Game {
  constructor(size, saved) {
    if (saved?.size === size) Object.assign(this, saved);
    else this.begin(size);
  }

  begin(size = this.size) {
    this.size = size;
    this.cells = Array(size * size).fill(0);
    this.score = 0;
    this.before = null;
    this.add();
    this.add();
  }

  /** A new tile in one of the empty places. */
  add() {
    const free = [...this.cells.keys()].filter(i => !this.cells[i]);
    if (free.length) this.cells[free[Math.floor(Math.random() * free.length)]] = Math.random() < 0.9 ? 2 : 4;
  }

  /** The places of a row or column, beginning where the tiles move to. */
  line(direction, n) {
    const last = this.size - 1, at = (row, column) => row * this.size + column;
    const place = {
      left: i => at(n, i), right: i => at(n, last - i), up: i => at(i, n), down: i => at(last - i, n),
    }[direction];
    return Array.from({length: this.size}, (_, i) => place(i));
  }

  /** Whether anything has moved. */
  move(direction) {
    const cells = [...this.cells], score = this.score;
    for (let n = 0; n < this.size; n++) {
      const places = this.line(direction, n), tiles = places.map(i => cells[i]).filter(Boolean), moved = [];
      while (tiles.length) {
        let tile = tiles.shift();
        // Every tile grows only once.
        if (tile === tiles[0]) {
          tile += tiles.shift();
          this.score += tile;
        }
        moved.push(tile);
      }
      places.forEach((place, i) => { this.cells[place] = moved[i] ?? 0; });
    }
    if (this.cells.every((tile, i) => tile === cells[i])) return false;
    this.before = {cells, score};
    this.add();
    return true;
  }

  /** Take back the last move. */
  undo() {
    Object.assign(this, this.before, {before: null});
  }

  get largest() { return Math.max(...this.cells); }

  /** Nothing can be moved any more. */
  get over() {
    const {cells, size} = this;
    return cells.every((tile, i) =>
      tile && tile !== cells[i + size] && ((i + 1) % size === 0 || tile !== cells[i + 1]));
  }
}
