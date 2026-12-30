// The PaperS3, and tablets and phones: 960×540 with touch, below the line with
// the name and the time 960×456. A remote has arrow keys.
export default {
  touch(x) { this.main.add(x < 480 ? -1 : 1); },

  key(name) {
    if (name === 'up' || name === 'right') this.main.add(1);
    else if (name === 'down' || name === 'left') this.main.add(-1);
    else if (name === 'ok') this.main.clear();
    else return false;
    return true;
  },

  // Called after everything that has happened. Only what looks different is
  // sent to the screen.
  draw(g) {
    g.text(this.app.settings.title, 480, 70, {size: 46, align: 'center', valign: 'middle'});
    g.circle(480, 270, 118, {stroke: 'black', line: 4});
    g.text(this.main.count, 480, 270, {size: 92, bold: true, align: 'center', valign: 'middle'});
    g.text('－', 180, 270, {size: 80, align: 'center', valign: 'middle'});
    g.text('＋', 780, 270, {size: 80, align: 'center', valign: 'middle'});
  },
};
