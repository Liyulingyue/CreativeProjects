import { useState, useEffect, useCallback, useRef } from "react";
import { listDirs, browseFiles } from "@/api/files";
import { getSimilarityJob, searchSimilar, startSimilarityIndex } from "@/api/similarity";
import { resolveThumbnailUrl } from "@/api/client";
import type { DirEntry, SimilarItem, SimilarSearchResponse, SimilarityJob } from "@/api/types";
import { PathInput } from "@/components/PathInput";

/** 嵌入模型选项。id 和后端 `EmbeddingModel::id()` 一致。 */
const MODELS = [
  { id: "mobilenet", label: "MobileNetV3（小模型，3.7MB）" },
  { id: "clip", label: "CLIP ViT-B/32（大模型，351MB）" },
];

/** 每个模型的默认阈值 —— 后端也是这个值，这里只是让界面显示得一致。 */
const DEFAULT_THRESHOLD: Record<string, number> = {
  mobilenet: 0.9,
  clip: 0.93,
};

export function Similar() {
  const [dirs, setDirs] = useState<DirEntry[]>([]);
  const [model, setModel] = useState("mobilenet");
  const [threshold, setThreshold] = useState(0.9);
  const [queryPath, setQueryPath] = useState("");
  const [response, setResponse] = useState<SimilarSearchResponse | null>(null);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [indexJob, setIndexJob] = useState<SimilarityJob | null>(null);
  const [indexing, setIndexing] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);

  const pollRef = useRef<number | null>(null);

  useEffect(() => {
    listDirs().then(setDirs).catch(() => {});
    return () => {
      if (pollRef.current !== null) window.clearTimeout(pollRef.current);
    };
  }, []);

  const handleModelChange = (id: string) => {
    setModel(id);
    setThreshold(DEFAULT_THRESHOLD[id] ?? 0.9);
  };

  const handleSearch = useCallback(async () => {
    const path = queryPath.trim();
    if (!path) return;
    setSearching(true);
    setError(null);
    try {
      const result = await searchSimilar({ path, model, threshold });
      setResponse(result);
    } catch (e) {
      setError(e instanceof Error ? e.message : "搜索失败");
      setResponse(null);
    } finally {
      setSearching(false);
    }
  }, [queryPath, model, threshold]);

  const handleBuildIndex = useCallback(async () => {
    setIndexing(true);
    setError(null);
    try {
      const job = await startSimilarityIndex({ model });
      setIndexJob(job);
      const poll = async (jobId: string) => {
        try {
          const current = await getSimilarityJob(jobId);
          setIndexJob(current);
          if (current.status === "running" || current.status === "pending") {
            pollRef.current = window.setTimeout(() => void poll(jobId), 1000);
          } else {
            setIndexing(false);
          }
        } catch {
          setIndexing(false);
        }
      };
      pollRef.current = window.setTimeout(() => void poll(job.job_id), 800);
    } catch (e) {
      setError(e instanceof Error ? e.message : "建立索引失败");
      setIndexing(false);
    }
  }, [model]);

  const pickQuery = (path: string) => {
    setQueryPath(path);
    setPickerOpen(false);
  };

  return (
    <div className="similar-page">
      <div className="similar-page__header">
        <div className="similar-page__controls">
          <label className="similar-page__field">
            <span className="similar-page__label">模型</span>
            <select
              className="similar-page__select"
              value={model}
              onChange={(e) => handleModelChange(e.target.value)}
            >
              {MODELS.map((m) => (
                <option key={m.id} value={m.id}>{m.label}</option>
              ))}
            </select>
          </label>

          <label className="similar-page__field">
            <span className="similar-page__label">阈值</span>
            <input
              className="similar-page__threshold"
              type="number"
              min={0}
              max={1}
              step={0.01}
              value={threshold}
              onChange={(e) => setThreshold(Number(e.target.value))}
            />
          </label>

          <button
            className="btn btn--sm"
            onClick={handleBuildIndex}
            disabled={indexing}
            title="为已添加的目录建立特征索引（缓存命中会跳过）"
          >
            {indexing ? "建索引中…" : "建立索引"}
          </button>

          {indexJob && (
            <span className="similar-page__job">
              {indexJob.stage || indexJob.status}
              {indexJob.total_files > 0 && ` · ${indexJob.processed}/${indexJob.total_files}`}
              {indexJob.cached > 0 && ` · 命中 ${indexJob.cached}`}
              {indexJob.failed > 0 && ` · 失败 ${indexJob.failed}`}
            </span>
          )}
        </div>

        <div className="similar-page__query">
          <PathInput
            value={queryPath}
            onChange={setQueryPath}
            onSelect={(p) => {
              setQueryPath(p);
              void handleSearch();
            }}
            onBrowse={() => setPickerOpen(true)}
            placeholder="输入要查询的图片完整路径"
            actionLabel="搜索"
          />
        </div>

        {error && <div className="error-msg">{error}</div>}
      </div>

      {response && (
        <>
          <div className="similar-page__summary">
            <div className="similar-page__query-card">
              <SimilarThumb item={response.query} size={320} />
              <div className="similar-page__query-info">
                <strong>{response.query.file_name}</strong>
                <span>查询图 · {response.model} · 阈值 {response.threshold.toFixed(2)}</span>
              </div>
            </div>
            <div className="similar-page__count">
              找到 <strong>{response.results.length}</strong> 张相似照片
              <span className="similar-page__scanned">（比较了 {response.scanned} 张）</span>
            </div>
          </div>

          {response.results.length === 0 ? (
            <div className="empty-state">
              没有超过阈值的结果 —— 可以把阈值调低一些，或先「建立索引」
            </div>
          ) : (
            <div className="similar-grid">
              {response.results.map((item) => (
                <SimilarCard key={item.path} item={item} />
              ))}
            </div>
          )}
        </>
      )}

      {!response && !searching && (
        <div className="empty-state">
          选一张照片，然后点「搜索」
        </div>
      )}
      {searching && <div className="empty-state">搜索中…</div>}

      {pickerOpen && (
        <ImagePicker dirs={dirs} onSelect={pickQuery} onClose={() => setPickerOpen(false)} />
      )}
    </div>
  );
}

function SimilarCard({ item }: { item: SimilarItem }) {
  const pct = (item.similarity * 100).toFixed(1);
  return (
    <div className="similar-card">
      <div className="similar-card__image">
        <SimilarThumb item={item} size={480} />
        <div className="similar-card__score">{pct}%</div>
      </div>
      <div className="similar-card__info">
        <span className="similar-card__name" title={item.path}>{item.file_name}</span>
        <span className="similar-card__size">{formatSize(item.file_size)}</span>
      </div>
    </div>
  );
}

function SimilarThumb({ item, size }: { item: SimilarItem; size: number }) {
  const [src, setSrc] = useState("");

  useEffect(() => {
    let active = true;
    setSrc("");
    resolveThumbnailUrl(item.thumbnail_url ?? "", item.path, size)
      .then((resolved) => {
        if (active) setSrc(resolved);
      })
      .catch(() => {
        if (active) setSrc("");
      });
    return () => {
      active = false;
    };
  }, [item.path, item.thumbnail_url, size]);

  if (!src) {
    return <div className="photo-card__placeholder">📷</div>;
  }
  return <img src={src} alt={item.file_name} loading="lazy" />;
}

/**
 * 从已添加的目录里挑一张照片当查询图。
 *
 * 走的是 `browseFiles`（按 dir_id 浏览），所以只列用户自己加过的目录，
 * 不会跑到整个文件系统里去。
 */
function ImagePicker({
  dirs,
  onSelect,
  onClose,
}: {
  dirs: DirEntry[];
  onSelect: (path: string) => void;
  onClose: () => void;
}) {
  const [dirId, setDirId] = useState(dirs[0]?.id ?? "");
  const [items, setItems] = useState<import("@/api/types").FileNode[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (id: string, subPath?: string) => {
    if (!id) return;
    setLoading(true);
    setError(null);
    try {
      const result = await browseFiles(id, subPath);
      setItems(result.items);
    } catch (e) {
      setError(e instanceof Error ? e.message : "加载失败");
      setItems([]);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (dirId) void load(dirId);
  }, [dirId, load]);

  if (dirs.length === 0) {
    return (
      <div className="overlay overlay--visible" onClick={onClose}>
        <div className="similar-picker" onClick={(e) => e.stopPropagation()}>
          <div className="similar-picker__header">
            <strong>还没有添加任何目录</strong>
            <button className="btn btn--sm" onClick={onClose}>关闭</button>
          </div>
          <div className="similar-picker__body">先在「浏览」页添加要搜索的照片目录</div>
        </div>
      </div>
    );
  }

  return (
    <div className="overlay overlay--visible" onClick={onClose}>
      <div className="similar-picker" onClick={(e) => e.stopPropagation()}>
        <div className="similar-picker__header">
          <select
            className="similar-page__select"
            value={dirId}
            onChange={(e) => setDirId(e.target.value)}
          >
            {dirs.map((d) => (
              <option key={d.id} value={d.id}>{d.name}</option>
            ))}
          </select>
          <button className="btn btn--sm" onClick={onClose}>关闭</button>
        </div>
        <div className="similar-picker__body">
          {loading && <div className="empty-state">加载中…</div>}
          {error && <div className="error-msg">{error}</div>}
          <div className="similar-picker__grid">
            {items
              .filter((i) => !i.is_dir)
              .map((item) => (
                <div
                  key={item.path}
                  className="similar-picker__item"
                  onClick={() => onSelect(item.path)}
                  title={item.path}
                >
                  {item.thumbnail_url ? (
                    <img src={item.thumbnail_url} alt={item.name} loading="lazy" />
                  ) : (
                    <div className="photo-card__placeholder">📷</div>
                  )}
                  <span>{item.name}</span>
                </div>
              ))}
          </div>
        </div>
      </div>
    </div>
  );
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
