<p align="center"><img src="assets/icon/inkstand-256.png" width="112" alt=""></p>
<h1 align="center">Inkstand</h1>
<p align="center">An e-paper display for your desk: dashboard, apps and a voice assistant</p>
<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/kxhhsn/inkstand?color=b93a27&label=release" alt="Release"></a>
  <a href="../../actions/workflows/ci.yml"><img src="../../actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue" alt="License"></a>
</p>
<p align="center"><a href="README.md">简体中文</a> | English</p>

Inkstand keeps an e-paper display such as the M5Stack PaperS3 or the ZECTRIX NOTE4 on your desk and shows the weather, prices, the time and the lyrics of the song that is playing. You can also play a round of 2048 on it. Pick up a Bluetooth voice remote, or hold the button of the display itself, to ask a question, play music or control things at home. No e-paper at hand? An old tablet or phone with a web browser works as well.

The program runs on your computer, a Raspberry Pi or a NAS; the display only shows pictures and reports touches. Flashing the firmware, setting up Wi-Fi and choosing the models all happen in one control panel. There is no command line to deal with.

> In the Song dynasty, scholars kept a small screen beside the inkstone on their desks, a *yàn píng* (砚屏). An e-paper display on a desk of today is not that different.

The control panel and the voice prompts are in Chinese for now.

![Control panel](docs/images/app.png)

| Home | Home, with another card enlarged |
| --- | --- |
| ![Home](docs/images/home.png) | ![Home with the weather enlarged](docs/images/home-weather.png) |
| **All apps** | **2048** |
| ![All apps](docs/images/apps.png) | ![2048](docs/images/2048.png) |
| **Prices** | **Weather** |
| ![Prices](docs/images/assets.png) | ![Weather](docs/images/weather.png) |
| **Forecast** | **Calendar** |
| ![Forecast](docs/images/forecast.png) | ![Calendar](docs/images/calendar.png) |
| **Now playing** | **Songs and sources** |
| ![Now playing](docs/images/music.png) | ![Songs and sources](docs/images/list.png) |
| **Clock** | **Conversation** |
| ![Clock](docs/images/clock.png) | ![Conversation](docs/images/talk.png) |

The NOTE4 is smaller and has pages of its own. The bottom line tells what its three buttons do:

| Home | Weather | Prices | Now playing | Conversation |
| --- | --- | --- | --- | --- |
| ![NOTE4 home](docs/images/note4-home.png) | ![NOTE4 weather](docs/images/note4-weather.png) | ![NOTE4 prices](docs/images/note4-assets.png) | ![NOTE4 music](docs/images/note4-music.png) | ![NOTE4 conversation](docs/images/note4-talk.png) |

## Features

- **Dashboard** – up to eight cards on the home page. Drag them around; each kind of display has a layout of its own. When nobody uses the display it can change to a clock, or to any page you like.
- **Apps** – prices, weather, music, calendar and clock are built in, and more can be installed. Apps are designed for each kind of display separately instead of being stretched to fit. Writing one takes nothing but a little JavaScript, see [Writing an app](docs/apps.md).
- **Voice assistant** – hold the button and talk. The answer starts while it is still being written, and you can interrupt it at any time. There are no fixed commands, and one sentence may contain several wishes: “volume to thirty, play something quiet, then show the clock”.
- **Your choice of models** – conversation, speech recognition and speech synthesis are set separately, each with Ollama on your own computer or any service with an OpenAI-compatible API. With local models only, it works offline.
- **Music** – local files with synchronised lyrics, Subsonic servers such as [Navidrome](https://www.navidrome.org/), and internet radio from all over the world. NetEase, QQ and Kugou Music are played through their official web pages with your own account.
- **Weather** – current conditions and a ten-day forecast for places worldwide, from Open-Meteo, MET Norway, WeatherAPI.com, QWeather or Caiyun. If one does not answer, the next one is asked.
- **Prices** – shares, funds, indexes, currencies, metals, futures and cryptocurrencies with charts, from Tencent, Sina, Binance, OKX and Gate, or [an interface of your own](docs/data-sources.md).
- **Memory** – tell it something and ask days later: “where did I say the car is parked last week?”. It stays on your computer.
- **Tools** – [MCP servers and HTTP endpoints](docs/tools.md), for example Home Assistant. Each tool may run freely, only after asking you, or not at all.
- **More than one display** – use several displays and remotes at once. One is the main display; the others follow it, are used on their own, or always show one page.
- **Quick and small** – the display begins to refresh about 27 ms after you press a key and takes the next one meanwhile. Written in Rust, it needs about 20 MB of memory when idle.

| Apps | Tools |
| --- | --- |
| ![Apps](docs/images/console-apps.png) | ![Tools](docs/images/tools.png) |
| **Weather and its sources** | **Music** |
| ![Weather and its sources](docs/images/data.png) | ![Music](docs/images/sources.png) |
| **Models** | **Remotes** |
| ![Models](docs/images/ai.png) | ![Remotes](docs/images/remotes.png) |
| **Home page layout** | **Displays and firmware** |
| ![Home page layout](docs/images/board.png) | ![Displays and firmware](docs/images/screens.png) |

## Download

Get the file for your system from [**Releases**](../../releases/latest):

| System | File |
| --- | --- |
| Windows 10, 11 (64-bit) | `inkstand-<version>-windows-x86_64-setup.exe` |
| macOS 14 or later (Apple silicon) | `inkstand-<version>-macos-arm64.dmg` |
| Ubuntu 22.04, Debian 12, Linux Mint 21 or later | `inkstand_<version>_amd64.deb` |
| Fedora, openSUSE | `inkstand-<version>-1.x86_64.rpm` |
| Other Linux (glibc 2.35 or later) | `inkstand-<version>-linux-x86_64.tar.gz` |
| Docker (NAS, servers) | [a compose file](#docker), used from a web browser |
| Linux Server, Raspberry Pi | [one command](#linux-server), used from a web browser |

All Linux packages also exist for ARM (`arm64`, `aarch64`).

The packages are not signed by a certificate authority, so the system stops them once:

- **Windows** shows “Windows protected your PC”: choose “More info → Run anyway”.
- **macOS**: open the app once, close the message, then choose “Open Anyway” in “System Settings → Privacy & Security”.

The Linux desktop version is the best tested one. Windows 11, macOS 27 and Ubuntu Server 26.04 were installed on real machines as well, the first two also with a PaperS3 and a voice remote. Windows 10 has not been tried yet; please [tell me](../../issues) if something does not work.

The program and the firmware of the displays are updated separately. The program looks for a new version on the page **设置** (Settings) and installs it, except for macOS and the archives. When there is a new firmware, the page **屏幕** (Displays) says so and installs it over Wi-Fi; if it does not work, the display goes back to the earlier one. Both are downloaded through a mirror by default, which can be changed or switched off in the settings.

## Supported devices

| Display | |
| --- | --- |
| [M5Stack PaperS3](https://docs.m5stack.com/en/core/PaperS3) | Runs the firmware of Inkstand, which is flashed from the control panel |
| [ZECTRIX NOTE4](https://www.zectrix.com/products.html) (black and white) | Keeps its own firmware and is connected over the local network. It has a microphone and a speaker, so you can talk to it without a remote and play music on it |
| Tablets, phones, e-readers | Anything with a web browser |

| Remote | |
| --- | --- |
| Xiaomi Bluetooth Voice Remote 2 | Voice and keys, tested |
| Xiaomi Bluetooth Remote 2 Pro and other Bluetooth voice remotes for Android TV | Voice and keys. Most of them use the same protocol, but not all were tried |
| Other Bluetooth remotes, remotes with a USB receiver (Linux only) | Keys |

Without a remote, touch the display or type your question in the control panel. [Keys and touches](docs/controls.md) (Chinese) describes every page.

## Getting started

With a PaperS3:

1. **Open Inkstand.** The first page lists the next steps.
2. **Flash the firmware.** Connect the PaperS3 with a USB data cable and press **安装固件** (Install firmware) on the page **屏幕** (Displays). Later updates arrive over Wi-Fi.
   On Linux, press **授权** (Allow) once before. If the display is not found, hold its power button until the red light on the back blinks, then try again.
3. **Set up Wi-Fi.** Enter the name and password on the same page (2.4 GHz only) and press **写入并添加** (Write and add). The dashboard appears after a few seconds.
   Without a cable, scan the QR code on the display with your phone, choose your Wi-Fi and enter its password. Then press **搜索屏幕** (Find displays) and **添加** (Add).
4. **Choose the models** on the page **AI 模型** (Models): an online service with your key, or Ollama on your own computer. See [Models](docs/ai.md) (Chinese).
5. **Add a remote** (optional). Pair it in the Bluetooth settings of your system; the first voice remote is used automatically. Press **授权** (Allow) once on the page **遥控器** (Remotes). From then on it controls Inkstand and is no longer a keyboard.

When you close the window, the program stays in the system tray. It can start with the system, see the page **设置** (Settings). To move a display to another computer, remove it on the old one first, then find and add it on the new one.

**NOTE4** (firmware 3.7.2 or later, in the same network): turn on **联网保持** (Keep connected) in its settings under **网络同步** (Network Sync), then find and add it on the page **屏幕**. Inkstand takes over the picture, the buttons and the recordings while it is connected. Holding both side buttons for three seconds brings back its own pages; its data and settings are not touched.

**Tablets and phones**: open the address given on the page **屏幕** in their browser and add them there. The first tap fills the screen, after that they work like a touch display.

## Docker

The easiest way on a NAS, for x86_64 and ARM64. Put a `compose.yaml` into a new folder:

```yaml
services:
  inkstand:
    image: ghcr.io/kxhhsn/inkstand:latest
    container_name: inkstand
    network_mode: host
    restart: unless-stopped
    volumes:
      - ./data:/data
      # The time zone of the host
      - /etc/localtime:/etc/localtime:ro
      # Your music: remove the # and put your own path before the colon
      # - /volume1/music:/music:ro
```

Then run this in the folder:

```bash
docker compose up -d
```

Open `http://address-of-the-nas:8765` from another device in the same network, choose a password, then find and add your display. Many NAS systems also take the same text in their Docker app, as a new “project” or “compose”.

Do not leave out `network_mode: host`, or no display will be found. Bluetooth remotes do not work inside a container; use Linux Server for them. [Docker](docs/docker.md) (Chinese) tells how to update, what to do when the image cannot be pulled, and how to flash a PaperS3 for the first time.

## Linux Server

For servers and a Raspberry Pi with systemd, on x86_64 and ARM64. No desktop is needed:

```bash
curl -fsSL https://github.com/kxhhsn/inkstand/releases/latest/download/install-server.sh | sudo sh
```

It runs as a service and prints the address of its page. Open it from another device in the same network; the first visitor chooses the password. Run the same command again to update, your settings and data are kept. Music folders, remotes, a reverse proxy and how to uninstall it are described in [Linux Server](docs/server.md) (Chinese).

## Apps

Press **添加应用** (Add app) on the page **应用** (Apps) and pick your display to see the apps that are made for it. A `.zip` file that somebody has sent you can be installed with **从文件安装** (Install from file).

You can also make one of your own. Decide which display it is for, then write how it looks and is used there; for both displays you write that part twice:

```bash
inkstand app new my-app papers3 note4    # create it for these displays
inkstand app run my-app                  # try it in the browser, reloads when you save
inkstand app pack my-app                 # pack it
```

You need neither an e-paper display nor a compiler. [Writing an app](docs/apps.md) (Chinese) has the details, and [2048](apps/2048) is a complete example. Contributions to this repository are welcome.

## How it works

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 24, "rankSpacing": 48}}}%%
flowchart TB
  remote["Remote"] -- "keys, voice" --> app["Inkstand (computer)"]
  browser["Browser"] -- "control panel" --> app
  app <-- "pictures, touches" --> paper["Display"]
  app -- "sound" --> speaker["Speaker"]
  app <-- "conversation, speech" --> ai["Models"]
  app <-- "weather, prices" --> data["Data sources"]
```

Everything is computed on the computer; the display shows pictures and reports what you do. Both keep a connection open, so that a new picture is sent at once, and a PaperS3 only receives what has changed.

Measured with a real PaperS3 and a Linux computer with 16 cores:

| | |
| --- | --- |
| From a key to the beginning of the refresh, Wi-Fi included (median) | 27 ms |
| Drawing the picture on the computer | 1.1 ms |
| Time between two looks at the touch panel | at most 11 ms, also during a refresh |
| Start of the program | about 3 ms |
| Memory, idle / after some use | about 20 MB / about 35 MB |

The window, and NetEase, QQ or Kugou Music, need the web component of the system, which is started when needed and ended afterwards.

## Security and privacy

- Only this computer can open the control panel by default. If you allow other devices, set a password as well; without one, anybody in the network can change the settings, read stored conversations and use your online services.
- Linux Server always asks for a password, which can only be chosen from the local network. The page is not encrypted, so do not expose it to the internet.
- A display gets pictures and may send touches only after you have added it.
- Keys are stored on your computer, readable for your user only, and never sent back to the page.
- With online models, recordings, text and the memory you have enabled are sent to the service you chose. Requests for weather and prices contain nothing but coordinates and symbols.
- Apps run in an isolated environment. They cannot read your settings, keys or memory, and only reach the hosts they have declared.
- A PaperS3 without a computer accepts the first one in the network that adds it. The network protocol of the NOTE4, which its maker defines, has neither encryption nor authentication.

Please report vulnerabilities as described in [SECURITY.md](SECURITY.md).

## Development

```bash
cargo run                     # Rust 1.92 or later and a C compiler
cargo test
pio run -d firmware           # firmware of the PaperS3, needs PlatformIO
```

See [docs/architecture.md](docs/architecture.md) for the structure of the code, [CONTRIBUTING.md](CONTRIBUTING.md) for how to contribute and [docs/releasing.md](docs/releasing.md) for how releases are made. Issues and pull requests are welcome in English and Chinese.

## Acknowledgements

- The voice protocol of the remotes and its decoder are adapted from [remote-mic-app / SayAll](https://github.com/HD838A/remote-mic-app) (GPL-3.0-only).
- The connection to the NOTE4 follows the published protocol of its maker, with [zectrix-local-push-sdk](https://github.com/itopinion/zectrix-local-push-sdk) (MIT) as a reference. Recordings and speech use [ropus](https://github.com/0x4D44/ropus) (BSD-3-Clause).
- Apps run on [QuickJS-ng](https://github.com/quickjs-ng/quickjs) through [rquickjs](https://github.com/DelSkayn/rquickjs) (both MIT).
- Weather data comes from [Open-Meteo](https://open-meteo.com/) (CC BY 4.0, the free interface is for non-commercial use) and [MET Norway](https://api.met.no/) (CC BY 4.0), or from [WeatherAPI.com](https://www.weatherapi.com/), [QWeather](https://www.qweather.com/) and [Caiyun](https://caiyunapp.com/) if you set them up. Places come from Open-Meteo and the contributors of [OpenStreetMap](https://www.openstreetmap.org/copyright) (ODbL).
- Prices come from the public interfaces of Tencent, Sina, Binance, OKX and Gate, radio stations from [Radio Browser](https://www.radio-browser.info/).
- Icons are from [Lucide](https://lucide.dev) (ISC). The large digits are a subset of DejaVu Sans Bold ([licence](assets/digits.LICENSE.txt)).
- The firmware uses [M5Unified](https://github.com/m5stack/M5Unified) and [M5GFX](https://github.com/m5stack/M5GFX). Its letters are drawn from [Noto Sans CJK](https://github.com/notofonts/noto-cjk) (SIL OFL 1.1) and DejaVu Sans Bold.

## License

[GPL-3.0-only](LICENSE)

Inkstand is a personal open source project and is not affiliated with the hardware makers, music platforms and AI providers mentioned here. Names and trademarks belong to their owners and are only used to describe compatibility. NetEase, QQ and Kugou Music are used through their official web pages; please respect their terms and copyright. Prices may be late or wrong and are not investment advice.
