#pragma once

// Everything the firmware writes by itself, with the letters it uses:
//
//   Head   46 pixels, bold      Label  30 pixels, bold      Text  28 pixels
//
// After a change, draw the letters again. They are the ones of the pages of
// the application: cargo run --example firmware_letters
#define PAPER_TEXTS(TEXT) \
  TEXT(Head, date, "%d 月 %d 日  星期%s") \
  TEXT(Head, weekdays, "天一二三四五六") \
  TEXT(Head, setUp, "设置 Wi-Fi") \
  TEXT(Head, updating, "正在更新固件") \
  TEXT(Label, noWifi, "未连接 Wi-Fi") \
  TEXT(Label, noComputer, "未连接到电脑") \
  TEXT(Label, notAdded, "等待添加") \
  TEXT(Text, wifiLost, "正在重新连接，请检查路由器") \
  TEXT(Text, hotspot, "连接热点 %s 可修改设置") \
  TEXT(Text, silent, "正在重新连接，请确认砚屏已运行") \
  TEXT(Text, searching, "正在查找，请在电脑上打开砚屏") \
  TEXT(Text, several, "请在电脑的“屏幕”页中搜索并添加") \
  TEXT(Text, waiting, "请在电脑的“屏幕”页中点击“添加”") \
  TEXT(Text, tooOld, "请更新电脑上的砚屏") \
  TEXT(Text, step1, "1. 手机扫码，连接热点 %s") \
  TEXT(Text, step2, "2. 在弹出的页面中选择 Wi-Fi 并填写密码") \
  TEXT(Text, step2more, "    没有弹出时，用浏览器打开 192.168.4.1") \
  TEXT(Text, step3, "3. 在电脑上打开砚屏，添加这块屏幕") \
  TEXT(Text, cable, "也可以用 USB 数据线连接电脑，在“屏幕”页中配置。") \
  TEXT(Text, about, "%s · 固件 %s") \
  TEXT(Text, fromTo, "%s · 固件 %s → %s") \
  TEXT(Text, patience, "通常不到半分钟，完成后自动重启。") \
  TEXT(Text, stayOn, "请不要关机。没有更新成功时，会恢复到现在的版本。")

namespace texts {
#define PAPER_TEXT(letters, name, text) constexpr char name[] = text;
PAPER_TEXTS(PAPER_TEXT)
#undef PAPER_TEXT
}  // namespace texts
