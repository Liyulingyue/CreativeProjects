# 部署

这台机器上的实例用 **systemd 托管的原生进程**跑，Docker 只当编译器用。

```
编译：docker build --target build  →  /opt/sfm-rs/sfm-rs
运行：systemd (sfm-rs.service)     →  0.0.0.0:16084
公网：frpc → 阿里云 <SERVER-IP>:16084
```

容器里那套 `docker-compose.yml` 仍然留着，但现在的角色变了：**它是构建脚本，
以及一条备用的退路**，不再是运行时。这台机器上跑着的那个容器是 `Exited` 状态，
端口是原生进程自己占着的。

---

## 为什么是原生进程

容器里跑也可以，但有两笔账要算：

**一、内层沙箱和外层容器会互相拆台。** Agent 工具里的 `run_command` 用 bubblewrap 做沙箱，参数里有 `--unshare-all` 和 `--proc /proc`（挂一个自己的 procfs）。这两件事在 Docker 里都做不到，除非先拆掉外层的防护：

| 需求 | 代价 |
| --- | --- |
| `--unshare-all` 要建 user namespace | Docker 默认 seccomp 禁止，得自带 `docker/seccomp-sfm.json` 放开 `clone`/`unshare` |
| `--proc /proc` 要在 /proc 上挂新 procfs | Docker 的 /proc 掩码锁住了 `/proc/kcore` 这类路径，内核的 `mount_too_revealing()` 因此拒绝挂载，只能 `systempaths=unconfined` |

也就是说：**为了让内层沙箱能跑，外层的 /proc 掩码被关掉了**。而 /proc 掩码正是防容器逃逸的常规手段。

原生跑没有这个问题：Ubuntu 24.04 自带 `/etc/apparmor.d/bwrap`，bwrap 直接可用（实测）。systemd 还能用声明式的方式加固外层，比那个 23KB 的手写 seccomp JSON 更好审。

**二、glibc 的那套检查没必要了。** 容器里运行镜像和构建镜像会漂移，所以 Dockerfile 里有一整套 `objdump` + `sort -V` 断言。原生跑没有"运行镜像"这回事。

顺带一个方向问题：**在旧 glibc 上编的二进制能跑在新 glibc 上，反过来不行。** 所以在 `rust:1.92-bookworm`（2.36）里编出来的产物，跑在 Ubuntu 24.04（2.39）宿主上没问题；当初卡住的是反方向。

---

## 构建

Docker 是编译器，不是运行时：

```bash
cd ~/Codes/CreativeProjects/SimpleFileManager-rs

# 只编到 build 阶段（源码没变的话全程命中缓存，1 秒）
sudo docker build --target build -t sfm-rs:build .

# 把二进制取出来
CID=$(sudo docker create sfm-rs:build)
sudo docker cp "$CID:/app/sfm-rs" /tmp/sfm-rs
sudo docker rm "$CID"

# 旧的留一份，回滚就是换回去
sudo cp /opt/sfm-rs/sfm-rs /opt/sfm-rs/sfm-rs.prev
sudo install -m 0755 /tmp/sfm-rs /opt/sfm-rs/sfm-rs
sudo systemctl restart sfm-rs
```

前端是 `rust-embed` 进二进制的，所以必须走 Dockerfile（它会先编前端再编 Rust），不能只跑 `cargo build`。

宿主上**不需要**装 Rust 工具链。

**这套流程里 Docker 只出现在编译那一步。跑起来的是 systemd 管的原生进程**，
`/opt/sfm-rs/sfm-rs` 直接被拉起，端口直接由它占着，没有容器转发。

---

## 日常运维

```bash
systemctl status sfm-rs          # 状态
journalctl -u sfm-rs -f          # 日志（单元里写的是 journal，不是文件）
sudo systemctl restart sfm-rs    # 重启
```

单元文件：`deploy/sfm-rs.service`，装在 `/etc/systemd/system/sfm-rs.service`。
环境文件：`~/.config/sfm-rs.env`（`chmod 600`），模板见 `deploy/sfm-rs.env.example`。
改了环境文件要 `systemctl restart` 才生效。

### 回滚

**换回上一个二进制**——这条路最直接，配置文件一个字都不用动：

```bash
sudo cp /opt/sfm-rs/sfm-rs.prev /opt/sfm-rs/sfm-rs
sudo systemctl restart sfm-rs
```

上一次装新版本之前先把旧的存成 `.prev`，所以这一步总是有东西可换。

**退回容器**是第二条路，只在二进制这条路走不通时才用：

```bash
sudo systemctl disable --now sfm-rs
sudo docker compose up -d
```

两件事要注意：

- **端口**：systemd 占着 16084，先把它停掉，容器才能抢到。
- **管理目录**：容器得挂到同一个管理目录，否则它会新建一个空数据库，
  起来就是个没有账号的空网盘。`.env` 里要有 `SFM_DATA_DIR`，镜像也得是现在的这个。
  详见下面「容器部署」。

---

## 单元里的加固，以及一处必须空着的地方

单元开了这些：`NoNewPrivileges`、`PrivateTmp`、`ProtectSystem=strict`、`ProtectHome=read-only`、
`ProtectKernelModules`、`RestrictSUIDSGID`、`LockPersonality`、`MemoryMax=1G`、`CPUQuota=300%`、`TasksMax=256`，
以及 `ReadWritePaths=<data 目录>`。

**`ProtectKernelTunables` 和 `ProtectProc` 故意没开。** 这两条会把 `/proc/kcore`、`/proc/keys`、
`/proc/sysrq-trigger` 这些用 `/dev/null` 盖住；内核的 `mount_too_revealing()` 一旦发现现有的 `/proc`
有被盖住的子路径，就拒绝在用户命名空间里挂新的 procfs，沙箱里的 bwrap 于是起不来：

```
bwrap: Can't mount proc on /newroot/proc: Operation not permitted
```

逐条实测过（`ProtectSystem=strict`、`ProtectHome`、`PrivateTmp`、`NoNewPrivileges`、
`ProtectKernelModules`、`LockPersonality`、`RestrictSUIDSGID`、`ReadWritePaths` 都不影响沙箱，
只有 `ProtectKernelTunables` 会）。代价很小：进程以普通用户跑，本来也改不动 `/proc/sys`。

`SystemCallFilter` 同样没开——bwrap 需要 `clone`/`unshare`/`mount`/`setns` 一整套。

---

## 换一个存储根（比如挂硬盘盒）

**能，而且不用手写 `cp`。** 程序自带一个命令：

```bash
sudo sfm-rs migrate-root --to /mnt/硬盘盒/data --manager /home/<user>/.local/share/sfm-rs
```

它做这些事：检查目标（文件系统类型、空间够不够、路径关系对不对）→ 停服务 →
把文件搬过去（保留权限和修改时间）→ 把管理目录单独搬到别处 →
逐个文件校验哈希 → 改配置文件 → 改单元的可写目录 → 起服务。
**任何一步出错就把配置和单元改回去并重启。**

### 用 sudo 跑

```bash
sudo sfm-rs migrate-root --to /mnt/硬盘盒/data --manager ~/.local/share/sfm-rs --systemd sfm-rs
```

命令要停服务，所以得用 sudo。两个地方因此要留神：

- **配置文件在哪**：sudo 之下 `$HOME` 是 root 的，命令会去找 `SUDO_USER` 的家目录，
  也就是服务跑的那个用户的 `~/.config/sfm-rs.env`。找不到就报错，不会拿默认值去猜。
- **属主**：命令是 root 跑的，复制出来的文件自然属于 root。命令会把属主改回源文件的属主，
  新的根目录则交给单元里 `User=` 说的那个人——服务得能往里写，否则连自己的数据库都打不开。

单元里的可写目录也要跟着改（`ProtectSystem=strict` 下，改错地方服务就只剩读权限）。
命令会自己改；没带 `--systemd` 就得自己动手：

```ini
ReadWritePaths=/mnt/硬盘盒/data /home/<user>/.local/share/sfm-rs
```

### 两个路径，两件事

网盘由两个目录组成，它们可以分开，也可以在一起：

| | 环境变量 | 放什么 | 换盘时 |
| --- | --- | --- | --- |
| **存储根** | `STORAGE_PATH` | 用户文件、回收站、版本快照、分片上传临时区 | 搬 |
| **管理目录** | `SFM_DATA_DIR` | app.db / search.db / file_index.db、设置、技能、缩略图 | 可以不搬 |

不写 `SFM_DATA_DIR` 时，管理目录就是 `<存储根>/.simplefilemanager`——和从前一样，
两个一起搬。写了它，两个就分开了：文件搬到大盘上，数据库留在本地盘。

```
存储根 (STORAGE_PATH)              管理目录 (SFM_DATA_DIR)
├── 健康档案/          ← 用户文件    ├── app.db / app.db-wal
├── .trash/                          ├── search.db
├── .versions/                       ├── file_index.db
└── .uploads/                        ├── settings.json
                                     ├── skills/  thumbnails/  tmp/
```

**数据库里的路径是相对于存储根的**（`util.rs:337`），所以搬完不用改任何一行数据：
索引、分享、收藏、版本全都还对得上。索引也不用重建——它记的是修改时间，
只有变过的文件才会重新读。

### 命令

```
sfm-rs migrate-root --to <目录> [选项]

  --to <目录>        新的存储根（必填）
  --manager <目录>   新的管理目录。给了它，数据库就不跟着文件走
  --env-file <文件>  要改的配置文件，默认 ~/.config/sfm-rs.env
  --systemd <单元>   迁移前后停、起这个 systemd 单元，并改它的可写目录
  --dry-run          只做检查，不动手
  --no-hash          校验时不算哈希，只比文件名和大小
  --force            目标目录不空也继续
```

先看一遍它要做什么：

```bash
sudo sfm-rs migrate-root --to /mnt/硬盘盒/data --manager ~/.local/share/sfm-rs --dry-run
```

### 两个必须注意的地方

**一、管理目录所在的文件系统必须是 ext4 / btrfs / xfs，不能是 exFAT 或 NTFS。**
SQLite 的 WAL 模式依赖 POSIX 文件锁，exFAT 和 NTFS 都不提供，症状是 `database is locked`，
严重时直接损坏索引库。命令会检查这一条，不合格就拒绝。
（文件放在 exFAT 上没问题——只有数据库不行。所以那种硬盘盒就只放文件，
管理目录留在本地盘。）

**二、别把管理目录放在 USB 盘上。** 部分硬盘盒的刷写行为不可靠，异常拔盘可能损坏 SQLite 的 WAL
（`-wal` / `-shm` 这两个文件对断电特别敏感）。分开放正好避开这件事。

### 单元里加两行，让盘没挂上时服务不要起来

```ini
RequiresMountsFor=/mnt/硬盘盒
After=mount.硬盘盒.mount
```

### 顺带一提

网盘页面上的"容量"是 `disk_info(&state.cfg.storage_root)`（`util.rs:420`，用 `fs2::total_space`），
也就是**存储根所在那个文件系统**的容量。换成外置盘后，显示的就是外置盘的容量——
这通常正是想要的，但如果你打算把根留在本地盘、只把个别大目录放到外置盘，就得留意这个数字。

---

## 容器部署（这台机器上不用）

**这台机器上的实例不是容器。** 跑起来的是 systemd 管的原生进程，Docker 只出现在
编译那一步。下面这套是给"想拿容器跑"的人准备的——另一台机器、或者临时试试。

```bash
docker compose build
docker compose up -d
```

容器挂两个目录，用的是服务自己的命名：

```yaml
volumes:
  - ${STORAGE_PATH:-./data}:/data          # 用户的文件
  - ${SFM_DATA_DIR:-/data/.simplefilemanager}:/manager   # 数据库、设置、缩略图
environment:
  STORAGE_PATH: /data
  SFM_DATA_DIR: /manager
```

注意第一个变量的名字以前是 `SFM_DATA_DIR`（那时候它指的是存储根）。现在
`STORAGE_PATH` 是存储根、`SFM_DATA_DIR` 是管理目录，和 systemd 那套一致——
同名两义会让挂载挂错地方。

**回滚到容器前先想一件事**：管理目录已经从存储根里搬出去了。旧二进制找不到
`<存储根>/.simplefilemanager`，会**新建一个空的**，起来就是一个没有账号的空网盘。
所以回滚用的镜像必须是现在的这个，而且 `.env` 里要有：

```
STORAGE_PATH=/home/<user>/Codes/CreativeProjects/SimpleFileManager-rs/data
SFM_DATA_DIR=/home/<user>/.local/share/sfm-rs
```

compose 里的加固是这套：

```yaml
cap_drop: [ALL]
security_opt:
  - no-new-privileges:true
  - seccomp:./docker/seccomp-sfm.json
  - apparmor:sfm-rs
  - systempaths=unconfined   # ← 因为上面说过的 procfs 那个坑
```

`apparmor:sfm-rs` 这个 profile 要先加载一次，忘了容器会起不来：

```bash
sudo apparmor_parser -r docker/apparmor/sfm-rs
```

## 编译环境在镜像库里

构建要用的镜像就放在这台机器的镜像库里：

```
sfm-rs:build          1.57GB   编译产物，里面是编好的二进制
rust:1.92-bookworm    1.55GB   编译器
node:20-alpine        136MB    前端构建
debian:bookworm-slim  74.9MB   运行时的基础镜像
```

加上构建缓存（cargo 的 crates 和 target 目录），一次重新构建大约一分钟；
缓存被清掉的话是四分半。日常构建不需要联网拉镜像。

> `docker image prune -a` 会把这几个镜像也带走（它们没有容器在用）。
> 真被带走了，`docker pull` 就能拉回来——机器上有 registry 镜像源和代理。

## 部署脚本在仓库里

```bash
sudo bash deploy/deploy.sh
```

拉代码 → 在 Docker 里编译 → 取出二进制 → 装到 `/opt/sfm-rs/sfm-rs` → 装单元 →
systemd 重启 → 健康检查。脚本在仓库里，不在谁家的临时目录里。

## 单元文件是渲染出来的

`deploy/sfm-rs.service.in` 是**模板**，不是能直接装的东西：里面的路径是
占位符。装到 `/etc/systemd/system/sfm-rs.service` 的那份是渲染出来的：

```bash
sudo bash deploy/install-unit.sh
```

路径从机器自己身上来——跑服务的用户、仓库在哪、存储根和管理目录
（这两个在 `~/.config/sfm-rs.env` 里说）——所以换机器、换盘都不用改模板。

为什么不是把装好的那份放进仓库：那份里有这台机器的路径，而下一次换盘
这些路径就全成死路径了。模板进仓库，装好的那份不进；两者不会分家，因为
除了这个脚本没有别的东西写那个文件。

`deploy/sfm-rs.env.example` 同样：里面的路径是示例的，照着改成自己的。

存储根放在会拔插的硬盘上：见 [external-disk.md](external-disk.md)。
