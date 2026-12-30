// g++ -std=c++17 -Wall -Wextra -Werror test_update.cpp && ./a.out
#include <cassert>
#include <cstdio>
#include <string>
#include "../src/update.h"

static std::string signature() {
  std::string all;
  for (size_t i = 0; i < update::SIGNATURE; ++i) all += static_cast<char>(i);
  return all;
}

// The signature is parted from the firmware wherever a packet ends.
static void parts() {
  const std::string firmware(1000, '\xe9'), all = signature() + firmware;
  for (size_t step : {1u, 7u, 255u, 256u, 257u, 700u, 4096u}) {
    update::File file;
    std::string got;
    for (size_t at = 0; at < all.size(); at += step) {
      const size_t size = std::min(step, all.size() - at);
      assert(file.feed(reinterpret_cast<const uint8_t *>(all.data()) + at, size, [&](const uint8_t *data, size_t part) {
        assert(part > 0);
        got.append(reinterpret_cast<const char *>(data), part);
        return true;
      }));
    }
    assert(got == firmware && !memcmp(file.signature(), signature().data(), update::SIGNATURE));
  }
  // Whoever cannot write any more says so.
  update::File file;
  assert(!file.feed(reinterpret_cast<const uint8_t *>(all.data()), all.size(), [](const uint8_t *, size_t) { return false; }));
}

int main() {
  parts();
  puts("update: ok");
}
