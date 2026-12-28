# PhotoAnalyzer

旅行相片自动分析工具 - 使用 OpenAI 多模态模型自动分析旅行照片质量、风格、内容等。

## 功能特性

- 支持单张图片和文件夹批量分析
- 输出结构化的 JSON/CSV 分析报告
- 支持多种图片格式 (jpg, png, gif, bmp, webp, tiff)
- 自定义分析维度和评分标准
- **一个可执行文件，两种用法**：双击开图形界面，命令行跑子命令

## 安装

```bash
pip install -r requirements.txt
```

配置环境变量（或创建 `.env` 文件）：

```env
OPENAI_API_KEY=your-api-key-here
OPENAI_BASE_URL=https://api.minimaxi.com/v1
OPENAI_VISION_MODEL_NAME=MiniMax-M3
```

## 使用方法

### 命令行（推荐）

打包后的可执行文件 **一个文件两种用法**：

```bash
# 直接运行 → 图形界面（双击也一样，不会留黑窗）
photoanalyzer

# serve 子命令 → 启动 HTTP 服务，浏览器访问内嵌前端
photoanalyzer serve --port 8001 --host 0.0.0.0 --no-open

# analyze 子命令 → 分析照片并导出结果
photoanalyzer analyze "D:\photos" --csv
photoanalyzer analyze "D:\photos\a.jpg" --json --output my_report
photoanalyzer analyze "D:\photos" --dry-run          # 只列出将要分析的图片

# dedup 子命令 → 找出疑似重复文件
photoanalyzer dedup "D:\photos" --output dup.json
photoanalyzer dedup "D:\photos" --embedding --embedding-model mobilenet

# similar 子命令 → 以图搜图
photoanalyzer similar "D:\photos\IMG_001.JPG" --limit 20

# 手动下载嵌入模型（CLIP 有 351MB，网络不通时先单独下）
photoanalyzer download-model clip --to "D:\models"
```

命令行下 Ctrl+C 能正常停掉服务（早期版本用 GUI subsystem 编译，Ctrl+C 无效，
只能开任务管理器杀进程）。

#### 有没有终端，形态不一样

程序根据「当前有没有交互式终端」自动选择行为：

| 启动方式 | 图形界面 | CLI 子命令 |
|---|---|---|
| 在 cmd / PowerShell 里运行 | 后台启动，**终端立即返回**提示符 | 前台运行，输出可见，Ctrl+C 有效 |
| 双击运行 | 释放控制台，**不留黑窗** | 释放控制台，输出转日志文件 |
| 从 GUI 程序 / 计划任务启动 | 同上，无黑窗 | 输出转日志文件 |

日志文件位置：`data/logs/photoanalyzer.log`。

在终端里跑 `photoanalyzer` 打开界面时，程序会把自己放到后台，终端立刻交还给你，
可以继续敲命令。

### Web 模式（浏览器访问）

除了桌面窗口，同一个 exe 也能当成**网页服务**跑 —— 手机、平板、别的电脑
用浏览器打开就能用，不用装客户端。

两种开启方式：

```bash
# 1) 命令行：serve 子命令
photoanalyzer serve --port 8001

# 2) 桌面端：设置页 →「Web 模式」→「开启 Web 模式」
```

启动后终端会打印访问方式：

```
  PhotoAnalyzer 已启动
    本机:    http://127.0.0.1:8001
    局域网:  http://192.168.0.123:8001#token=9d9f26137c2539ab7f4852a7c398c3e7
    访问令牌: 9d9f26137c2539ab7f4852a7c398c3e7（局域网设备访问时需要）
```

#### 访问令牌

PhotoAnalyzer 的 API 里有**删照片**的接口（`DELETE /api/files`），所以暴露到局域网
时必须有人把关：

| 访问来源 | 需要令牌吗 |
|---|---|
| 本机（`127.0.0.1`） | **不需要** —— 本机的浏览器和桌面窗口自己都不受影响 |
| 局域网其它设备 | **需要** —— 网址末尾带 `#token=<令牌>` |

- 令牌在启动时自动生成并打印；也可以用 `--token <令牌>` 指定，或 `--no-token` 彻底关闭
  （只在完全信任的网络里用 —— 关闭等于把删除权限也开放给同网段任何人）。
- `#token=…` 是**网址片段**，浏览器不会把它发给服务器，所以令牌不会进访问日志，
  只出现在用户亲手点开的那个链接里。
- 令牌**只有本机读得到**：`GET /api/__web` 会检查来源 IP，非回环一律 403。
  桌面端的设置页里能看到它（带复制按钮），局域网设备拿不到。
- 也支持请求头 `X-Photo-Token: <令牌>`（`<img src>` 没法带自定义头，
  所以图片这类子资源走的是 `?token=` 查询参数）。

#### 技术要点

- **同源**：页面和 API 在同一个服务上，浏览器那套限制（CORS / 混合内容 / 证书信任）
  全都不适用。前端的 API 基址是相对路径 `/api`，不是写死的 `127.0.0.1:8001`
  —— 写死的话手机上打开时请求会打到**手机自己的** localhost，直接「Failed to fetch」。
- **状态共用**：桌面端的窗口和网页服务挂的是**同一份** `AppState`，
  所以界面里删掉的目录，网页那边立刻就看不到。
- **SPA 回退**：`/explorer` 这类前端路由由后端回退到 `index.html`；
  但 `/api/` 下面不存在的接口返回 404 JSON（不返回 HTML，否则前端会拿 HTML 当 JSON 解析）。

#### 环境变量

| 变量 | 说明 |
|---|---|
| `PHOTO_ANALYZER_TOKEN` | 指定访问令牌（不给就自动生成） |
| `PHOTO_ANALYZER_NO_TOKEN` | `1` = 关闭访问令牌 |
| `HOST` / `PORT` | 监听地址与端口（默认 `0.0.0.0:8001`）|

#### analyze 的输出文件

| 文件 | 内容 |
|------|------|
| `analysis_result.json` | 结构化结果数组 |
| `analysis_result.csv` | 表格（UTF-8 BOM，Excel 直接打开中文不乱码） |
| `analysis_result.jsonl` | 增量落盘，每行一条，用于断点续传 |
| `analysis_result.checkpoint.json` | 已完成的文件清单 |

CSV 列与 Python 版一致：
`file_path, file_name, success, error, score, style, caption, main_objects, blurry, comments, recommendations`

#### 断点续传

```bash
photoanalyzer analyze "D:\photos" --resume
```

复用已有的 `.jsonl`，跳过已成功的文件。中途 Ctrl+C 打断后重跑即可继续。

**失败的图片不算「已完成」**，下次 `--resume` 会自动重试 —— 所以额度中途耗尽、
或者遇到网络抖动导致部分图片失败时，额度恢复后直接重跑就能补齐，不用手动清理。

#### API 凭据

按以下优先级取值，三处都没有会明确报错：

1. `--api-key` / `--base-url` / `--model` 命令行参数
2. 环境变量 `PHOTO_ANALYZER_API_KEY` / `PHOTO_ANALYZER_BASE_URL` / `PHOTO_ANALYZER_MODEL`
3. 图形界面设置页保存的配置（`data/settings.json`）

```bash
photoanalyzer analyze "D:\photos" --api-key sk-xxx
```

#### 大图处理（`max_image_dim`）

有些视觉模型接口吃不下大图 —— 实测 10MB 的 base64 请求会让服务端挂住不返回。

| 配置 | 行为 |
|---|---|
| **不填（默认）** | 直接发原图；请求失败时自动缩小一半重试（最多 3 次） |
| 填了（如 `1536`） | 发送前检查，长边超过该值就先压缩到该值 |

```bash
photoanalyzer analyze "D:\photos" --max-image-dim 1536
```

也可以在设置页「图片长边上限 (px)」里配置，或用环境变量
`PHOTO_ANALYZER_MAX_IMAGE_DIM`。

对 4800×3200 的原图，设成 1536 后单张请求从「挂死超时」变成约 9 秒完成，
评分结果不受影响。

CLI 与图形界面**共用同一份设置**，CLI 跑出来的评分在图形界面里也能直接看到
（结果写入照片目录下的 `.photoanalyzer/`，与图形界面行为一致）。
不想要这个副作用可以加 `--no-persist`。

#### 旧写法兼容

`--serve` 仍然可用，等价于 `serve` 子命令：

```bash
photoanalyzer --serve --port 9000 --no-open
```

#### 直接打开某个文件或目录

不写子命令、直接给路径，会在图形界面里打开那个位置
（资源管理器「打开方式」就是这样调用的）：

```bash
photoanalyzer "D:\photos\a.jpg"
```

### Python 版（早期原型）

仓库里还保留着 Python 实现，功能与上面的 CLI 有重叠，日常推荐用 Rust 版本。

#### 分析单张图片

```bash
python analyze_single.py "path/to/image.jpg"
python analyze_single.py "path/to/image.jpg" -o result
python analyze_single.py "path/to/image.jpg" --csv
```

### 批量分析文件夹

```bash
python analyze_folder.py "path/to/folder"
python analyze_folder.py "path/to/folder" -o my_report
python analyze_folder.py "path/to/folder" --csv --delay 2.0
python analyze_folder.py "path/to/folder" --dry-run
```

### 参数说明

#### analyze_single.py

| 参数 | 说明 |
|------|------|
| `image_path` | 图片文件路径 |
| `-o, --output` | 输出文件路径（不含扩展名） |
| `--json` | 导出 JSON 格式 |
| `--csv` | 导出 CSV 格式 |
| `--no-export` | 不导出文件，只打印结果 |

#### analyze_folder.py

| 参数 | 说明 |
|------|------|
| `folder_path` | 文件夹路径 |
| `-o, --output` | 输出文件路径，默认 `analysis_result` |
| `-r, --recursive` | 递归遍历子文件夹（默认开启） |
| `--no-recursive` | 不递归遍历子文件夹 |
| `--json` | 导出 JSON 格式 |
| `--csv` | 导出 CSV 格式 |
| `--no-export` | 不导出文件，只打印摘要 |
| `--delay` | 每次请求间隔（秒），默认 1.0 |
| `--dry-run` | 仅列出将要分析的图片 |

## 输出格式

分析结果包含以下字段：

| 字段 | 说明 |
|------|------|
| `score` | 照片质量评分 (0-100) |
| `style` | 照片风格描述 |
| `caption` | 中文图片说明（不超过 30 字） |
| `main_objects` | 主要物体列表（至少 2 个） |
| `blurry` | 清晰度：模糊/略微模糊/清晰 |
| `comments` | 详细评价（至少 50 字） |
| `recommendations` | 改进建议（至少 30 字） |

## 项目结构

```
PhotoAnalyzer/
├── rust/                # Rust 主干（HTTP 服务 + CLI）
│   ├── src/
│   │   ├── lib.rs       # axum 路由、服务启动
│   │   ├── main.rs      # 独立 CLI 入口
│   │   ├── cli.rs       # 子命令：serve / analyze / dedup / similar
│   │   ├── analysis.rs  # 分析核心逻辑（HTTP 与 CLI 共用）
│   │   ├── models.rs    # 数据结构
│   │   ├── services.rs  # 状态与持久化
│   │   ├── paths.rs     # 数据目录解析
│   │   ├── web.rs       # Web 模式：访问令牌、局域网地址、鉴权中间件
│   │   └── handlers/    # HTTP handler
│   ├── build.rs         # 前端产物变了要重编本 crate（rust-embed 自己不管）
│   └── Cargo.toml
├── desktop/             # Tauri 桌面壳（GUI + CLI 两种用法）
│   ├── src/main.rs
│   ├── src/web_mode.rs  # 桌面端的「Web 模式」开关（启停 HTTP 服务）
│   └── tauri.conf.json
├── web/frontend/        # React 前端
├── src/                 # Python 早期原型
├── app/                 # Python FastAPI 后端
├── Scripts/             # 打包脚本
├── analyze_single.py    # 单文件分析入口（Python 版）
├── analyze_folder.py    # 文件夹批量分析入口（Python 版）
├── requirements.txt
└── README.md
```

## 环境变量

| 变量 | 说明 | 默认值 |
|------|------|--------|
| `OPENAI_API_KEY` | OpenAI API 密钥 | `your-api-key-here` |
| `OPENAI_BASE_URL` | API 地址 | `https://api.minimaxi.com/v1` |
| `OPENAI_VISION_MODEL_NAME` | 视觉模型名称 | `MiniMax-M3` |
| `PHOTO_ANALYZER_API_KEY` | CLI 用的 API 密钥（覆盖设置页） | 空 |
| `PHOTO_ANALYZER_BASE_URL` | CLI 用的 API 地址 | 空 |
| `PHOTO_ANALYZER_MODEL` | CLI 用的模型名 | 空 |
| `PHOTO_ANALYZER_MAX_IMAGE_DIM` | 上传前图片长边上限（像素） | 空 = 不限制 |
| `PHOTO_ANALYZER_DATA_DIR` | 数据目录（设置、缓存、结果） | exe 同级 `data/` |
| `PHOTO_ANALYZER_OPEN_BROWSER` | 是否自动打开浏览器（`serve` 子命令也认） | `true` |
| `PHOTO_ANALYZER_EXPOSE_HTTP` | 桌面版是否额外暴露 HTTP 服务 | `false` |

#### 去重

```bash
photoanalyzer dedup "D:\photos" --output dup.json

# 启用语义嵌入阶段（抓「同一场景但像素不同」的近似重复）
photoanalyzer dedup "D:\photos" --embedding --embedding-model mobilenet

# 以图搜图
photoanalyzer similar "D:\photos\IMG_001.JPG" --model mobilenet --limit 20
```

三个阶段按**顺序瀑布**执行（不是求交集）：

| 阶段 | 条件 | 说明 |
|---|---|---|
| 1. EXIF 时间聚类 | 同相机品牌 + 同型号 + 拍摄时间差 `<= 5s` | 连拍检测，**不比较相似度** |
| 2. 感知哈希 | pHash / aHash / dHash 中至少 2/3 的 Hamming 距离 `<= 5` | 只处理上一阶段漏掉的 |
| 3. 语义嵌入 | 余弦相似度 `>= 阈值`（默认 MobileNet 0.90 / CLIP 0.93） | 抓同一场景但构图/光线不同的近似重复 |

只有长度 > 1 的组才算「已处理」，所以 EXIF 阶段的落单项会流转到哈希阶段，
再流转到嵌入阶段。

- **前两个阶段是贪心锚点**：以输入顺序里第一个未访问的项为锚，只跟**锚点**比，
  没有传递性。结果依赖输入顺序。
- **嵌入阶段是 average linkage**（凝聚式聚类，Lance-Williams 更新），
  对齐 Python 的 `scipy linkage(method="average")` +
  `fcluster(criterion="distance")`；阈值切断时与 scipy 完全一致。
- **失败的项直接丢弃**（读不到 EXIF / 解码失败），不会作为单元素组返回。
- 同一张照片的不同格式（JPG + RAW）会归入同一个文件族，界面上显示
  「同照片 N 个格式」；RAW 不参与哈希计算。
- 特征会缓存到 `<目录>/.photoanalyzer/`，重跑很快。

##### 语义嵌入（第三阶段）

嵌入由 [mixpipe](https://crates.io/crates/mixpipe) 提供，两个模型可选：

| 模型 id | 底层模型 | 维度 | 模型文件 | 特点 |
|---|---|---|---|---|
| `mobilenet`（默认档） | MobileNetV3 倒数第二层特征 | 576 | **3.7 MB** | 快，特征偏全局色彩/纹理 |
| `clip`（大模型档） | CLIP ViT-B/32 视觉编码器 + 投影 | 512 | 351 MB | 语义判别力强，能认「同一场景不同取景」 |

模型文件在**首次使用时自动下载**，缓存在 `%LOCALAPPDATA%\mixpipe\models\`。
CLIP 那个 351 MB 可能要等一会儿 —— 去重任务和建索引任务的状态里会显示
「加载模型…」，不会看起来像卡死。

##### 指定模型位置 / 手动下载

模型几百 MB，有些网络环境下载不动。两种办法：

**手动下载**（设置页有「下载模型」按钮，命令行也行）：

```bash
# 下到默认缓存目录
photoanalyzer download-model clip

# 下完顺便复制一份到自己指定的位置
photoanalyzer download-model clip --to "D:\models"
```

**指定模型位置**（设置页 → 去重阶段配置 → 嵌入特征去重 → 模型文件路径）：

- 填**目录** → 取 `<目录>/mobilenetv3_embed.onnx`（或 `clip_vit_b32_embed.onnx`）
- 填**文件** → 直接用它，文件名不必和标准名一致
- 留空 → 用默认缓存目录，缺文件时自动下载

配置存在 `settings.json` 的 `embedding_model_paths` 里，按模型 id 分开配：

```json
{
  "embedding_model_paths": {
    "mobilenet": "D:\models\mobilenetv3_embed.onnx",
    "clip": "D:\models"
  }
}
```

命令行临时指定：

```bash
photoanalyzer dedup "D:\photos" --embedding --embedding-model-path "D:\models"
photoanalyzer similar "D:\photos.jpg" --model-path "D:\models"
```

配了的路径**优先**于默认来源；配的文件不在了就退回默认（并记一条警告日志），
不会因为路径写错就让整个功能罢工。

**阈值是实测定的**（G:\合肥 86 张，3655 个两两组合）：

| 模型 | 无关照片均值 | 中位 | p90 | p99 | 默认阈值 | 过线比例 |
|---|---|---|---|---|---|---|
| MobileNetV3 | 0.455 | 0.428 | 0.677 | 0.858 | **0.90** | 0.33% |
| CLIP ViT-B/32 | 0.602 | 0.573 | 0.795 | 0.920 | **0.93** | 0.68% |

两个模型的相似度基线不一样，所以阈值不能共用。MobileNetV3 用 0.80 的话
会有 3.34% 的照片对被判成「相似」—— 那基本等于没筛（这批照片是同一次拍摄，
色彩/构图本来就接近）。

在设置页可以随时改模型和阈值：调低 → 捞出更多相似（宁可多列给人看）；
调高 → 只留几乎一样的。

##### 「找相似照片」

侧栏多了一个「相似照片」页：选一张图，列出库里所有相似照片（按相似度降序）。

- 「建立索引」给已添加的目录算一遍特征，缓存到
  `<目录>/.photoanalyzer/embeddings/`；缓存命中会跳过，所以重复点很快。
- 搜索时查询图自己不在索引里会现算一份。
- 和去重第三阶段**共用同一份索引** —— 建过一次两边都能用。
- CLI 等价写法：`photoanalyzer similar <图片> --model mobilenet --limit 20`

##### 与 Python 版的差异

- **嵌入的预处理不同**：Python 用 torch `CLIPProcessor`（短边缩放 + 中心裁剪），
  这里用 mixpipe（整张 squash 到 224×224，最近邻）。两边算出的嵌入值**对不上**，
  所以**嵌入缓存不能跨实现混用**（混了会算出错的相似度）；跨实现只能比分组结构，
  不能比数值。哈希和 EXIF 的缓存是互通的。
- **Python 的嵌入阶段其实出不了组**：`src/dedup/embedding.py` 用
  `scipy.spatial.distance.pdist(embeddings)` 算的是**欧氏距离**，
  却拿 `1 - similarity_threshold`（余弦距离的阈值）去切。特征向量没归一化，
  欧氏距离的量级和余弦距离完全不是一回事 —— 实测同一批照片，
  Python 那边是 **0 组**，这边（改用余弦距离）是 **6 组**。
  所以嵌入的分组结果和 Python **不互通**，以本实现为准。
- 缩放器不逐位对齐 Pillow：`image` crate 的 Lanczos3 与 Pillow 接近但不完全相同，
  灰度转换和 DCT 是严格对齐的。实测 9 个哈希里 8 个逐位相同，
  唯一差异是 1 位（远低于阈值 5，不影响分组）。
- 缓存键统一成 `sha256`，与 Python 互通（原来 Rust 用 SipHash，两边缓存互不相通）。

##### 依赖版本的一个坑

`rust/Cargo.toml` 里有一行 `ort = "=2.0.0-rc.13"`：

```toml
# 版本锁：mixpipe 0.1.3 是照着 ort 2.0.0-rc.13 的 API 写的，
# 而 ort 2.0.0-rc.15 改了 `Session::builder()` 的签名（要传 `&Environment`），
# mixpipe 自己没跟着改 —— 不锁住就会解析到 rc.15 然后编译失败。
ort = "=2.0.0-rc.13"
```

mixpipe 自己没发 `Cargo.lock`（库的惯例），所以它**目前也编不过** rc.15。
等 mixpipe 发布兼容 rc.15 的版本后，删掉这行、把 `mixpipe` 换成新版本号即可。

## License

MIT
