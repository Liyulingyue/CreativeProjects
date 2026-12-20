# RagasTest

用 [Ragas](https://github.com/explodinggradients/ragas) 评估 RAG 效果的两个试验脚本，语言模型和向量模型都指向百度 AI Studio 的 OpenAI 兼容接口。

## 脚本

- `mini_eval.py`：对一组问答数据跑 `Faithfulness`（忠实度）和 `AnswerRelevancy`（答案相关性），用 `evaluate()` 输出结果和表格。
- `ContextPrecision.py`：单独算一次 `ContextPrecision`（上下文精确度），演示异步指标 `ascore()` 的用法。

模型配置直接写在脚本里：

- 语言模型：`ernie-4.5-21b-a3b`，通过 `llm_factory(model=..., client=OpenAI(...))` 接入
- 向量模型：`bge-large-zh`，用 `langchain_openai` 的 `OpenAIEmbeddings`，再包一层 `LangchainEmbeddingsWrapper`

`mini_eval.py` 把 `AnswerRelevancy` 的 `n` 设成了 1，因为百度 AI Studio 暂不支持 `n > 1` 的请求。

## 安装

```bash
pip install -r requirements.txt
pip install langchain-openai
```

`requirements.txt` 里只列了 `ragas`，脚本还用到了 `langchain_openai`，所以要另外装。

## 运行

先把脚本里的 `**********` 换成自己的 API Key：

```bash
python mini_eval.py
python ContextPrecision.py
```

测试数据（问题、回答、检索到的上下文、参考答案）也写在脚本里，换成自己的即可。
