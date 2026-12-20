# QAGeneration

从长文本里批量生成问答对（QA）的小工具：把文本切块，逐块让大模型严格依据原文生成 QA，并在生成过程中约束问句和答案的长度分布，结果写成 JSONL。适合给知识库、评测集造数据。

## 特点

- 严格基于原文：提示词要求每条 QA 都能在原文里找到依据
- 长度分布可控：`DistributionPlanner` 实时统计已生成的问句、答案长度，按目标区间和分箱给模型下达调整要求
- 流式读取：逐行读 `.jsonl`，大数据集不会一次载入内存
- 三种输出模板：Q/A、Q/Thought/A、Q/Context/A

## 安装

```bash
pip install -r requirements.txt
cp .env.example .env   # 填入 MODEL_KEY
```

`.env` 里的配置项：

| 变量 | 说明 | 默认值 |
|---|---|---|
| `MODEL_KEY` | 模型接口的 API Key，必填 | 无 |
| `MODEL_URL` | OpenAI 兼容接口地址 | 百度 AI Studio |
| `MODEL_NAME` | 模型名 | `gpt-4o`（`.env.example` 里给的是 `ernie-4.5-vl-28b-a3b`） |
| `INPUT_PATH`、`OUTPUT_PATH` | 默认的输入、输出路径 | `data/coffee_test.jsonl`、`data/qas_coffee_result.jsonl` |
| `Q_RANGE`、`A_RANGE`、`BINS` | 问句、答案的长度区间与分箱数 | `20-350`、`50-500`、`5` |

## 使用

准备输入文件：`.jsonl` 每行一个 JSON 对象，取其中的 `content` 或 `text` 字段作为文本；也支持 `.json`。

```bash
python run.py --input data/my_text.jsonl --output data/my_qas.jsonl --max-items 5
```

常用参数：

| 参数 | 说明 | 默认值 |
|---|---|---|
| `--input`、`--output`、`--log` | 输入、输出、日志文件 | 日志在 `data/run.log` |
| `--max-items` | 最多处理多少个文本块，适合先试跑 | 不限 |
| `--chunk-size` | 每个文本块的最大字符数 | `1500` |
| `--q-range`、`--a-range` | 问句、答案的目标长度区间，写成 `LOW-HIGH` | `20-350`、`50-500` |
| `--bins` | 长度分箱数；`--q-bins`、`--a-bins` 可以分别覆盖 | `5` |
| `--joint` | 是否启用问句 × 答案的二维联合分箱 | 开 |
| `--sleep` | 两次请求之间等待的秒数 | `0.5` |
| `--template-idx` | 输出模板：`0` 是 Q/A，`1` 是 Q/Thought/A，`2` 是 Q/Context/A | `2` |
| `--model` | 覆盖 `.env` 里的模型名 | 无 |

`data/` 目录不进版本库。

## 目录结构

```
QAGeneration/
├── run.py            # 命令行入口与主流程
├── src/
│   ├── generator.py  # QAGenerator：提示词与生成逻辑，基于 openaijsonwrapper
│   ├── planner.py    # DistributionPlanner：长度分布统计与调整建议
│   ├── logger.py     # 统一日志
│   └── utils.py      # 文本加载与切块
└── data/             # 输入、输出、日志
```
