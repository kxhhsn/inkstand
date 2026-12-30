#pragma once

// What a finger on the panel does. A touch is told at once. Only while the page
// wants swipes, it is told when it is clear which of both it is: as soon as the
// finger has moved far enough, or when it is lifted.
#include <stdlib.h>

struct Finger {
  // Pixels of the panel, which has ten of them in a millimetre.
  static constexpr int FAR = 64;

  struct Event {
    enum Kind { Nothing, Touch, Swipe } kind;
    int x, y, toX, toY;
  };

  Event follow(bool down, int x, int y, bool swipes) {
    const bool begins = down && !down_, ends = !down && down_;
    down_ = down;
    if (begins) {
      x_ = x;
      y_ = y;
      told_ = !swipes;
      return told_ ? Event{Event::Touch, x, y, x, y} : Event{};
    }
    if (told_ || (!down && !ends)) return {};
    const bool far = down && (abs(x - x_) >= FAR || abs(y - y_) >= FAR);
    if (!far && !ends) return {};
    told_ = true;
    return far ? Event{Event::Swipe, x_, y_, x, y} : Event{Event::Touch, x_, y_, x_, y_};
  }

 private:
  bool down_ = false, told_ = true;
  int x_ = 0, y_ = 0;
};
