# OhMyDashboard

一个给自己机器用的服务器监控面板：看系统资源，管 Docker 容器和 systemd 自启项，查进程和端口，还能开网页终端。前后端分离，后端跑在被监控的 Linux 机器上。

## 功能

- 系统资源监控：CPU / 内存 / 磁盘
- Docker 容器管理：容器与镜像列表，启 / 停 / 重启
- Systemd 自启项管理：列表、详情、日志
- 进程管理：查看 / 搜索 / 排序 / 结束进程
- 网络监控：网卡状态、实时速度、TCP / UDP 连接数
- 网页终端（xterm + node-pty）

进度和待办见 [ROADMAP.md](ROADMAP.md)。

## 注意

这个面板目前没有登录和权限控制，而且会执行高权限操作：Docker 命令通过 `sudo` 运行（需要你在页面上输入 sudo 密码），另外还能结束进程、关机和重启。只在本机或可信的内网里用，不要暴露到公网。

## 运行

后端需要 Python 3；终端功能另外需要 Node.js。

```bash
cd backend
pip install -r requirements.txt
(cd app/core/pty_bridge && npm install)   # 终端功能的依赖，用不到终端可以跳过
python run.py
```

后端默认监听 `0.0.0.0:8000`。`--host`、`--port` 改监听地址，`--reload` 开启自动重载。

前端：

```bash
cd frontend
npm install
npm run dev      # 开发服务器，把 /api、/system、/status、/ws 代理到 localhost:8000
npm run build    # 产物在 dist/
```

## API

REST 接口都在 `/api/v1` 下：

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/status` | 在线状态与服务器时间 |
| GET | `/system/info` | 系统资源 |
| GET | `/system/docker`、`/system/docker/images` | 容器、镜像 |
| POST | `/system/docker/{container_id}/{action}` | 容器启 / 停 / 重启 |
| POST、DELETE | `/system/docker/auth` | 提交、清除 sudo 密码 |
| GET | `/system/startup` | 自启项列表 |
| GET | `/system/startup/{name}/logs` | 自启项日志 |
| GET | `/system/processes` | 进程列表 |
| POST | `/system/processes/{pid}/kill` | 结束进程 |
| GET | `/system/network` | 网卡与连接信息 |
| POST | `/system/power/{action}` | 关机、重启 |

终端走 WebSocket：`/ws/terminal/{session_id}`。

## 目录结构

```
OhMyDashboard/
├── backend/
│   ├── run.py              # 启动入口，启动前检查终端依赖
│   └── app/
│       ├── main.py         # FastAPI 应用
│       ├── routers/        # status、system、terminal
│       ├── services.py     # 系统、Docker、systemd、进程、网络的采集与操作
│       └── core/           # 终端管理，pty_bridge（node-pty 桥接）
└── frontend/               # React 19 + Vite + TypeScript + Tailwind CSS 4 + xterm
    └── src/pages/          # Dashboard、Docker、Network、Process、Startup、Terminal
```
