import { useCallback, useEffect, useState } from "react";
import "./App.css";
import Chat from "./Chat";
import Models from "./Models";
import { LoadedInfo, modelState } from "./tauri";

type Tab = "chat" | "models";

function App() {
  const [tab, setTab] = useState<Tab>("chat");
  const [loaded, setLoaded] = useState<LoadedInfo | null>(null);

  const refreshLoaded = useCallback(() => {
    modelState().then(setLoaded).catch(() => setLoaded(null));
  }, []);

  useEffect(() => {
    refreshLoaded();
  }, [refreshLoaded]);

  return (
    <div className="app">
      <header className="topbar">
        <div className="brand">
          <span className="brand-dot" />
          PocketLLM
          <span className="brand-sub">
            {loaded ? `${loaded.name} · ${loaded.threads}线程` : "未加载模型"}
          </span>
        </div>
        <nav className="tabs">
          <button
            className={tab === "chat" ? "tab active" : "tab"}
            onClick={() => setTab("chat")}
          >
            对话
          </button>
          <button
            className={tab === "models" ? "tab active" : "tab"}
            onClick={() => setTab("models")}
          >
            模型
          </button>
        </nav>
      </header>

      <main className="content">
        {tab === "chat" ? (
          <Chat loaded={loaded} />
        ) : (
          <Models loaded={loaded} onChanged={refreshLoaded} />
        )}
      </main>
    </div>
  );
}

export default App;
