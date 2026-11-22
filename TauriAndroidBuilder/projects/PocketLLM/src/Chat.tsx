import { useEffect, useRef, useState } from "react";
import {
  ChatMsg,
  GenSummary,
  LoadedInfo,
  chat,
  stopGeneration,
} from "./tauri";

interface Props {
  loaded: LoadedInfo | null;
}

export default function Chat({ loaded }: Props) {
  const [msgs, setMsgs] = useState<ChatMsg[]>([]);
  const [input, setInput] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [partial, setPartial] = useState("");
  const [stats, setStats] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const acc = useRef(""); // 流式累计缓冲（闭包里拿最新值）
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    // 有新内容时滚到底部
    const el = listRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [msgs, partial]);

  async function send() {
    if (!input.trim() || streaming) return;
    const history: ChatMsg[] = [...msgs, { role: "user", content: input.trim() }];
    setInput("");
    setMsgs(history);
    setStreaming(true);
    setPartial("");
    setStats(null);
    setError(null);
    acc.current = "";
    try {
      const summary: GenSummary = await chat(
        history.filter((m) => m.role !== "system"),
        {
          temperature: 0.7,
          maxTokens: 1024,
          system: "你是一个运行在手机本地的 AI 助手，回答简洁准确。",
        },
        ({ event, data }) => {
          if (event === "delta") {
            acc.current += data.text as string;
            setPartial(acc.current);
          } else if (event === "failed") {
            setError(data.message as string);
          }
        },
      );
      if (acc.current) {
        setMsgs((m) => [...m, { role: "assistant", content: acc.current }]);
      }
      setStats(
        `${summary.tokens} tok · ${summary.tokPerS.toFixed(1)} tok/s · ${finishLabel(summary.finish)}`,
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setPartial("");
      setStreaming(false);
    }
  }

  function finishLabel(f: string) {
    switch (f) {
      case "eos":
        return "正常结束";
      case "limit":
        return "达到长度上限";
      case "cancelled":
        return "已手动停止";
      case "sequence":
        return "命中停止词";
      default:
        return f;
    }
  }

  if (!loaded) {
    return (
      <div className="chat-empty">
        <div className="empty-card">
          <h2>还没有加载模型</h2>
          <p>到「模型」页下载并加载一个小模型（推荐 LFM2.5-230M，146MB）</p>
        </div>
      </div>
    );
  }

  return (
    <div className="chat">
      <div className="msg-list" ref={listRef}>
        {msgs.length === 0 && (
          <div className="chat-hint">
            纯本地推理 · {loaded.arch} · 上下文 {loaded.contextLength}
          </div>
        )}
        {msgs.map((m, i) => (
          <div key={i} className={`msg ${m.role}`}>
            {m.content}
          </div>
        ))}
        {partial && <div className="msg assistant streaming">{partial}</div>}
        {streaming && (
          <button className="stop-btn" onClick={() => stopGeneration()}>
            ■ 停止
          </button>
        )}
        {stats && <div className="stats">{stats}</div>}
        {error && <div className="error-box">{error}</div>}
      </div>

      <div className="composer">
        <textarea
          value={input}
          rows={1}
          placeholder={streaming ? "生成中…" : "输入问题…"}
          disabled={streaming}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              send();
            }
          }}
        />
        <button className="send-btn" disabled={streaming || !input.trim()} onClick={send}>
          发送
        </button>
      </div>
    </div>
  );
}
