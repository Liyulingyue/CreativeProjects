# TTSTools

把 [Rust Book](https://doc.rust-lang.org/book/) 的 Markdown 源文件转成可收听的 MP3。目前只有一个脚本 `build_audio.py`，语音合成用 [edge-tts](https://github.com/rany2/edge-tts)。

## 它做了什么

对每一章：

1. 去掉 Markdown 噪音，把正文切成适合朗读的片段（每段不超过 4500 字符）
2. 代码块交给“代码朗读器”，把 Rust 的语法和运算符翻成读得出来的词
3. 每个片段用 edge-tts 合成，再拼接成这一章的一个 MP3

其他细节：

- 中英自动切换音色：片段里中文字符占比达到 20% 用 `zh-CN-XiaoxiaoNeural`，否则用 `en-US-AriaNeural`
- 可断点续跑：已经生成过的 MP3 会跳过
- 对 edge-tts 偶发的 403 / 429 自动重试，片段之间、章节之间留有间隔

## 安装

```bash
pip install edge-tts
```

合成走微软 Edge 的在线语音服务，需要联网。

## 准备源文件

脚本读取 `TTSTools/references/book/src/` 下的所有 `.md`。这个目录不在版本库里，需要自己把 Rust Book 的源码放进来，比如：

```bash
git clone --depth 1 https://github.com/rust-lang/book.git TTSTools/references/book
```

放好之后，`references/book/src/` 下应该是 `ch01-01-installation.md` 这样的章节文件。

## 使用

```bash
python build_audio.py                                # 全部章节
python build_audio.py ch01-02                        # 只处理文件名以这些前缀开头的章节，可以写多个
python build_audio.py --dry-run                      # 只看统计，不发请求
python build_audio.py --voice zh-CN-XiaoxiaoNeural   # 所有片段强制用同一个音色
```

## 输出

| 路径 | 内容 |
|---|---|
| `output/audio/` | 每章一个 MP3，以及按书的顺序生成的播放列表 `rust_book.m3u` |
| `output/meta/<章节>.json` | 每章的切分结果、各片段用的音色 |
| `output/meta/manifest.json` | 所有章节的汇总 |

`references/` 和 `output/` 都不进版本库。
