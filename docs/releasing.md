# 发布新版本

软件、PaperS3 的固件和 `apps/` 中的应用分别编号、分别发布，互不影响：

| | 软件 | PaperS3 固件 |
| --- | --- | --- |
| 版本号 | `Cargo.toml` 的 `version`，例如 `1.1.0` | `firmware/VERSION`，两段，例如 `1.1` |
| 更新日志 | `CHANGELOG.md` | `firmware/CHANGELOG.md` |
| 标签 | `v1.1.0` | `firmware-1.1` |
| 工作流 | [release.yml](../.github/workflows/release.yml) | [firmware.yml](../.github/workflows/firmware.yml) |
| 发布到 | 每个版本一个 Release | 固定的 Release [PaperS3 固件](https://github.com/kxhhsn/inkstand/releases/tag/papers3-firmware) |

软件始终支持旧固件；固件需要较新的软件时，写明最低版本即可。两边都有改动时，先发布软件，再发布固件。

## 软件

1. 确认 `main` 上的 CI 通过。
2. 修改 `Cargo.toml` 的 `version`，然后运行一次 `cargo check` 更新 `Cargo.lock`。
3. 在 `CHANGELOG.md` 把“未发布”的内容移到新版本标题下，例如 `## [1.1.0]`，再留一个空的 `## [未发布]`。
4. 提交后打标签并推送，标签必须是 `v` 加软件版本号：

   ```bash
   git tag v1.1.0
   git push origin main v1.1.0
   ```

工作流会编译各个平台的软件，以 CHANGELOG 中这个版本的内容为说明创建 Release，并上传：

| 文件 | 内容 |
| --- | --- |
| `inkstand_1.1.0_amd64.deb`、`…_arm64.deb` | Debian、Ubuntu |
| `inkstand-1.1.0-1.x86_64.rpm`、`….aarch64.rpm` | Fedora、openSUSE |
| `inkstand-1.1.0-linux-….tar.gz` | 其他 Linux |
| `inkstand-server-1.1.0-….tar.gz` | Linux 服务器版，静态链接，自带中文字体 |
| `install-server.sh` | 下载并安装上一项的脚本，文件名不能改 |
| `inkstand-docker-1.1.0-….tar.gz` | Docker 镜像，供无法访问镜像仓库的用户导入 |
| `inkstand-1.1.0-windows-x86_64-setup.exe` | Windows。经镜像检查更新时，软件从这个文件名得知最新版本，文件名不能改 |
| `inkstand-1.1.0-macos-arm64.dmg` | macOS（Apple 芯片） |
| `SHA256SUMS.txt` | 校验值 |

发布前，工作流会在 x86 与 ARM 上各安装一次 `.deb` 与服务器版，确认网页能打开，否则不发布。CI 另外在 Ubuntu 22.04、24.04、26.04，Debian 12、13，Fedora，openSUSE Leap、Tumbleweed 与 Arch 中安装并启动软件（`scripts/try_package.sh`）。

### Docker 镜像

镜像由服务器版的安装包直接组成（`scripts/package_docker.sh`），不需要另外编译。工作流在发布前启动一次 x86 镜像（`scripts/try_image.sh`），Release 创建后再推送到 `ghcr.io/kxhhsn/inkstand`，标签是版本号和 `latest`。

第一次推送后，请到 GitHub 的 Packages 页面确认镜像是公开的；如果是私有的，在它的“Package settings → Change visibility”中改为 Public，否则其他人拉取不到。只需要做一次。

### macOS 的签名

macOS 按签名记住用户给予的权限。安装包因此始终使用同一个自签名证书，更新后不必重新授权；它不能代替 Apple 的公证，首次打开时的提示仍会出现。

证书与私钥保存在仓库的 Actions 密钥中：`MACOS_SIGNING_CERTIFICATE` 是 `.p12` 文件的 Base64 内容，`MACOS_SIGNING_PASSWORD` 是它的密码。证书的 SHA-1 指纹为 `756184294844F15C7147A95C8193A91711269A0D`，有效期到 2056 年。请在仓库之外另存一份：更换证书后，所有用户都要重新授权。没有设置密钥时（例如在复刻的仓库中），安装包使用临时签名。

## 固件

1. 把 `firmware/VERSION` 改为新的版本号。
2. 在 `firmware/CHANGELOG.md` 把“未发布”的内容移到新版本标题下，写明日期，例如 `## [1.1] - 2027-01-10`，并注明“需要砚屏 1.1.0 或更高版本。”。软件较旧时，页面会请用户先更新软件，不会安装。
3. 提交后打标签并推送，标签必须是 `firmware-` 加固件版本号：

   ```bash
   git tag firmware-1.1
   git push origin main firmware-1.1
   ```

工作流会编译固件，加到固件页面，旧版本保留在那里。软件从页面上的 `firmware.json` 得知有哪些版本，它由 `scripts/publish_firmware.py` 根据固件文件与更新日志生成，不要手动修改。

固件页面标记为 Pre-release，请不要取消：GitHub 的“Latest”应始终指向软件，安装脚本与镜像检查更新都依赖它。

### 固件的签名

通过 Wi-Fi 更新时，屏幕只接受有签名的固件。签名使用 macOS 证书的同一个私钥（见上文的两个 Actions 密钥），工作流在发布时生成，写在 `firmware.json` 的 `signature` 中；对应的公钥是 `firmware/publisher.pem`，编译时写进固件。私钥丢失后，已经发出的固件只能用 USB 更新到使用新公钥的版本。没有设置密钥时，固件照常发布，但只能用 USB 安装。

## 应用

`apps/` 中的每个文件夹是一个应用，版本号写在它的 `app.json` 里。修改后提高版本号并合并到 `main`，工作流 [apps.yml](../.github/workflows/apps.yml) 会打包，并放到固定的 Release [Apps](https://github.com/kxhhsn/inkstand/releases/tag/apps)，控制台的“添加应用”读取那里的 `apps.json`，按屏幕分类列出。没有提高版本号却改了内容时，工作流会报错。

`apps/template` 是 `inkstand app new` 使用的模板，不会发布。发布前可以先检查：

```bash
python3 scripts/publish_apps.py --check
```

### 换到自己的服务器

应用商店只是一个文件夹：`apps.json` 与它列出的 `.zip` 文件，放在任何能用 HTTPS 访问的地方都可以，例如网站的一个目录。

1. 生成这个文件夹并上传，例如上传到 `https://example.com/apps`：

   ```bash
   python3 scripts/publish_apps.py --to 文件夹
   ```

2. 把 GitHub 上的列表换成新的地址，并停用工作流 `apps.yml`：

   ```bash
   echo '{"apps": [], "moved_to": "https://example.com/apps"}' > apps.json
   gh release upload apps apps.json --clobber
   ```

用户的程序先读取 GitHub 上的列表，看到新的地址后改到那里读取和下载，已经安装的旧版本也一样，不需要更新。

## 复刻后发布

软件从 `src/releases.rs` 中 `REPOSITORY` 指定的仓库检查更新和获取固件，安装脚本使用 `packaging/server/install.sh` 中的同名设置。复刻（fork）后发布前，请把两处改为自己的仓库。需要通过 Wi-Fi 更新固件时，另把 `firmware/publisher.pem` 换成自己的公钥，并设置上面的两个 Actions 密钥：

```bash
openssl x509 -in 证书.crt -noout -pubkey > firmware/publisher.pem
```

## 在自己电脑上打包

```bash
cargo build --release
scripts/package_linux.sh target/release/inkstand dist

# Linux 服务器版：静态链接，需要 musl 工具链与 fonttools
rustup target add x86_64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
scripts/package_server.sh target/x86_64-unknown-linux-musl/release/inkstand dist

pio run -d firmware
python3 scripts/merge_firmware.py papers3 dist/inkstand-papers3-test.bin
```

合并后的固件可以在“屏幕”页用“选择本地 .bin 文件”先试装一次。
