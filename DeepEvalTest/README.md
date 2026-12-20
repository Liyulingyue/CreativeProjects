# DeepEvalTest

用 [DeepEval](https://github.com/confident-ai/deepeval) 评估大模型的几个试验脚本，重点在于把评估用的模型换成任意 OpenAI 兼容接口（脚本里默认是百度的文心系列）。

## 脚本

| 文件 | 指标 | 运行方式 |
|---|---|---|
| `test_chatbot.py` | G-Eval（Correctness，正确性） | pytest 风格，用 `assert_test` 断言 |
| `test_chatbot2.py` | G-Eval（Correctness，正确性） | 直接运行，用 `evaluate()` 跑一组用例 |
| `eval_data.py` | Faithfulness（忠实度） | 直接运行，对一组用例调 `evaluate()` |
| `eval_data_simple.py` | Faithfulness（忠实度） | 直接运行，单个用例调 `measure()`，打印分数和理由 |

`test_chatbot2.py` 和 `eval_data.py` 通过 `AsyncConfig` 把并发限制为 1、用例间隔 1 秒，避免触发接口的频控。`eval_data_simple.py` 的注释里逐步解释了 Faithfulness 的计算过程。

## 安装

```bash
pip install -r requirements.txt
cp .env.example .env
```

`.env` 里配置评估模型：

| 变量 | 说明 |
|---|---|
| `LITELLM_MODEL` | 模型名。不填时各脚本用各自的默认值（`ernie-4.0-8k-latest` 或 `ernie-4.5-21b-a3b`） |
| `LITELLM_API_KEY` | API Key |
| `LITELLM_API_BASE` | OpenAI 兼容接口地址 |

## 运行

```bash
deepeval test run test_chatbot.py
python test_chatbot2.py
python eval_data.py
python eval_data_simple.py
```

用例都写在脚本里（例如退换货、简单问答），换成自己的数据即可。
