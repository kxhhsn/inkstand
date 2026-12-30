#pragma once

// A new firmware that the computer sends over the network. A signature stands
// in front of it, so that nobody else in the network can put anything into the
// screen.
//
// Independent of Arduino, so that it can be tested on a computer.
#include <stddef.h>
#include <stdint.h>
#include <string.h>

namespace update {

// RSA with 2048 bits over the SHA-256 of the firmware.
constexpr size_t SIGNATURE = 256;
// A new firmware has this long to get a picture. Otherwise the earlier one
// comes back.
#ifndef TRIAL_SECONDS
#define TRIAL_SECONDS 180
#endif
// Without power from outside the battery must last until the end.
constexpr int LOWEST_CHARGE = 30;
// The computer or the Wi-Fi is gone if nothing arrives for so long.
constexpr unsigned long SILENCE_MS = 30000;

// Why it did not work, as the computer gets to know it.
constexpr char BATTERY[] = "battery", NETWORK[] = "network", MEMORY[] = "memory", FOREIGN[] = "foreign";

// Parts the signature from the firmware behind it while both arrive.
class File {
 public:
  // `firmware` says whether it could use its bytes.
  template <typename Sink>
  bool feed(const uint8_t *data, size_t size, Sink firmware) {
    const size_t rest = SIGNATURE - signed_, part = size < rest ? size : rest;
    memcpy(signature_ + signed_, data, part);
    signed_ += part;
    return part == size || firmware(data + part, size - part);
  }

  const uint8_t *signature() const { return signature_; }

 private:
  uint8_t signature_[SIGNATURE] = {};
  size_t signed_ = 0;
};

}  // namespace update
