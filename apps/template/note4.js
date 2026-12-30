// The NOTE4: 400×300, between the line with the name and the line that explains
// the keys 400×232. It has three keys and no touch, and a new picture takes
// about a second.
export default {
  key(name) {
    if (name === 'up') this.main.add(1);
    else if (name === 'down') this.main.add(-1);
    else if (name === 'ok') this.main.clear();
    else return false;
    return true;
  },

  draw(g) {
    g.text(this.app.settings.title, 200, 36, {size: 24, align: 'center', valign: 'middle'});
    g.text(this.main.count, 200, 136, {size: 110, bold: true, align: 'center', valign: 'middle'});
  },
};
