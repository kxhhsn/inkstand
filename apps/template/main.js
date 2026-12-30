// What the application knows and does, whatever screen shows it. How it looks
// and is used is in a file of its own for every kind of screens.
// docs/apps.md tells everything that is possible.
export default {
  start(app) {
    this.count = app.storage.get('count', 0);
  },

  add(number) {
    this.count += number;
    this.app.storage.set('count', this.count);
  },

  clear() { this.add(-this.count); },
};
