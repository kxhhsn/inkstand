// g++ -std=c++17 -Wall -Wextra -Werror test_finger.cpp && ./a.out
#include <cassert>
#include <cstdio>
#include "../src/finger.h"

using Event = Finger::Event;

int main() {
  // A touch counts when it begins, and only once.
  Finger finger;
  Event event = finger.follow(true, 100, 200, false);
  assert(event.kind == Event::Touch && event.x == 100 && event.y == 200);
  assert(finger.follow(true, 400, 200, false).kind == Event::Nothing);
  assert(finger.follow(false, 400, 200, false).kind == Event::Nothing);
  assert(finger.follow(false, 0, 0, false).kind == Event::Nothing);
  // Where somebody may swipe it has to wait until the finger is lifted.
  assert(finger.follow(true, 100, 200, true).kind == Event::Nothing);
  assert(finger.follow(true, 130, 190, true).kind == Event::Nothing);
  event = finger.follow(false, 130, 190, true);
  assert(event.kind == Event::Touch && event.x == 100 && event.y == 200 && event.toX == 100);
  assert(finger.follow(false, 130, 190, true).kind == Event::Nothing);
  // A swipe is told while the finger still moves, and lifting it is nothing more.
  assert(finger.follow(true, 300, 300, true).kind == Event::Nothing);
  event = finger.follow(true, 305, 300 - Finger::FAR, true);
  assert(event.kind == Event::Swipe && event.x == 300 && event.y == 300 && event.toX == 305 && event.toY == 236);
  assert(finger.follow(true, 305, 100, true).kind == Event::Nothing);
  assert(finger.follow(false, 305, 100, true).kind == Event::Nothing);
  // The page may change while the finger is down.
  assert(finger.follow(true, 10, 10, false).kind == Event::Touch);
  assert(finger.follow(true, 200, 10, true).kind == Event::Nothing);
  assert(finger.follow(false, 200, 10, true).kind == Event::Nothing);
  std::puts("ok");
}
