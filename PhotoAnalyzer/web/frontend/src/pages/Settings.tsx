import { useState, useEffect } from "react";
import { getSettings, updateSettings } from "@/api/settings";
import { downloadModel, getModelJob } from "@/api/similarity";
import { WebModePanel } from "@/components/WebModePanel";
import type { AppSettings, DedupStageConfig, ModelJob } from "@/api/types";

const DEFAULT_SETTINGS: AppSettings = {
  api_key: "",
  base_url: "https://api.minimaxi.com/v1",
  model: "MiniMax-M3",
  delay: 1000,
  storage_mode: "folder",
  dedup_stages: [
    { type: "exif", enabled: true, params: { time_window: 5 } },
    { type: "phash", enabled: true, params: { threshold: 8 } },
    { type: "embedding", enabled: false, params: { model: "mobilenet", threshold: 0.9 } },
  ],
};

/** 嵌入模型选项。id 和后端 `EmbeddingModel::id()` 一致。 */
const EMBEDDING_MODELS = [
  { id: "mobilenet", label: "MobileNetV3（小模型，3.7MB）" },
  { id: "clip", label: "CLIP ViT-B/32（大模型，351MB）" },
];

/** 每个模型的默认阈值，和后端 `EmbeddingModel::default_threshold()` 一致。 */
const EMBEDDING_DEFAULT_THRESHOLD: Record<string, number> = {
  mobilenet: 0.9,
  clip: 0.93,
};

export function Settings() {
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [loading, setLoading] = useState(true);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showApiKey, setShowApiKey] = useState(false);
  // 模型下载任务
  const [modelJob, setModelJob] = useState<ModelJob | null>(null);
  const [downloading, setDownloading] = useState(false);

  useEffect(() => {
    setLoading(true);
    getSettings()
      .then((s) => {
        setSettings({ ...DEFAULT_SETTINGS, ...s });
        setError(null);
      })
      .catch((e) => {
        setError(e instanceof Error ? e.message : "无法加载配置");
      })
      .finally(() => {
        setLoading(false);
      });
  }, []);

  const handleChange = (key: keyof AppSettings, value: unknown) => {
    setSettings((prev) => ({ ...prev, [key]: value }));
    setSaved(false);
  };

  const handleSave = async () => {
    try {
      const result = await updateSettings(settings);
      setSettings(result);
      setSaved(true);
      setError(null);
      setTimeout(() => setSaved(false), 2000);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Failed to save");
    }
  };

  const toggleStage = (index: number) => {
    setSettings((prev) => {
      const stages = [...prev.dedup_stages];
      stages[index] = { ...stages[index], enabled: !stages[index].enabled };
      return { ...prev, dedup_stages: stages };
    });
    setSaved(false);
  };

  /** 改嵌入阶段的参数（模型 / 阈值）。 */
  const setStageParam = (index: number, key: string, value: unknown) => {
    setSettings((prev) => {
      const stages = [...prev.dedup_stages];
      stages[index] = {
        ...stages[index],
        params: { ...stages[index].params, [key]: value },
      };
      return { ...prev, dedup_stages: stages };
    });
    setSaved(false);
  };

  /** 切换模型时把阈值也带到该模型的默认档。 */
  const setEmbeddingModel = (index: number, model: string) => {
    setSettings((prev) => {
      const stages = [...prev.dedup_stages];
      stages[index] = {
        ...stages[index],
        params: {
          ...stages[index].params,
          model,
          threshold: EMBEDDING_DEFAULT_THRESHOLD[model] ?? stages[index].params.threshold,
        },
      };
      return { ...prev, dedup_stages: stages };
    });
    setSaved(false);
  };

  /** 改某个模型的路径（文件或目录）。 */
  const setModelPath = (model: string, path: string) => {
    setSettings((prev) => {
      const paths = { ...(prev.embedding_model_paths ?? {}) };
      if (path.trim()) {
        paths[model] = path;
      } else {
        delete paths[model];
      }
      return { ...prev, embedding_model_paths: paths };
    });
    setSaved(false);
  };

  /** 手动触发模型下载。 */
  const handleDownloadModel = async (model: string) => {
    setDownloading(true);
    setModelJob(null);
    try {
      const job = await downloadModel(model);
      setModelJob(job);
      const poll = async (jobId: string) => {
        try {
          const current = await getModelJob(jobId);
          setModelJob(current);
          if (current.status === "running" || current.status === "pending") {
            window.setTimeout(() => void poll(jobId), 1000);
          } else {
            setDownloading(false);
          }
        } catch {
          setDownloading(false);
        }
      };
      window.setTimeout(() => void poll(job.job_id), 800);
    } catch {
      setDownloading(false);
    }
  };

  const renderSectionHeader = (title: string) => (
    <div className="settings-section__header">
      <h3>{title}</h3>
      <button className="btn btn--sm" onClick={handleSave}>
        {saved ? "已保存全部 ✓" : "保存全部"}
      </button>
    </div>
  );

  if (loading) {
    return (
      <div className="page">
        <div className="loading">加载设置中...</div>
      </div>
    );
  }

  return (
    <div className="page">
      <h1>设置</h1>
      
      {error && <div className="error-message" style={{ marginBottom: '1rem' }}>{error}</div>}
      {saved && <div className="success-message" style={{ marginBottom: '1rem' }}>保存成功！</div>}

      <div className="card">
        {renderSectionHeader("API 配置")}

        <div className="form-group">
          <label>API Key</label>
          <div className="input-with-action">
            <input
              type={showApiKey ? "text" : "password"}
              value={settings.api_key}
              onChange={(e) => handleChange("api_key", e.target.value)}
              placeholder="sk-..."
            />
            <button
              className="btn btn--sm"
              onClick={() => setShowApiKey(!showApiKey)}
            >
              {showApiKey ? "隐藏" : "显示"}
            </button>
          </div>
        </div>

        <div className="form-group">
          <label>Base URL</label>
          <input
            type="text"
            value={settings.base_url}
            onChange={(e) => handleChange("base_url", e.target.value)}
          />
        </div>

        <div className="form-group">
          <label>模型</label>
          <input
            type="text"
            value={settings.model}
            onChange={(e) => handleChange("model", e.target.value)}
          />
        </div>

        <div className="form-group">
          <label>请求间隔 (ms)</label>
          <input
            type="number"
            value={settings.delay}
            onChange={(e) => handleChange("delay", Number(e.target.value))}
            min={0}
            step={100}
          />
        </div>

        <div className="form-group">
          <label>图片长边上限 (px)</label>
          <input
            type="number"
            value={settings.max_image_dim ?? ""}
            placeholder="留空 = 不限制，直接发原图"
            onChange={(e) => {
              const raw = e.target.value.trim();
              handleChange("max_image_dim", raw === "" ? undefined : Number(raw));
            }}
            min={256}
            step={128}
          />
          <p className="form-hint">
            填了才在发送前压缩；留空则直接发原图，请求失败时自动重试缩小。
          </p>
        </div>
      </div>

      <div className="card">
        {renderSectionHeader("缓存存储模式")}
        <div className="storage-mode">
          <div
            className={`storage-mode__option ${settings.storage_mode === "project" ? "storage-mode__option--active" : ""}`}
            onClick={() => handleChange("storage_mode", "project")}
          >
            <div className="storage-mode__header">
              <span className="storage-mode__name">项目模式</span>
              {settings.storage_mode === "project" && <span className="storage-mode__badge">当前</span>}
            </div>
            <div className="storage-mode__desc">
              缓存数据集中存储在 PhotoAnalyzer/data/ 目录下，与程序绑定。换机器需重新计算。
            </div>
          </div>
          <div
            className={`storage-mode__option ${settings.storage_mode === "folder" ? "storage-mode__option--active" : ""}`}
            onClick={() => handleChange("storage_mode", "folder")}
          >
            <div className="storage-mode__header">
              <span className="storage-mode__name">文件夹模式</span>
              {settings.storage_mode === "folder" && <span className="storage-mode__badge">当前</span>}
            </div>
            <div className="storage-mode__desc">
              缓存数据存储在图片目录下的 .photoanalyzer/ 隐藏文件夹中，与图片绑定。移动文件夹后缓存仍有效。
            </div>
          </div>
        </div>
      </div>

      <div className="card">
        {renderSectionHeader("去重阶段配置")}
        {settings.dedup_stages.map((stage: DedupStageConfig, i: number) => (
          <div key={stage.type} className="stage-config">
            <label className="stage-config__label">
              <input
                type="checkbox"
                checked={stage.enabled}
                onChange={() => toggleStage(i)}
              />
              <span>{stage.type === "exif" ? "EXIF 时间分组" : stage.type === "phash" ? "感知哈希去重" : "嵌入特征去重"}</span>
            </label>
            <span className="stage-config__desc">
              {stage.type === "exif"
                ? "按拍摄时间和相机型号分组"
                : stage.type === "phash"
                  ? "基于感知哈希检测相似图片"
                  : "基于深度特征聚类，抓「同一场景但像素不同」的近似重复"}
            </span>
            {stage.type === "embedding" && (
              <>
              <div className="stage-config__options">
                <select
                  className="stage-config__select"
                  value={String(stage.params.model ?? "mobilenet")}
                  onChange={(e) => setEmbeddingModel(i, e.target.value)}
                >
                  {EMBEDDING_MODELS.map((m) => (
                    <option key={m.id} value={m.id}>{m.label}</option>
                  ))}
                </select>
                <label className="stage-config__threshold">
                  阈值
                  <input
                    type="number"
                    min={0}
                    max={1}
                    step={0.01}
                    value={Number(stage.params.threshold ?? 0.9)}
                    onChange={(e) => setStageParam(i, "threshold", Number(e.target.value))}
                  />
                </label>
                <span className="stage-config__hint">
                  调低 → 捞出更多相似（宁可多列）；调高 → 只留几乎一样的
                </span>
              </div>
              <div className="stage-config__options">
                  <input
                    className="stage-config__path"
                    type="text"
                    placeholder="模型文件路径（.onnx 文件或模型目录，可留空）"
                    value={settings.embedding_model_paths?.[String(stage.params.model ?? "mobilenet")] ?? ""}
                    onChange={(e) =>
                      setModelPath(String(stage.params.model ?? "mobilenet"), e.target.value)
                    }
                    spellCheck={false}
                  />
                  <button
                    className="btn btn--sm"
                    onClick={() => handleDownloadModel(String(stage.params.model ?? "mobilenet"))}
                    disabled={downloading}
                    title="手动下载模型到默认缓存目录"
                  >
                    {downloading ? "下载中…" : "下载模型"}
                  </button>
                  {modelJob && (
                    <span className="stage-config__hint">
                      {modelJob.stage || modelJob.status}
                      {modelJob.file_size
                        ? ` · ${(modelJob.file_size / 1024 / 1024).toFixed(1)} MB`
                        : ""}
                      {modelJob.error ? ` · ${modelJob.error}` : ""}
                    </span>
                  )}
              </div>
              </>
            )}
          </div>
        ))}
      </div>

      <div className="card">
        {renderSectionHeader("Web 模式")}
        <WebModePanel />
      </div>

      <div className="settings-actions">
        <button className="btn btn--primary" onClick={handleSave}>
          {saved ? "已保存全部 ✓" : "保存全部"}
        </button>
        {error && <span className="error-msg">{error}</span>}
      </div>
    </div>
  );
}
