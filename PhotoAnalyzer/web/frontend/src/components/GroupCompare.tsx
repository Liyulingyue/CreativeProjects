import { useEffect, useRef, useState } from "react";
import type { AnalysisResult, DedupGroup } from "@/api/types";
import { resolveThumbnailUrl } from "@/api/client";

interface GroupCompareProps {
  /** 全部分组，用于在组之间切换 */
  groups: DedupGroup[];
  currentGroupId: string | null;
  results: Map<string, AnalysisResult>;
  selectedPaths: Set<string>;
  onToggle: (path: string) => void;
  onChangeGroup: (groupId: string) => void;
  onClose: () => void;
}

function scoreClass(score: number): string {
  if (score >= 70) return "score--good";
  if (score >= 40) return "score--mid";
  return "score--low";
}

/**
 * 卡片尺寸档位，按**每行列数**控制。
 *
 * 早先用的是「最小宽度 + auto-fit + 1fr」：1fr 表示拉伸填满，
 * 所以最小宽度只在「卡片数 × 最小宽 > 面板宽」时才起作用 ——
 * 组里只有 2~5 张时永远填不满，四档看起来完全一样。
 * 改成固定列数后，任何张数下切换都有明确差异。
 */
const SIZE_PRESETS = [
  { key: "s", label: "5 列", cols: 5 },
  { key: "m", label: "4 列", cols: 4 },
  { key: "l", label: "3 列", cols: 3 },
  { key: "xl", label: "2 列", cols: 2 },
] as const;

const SIZE_STORAGE_KEY = "photoanalyzer.dedupCompareSize";

/** 对比视图请求的图片长边像素。 */
const COMPARE_IMAGE_SIZE = 1600;

function loadSizeKey(): string {
  try {
    const saved = window.localStorage.getItem(SIZE_STORAGE_KEY);
    if (saved && SIZE_PRESETS.some((p) => p.key === saved)) return saved;
  } catch {
    // localStorage 不可用（隐私模式等）就退回默认
  }
  return "m";
}

/**
 * 组内大图网格 —— 挑片时一眼看全组所有候选。
 *
 * 现有的 ImagePreview 是「顺序翻看」（方向键一张张切），适合看单张细节；
 * 这里补的是「并排总览」：一屏看到组内全部照片，直接勾选要删的。
 *
 * 键盘：
 * - 方向键移动焦点，Enter / 空格勾选，Esc 关闭
 * - PageUp / PageDown 切到上一组 / 下一组
 */
export function GroupCompare({
  groups,
  currentGroupId,
  results,
  selectedPaths,
  onToggle,
  onChangeGroup,
  onClose,
}: GroupCompareProps) {
  const [focusIndex, setFocusIndex] = useState(0);
  const [sizeKey, setSizeKey] = useState<string>(loadSizeKey);
  const cardRefs = useRef<(HTMLDivElement | null)[]>([]);

  const sizeIndex = Math.max(0, SIZE_PRESETS.findIndex((p) => p.key === sizeKey));
  const cols = SIZE_PRESETS[sizeIndex].cols;

  const changeSize = (key: string) => {
    setSizeKey(key);
    try {
      window.localStorage.setItem(SIZE_STORAGE_KEY, key);
    } catch {
      // 存不了就算了，不影响本次使用
    }
  };

  const stepSize = (delta: number) => {
    const next = Math.min(SIZE_PRESETS.length - 1, Math.max(0, sizeIndex + delta));
    changeSize(SIZE_PRESETS[next].key);
  };

  const groupIndex = groups.findIndex((g) => g.group_id === currentGroupId);
  const group = groupIndex >= 0 ? groups[groupIndex] : null;
  const hasPrev = groupIndex > 0;
  const hasNext = groupIndex >= 0 && groupIndex < groups.length - 1;

  // 切组时焦点回到第一张
  useEffect(() => {
    setFocusIndex(0);
  }, [currentGroupId]);

  // 键盘移动焦点时把卡片滚进可视区。
  // 网格靠滚动预览，焦点不跟滚的话会跑到屏幕外看不见。
  useEffect(() => {
    const el = cardRefs.current[focusIndex];
    el?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [focusIndex]);

  useEffect(() => {
    if (!group) return;

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
        return;
      }
      // +/- 调整卡片大小
      if (e.key === "+" || e.key === "=") {
        e.preventDefault();
        stepSize(1);
        return;
      }
      if (e.key === "-" || e.key === "_") {
        e.preventDefault();
        stepSize(-1);
        return;
      }
      if (e.key === "PageUp") {
        e.preventDefault();
        if (groupIndex > 0) onChangeGroup(groups[groupIndex - 1].group_id);
        return;
      }
      if (e.key === "PageDown") {
        e.preventDefault();
        if (groupIndex < groups.length - 1) onChangeGroup(groups[groupIndex + 1].group_id);
        return;
      }

      const count = group.items.length;
      if (count === 0) return;

      // 网格是自适应列数，这里按「左右 = 前后一张」处理，
      // 上下按大约一行的跨度移动，够用且不依赖实际列数计算。
      const cols = Math.max(1, Math.round(Math.sqrt(count * 1.6)));
      if (e.key === "ArrowRight") {
        e.preventDefault();
        setFocusIndex((i) => Math.min(count - 1, i + 1));
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        setFocusIndex((i) => Math.max(0, i - 1));
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setFocusIndex((i) => Math.min(count - 1, i + cols));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setFocusIndex((i) => Math.max(0, i - cols));
      } else if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        onToggle(group.items[focusIndex].path);
      }
    };

    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [group, groups, groupIndex, focusIndex, sizeIndex, onToggle, onClose, onChangeGroup]);

  if (!group) return null;

  const selectedCount = group.items.filter((i) => selectedPaths.has(i.path)).length;

  return (
    <div className="group-compare" onClick={onClose}>
      <div className="group-compare__panel" onClick={(e) => e.stopPropagation()}>
        <div className="group-compare__header">
          <div className="group-compare__title">
            <strong>{group.group_id}</strong>
            <span className="group-compare__meta">
              第 {groupIndex + 1} / {groups.length} 组 · {group.items.length} 张 · 已选{" "}
              {selectedCount} 张待删
            </span>
          </div>
          <div className="group-compare__nav">
            <button
              className="btn btn--sm"
              disabled={!hasPrev}
              onClick={() => hasPrev && onChangeGroup(groups[groupIndex - 1].group_id)}
              title="上一组 (PageUp)"
            >
              ← 上一组
            </button>
            <button
              className="btn btn--sm"
              disabled={!hasNext}
              onClick={() => hasNext && onChangeGroup(groups[groupIndex + 1].group_id)}
              title="下一组 (PageDown)"
            >
              下一组 →
            </button>
          </div>
          <div className="group-compare__sizes">
            {SIZE_PRESETS.map((preset) => (
              <button
                key={preset.key}
                className={`btn btn--sm ${preset.key === sizeKey ? "btn--active" : ""}`}
                onClick={() => changeSize(preset.key)}
                title={`每行 ${preset.cols} 张（快捷键 +/-）`}
              >
                {preset.label}
              </button>
            ))}
          </div>
          <div className="group-compare__hint">
            方向键移动 · Enter 勾选 · PgUp/PgDn 换组 · +/- 调大小 · Esc 关闭
          </div>
          <button className="btn btn--sm" onClick={onClose}>
            关闭
          </button>
        </div>

        <div
          className="group-compare__grid"
          style={{
            // 固定列数：档位切换在任何张数下都有明确差异。
            // minmax(0, 1fr) 而不是裸 1fr —— 防止超宽内容把轨道撑破。
            gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`,
          }}
        >
          {group.items.map((item, i) => {
            const selected = selectedPaths.has(item.path);
            const r = results.get(item.path);
            const score = r?.success && r.data ? r.data.score : null;
            const focused = i === focusIndex;

            return (
              <div
                key={item.path}
                ref={(el) => { cardRefs.current[i] = el; }}
                className={[
                  "group-compare__card",
                  selected ? "group-compare__card--selected" : "",
                  focused ? "group-compare__card--focused" : "",
                ]
                  .filter(Boolean)
                  .join(" ")}
                onClick={() => {
                  setFocusIndex(i);
                  onToggle(item.path);
                }}
              >
                <div className="group-compare__image">
                  <CompareThumb
                    itemPath={item.path}
                    thumbnailUrl={item.thumbnail_url}
                    alt={item.file_name}
                  />
                  {score !== null && (
                    <div className={`dedup-item__score ${scoreClass(score)}`}>
                      {score}
                    </div>
                  )}
                  <div className="group-compare__check">
                    <input
                      type="checkbox"
                      checked={selected}
                      onChange={() => onToggle(item.path)}
                      onClick={(e) => e.stopPropagation()}
                    />
                  </div>
                </div>

                <div className="group-compare__info">
                  <div className="group-compare__name">{item.file_name}</div>
                  <div className="group-compare__sub">
                    {(item.file_size / 1024 / 1024).toFixed(1)} MB
                    {item.siblings.length > 0 && ` · 同照片 ${item.siblings.length + 1} 个格式`}
                    {item.similarity > 0 && ` · 相似度 ${(item.similarity * 100).toFixed(0)}%`}
                  </div>
                  {r?.success && r.data && (
                    <div className="group-compare__caption">{r.data.caption}</div>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

/** 缩略图：解析 thumbnail_url，失败时回退到占位符。 */
function CompareThumb({
  itemPath,
  thumbnailUrl,
  alt,
}: {
  itemPath: string;
  thumbnailUrl: string | null;
  alt: string;
}) {
  const [src, setSrc] = useState("");

  useEffect(() => {
    let active = true;
    // thumbnail_url 可能是 null（后端没生成缩略图地址）。
    // 传空串即可：in-process 模式会退回用 itemPath 解析，
    // HTTP 模式解析出空串后走占位符。
    //
    // 请求 1600px 而不是默认的 200px：200px 放到大卡片里是 3.8 倍拉伸，
    // 全是糊的，尺寸档位调再大也没用。1600px 足够判断画质，
    // 单张约 300KB（解码约 9MB），21 张的大组也扛得住。
    resolveThumbnailUrl(thumbnailUrl ?? "", itemPath, COMPARE_IMAGE_SIZE)
      .then((resolved) => {
        if (active) setSrc(resolved);
      })
      .catch(() => {
        if (active) setSrc("");
      });
    return () => {
      active = false;
    };
  }, [thumbnailUrl, itemPath]);

  if (!src) {
    return <div className="group-compare__placeholder">📷</div>;
  }
  return <img src={src} alt={alt} />;
}
