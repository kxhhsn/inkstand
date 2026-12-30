# 用 Docker 部署

适合 NAS，以及已经在用 Docker 的服务器。镜像支持 x86_64 和 ARM64，里面只有程序、中文字体和证书，解开后约 36 MB。

## 部署

1. 新建一个文件夹，例如 `inkstand`，再在里面建一个 `data` 文件夹，设置和数据都放在那里。
2. 在 `inkstand` 文件夹中新建 `compose.yaml`：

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

3. 在这个文件夹中运行：

   ```bash
   docker compose up -d
   ```

4. 用同一局域网中的电脑或手机打开 `http://主机的地址:8765`，设置访问密码，再到“屏幕”页搜索并添加屏幕。

`network_mode: host` 不能省略。砚屏通过局域网广播查找屏幕，屏幕也要能连到它；换成其他网络时，网页可以打开，屏幕却找不到，“屏幕”页会提示这一点。

不用 compose 时，一条命令也可以：

```bash
docker run -d --name inkstand --network host --restart unless-stopped -v inkstand:/data -v /etc/localtime:/etc/localtime:ro ghcr.io/kxhhsn/inkstand
```

### 在 NAS 上

NAS 的 Docker 管理界面里一般有“项目”或“Compose”。新建一个，选择上面的文件夹，粘贴 `compose.yaml` 的内容，然后启动，例如群晖的“Container Manager → 项目”，飞牛的“Docker → Compose”。

逐项填写的“创建容器”向导默认使用桥接网络，用它时记得把网络改为 host。提示找不到 `data` 文件夹时，先手动建好。

### 拉取镜像很慢或失败

在 [Releases](https://github.com/kxhhsn/inkstand/releases/latest) 下载 `inkstand-docker-<版本>-x86_64.tar.gz`（ARM 设备选 `aarch64`），传到主机上导入：

```bash
docker load -i inkstand-docker-1.0.0-x86_64.tar.gz
```

NAS 上可以在 Docker 管理界面的镜像列表中导入。之后照常部署，不会再去下载。

## 更新

```bash
docker compose pull && docker compose up -d
```

用文件导入的，重新导入新版本，再运行 `docker compose up -d`。设置和数据在 `data` 文件夹中，不受影响。“设置”页检查到新版本时会有提示。

## PaperS3 的固件

第一次写入固件需要 USB。最省事的办法是在自己的电脑上完成：

1. 在电脑上安装砚屏，用 USB 线连接 PaperS3，在“屏幕”页安装固件。
2. 拔下数据线，用手机扫描屏幕上的二维码，为它配置 Wi-Fi。
3. 退出电脑上的砚屏，在 NAS 的砚屏中点“搜索屏幕”，找到后添加。

也可以把 PaperS3 接到主机上，在 `compose.yaml` 中加入下面两行并重新运行 `docker compose up -d`，写完再删掉：

```yaml
    devices:
      - /dev/ttyACM0:/dev/ttyACM0
```

以后的固件通过 Wi-Fi 更新，不再需要 USB。NOTE4 不需要写固件，直接搜索并添加。

## 和其他版本的不同

- **蓝牙遥控器**：容器里不能用。需要遥控器时，请安装 [Linux 服务器版](server.md)；也可以按住 NOTE4 的按键说话，或在网页中打字。
- **声音**：容器没有声音输出，音乐和语音可以由 NOTE4 播放。
- **音乐**：网易云、QQ 与酷狗音乐需要图形桌面，不可用。镜像不含 ffmpeg，WMA、APE 等格式不能播放。
- **MCP 服务**：只能使用通过网址连接的服务，`npx`、`uvx` 这类命令在容器中没有。
- **Windows 与 macOS**：请直接安装对应的版本。Docker Desktop 中的容器收不到局域网广播，找不到屏幕。

## 常用操作

| 操作 | 命令 |
| --- | --- |
| 查看日志 | `docker logs inkstand` |
| 重设访问密码 | `docker exec inkstand inkstand reset-password`，然后重新打开网页 |
| 停止并移除 | `docker compose down`，`data` 文件夹会保留 |

- **端口**：8765 被占用时会使用下一个空闲的端口，日志里写着实际的地址。也可以在“设置”页的“高级：端口与主机名”中更改。
- **时间**：与主机相同。主机没有设置时区时，使用第一次打开网页的浏览器所在的时区。屏幕上的时间不对，可以在“设置”页更改时区。
- **备份**：备份 `data` 文件夹即可。
- **以普通用户运行**：加上 `user: "1000:1000"`，并允许这个用户写入 `data` 文件夹。
- **反向代理**：与 [Linux 服务器版](server.md#反向代理)相同。
