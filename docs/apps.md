# 开发应用

应用是一个文件夹，里面有一份说明（`app.json`）、应用的数据与规则（`main.js`）、每种屏幕各一个文件，以及一个图标。砚屏负责屏幕、按键、触摸、保存和刷新，应用只需要说明“画什么”和“按下之后怎样”。不需要编译，也不需要改动砚屏的代码。

仓库里的 [`apps/2048`](../apps/2048) 是一个完整的例子，用到了下面的大部分内容。

## 先选屏幕

写应用之前，先决定它给哪些屏幕用。可以只适配一种，也可以适配几种：

- **适合才适配。** 屏幕的大小、按键和刷新速度差别很大，同一个应用在这块屏幕上好用，在另一块上不一定好用。例如 2048 需要四个方向，所以只适配 PaperS3，没有适配只有三个键的 NOTE4。
- **每种屏幕单独做。** 画面和操作写在各自的文件里，按那块屏幕的尺寸和按键来设计。不做一个通用版本再缩放到各种屏幕上，那样每块屏幕上的效果都不好。
- **没有适配的屏幕上不会出现。** 用户在那块屏幕的应用列表、首页和待机页面里都看不到它，“添加应用”也按屏幕分类。

`app.json` 的 `screens` 写明适配了哪些屏幕。每写一种，文件夹里就要有它的文件，缺少时不能打包：

| 屏幕 | 名称 | 文件 | 画面 | 操作 | 换一幅画面 |
| --- | --- | --- | --- | --- | --- |
| [PaperS3](#papers3papers3) | `papers3` | `papers3.js` | 960×540，黑白，照片可用 16 级灰度 | 触摸、滑动、遥控器 | 不到 0.1 秒 |
| [NOTE4](#note4note4) | `note4` | `note4.js` | 400×300，黑白 | 三个按键、遥控器 | 约 1 秒 |

砚屏以后支持新的屏幕时，会加到这张表里。已有的应用不受影响，也不会自动出现在新屏幕上；要适配它，写一个新的文件并提高版本号即可。

### PaperS3（`papers3`）

平板与手机用浏览器作为屏幕时，显示的也是这一种。

- **画面**：上方 84 像素是标题和时间，应用使用下面的 960×456；`"fullscreen": true` 时使用全部的 960×540。
- **操作**：可以触摸和滑动，用户手里也可能只有遥控器，所以两种都要能用。遥控器有方向键、确认、返回和菜单。
- **字号**：正文 26 以上。触摸的按钮边长 70 以上，手指才点得准。
- **适合**：游戏、动画、照片，以及内容较多的页面。每秒最多显示约 15 幅黑白画面，一般用 `app.every(100, …)` 就够了。

### NOTE4（`note4`）

- **画面**：上方是标题和时间，下方一行说明按键，应用使用中间的 400×232；`"fullscreen": true` 时使用全部的 400×300。
- **操作**：没有触摸，只有上、下和确认三个键。长按上键是 `back`，长按下键是 `menu`，按住确认键是对助手说话。它作为主屏时，遥控器的左右键也会传给应用，但不能只靠它们。
- **字号**：正文 15 以上。
- **适合**：一眼看完的内容、清单、提醒、计数。换一幅画面约需 1 秒，不适合动画和需要连续操作的游戏。

## 五分钟上手

只需要装好砚屏，不需要墨水屏。

```bash
inkstand app new my-app                  # 新建一个适配 PaperS3 的应用
inkstand app new my-app papers3 note4    # 或者写明适配哪些屏幕
inkstand app run my-app                  # 试运行
```

`run` 会为每种屏幕给出一个网址，用浏览器打开就是那块屏幕：方向键、回车、`Esc`（返回）和 `M`（菜单）相当于按键，鼠标点击和拖动相当于触摸和滑动。修改并保存文件后，应用自动重新载入；`console.log` 的内容和出错的位置显示在终端里。它使用自己的数据文件夹，不影响正在使用的砚屏。

完成后打包：

```bash
inkstand app pack my-app     # 得到 my-app-0.1.zip
```

在控制台的“应用 → 添加应用”页点击“从文件安装”，选择这个文件，就能在真正的屏幕上使用。

还可以直接画成图片，适合核对排版：

```bash
inkstand app shot my-app out.png key:up touch:480,300 swipe:left
inkstand app shot my-app note4.png --screen note4 key:up
inkstand app shot my-app home.png page:home        # 首页上的卡片
```

Windows 上的程序是 `%LOCALAPPDATA%\Programs\Inkstand\Inkstand.exe`，macOS 上是 `/Applications/Inkstand.app/Contents/MacOS/inkstand`。

## app.json

```json
{
  "id": "my-app",
  "name": "我的应用",
  "version": "0.1",
  "description": "一句话说明它做什么",
  "inkstand": "1.0",
  "screens": {
    "papers3": {"swipes": true},
    "note4": {"keys": [["上下", "选择"], ["确认", "开始"]]}
  }
}
```

| 字段 | 说明 |
| --- | --- |
| `id` | 必填。小写字母、数字和连字符，最多 32 个字符。发布后不要更改，数据按它保存 |
| `name` | 必填。显示的名称，最多 16 个字 |
| `version` | 必填。数字版本号，例如 `1.0` |
| `screens` | 必填。适配的屏幕，以及它在每种屏幕上的选项，没有选项时写 `{}` |
| `description` | 一句话介绍，最多 80 个字 |
| `author` | 作者 |
| `inkstand` | 需要的最低砚屏版本 |
| `background` | `true` 时没有人看也继续运行，例如需要慢慢长大的桌宠。默认在离开两分钟后结束 |
| `uses` | 需要看板上的哪些数据：`weather`、`quotes`、`music` |
| `network` | 需要访问的主机名，例如 `["api.example.com"]`，可以用 `*.example.com`。没有写明的一律不能访问，安装时会告诉用户 |
| `settings` | 控制台上的设置项，见[设置](#设置) |
| `uploads` | 允许用户上传文件，见[文件](#文件) |
| `page` | 自己的设置页，一个 `.html` 文件，见[自己的设置页](#自己的设置页) |
| `tools` | 助手可以使用的功能，见[助手](#助手) |

每种屏幕的选项都可以省略：

| 选项 | 说明 |
| --- | --- |
| `fullscreen` | `true` 时占满整块屏幕，不显示标题和时间。在 PaperS3 上，从屏幕左边缘向右滑可以返回；最好也提供一个退出的办法，见 `app.exit()` |
| `card` | `true` 时自己画首页上的卡片，否则卡片显示图标和名称 |
| `talk` | `true` 时由应用自己显示与助手的对话，见[助手](#助手) |
| `swipes` | 用于 PaperS3。`true` 时能收到滑动。点击要等手指抬起才能确定，会略慢一点，所以只在需要时打开 |
| `keys` | 用于 NOTE4。底部的按键说明，最多 4 组，例如 `[["上下", "选择"], ["确认", "开始"]]`。“长按上 返回”会自动加上 |

图标有两个：`icon.png` 必须有，正方形，边长 192 像素或更大，黑色图案、透明背景，用在屏幕上；`icon.svg` 可以没有，可以带颜色，用在控制台上。

## main.js

应用知道什么、能做什么，与屏幕无关：分数、清单、从网络取来的数据，以及它们怎样变化。导出一个对象或一个类，函数都可以省略，`this.app` 是下面说的接口：

```js
export default {
  start(app) {
    this.count = app.storage.get('count', 0);
  },
  add(number) {
    this.count += number;
    this.app.storage.set('count', this.count);
  },
};
```

| 函数 | 什么时候调用 |
| --- | --- |
| `start(app)` | 启动时，一次 |
| `open()`、`close()` | 有人打开了它的页面，或所有屏幕都离开了 |
| `minute()` | 每到新的一分钟 |
| `changed()` | 用户修改了设置，或上传、删除了文件 |
| `talk()` | 对话有了变化，需要 `"talk": true` |
| `status()` | 返回一句话，告诉助手现在的情况，例如“分数 128” |
| `tools` | 助手可以使用的功能，见[助手](#助手) |

代码可以分成几个文件，用 `import {…} from './game.js'` 引入。

## 每种屏幕的文件

`papers3.js`、`note4.js` 决定应用在那块屏幕上的样子和操作方法。同样导出一个对象或一个类，`this.main` 是 `main.js` 导出的对象，`this.app` 是同一个接口：

```js
// note4.js：400×232，三个按键
export default {
  key(name) {
    if (name === 'up') this.main.add(1);
    else if (name === 'down') this.main.add(-1);
    else return false;
    return true;
  },
  draw(g) {
    g.text(this.main.count, 200, 116, {size: 110, bold: true, align: 'center', valign: 'middle'});
  },
};
```

每次发生了什么（按键、触摸、定时器、设置变化……），砚屏都会接着调用一次 `draw`，在一张空白的画面上重新画出全部内容。不需要考虑哪里变了：画面和上次相同时屏幕不会刷新，不同时只刷新有变化的部分。几种屏幕同时显示它时，数据是同一份，画面各画各的。

| 函数 | 什么时候调用 |
| --- | --- |
| `draw(g)` | 必须有。需要画面时 |
| `card(g)` | 需要首页卡片时，要写明 `"card": true`。卡片有几种大小，由首页布局决定，按 `g.width` 与 `g.height` 安排 |
| `key(name)` | 按下 `up`、`down`、`left`、`right`、`ok`、`back` 或 `menu`。对 `back` 和 `menu` 返回 `true` 表示已经处理，否则砚屏按平常的方式离开 |
| `touch(x, y)` | 点击，坐标与 `draw` 相同 |
| `swipe(direction)` | 向 `left`、`right`、`up`、`down` 滑动，要写明 `"swipes": true` |
| `open()`、`close()` | 有人在这种屏幕上打开了它，或离开了 |

### app

| 接口 | 说明 |
| --- | --- |
| `app.screens` | 正在显示它的屏幕，例如 `['papers3']`。没有人看时是空的 |
| `app.settings` | 当前的设置，例如 `app.settings.title` |
| `app.storage` | `get(键, 默认值)`、`set(键, 值)`、`remove(键)`、`clear()`。能写成 JSON 的都可以保存，合计 2 MB |
| `app.every(毫秒, 函数)`、`app.after(毫秒, 函数)` | 反复执行，或稍后执行一次。返回编号，用 `app.stop(编号)` 取消。没有人看时会暂停，除非 `"background": true` |
| `app.files` | 用户上传的文件和应用自带的文件：`list()`、`text(名称)`、`json(名称)`、`bytes(名称)`、`size(名称)`（图片的宽和高） |
| `app.fetch(网址, {method, headers, body})` | 访问网络，返回 Promise，结果有 `ok`、`status`、`text()`、`json()`。只能访问 `network` 中的主机 |
| `app.dashboard()` | `uses` 中声明的数据，见下 |
| `app.time()` | 用户所在时区的时间：`year`、`month`、`day`、`weekday`（1 是周一）、`hour`、`minute`、`second` |
| `app.say(文字)` | 用助手的声音说一句话。正在对话时不会插嘴 |
| `app.talk` | 正在进行的对话：`title`、`user`、`reply`，没有时是 `null` |
| `app.exit()` | 离开应用 |
| `console.log`、`warn`、`error` | 写入运行记录，在控制台中应用的“关于”里可以看到 |

`app.dashboard()` 返回：

```js
{
  weather: {city, text, sky, night, temperature, high, low, rain, days: [{name, text, sky, high, low, rain}]},
  music: {playing, title, artist, album, position, duration, line},   // line 是正在唱的歌词
  quotes: [{name, price, change}],                                     // change 是涨跌幅，单位 %
}
```

`sky` 是 `clear`、`partly`、`clouds`、`overcast`、`fog`、`showers`、`rain`、`heavy_rain`、`sleet`、`snow`、`thunder` 或 `unknown`。还没有取得的数值是 `null`。

### g

颜色可以写 `'black'`、`'white'`，或 0（黑）到 1（白）之间的数。墨水屏显示纯黑和纯白比灰色快得多，所以中间的颜色会变成疏密不同的网点；文字只用黑或白。

| 接口 | 说明 |
| --- | --- |
| `g.width`、`g.height` | 画面的大小 |
| `g.clear(颜色)` | 填满整个画面。画面开始时已经是白色 |
| `g.text(文字, x, y, {size, bold, align, valign, color, width})` | 写一行字，返回它的宽度。`align` 是 `left`、`center`、`right`；`valign` 是 `top`、`middle`、`baseline`；超过 `width` 时截断 |
| `g.paragraph(文字, x, y, {width, size, bold, align, color, line, limit})` | 自动换行，返回下一行的 y。`line` 是行高，`limit` 是最多几行 |
| `g.measure(文字, {size, bold})` | 文字的宽度 |
| `g.rect(x, y, 宽, 高, {fill, stroke, line, radius})` | 矩形。`fill` 填充，`stroke` 描边，`line` 是边的粗细，`radius` 是圆角 |
| `g.circle(x, y, 半径, {fill, stroke, line})` | 圆 |
| `g.line([[x, y], …], {width, color})` | 折线 |
| `g.polygon([[x, y], …], {fill})` | 多边形 |
| `g.path(d, {x, y, scale, fill})` | SVG 路径的 `d`，适合图标和插画 |
| `g.image(名称, x, y, {width, height, invert, gray})` | 图片（PNG、JPEG、WebP）。只写宽或高时按比例缩放，灰色变成网点。`gray: true` 在 PaperS3 上保留 16 级灰度，刷新较慢，适合静止的照片 |
| `g.bitmap(字节, x, y, 宽, 高, {scale, offset, transparent})` | 点阵：每个像素一位，1 是黑，每行从新的字节开始。`scale` 放大成大像素，`offset` 是从第几个字节开始，适合逐帧动画和像素画 |

## 为墨水屏设计

- **少刷新**：屏幕每次变化都要刷新，也会磨损。有变化时再画，不要全天播放动画；可以播放几秒后停下，或每小时播放一次。
- **不要做过渡**：滑动、淡入淡出在墨水屏上只会变得模糊，直接显示结果更好。
- **一眼能看懂**：屏幕通常放在一两米外，先放最重要的一个数或一句话，其余的写小一点，或者不写。

## 设置

`settings` 中的每一项会显示在控制台里，修改后立即生效，并调用 `changed()`：

```json
"settings": [
  {"key": "title", "label": "标题", "type": "text", "default": "你好"},
  {"key": "speed", "label": "速度", "type": "number", "default": 3, "min": 1, "max": 9, "help": "数字越大越快"},
  {"key": "sound", "label": "说话", "type": "toggle", "default": true},
  {"key": "style", "label": "样式", "type": "choice", "options": [["round", "圆形"], ["square", "方形"]]},
  {"key": "token", "label": "密钥", "type": "secret"}
]
```

`secret` 用来填写密钥：保存在本机，只有应用自己能读到，控制台不会再显示它。

## 文件

```json
"uploads": {"label": "图片", "help": "最多 500 个，共 512 MB", "accept": "image/png,image/jpeg"}
```

用户可以在控制台上传和删除文件，单个文件不超过 64 MB。应用用 `app.files` 读取，用 `g.image` 显示。

## 自己的设置页

设置项和上传不够用时，例如要预览、裁剪，或把视频转换成点阵，可以带一个自己的网页：`"page": "page.html"`。它显示在控制台的应用页中，通过 `window.inkstand` 与应用交换数据：

```js
const settings = await inkstand.settings();
await inkstand.save({title: '新的标题'});      // 只需要写有变化的项
const files = await inkstand.files();          // [{name, size}, …]
await inkstand.write('cat.bin', bytes);        // Blob、ArrayBuffer、Uint8Array 或文字
const data = await inkstand.read('cat.bin');   // ArrayBuffer
await inkstand.remove('cat.bin');
await inkstand.notify('已保存');
```

写入文件后，应用会收到 `changed()`。

出于安全，这个网页运行在隔离的框架里：样式和脚本都要写在同一个文件中，不能访问网络，也不能读取控制台的内容。

## 助手

在 `tools` 中列出功能，用户就可以用说话来操作它：

```json
"tools": [{
  "name": "feed",
  "title": "喂食",
  "description": "给桌宠喂食。用户说“喂猫”“给它吃点东西”时使用。",
  "example": "“喂一下小砚”",
  "changes": true,
  "parameters": {
    "type": "object",
    "properties": {"food": {"type": "string", "enum": ["鱼", "饼干"]}},
    "additionalProperties": false
  }
}]
```

```js
// main.js
export default {
  tools: {
    feed: ({food = '鱼'}) => { pet.eat(food); return `好的，已经喂了${food}。`; },
  },
  …
};
```

- `description` 是写给模型看的，写清楚什么时候用。`changes` 表示会改变什么，用户可以在“工具”页要求先征得同意。
- 会改变什么的功能返回一句话，助手会直接说出来，所以要写实际发生的事。查询类的功能返回对象，由模型组织语言。
- 做不到时抛出错误：`throw new Error('它已经吃饱了')`，助手会如实告诉用户。
- 可以返回 Promise，最长等待 25 秒。

平时对话会占用整个屏幕。`"talk": true` 时画面留给应用，由它从 `app.talk` 取得正在说的话，自己画出来，例如放进桌宠的气泡里。

## 限制

每个应用在自己的线程和 JavaScript 环境中运行，出错或卡住不会影响别的功能。支持现代 JavaScript（ES2023），没有浏览器或 Node.js 的接口，也没有 `setTimeout`，请使用 `app.after`。

- 内存 96 MB，一次操作最多 1 秒，启动最多 5 秒。耗时的工作分成几步，用 `app.after` 继续。
- `start` 或 `draw` 出错时应用停止，屏幕显示原因，按确认键重新启动。其他函数出错只写入运行记录。
- 安装包解开后不超过 48 MB、800 个文件。

## 发布

控制台的“添加应用”就是应用商店：它从服务器读取列表，按屏幕分类，用户点击“安装”时才下载。

把应用放进仓库的 `apps/` 文件夹并提交 Pull Request，文件夹名与 `id` 相同。合并后会自动检查、打包并上架，出现在它适配的每种屏幕下。以后每次修改都要提高 `version`，用户会看到更新提示。

也可以把 `.zip` 文件直接发给别人安装。
