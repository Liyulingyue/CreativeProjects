import { useCallback, useEffect, useState } from "react";
import {
  CuratedModel,
  LoadedInfo,
  LocalModel,
  RemoteFile,
  deleteModel,
  downloadModel,
  listCuratedModels,
  listLocalModels,
  listRemoteFiles,
  loadModel,
  unloadModel,
} from "./tauri";

interface Props {
  loaded: LoadedInfo | null;
  onChanged: () => void;
}

interface DownloadState {
  downloaded: number;
  total: number;
  stage: string;
}

function mb(bytes: number) {
  return (bytes / 1024 / 1024).toFixed(0) + " MB";
}

export default function Models({ loaded, onChanged }: Props) {
  const [curated, setCurated] = useState<CuratedModel[]>([]);
  const [local, setLocal] = useState<LocalModel[]>([]);
  const [downloads, setDownloads] = useState<Record<string, DownloadState>>({});
  const [loadingName, setLoadingName] = useState<string | null>(null);
  const [loadStage, setLoadStage] = useState<string>("");
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [repoInput, setRepoInput] = useState("");
  const [remoteFiles, setRemoteFiles] = useState<RemoteFile[] | null>(null);
  const [querying, setQuerying] = useState(false);

  const refreshLocal = useCallback(() => {
    listLocalModels()
      .then(setLocal)
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    listCuratedModels().then(setCurated).catch((e) => setError(String(e)));
    refreshLocal();
  }, [refreshLocal]);

  function startDownload(repoId: string, file: string) {
    setError(null);
    setNotice(null);
    setDownloads((d) => ({
      ...d,
      [file]: { downloaded: 0, total: 0, stage: "连接中" },
    }));
    downloadModel(repoId, file, ({ event, data }) => {
      if (event === "started") {
        setDownloads((d) => ({
          ...d,
          [file]: { downloaded: data.resumeFrom ?? 0, total: data.total ?? 0, stage: "下载中" },
        }));
      } else if (event === "progress") {
        setDownloads((d) => ({
          ...d,
          [file]: { downloaded: data.downloaded, total: data.total, stage: "下载中" },
        }));
      } else if (event === "verifying") {
        setDownloads((d) => ({
          ...d,
          [file]: { downloaded: data.downloaded, total: data.downloaded, stage: "sha256 校验中" },
        }));
      } else if (event === "failed") {
        setDownloads((d) => {
          const n = { ...d };
          delete n[file];
          return n;
        });
        setError(data.message as string);
      }
    })
      .then(() => {
        setDownloads((d) => {
          const n = { ...d };
          delete n[file];
          return n;
        });
        setNotice(`${file} 下载完成`);
        refreshLocal();
      })
      .catch((e) => {
        setError(String(e));
        refreshLocal(); // 保留 .part 的场景
      });
  }

  async function doLoad(name: string) {
    setError(null);
    setLoadingName(name);
    setLoadStage("mmap 加载中…");
    try {
      await loadModel(name, undefined, ({ event, data }) => {
        if (event === "stage") setLoadStage(data.stage as string);
      });
      onChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setLoadingName(null);
      setLoadStage("");
    }
  }

  async function doDelete(name: string) {
    if (!confirm(`删除 ${name}？`)) return;
    try {
      await deleteModel(name);
      refreshLocal();
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  }

  async function queryRepo() {
    if (!repoInput.trim()) return;
    setQuerying(true);
    setError(null);
    setRemoteFiles(null);
    try {
      const files = await listRemoteFiles(repoInput.trim());
      if (files.length === 0) setError("该仓库没有 .gguf 文件");
      setRemoteFiles(files);
    } catch (e) {
      setError(String(e));
    } finally {
      setQuerying(false);
    }
  }

  const localSet = new Set(local.map((m) => m.name));

  return (
    <div className="models-page">
      {notice && <div className="notice-box">{notice}</div>}
      {error && <div className="error-box">{error}</div>}

      {loaded && (
        <div className="loaded-banner">
          当前已加载：<b>{loaded.name}</b> · {loaded.arch} · {loaded.threads} 线程 · 上下文{" "}
          {loaded.contextLength}
          <button className="mini-btn" onClick={() => unloadModel().then(onChanged)}>
            卸载
          </button>
        </div>
      )}

      <h3 className="section-title">精选模型（引擎已验证）</h3>
      <div className="model-list">
        {curated.map((m) => {
          const dl = downloads[m.file];
          const has = localSet.has(m.file);
          return (
            <div key={m.id} className="model-card">
              <div className="model-head">
                <b>{m.label}</b>
                <span className="size">{mb(m.sizeBytes)}</span>
                {m.recommended && <span className="badge">推荐</span>}
              </div>
              <div className="model-desc">{m.description}</div>
              {dl ? (
                <div className="dl">
                  <div className="dl-bar">
                    <div
                      className="dl-fill"
                      style={{
                        width: dl.total
                          ? `${((dl.downloaded / dl.total) * 100).toFixed(1)}%`
                          : "8%",
                      }}
                    />
                  </div>
                  <span className="dl-text">
                    {dl.stage} {dl.total ? `${mb(dl.downloaded)} / ${mb(dl.total)}` : mb(dl.downloaded)}
                  </span>
                </div>
              ) : (
                <div className="model-actions">
                  {!has && (
                    <button
                      className="btn"
                      onClick={() => startDownload(m.repoId, m.file)}
                    >
                      下载
                    </button>
                  )}
                  {has && (
                    <button
                      className="btn primary"
                      disabled={!!loaded || loadingName !== null}
                      onClick={() => doLoad(m.file)}
                    >
                      {loaded?.name === m.file ? "使用中" : "加载"}
                    </button>
                  )}
                  {has && (
                    <button
                      className="btn danger"
                      onClick={() => doDelete(m.file)}
                    >
                      删除
                    </button>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      {loadingName && (
        <div className="notice-box">加载 {loadingName}：{loadStage}</div>
      )}

      <h3 className="section-title">本地模型</h3>
      <div className="model-list">
        {local.length === 0 && <div className="model-desc">还没有下载任何模型</div>}
        {local.map((m) => (
          <div key={m.name} className="model-card slim">
            <div className="model-head">
              <span className="mono">{m.name}</span>
              <span className="size">{mb(m.sizeBytes)}</span>
            </div>
          </div>
        ))}
      </div>

      <h3 className="section-title">自定义 ModelScope 仓库</h3>
      <div className="custom-repo">
        <input
          className="repo-input"
          placeholder="例如 Qwen/Qwen3-1.7B-GGUF"
          value={repoInput}
          onChange={(e) => setRepoInput(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && queryRepo()}
        />
        <button className="btn" disabled={querying} onClick={queryRepo}>
          {querying ? "查询中…" : "查询文件"}
        </button>
      </div>
      {remoteFiles && (
        <div className="model-list">
          {remoteFiles.map((f) => (
            <div key={f.name} className="model-card slim">
              <div className="model-head">
                <span className="mono">{f.name}</span>
                <span className="size">{mb(f.sizeBytes)}</span>
                <button
                  className="btn"
                  disabled={downloads[f.name] !== undefined}
                  onClick={() => startDownload(repoInput.trim(), f.name)}
                >
                  下载
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
