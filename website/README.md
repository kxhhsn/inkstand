# 砚屏的网站

https://inkstand.5--5.com ：首页、下载、应用、文档，以及只有网站主人能用的管理页。放在 Cloudflare Workers 上，使用免费的额度，不需要绑定付款方式。

页面与安装包是静态文件，由 Cloudflare 直接发送。只有三类请求经过一个小程序（`src/worker.js`）：`/apps/` 的应用列表与安装包，`/api/` 的管理功能，`/film/` 的短片。应用与短片由网站主人在管理页上传，保存在 Workers KV 中，不在仓库里。

## 在自己电脑上预览

需要 Python 3.12 与 Node.js 22 以上，不用安装别的东西：

```bash
python3 website/build.py --packages 文件夹    # 文件夹里是一个版本的全部安装包与 SHA256SUMS.txt
node website/preview.mjs                      # 打开 http://127.0.0.1:8790
```

没有安装包时，用 `--packages github` 下载最新版本，约 160 MB。下载的文件在 `.cache/` 里，没有变化的不会重新下载。

`preview.mjs` 运行真正的程序，上传的应用与短片保存在 `website/.preview/`，与正式的网站无关；管理页的密码写在登录框下面。加上 `--lan`，同一网络里的手机也能打开。

```bash
node --test 'website/test/*.test.mjs' && python3 -m unittest discover website/test
```

## 内容从哪里来

| 内容 | 来源 |
| --- | --- |
| 页面 | `pages/`，共同的头尾是 `layout.html` |
| 样式、脚本、图片 | `static/` |
| 文档 | 仓库的 `docs/`，由 `documents.py` 转换；`build.py` 的 `DOCS` 决定收录哪些 |
| 版本、日期、大小、校验值 | 安装包、`SHA256SUMS.txt` 与 `CHANGELOG.md`，不用手工修改 |
| 标题的字体 | `static/font/`，只含标题用到的字。标题有了新字时 `build.py` 会提示，再运行一次 `font.py`（需要 fonttools） |

## 第一次部署

在 [Cloudflare 的控制台](https://dash.cloudflare.com/)中操作，`5--5.com` 须在同一个账号里：

1. **Workers & Pages → Create application**，连接 GitHub 并选择这个仓库。名称填 `inkstand`，与 `wrangler.jsonc` 一致。
2. 构建设置：

   | 项目 | 填写 |
   | --- | --- |
   | Root directory | `website` |
   | Build command | `python3 build.py --packages github` |
   | Deploy command | `npx wrangler deploy` |

3. 部署完成后，在 **Settings → Variables and Secrets** 添加一项，类型选 **Secret**，名称是 `ADMIN_PASSWORD`，内容是管理页的密码，至少 12 个字符。没有它时，管理页不能登录。
4. 在 **Settings → Build** 中设置两处：**Build watch paths** 只保留 `website/*`、`docs/*`、`README.md` 与 `CHANGELOG.md`，其他改动不会重新构建；**Branch control** 中关掉 **Enable Preview Builds**，其他分支不需要预览。
5. 打开 `/admin/` 并登录，上传首页的短片与应用。在这之前，首页的“看短片”不能播放，应用页是空的。

域名记录、证书与应用的存储空间由第一次部署自动建立。之后把存储空间的编号写进 `wrangler.jsonc` 的 `kv_namespaces`（`"id"`），以后每次部署都会使用同一个。

## 发布新版本以后

安装包在构建时从 GitHub 取得，所以要等新版本的全部文件都上传以后，再重新构建一次：在控制台点 **Retry build**，或在 **Settings → Builds → Deploy Hooks** 建立一个网址，由发布流程的最后一步访问。网站只保留最新的版本。

单个文件不能超过 25 MiB，超过时 `build.py` 会停止并说明是哪一个。1.0.0 中最大的是 Docker 镜像文件，21.3 MiB。

## 管理页

打开 `/admin/` 并登录，把文件拖进去，或者点“选择文件”。先检查，看过以后再发布。改动最多一分钟后在所有地方生效。

### 应用

上传 `inkstand app pack` 得到的 `.zip`。浏览器先按与砚屏相同的规则检查（`src/package.js`），发布时由程序再检查一次。同一个版本号的内容不能改变，版本号只能提高。下架后已经安装的不受影响，还可以重新上架。

- 图片：PaperS3 是 960 × 540，NOTE4 是 400 × 300，可以用 `inkstand app shot` 生成。
- `network` 中有 `localhost`、`127.0.0.1` 这类指向电脑自己的地址时不能上架：1.0.0 不会拦住这样的应用。
- 换下的安装包再保留一天，读到旧列表的砚屏仍能下载。
- 免费的额度中，每次请求只有 10 毫秒的计算时间。在普通电脑上量过：0.5 MB 的应用用 5 毫秒，2 MB 用 12 毫秒。Cloudflare 允许偶尔超出，很大的应用则可能发布不了，那时会提示“网站出错了”。

`/apps/apps.json` 与 `scripts/publish_apps.py` 生成的格式相同，另有 `pictures` 与 `published` 两项供网页使用。让已经安装的砚屏改用这里，见 [docs/releasing.md](../docs/releasing.md) 的“换到自己的服务器”，地址是 `https://inkstand.5--5.com/apps`。

### 首页的短片

上传一个 `.mp4`，不超过 50 MB，须为 H.264 编码：所有的浏览器和手机都能播放它，更新的编码不行。访客点“看短片”以后才会下载和播放。封面取自全长十分之一处的画面；个别浏览器取不出来，那时没有封面，不影响播放。

浏览器把短片切成 1 MB 的小段，一段一段地送上去，网络断了可以接着传。`src/film.js` 再按访客需要的位置把它们拼起来：Safari 与 iPhone 只播放能分段读取的视频，而 KV 只能整个读出一项。全部送到以后才会换掉旧的短片；旧的那个保留到下次更换，正在看的人不受影响。

看一遍短片约读取 KV 十次，免费的额度是每天十万次。

## 给签名留的位置

现在的列表与安装包都没有签名。以后加上时，网站不需要改变结构：

- 应用：列表中每个应用可以多一项 `signature`，内容是用发布者的私钥对这个应用的 `sha256`、`id` 与 `version` 的签名。砚屏 1.0.0 会忽略不认识的项目。管理页到时要多收一个签名文件。
- 安装包：发布时附上 `SHA256SUMS.txt.sig`，`build.py` 会取来，一起放进 `/download/`。

私钥只保存在发布者的电脑与 GitHub 的 Actions 密钥中，不能放进网站或 Cloudflare。
