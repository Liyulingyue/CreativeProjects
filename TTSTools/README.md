# TTSTools

把书变成可以路上听的 MP3。语音合成用 [edge-tts](https://github.com/rany2/edge-tts)。

## 两个脚本

### `build_audio.py`：Rust Book

把 [Rust Book](https://doc.rust-lang.org/book/) 的 Markdown 源文件转成 MP3。

对每一章：

1. 去掉 Markdown 噪音，把正文切成适合朗读的片段（每段不超过 4500 字符）
2. 代码块交给"代码朗读器"，把 Rust 的语法和运算符翻成读得出来的词
3. 每个片段用 edge-tts 合成，再拼接成这一章的一个 MP3

其他细节：

- 中英自动切换音色：片段里中文字符占比达到 20% 用 `zh-CN-XiaoxiaoNeural`，否则用 `en-US-AriaNeural`
- 可断点续跑：已经生成过的 MP3 会跳过
- 对 edge-tts 偶发的 403 / 429 自动重试，片段之间、章节之间留有间隔

### `build_gutenberg.py`：Project Gutenberg 的整本书

```bash
python build_gutenberg.py split <profile> <原始文件> <章节目录>   # 切分
python build_gutenberg.py tts <章节目录> <输出目录> --name <书名>  # 合成
```

`split` 把 Gutenberg 的纯文本切成一章一个 Markdown，`tts` 再合成 MP3 和播放列表，
合成部分直接复用 `build_audio.py` 的函数。

切分规则按书写在脚本里的 `GENERIC` / `TIDY` 两张表中，通用选项有：

| 选项 | 作用 |
|---|---|
| `heading` | 标题行的正则（整行匹配） |
| `title_next` / `title_two_lines` | 标题写在下一行 / 章号和标题分成两行 |
| `label` | 章节标题模板，可用 `{g1}` `{g2}` `{title}` `{n}` `{part}` |
| `part` | 分卷标题，`{part}` 是卷名 |
| `start` / `stop` | 正文起止位置 |
| `front_title` / `front_start` / `front_stop` | 卷首序言单独成章，`front_stop` 用来避开目录 |
| `strip` / `drop_para` | 整段删掉的正则 |
| `group` / `keep` | 每几章合一章 / 只留第几章 |

送去合成之前还有一轮清理。这些老书里到处都是只对眼睛有意义的东西：

- 首字下沉（段首的 `HIGH above the city`，实际是 `High`）
- 用下划线标的斜体（`_Answer._`）和方括号里的脚注编号
- 插图说明 `[Illustration: …]`、边注 `[Sidenote: …]`
- 分隔线 `* * * * *`、全大写的图注
- 旧币制写法（`1,000_l._`、`£12, 18s. 11d.`）、幂（`2^n`）、ASCII 示意图表格
- 解答末尾按等第列出答对读者姓名的名单（只是一串人名）

## 检查工具

切分完、合成前，先跑一遍检查：

```bash
python check_text.py                                    # 有没有丢词、有没有残留符号
python check_gaps.py <原始文件> <章节目录>               # 原文里哪些行段没被覆盖
python check_coverage.py <书名> <原始文件> <章节目录>    # 原文的句子是否都在成品里
```

`check_text.py` 把每本书的成品与原文逐词比对，丢词和残留符号都会报出来。
`check_gaps.py` 按原文位置报出没被覆盖的段落——用来发现"整卷漏掉了"这类问题。

## 扫描版 PDF：OCR

《西游记》英译本（Timothy Richard 的 *A Mission to Heaven*, 1913）只有扫描件，
PDF 自带的文字层错字太多，所以自己重新识别：

```bash
pip install rapidocr-onnxruntime
python ocr_pdf.py <pdf> <输出目录> --dpi 200
```

每页一个 txt，另有一个合在一起的 `all.txt`。章标题是装饰体，OCR 常认不全，
所以 `build_mission_to_heaven.py` 从 PDF 文字层找每章的起始页，正文用 OCR 的结果。

## 安装

```bash
pip install edge-tts
```

合成走微软 Edge 的在线语音服务，需要联网。

## 准备源文件

`build_audio.py` 读取 `TTSTools/references/book/src/` 下的所有 `.md`。
这个目录不在版本库里，需要自己把 Rust Book 的源码放进来，比如：

```bash
git clone --depth 1 https://github.com/rust-lang/book.git TTSTools/references/book
```

## 使用

```bash
python build_audio.py                                # 全部章节
python build_audio.py ch01-02                        # 只处理文件名以这些前缀开头的章节
python build_audio.py --dry-run                      # 只看统计，不发请求
python build_audio.py --voice zh-CN-XiaoxiaoNeural   # 所有片段强制用同一个音色
```

## 输出

| 路径 | 内容 |
|---|---|
| `output/<书名>/audio/` | 每章一个 MP3 |
| `output/<书名>/<书名>.m3u` | 播放列表 |
| `output/<书名>/meta/manifest.json` | 每章的字符数、片段数、时长 |

`references/` 和 `output/` 都不进版本库。
