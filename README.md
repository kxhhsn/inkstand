<p align="center"><img src="assets/icon/inkstand-256.png" width="112" alt=""></p>
<h1 align="center">砚屏</h1>
<p align="center">放在书桌上的墨水屏：看板、应用和语音助手</p>
<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/kxhhsn/inkstand?color=b93a27&label=release" alt="Release"></a>
  <a href="../../actions/workflows/ci.yml"><img src="../../actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-blue" alt="License"></a>
</p>
<p align="center">简体中文 | <a href="README.en.md">English</a></p>

砚屏让 M5Stack PaperS3、ZECTRIX NOTE4 这样的墨水屏常驻在书桌上，显示天气、行情、时间和正在播放的歌词，也能玩一局 2048。拿起蓝牙语音遥控器，或者按住屏幕自己的按键，就可以提问、点歌、控制家里的设备。手边没有墨水屏，用旧平板或手机打开一个网页也行。

程序运行在你的电脑、树莓派或 NAS 上，屏幕只负责显示。装好以后，写固件、连 Wi-Fi、选模型都在同一个控制台里完成，不需要命令行。

> 宋代文人的书桌上，砚台旁边立着一面小屏风，叫作“砚屏”。墨水屏摆在今天的书桌上，差不多也是这个样子。

![控制台](docs/images/app.png)

| 首页 | 首页，任选一张卡片放大 |
| --- | --- |
| ![首页](docs/images/home.png) | ![天气放大的首页](docs/images/home-weather.png) |
| **全部应用** | **2048** |
| ![全部应用](docs/images/apps.png) | ![2048](docs/images/2048.png) |
| **行情** | **天气** |
| ![行情](docs/images/assets.png) | ![天气](docs/images/weather.png) |
| **预报** | **日历** |
| ![预报](docs/images/forecast.png) | ![日历](docs/images/calendar.png) |
| **正在播放** | **歌单与音源** |
| ![正在播放](docs/images/music.png) | ![歌单与音源](docs/images/list.png) |
| **时钟** | **对话** |
| ![时钟](docs/images/clock.png) | ![对话](docs/images/talk.png) |

NOTE4 的屏幕小一些，页面是单独设计的，底部写着三个按键现在能做什么：

| 首页 | 天气 | 行情 | 正在播放 | 对话 |
| --- | --- | --- | --- | --- |
| ![NOTE4 首页](docs/images/note4-home.png) | ![NOTE4 天气](docs/images/note4-weather.png) | ![NOTE4 行情](docs/images/note4-assets.png) | ![NOTE4 正在播放](docs/images/note4-music.png) | ![NOTE4 对话](docs/images/note4-talk.png) |

## 功能

- **看板**：首页最多放 8 张卡片，拖一拖就能换位置，每种屏幕各有各的布局。没人用的时候自动换成时钟，或者你喜欢的页面。
- **应用**：除了内置的行情、天气、音乐、日历和时钟，还可以安装别的应用。应用是为每种屏幕单独设计的，不是把同一个画面放大缩小。自己写一个也不难，会一点 JavaScript 就够了，见[开发应用](docs/apps.md)。
- **语音助手**：按住说话，边想边答，随时可以打断。没有固定口令，一句话里可以交代几件事，例如“音量调到三十，放首安静点的歌，然后显示时钟”。
- **模型自己选**：对话、语音识别和语音合成分别设置，可以用本机的 Ollama，也可以用任何兼容 OpenAI 接口的服务。全部用本机模型时，不联网也能对话。
- **音乐**：本地音乐和同步歌词、[Navidrome](https://www.navidrome.org/) 这类 Subsonic 服务器、全球的网络电台；网易云、QQ 和酷狗音乐通过官方网页播放，用你自己的账号。
- **天气**：全球城市和区县的实况与 10 天预报，来自 Open-Meteo、挪威气象局、WeatherAPI.com、和风天气或彩云天气，一家没有响应就换下一家。
- **行情**：股票、基金、指数、外汇、贵金属、期货和加密货币，带走势图。数据来自腾讯财经、新浪财经、Binance、OKX 与 Gate，也可以[接入自己的接口](docs/data-sources.md)。
- **记忆**：可以让它记住一些事，过几天再问。例如“上周我说车停在哪里”。内容只保存在你的电脑上。
- **工具**：支持 [MCP 服务和 HTTP 接口](docs/tools.md)，可以接入 Home Assistant 之类的系统。每个工具都能设为直接执行、先问我或停用。
- **多块屏幕**：可以同时用几块屏幕和几个遥控器。一块是主屏，其余的跟随它、单独操作，或固定显示一页。
- **反应快，占用少**：按下按键后约 27 毫秒屏幕开始刷新，刷新时可以继续操作。程序用 Rust 编写，空闲时约占 20 MB 内存。

可以这样说：“周末上海天气怎么样”“茅台股价多少”“换一首中文歌”“来点适合下雨天听的歌”“切换到网易云”“打开比特币行情”“打开 2048”“帮我记一下，我的车停在三楼”“黄金和比特币哪个涨得多，把涨得多的显示到屏幕上”。

| 应用 | 工具 |
| --- | --- |
| ![应用](docs/images/console-apps.png) | ![工具](docs/images/tools.png) |
| **天气与数据源** | **音乐与音源** |
| ![天气与数据源](docs/images/data.png) | ![音乐与音源](docs/images/sources.png) |
| **AI 模型** | **遥控器** |
| ![AI 模型](docs/images/ai.png) | ![遥控器](docs/images/remotes.png) |
| **首页布局** | **屏幕与固件** |
| ![首页布局](docs/images/board.png) | ![屏幕与固件](docs/images/screens.png) |

## 下载

在 [**Releases**](../../releases/latest) 下载对应的文件：

| 系统 | 文件 |
| --- | --- |
| Windows 10、11（64 位） | `inkstand-<版本>-windows-x86_64-setup.exe` |
| macOS 14 以上（Apple 芯片） | `inkstand-<版本>-macos-arm64.dmg`，打开后把应用拖进“应用程序” |
| Ubuntu 22.04、Debian 12、Linux Mint 21 及更新版本 | `inkstand_<版本>_amd64.deb` |
| Fedora、openSUSE | `inkstand-<版本>-1.x86_64.rpm` |
| 其他 Linux（glibc 2.35 以上） | `inkstand-<版本>-linux-x86_64.tar.gz`，解压后运行 `inkstand` |
| Docker（NAS、服务器） | [用 compose 部署](#docker)，用网页操作 |
| Linux Server（服务器、树莓派） | [一条命令安装](#linux-server)，用网页操作 |

Linux 的安装包都有 ARM 版本，文件名中带 `arm64` 或 `aarch64`。

安装包没有购买代码签名，第一次打开时系统会拦一下：

- **Windows** 提示“Windows 已保护你的电脑”时，点“更多信息 → 仍要运行”。
- **macOS** 先打开一次并关掉提示，再到“系统设置 → 隐私与安全性”中点“仍要打开”。

Linux 桌面版测试得最充分。Windows 11、macOS 27 和 Ubuntu Server 26.04 也都在真机上装过，前两个还连过 PaperS3，试过遥控器的语音和按键。Windows 10 还没有机会试，遇到问题请[告诉我](../../issues)。

软件和屏幕固件分开更新。软件在“设置”页检查新版本，除了压缩包和 macOS，都可以直接安装；固件有新版本时“屏幕”页会提示，点一下就通过 Wi-Fi 更新，没有成功会自动退回原来的版本。两者默认经过镜像下载，可以在“设置”页更换或关闭。

## 支持的设备

| 屏幕 | |
| --- | --- |
| [M5Stack PaperS3](https://docs.m5stack.com/en/core/PaperS3) | 需要写入砚屏的固件，在控制台中点一下即可 |
| [ZECTRIX NOTE4](https://www.zectrix.com/products.html)（黑白版） | 保留原厂固件，通过局域网连接。自带麦克风和扬声器，没有遥控器也能说话，还可以播放音乐 |
| 平板、手机、电子书 | 有浏览器就行 |

| 遥控器 | |
| --- | --- |
| 小米蓝牙语音遥控器（2 代） | 语音和按键，真机测试过 |
| 小米蓝牙遥控器 2 Pro，其他安卓电视的蓝牙语音遥控器 | 语音和按键。大多使用相同的协议，但没有逐一试过 |
| 其他蓝牙遥控器，使用 USB 接收器的遥控器（仅 Linux） | 按键 |

没有遥控器时，可以直接点屏幕，或在控制台里打字提问。每一页怎样操作，见[按键与触摸](docs/controls.md)。

## 快速开始

以 PaperS3 为例：

1. **打开砚屏**，“概览”页会列出接下来的步骤。
2. **写入固件**：用能传数据的 USB 线连接 PaperS3，在“屏幕”页点“安装固件”。以后就用 Wi-Fi 更新了。
   Linux 第一次使用时要点一次“授权”。没有识别到屏幕时，按住侧边的电源键直到背面红灯闪烁，松开再试。
3. **连接 Wi-Fi**：在同一页填写 Wi-Fi 名称和密码（只支持 2.4 GHz），点“写入并添加”，几秒后屏幕就会显示内容。
   没有数据线时，用手机扫屏幕上的二维码，选择 Wi-Fi 并填写密码，再回到“屏幕”页点“搜索屏幕”并添加。
4. **选择模型**：在“AI 模型”页选一个在线服务并填写密钥，或者选择本机的 Ollama。怎么选见 [AI 模型](docs/ai.md)。
5. **添加遥控器**（可选）：先在系统的蓝牙设置里配对，砚屏会自动用上第一个语音遥控器。第一次使用时，在“遥控器”页点一次“授权”，之后它只控制砚屏，不再当键盘用。

关掉窗口后，程序留在系统托盘里。想让它开机自动启动，在“设置”页打开即可。换一台电脑时，先在旧电脑上移除屏幕，再到新电脑上搜索并添加。

### NOTE4

需要原厂固件 3.7.2 或更高版本，并和电脑在同一个局域网：

1. 在设备的“设置 → 网络同步”中打开“联网保持”。
2. 在砚屏的“屏幕”页点“搜索屏幕”，找到后点“添加”。

连接期间，画面、按键和录音都由砚屏处理，原厂的 AI 服务会暂停。同时按住上、下键三秒就回到原厂界面，设备里的数据和设置都不受影响。想再连接，在“屏幕”页点一下，或在设备的“设置 → 网络同步”中选“连接管理端”。

### 平板与手机

用它们的浏览器打开“屏幕”页给出的地址，再在该页点“添加”。第一次点画面会进入全屏，之后就和触摸屏幕一样，也可以滑动。

## Docker

NAS 上用这个版本最方便，支持 x86_64 和 ARM64。新建一个文件夹，放入 `compose.yaml`：

```yaml
services:
  inkstand:
    image: ghcr.io/kxhhsn/inkstand:latest
    container_name: inkstand
    network_mode: host
    restart: unless-stopped
    volumes:
      - ./data:/data
      # 使用主机的时区
      - /etc/localtime:/etc/localtime:ro
      # 音乐文件夹：去掉下一行开头的 #，把冒号前面改成自己的路径
      # - /volume1/music:/music:ro
```

然后在这个文件夹里运行：

```bash
docker compose up -d
```

用同一网络里的电脑或手机打开 `http://NAS 的地址:8765`，设置访问密码，再搜索并添加屏幕。群晖、飞牛这类 NAS 也可以在 Docker 管理界面里新建“项目”或“Compose”，粘贴同样的内容。

`network_mode: host` 不能省，否则找不到屏幕。蓝牙遥控器在容器里用不了，需要的话请用下面的 Linux Server。更新方法、镜像拉不下来怎么办、第一次怎样写固件，见[用 Docker 部署](docs/docker.md)。

## Linux Server

给服务器和树莓派用的版本，不需要图形桌面，支持 x86_64 和 ARM64，系统要有 systemd：

```bash
curl -fsSL https://github.com/kxhhsn/inkstand/releases/latest/download/install-server.sh | sudo sh
```

连不上 GitHub 时用镜像：

```bash
curl -fsSL https://github.662002.xyz/https://github.com/kxhhsn/inkstand/releases/latest/download/install-server.sh | sudo sh
```

装好后随系统启动，终端里会显示网页地址。用同一网络里的电脑或手机打开，第一次访问时设置密码。更新时再运行一次同样的命令，设置和数据都会保留。

音乐文件夹的权限、遥控器配对、反向代理和卸载方法，见 [Linux 服务器版](docs/server.md)。

## 应用

在控制台的“应用”页点“添加应用”，选好屏幕，就能看到适合它的应用；别人发给你的 `.zip` 文件，用“从文件安装”。

也可以自己做一个。先想好给哪种屏幕用，再为它写画面和操作，两种都想支持就各写一份：

```bash
inkstand app new my-app papers3 note4    # 新建，写明给哪些屏幕用
inkstand app run my-app                  # 在浏览器里试，保存后自动更新
inkstand app pack my-app                 # 打包
```

不用准备墨水屏，也不用编译。完整的说明在[开发应用](docs/apps.md)，[2048](apps/2048) 是现成的例子。做好了欢迎提交到这个仓库。

## 工作方式

```mermaid
%%{init: {"flowchart": {"nodeSpacing": 24, "rankSpacing": 48}}}%%
flowchart TB
  remote["遥控器"] -- "按键、语音" --> app["砚屏（电脑）"]
  browser["浏览器"] -- "控制台" --> app
  app <-- "画面、触摸" --> paper["屏幕"]
  app -- "声音" --> speaker["音箱"]
  app <-- "对话、语音" --> ai["AI 模型"]
  app <-- "天气、行情" --> data["数据源"]
```

计算都在电脑上，屏幕只显示画面、传回操作。两边保持一个长连接，画面一变就送过去；PaperS3 只接收有变化的部分。

在 PaperS3 真机和一台 16 核的 Linux 电脑上测得：

| 项目 | 结果 |
| --- | --- |
| 从按键到屏幕开始刷新（含 Wi-Fi 传输，中位数） | 27 ms |
| 其中电脑生成画面 | 1.1 ms |
| 触摸读取间隔 | 不超过 11 ms，屏幕刷新时也一样 |
| 程序启动到可用 | 约 3 ms |
| 内存：空闲 / 使用一段时间后 | 约 20 MB / 约 35 MB |

打开窗口，或播放网易云、QQ、酷狗音乐时，会另外启动系统的网页组件，用完就释放。

## 常见问题

- **电脑没有识别到 USB 连接的屏幕**：换一根能传数据的线。PaperS3 可以按住侧边电源键直到背面红灯闪烁，进入下载模式。
- **屏幕显示“未连接到电脑”**：看看程序是否在运行，“设置”里是否打开了“局域网访问”，两边是不是同一个网络。被移除过的屏幕要在“屏幕”页重新搜索并添加。电脑换了 IP 不用管，半分钟内会自动重新找到。防火墙要放行 8765 端口（TCP 和 UDP），例如 `sudo ufw allow 8765`。
- **找不到 NOTE4，或者连上后中断**：确认“联网保持”已打开，固件不低于 3.7.2。路由器开了访客网络或 AP 隔离时，电脑访问不到它。自动搜索不到，可以展开搜索结果下面的“按 IP 地址查找”，在设备的“设置 → 网络同步 → 连接管理端”里能看到地址。同一时间只能由一台电脑使用。
- **汉字显示成方框**：装一个中文字体，例如 `sudo apt install fonts-noto-cjk`，再重启程序。
- **关掉窗口后找不到程序**：再启动一次就会回来。GNOME 需要 AppIndicator 扩展才显示托盘图标，Ubuntu 已经自带。
- **启动后打开的是浏览器而不是窗口，或不能用网易云、QQ、酷狗**：系统缺少 WebKitGTK，安装 `libwebkitgtk-6.0-4` 或 `libwebkit2gtk-4.1-0`；网页播放没有声音时，再装 `gstreamer1.0-libav`。
- **WMA、APE 等格式不能播放**：安装 `ffmpeg`。
- **Windows 上遥控器的“返回”键和音量键没有反应**：Windows 不会把这几个键交给程序，在“遥控器”页点“授权”即可。用的是系统自带的驱动，不会安装别的软件；重新配对后要再授权一次。点“恢复为键盘”或卸载程序就能还原。
- **macOS 上遥控器没有反应**：在“遥控器”页点“授权”，并在“系统设置 → 隐私与安全性”的“蓝牙”和“输入监控”中打开砚屏。“输入监控”是 macOS 读取遥控器按键必需的权限，砚屏只打开遥控器，不会读取键盘。
- **列表里没有 USB 遥控器**：有些接收器会被当成键盘，在“添加遥控器”里展开“列表中没有？”就能选到。

## 安全与隐私

- 控制台默认只能在本机打开。打开“远程网页控制”后，同一网络里的设备也能进来，记得同时设置访问密码，否则任何人都能改设置、看对话记忆、使用你的在线服务。
- Linux 服务器版始终要密码，第一次设置只接受局域网访问。密码只保存加盐的散列值，连续输错要等一会儿。网页没有加密，不要直接放到公网上。
- 只打开“局域网访问”时，其他设备读不到设置和密钥；只有在“屏幕”页添加过的屏幕才能取得画面、发送触摸。
- 密钥保存在本机的数据文件夹里，只有当前用户能读，不会传回网页。音乐平台的登录信息也一样，退出登录时删除。
- 使用在线模型时，录音、文字和已启用的记忆会发送给你选择的服务商。天气和行情请求只包含城市坐标与行情代码。
- 安装的应用在隔离的环境里运行，读不到你的设置、密钥和记忆，只能访问它事先写明的网站。
- 还没有连接电脑的 PaperS3，会接受同一局域网里第一台添加它的电脑。NOTE4 使用原厂定义的局域网协议，没有加密和身份验证。

发现安全问题，请按 [SECURITY.md](SECURITY.md) 私下告诉我。

## 参与开发

```bash
cargo run                     # 需要 Rust 1.92 以上和 C 编译器
cargo test
pio run -d firmware           # PaperS3 的固件，需要 PlatformIO
```

代码结构见 [docs/architecture.md](docs/architecture.md)，怎样提交改动见 [CONTRIBUTING.md](CONTRIBUTING.md)，发布流程见 [docs/releasing.md](docs/releasing.md)。

## 致谢

- 遥控器的语音协议和解码改编自 [remote-mic-app / SayAll](https://github.com/HD838A/remote-mic-app)（GPL-3.0-only）。
- NOTE4 的连接依据原厂公开的局域网协议实现，并参考了 [zectrix-local-push-sdk](https://github.com/itopinion/zectrix-local-push-sdk)（MIT）；录音和播报的编解码使用 [ropus](https://github.com/0x4D44/ropus)（BSD-3-Clause）。
- 应用运行在 [QuickJS-ng](https://github.com/quickjs-ng/quickjs) 上，通过 [rquickjs](https://github.com/DelSkayn/rquickjs) 接入（均为 MIT）。
- 天气数据来自 [Open-Meteo](https://open-meteo.com/)（CC BY 4.0，免费接口仅限非商业用途）与 [MET Norway](https://api.met.no/)（CC BY 4.0），以及你自己配置的 [WeatherAPI.com](https://www.weatherapi.com/)、[和风天气](https://www.qweather.com/)、[彩云天气](https://caiyunapp.com/)。地点数据来自 Open-Meteo 与 [OpenStreetMap](https://www.openstreetmap.org/copyright) 贡献者（ODbL）。
- 行情数据来自腾讯财经、新浪财经、Binance、OKX 与 Gate 的公开接口。电台目录来自 [Radio Browser](https://www.radio-browser.info/)。
- 界面图标来自 [Lucide](https://lucide.dev)（ISC），看板数字使用 DejaVu Sans Bold 的子集（[许可](assets/digits.LICENSE.txt)）。
- 固件使用 [M5Unified](https://github.com/m5stack/M5Unified) 和 [M5GFX](https://github.com/m5stack/M5GFX)，自带的文字由 [Noto Sans CJK](https://github.com/notofonts/noto-cjk)（SIL OFL 1.1）与 DejaVu Sans Bold 绘制。

## 许可证

[GPL-3.0-only](LICENSE)

砚屏是个人开源项目，与文中提到的硬件厂商、音乐平台和 AI 服务商没有关联。产品名称和商标归各自的权利人所有，这里只用来说明兼容性。网易云、QQ 和酷狗的功能通过官方网页实现，请遵守各平台的用户协议和版权规定。行情数据可能有延迟或错误，仅供参考，不构成投资建议。
