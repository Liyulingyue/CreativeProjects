# CameraMentor

实时相机画面分析的 PWA：按设定频率截取摄像头画面，发给一个可配置的分析接口，再把返回的检测框叠画在画面上，同时显示请求延迟和接口返回的信息。

它只负责“采集 → 发送 → 展示”，分析能力由你配置的后端接口提供。

## 功能

- 摄像头取景，默认 1 帧/秒截帧，可切换前后摄像头
- 支持 `multipart` 和 `base64` 两种请求格式，图片字段名和附加请求头可配置
- 检测框按归一化坐标叠画在画面上，带标签和置信度
- 状态栏显示运行状态和单次请求延迟，信息面板显示接口返回的内容
- Mock 模式：不配后端也能看效果
- 设置保存在浏览器本地（localStorage）
- PWA：可安装，全屏显示

## 运行

需要 Node.js。

```bash
npm install
npm run dev
```

开发服务器地址是 `https://localhost:5183`（自签名证书），局域网里的其他设备也可以通过本机 IP 访问。浏览器只在 HTTPS 或 localhost 下开放摄像头。

```bash
npm run build
```

产物在 `dist/`，部署到任意静态服务器即可，同样需要 HTTPS。

## 配置

在设置面板里配置：

| 项 | 说明 | 默认值 |
|---|---|---|
| API 地址 | 分析接口的 URL | 空 |
| 请求格式 | `multipart`（表单文件）或 `base64`（JSON） | `multipart` |
| 图片字段 | 请求里图片用的字段名 | `image` |
| 帧率 | 每秒截帧次数 | `1` |
| 摄像头 | 后置（`environment`）或前置（`user`） | 后置 |
| 叠加字段 | 响应 JSON 里检测框数组的路径 | `boxes` |
| 信息字段 | 响应 JSON 里要显示到信息面板的内容的路径 | 空 |
| Mock 模式 | 不发请求，使用示例数据 | 关 |
| 附加请求头 | JSON 格式，比如鉴权头 | `{}` |

字段路径用点号分隔，例如 `result.boxes`。“信息字段”留空时信息面板显示完整响应；路径没匹配到时会提示，并回退到完整响应。

## 接口约定

前端向 API 地址发 `POST` 请求，超时 15 秒：

- `multipart`：表单，图片文件放在“图片字段”里，文件名 `frame.jpg`
- `base64`：JSON，`{ "<图片字段>": "<base64 字符串>" }`

响应是 JSON。“叠加字段”指向一个数组，每个元素是一个检测框：

```json
{
  "boxes": [
    { "x": 0.15, "y": 0.2, "w": 0.35, "h": 0.4, "label": "Object", "confidence": 0.92 }
  ],
  "analysis": "检测到 1 个目标"
}
```

- 坐标是相对画面宽高的比例（0 到 1）。写法可以是 `bbox: [x, y, w, h]`，也可以是 `x` / `y` / `w` / `h`、`x` / `y` / `width` / `height`、`x` / `y` / `x2` / `y2`、`x1` / `y1` / `x2` / `y2`。
- 标签取 `label`、`class` 或 `name`；置信度取 `confidence`、`score` 或 `conf`。

上面的例子把“信息字段”设为 `analysis`，信息面板就会显示那段文字。

## 目录结构

```
CameraMentor/
├── index.html
├── vite.config.js           # Vite + PWA + 自签名 HTTPS
└── src/
    ├── App.jsx              # 主流程：截帧 → 请求 → 叠加
    ├── components/          # 顶栏、画面、状态栏、信息面板、设置面板
    ├── hooks/               # useCamera（摄像头）、useSettings（设置）
    └── utils/               # api（请求）、overlay（画框）、constants（默认设置）
```
