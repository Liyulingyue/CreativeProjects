import { useState, useEffect, useCallback, useRef } from 'react';
import { Link } from 'react-router-dom';
import { useEmbeddingProviders } from '../hooks/useEmbeddingProviders';
import { fetchAutoIndexStatus, fetchCurrentUser, fetchIndexSkipped, fetchOcrDocument, fetchOcrStatus, fetchSettings, pauseAutoIndex, recogniseOne, resumeAutoIndex, runAutoIndexNow, startOcr, stopOcr, updateSettings } from '../api';
import { authFetch } from '../auth';
import { useToast } from './ui/Toast';
import { ConfirmDialog, Sheet } from './ui/Dialog';
import { Icon } from './ui/Icon';
import { Toggle } from './ui/Toggle';
import type { AutoIndexStatus } from '../types';
import type { IndexSkipped, OcrDocumentText, OcrStatus } from '../api';

interface IndexedFile {
  id: string;
  file_path: string;
  content_preview: string;
  chunk_count: number;
  total_chunks: number;
  percent: number;
}
interface IndexStats {
  indexed_count: number;
  vector_count: number;
  total_chunks: number;
  semantic_percent: number;
}

/**
 * The backend hands out an ISO timestamp ("2026-10-28T09:20:33"). Spelling
 * that out verbatim put 19 characters of punctuation into a one-line status
 * strip, and on a phone it was most of what pushed the readable part out of
 * view. Show the minute instead; the exact value stays in the title.
 */
function formatScanTime(iso: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/.exec(iso);
  if (!m) return iso;
  return `${m[2]}-${m[3]} ${m[4]}:${m[5]}`;
}



/**
 * Background-work schedule, modelled on Windows Update's active hours: pick a
 * window during which indexing may run, or pause it for a while. Indexing is
 * deferrable, so keeping it out of the hours you are actually using the machine
 * is the cheapest way to reclaim the cores.
 */
function ScheduleControl({ status, onPause, onResume, onChangeHours }: {
  status: AutoIndexStatus;
  onPause: (seconds: number) => void;
  onResume: () => void;
  onChangeHours: (window: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const [start, setStart] = useState('23:00');
  const [end, setEnd] = useState('07:00');

  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', close);
    return () => document.removeEventListener('mousedown', close);
  }, [open]);

  const paused = status.paused_remaining !== 0 || status.paused_indefinitely;
  const scheduled = status.active_hours && status.active_hours !== 'all';

  const label = paused
    ? status.paused_indefinitely ? '索引已暂停' : `索引暂停 · ${Math.ceil(status.paused_remaining / 60)} 分钟后恢复`
    : scheduled
      ? (status.in_active_hours ? '索引时段内' : '索引等待时段')
      : '索引全天运行';

  const tone = paused ? 'bg-amber-50 text-amber-700 hover:bg-amber-100'
    : scheduled && !status.in_active_hours ? 'bg-slate-100 text-slate-500 hover:bg-slate-200'
    : 'bg-slate-100 text-slate-600 hover:bg-slate-200';

  return (
    <div className="relative" ref={ref}>
      <button onClick={() => setOpen(v => !v)}
        title="点击调整索引运行时段，或临时暂停索引"
        className={`flex items-center gap-1.5 px-3 py-2 rounded-lg text-sm font-medium transition-colors ${tone}`}>
        <Icon name="clock" size={15} />
        {label}
        <Icon name="chevronDown" size={12} />
      </button>

      {open && (
        <div className="absolute right-0 top-full mt-1 z-30 bg-white border border-slate-200 rounded-lg shadow-popover p-3 w-[calc(100vw-2rem)] max-w-[268px] space-y-3">
          <div>
            <div className="text-xs font-medium text-slate-500 mb-1.5">暂停索引</div>
            <div className="flex flex-wrap gap-1.5">
              {paused ? (
                <button onClick={() => { onResume(); setOpen(false); }}
                  className="px-2.5 py-2.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700">
                  立即恢复
                </button>
              ) : (
                <>
                  {[300, 1800].map(sec => (
                    <button key={sec} onClick={() => { onPause(sec); setOpen(false); }}
                      className="px-2.5 py-2.5 rounded-lg border border-slate-200 text-xs text-slate-600 hover:border-indigo-300 hover:text-indigo-600">
                      {sec / 60} 分钟后
                    </button>
                  ))}
                  <button onClick={() => { onPause(0); setOpen(false); }}
                    className="px-2.5 py-2.5 rounded-lg border border-slate-200 text-xs text-slate-600 hover:border-indigo-300 hover:text-indigo-600">
                    一直暂停
                  </button>
                </>
              )}
            </div>
          </div>

          <div className="border-t border-slate-100 pt-3">
            <div className="text-xs font-medium text-slate-500 mb-1.5">索引运行时段</div>
            <div className="space-y-1.5">
              <label className="flex items-center gap-2 py-2 text-xs text-slate-600 cursor-pointer">
                <input type="radio" checked={status.active_hours === 'all'}
                  onChange={() => onChangeHours('all')} className="accent-indigo-600" />
                全天都可以索引
              </label>
              <label className="flex items-center gap-2 py-2 text-xs text-slate-600 cursor-pointer">
                <input type="radio" checked={status.active_hours !== 'all'}
                  onChange={() => onChangeHours(`${start}-${end}`)} className="accent-indigo-600" />
                只在指定时段索引
              </label>
              {status.active_hours !== 'all' && (
                <div className="flex flex-wrap items-center gap-1.5 pl-5">
                  <input type="time" value={start}
                    onChange={(e) => { setStart(e.target.value); onChangeHours(`${e.target.value}-${end}`); }}
                    className="px-2 py-2 rounded border border-slate-200 text-base sm:text-xs" />
                  <span className="text-slate-400 text-xs">至</span>
                  <input type="time" value={end}
                    onChange={(e) => { setEnd(e.target.value); onChangeHours(`${start}-${e.target.value}`); }}
                    className="px-2 py-2 rounded border border-slate-200 text-base sm:text-xs" />
                </div>
              )}
              {status.active_hours !== 'all' && !status.in_active_hours && (
                <div className="pl-5 text-[11px] text-slate-400">当前不在时段内，索引会等到时段开始</div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

/**
 * The four counters. Extracted because a phone shows them inside the
 * status sheet while a desktop shows them in the header, and there is
 * no reason for the two copies to drift.
 */
function StatCards({ stats, autoStatus, skippedCount, showSkipped, onToggleSkipped }: {
  stats: IndexStats | null;
  autoStatus: AutoIndexStatus | null;
  skippedCount: number;
  showSkipped: boolean;
  onToggleSkipped: () => void;
}) {
  return (
    <div className="flex flex-wrap gap-2 sm:gap-3 w-full sm:w-auto">
      <div className="flex-1 basis-[calc(50%-0.25rem)] sm:basis-auto bg-indigo-50 rounded-lg px-4 py-2 text-center">
        <div className="text-xl font-bold text-indigo-600">{stats?.indexed_count ?? '-'}</div>
        <div className="text-xs text-slate-500">已索引</div>
      </div>
      <div
        className="flex-1 basis-[calc(50%-0.25rem)] sm:basis-auto bg-indigo-50 rounded-lg px-4 py-2 text-center"
        title={`已向量化 ${stats?.vector_count ?? 0} 块，共 ${stats?.total_chunks ?? 0} 块`}
      >
        <div className="text-xl font-bold text-indigo-600">{stats?.semantic_percent ?? 0}%</div>
        <div className="text-xs text-slate-500">
          语义覆盖 {stats?.vector_count ?? 0}/{stats?.total_chunks ?? 0}
        </div>
      </div>
      {autoStatus && (
        <div className="flex-1 basis-[calc(50%-0.25rem)] sm:basis-auto bg-slate-50 rounded-lg px-4 py-2 text-center">
          <div className="text-xl font-bold text-slate-600">{autoStatus.indexed_files}</div>
          <div className="text-xs text-slate-500">扫描到的文件</div>
        </div>
      )}
      {skippedCount > 0 && (
        <button
          onClick={onToggleSkipped}
          className={`flex-1 basis-[calc(50%-0.25rem)] sm:basis-auto bg-amber-50 rounded-lg px-4 py-2 text-center transition-colors hover:bg-amber-100 ${
            showSkipped ? 'ring-1 ring-amber-300' : ''
          }`}
          title="查看未索引的文件"
        >
          <div className="text-xl font-bold text-amber-600">{skippedCount}</div>
          <div className="text-xs text-amber-700 flex items-center gap-1">
            未索引
            <Icon name={showSkipped ? 'chevronDown' : 'chevronRight'} size={11} />
          </div>
        </button>
      )}
    </div>
  );
}

export function IndexPage() {
  const { toast } = useToast();
  const embProvidersApi = useEmbeddingProviders();
  const [stats, setStats] = useState<IndexStats | null>(null);
  const [files, setFiles] = useState<IndexedFile[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [autoStatus, setAutoStatus] = useState<AutoIndexStatus | null>(null);
  const [isScanning, setIsScanning] = useState(false);
  const [confirmDeleteFile, setConfirmDeleteFile] = useState<string | null>(null);
  // Emptying the index and dropping a file out of it are the
  // administrator's business -- the backend says so, and a button
  // that always fails is worse than no button.
  const [isAdmin, setIsAdmin] = useState(false);
  const [skipped, setSkipped] = useState<IndexSkipped | null>(null);
  const [ocr, setOcr] = useState<OcrStatus | null>(null);
  const [ocrDoc, setOcrDoc] = useState<OcrDocumentText | null>(null);
  const [ocrDocBusy, setOcrDocBusy] = useState(false);
  // Whether the OCR pass also reads the photos, not only the scanned
  // PDFs. It lives here rather than in the settings page because this
  // is the only place the recognition is actually started.
  const [ocrImages, setOcrImages] = useState(false);
  const skippedCount = skipped
    ? skipped.unsupported.length + skipped.failed.length + skipped.oversized.length
    : 0;

  useEffect(() => {
    fetchCurrentUser().then(u => setIsAdmin(!!u.is_admin)).catch(() => setIsAdmin(false));
    fetchSettings().then(s => setOcrImages(!!s.ocr_images)).catch(() => {});
  }, []);
  const [showSkipped, setShowSkipped] = useState(false);
  const [showStatusSheet, setShowStatusSheet] = useState(false);
  const [showOcrSheet, setShowOcrSheet] = useState(false);

  const handlePause = async (seconds: number) => {
    try { await pauseAutoIndex(seconds); await loadAutoStatus(); }
    catch (e) { toast('暂停失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error'); }
  };
  const handleResume = async () => {
    try { await resumeAutoIndex(); await loadAutoStatus(); }
    catch (e) { toast('恢复失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error'); }
  };

  const loadAutoStatus = useCallback(async () => {
    try { setAutoStatus(await fetchAutoIndexStatus()); } catch (e) { console.error('Failed:', e); }
  }, []);

  // Skip counts are populated by a scan, so refresh them alongside the scan
  // status rather than only on first mount.
  const loadSkipped = useCallback(async () => {
    try { setSkipped(await fetchIndexSkipped()); } catch { /* non-fatal */ }
  }, []);

  const loadOcr = useCallback(async () => {
    try { setOcr(await fetchOcrStatus()); } catch { /* non-fatal */ }
  }, []);

  const loadIndex = async () => {
    setIsLoading(true);
    try {
      const [statsRes, filesRes] = await Promise.all([authFetch('/api/rag/status'), authFetch('/api/rag/files')]);
      if (statsRes.ok) setStats(await statsRes.json());
      if (filesRes.ok) setFiles((await filesRes.json()).files || []);
    } catch (e) { console.error('Failed:', e); } finally { setIsLoading(false); }
  };

  useEffect(() => {
    loadIndex(); loadAutoStatus(); loadSkipped(); loadOcr();
    // The 10s tick refreshes the dashboard counts and the per-file progress
    // list as well, so the user sees vectorisation progress update in place
    // rather than waiting for the next mount or manual scan. Without this the
    // "已向量化 X/Y" widget stays frozen at whatever value it had on first
    // load, even though the indexer is actively producing vectors.
    const timer = setInterval(() => { loadIndex(); loadAutoStatus(); loadSkipped(); loadOcr(); }, 10000);
    return () => clearInterval(timer);
  }, [loadAutoStatus, loadOcr, loadSkipped]);

  const handleScanNow = async () => {
    setIsScanning(true);
    try {
      // The scan runs in the background now, so this returns immediately:
      // polling is what actually reports progress.
      await runAutoIndexNow();
      toast('扫描已开始，后台运行', 'success');
      await loadAutoStatus();
      await loadSkipped();
    }
    catch { toast('扫描失败', 'error'); } finally { setIsScanning(false); }
  };

  const handleLookAtOcr = async (path: string) => {
    setOcrDocBusy(true);
    try {
      setOcrDoc(await fetchOcrDocument(path));
    } catch {
      setOcrDoc(null);
    } finally {
      setOcrDocBusy(false);
    }
  };

  const handleStartOcr = async () => {
    try {
      await startOcr();
      toast('已开始识别扫描件', 'success');
      await loadOcr();
    } catch (e) {
      toast('开始识别失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error');
    }
  };

  // The photos setting is saved the moment it is flipped: it belongs
  // to the recognition that is about to start, not to a form that is
  // filled in elsewhere.
  const handleToggleOcrImages = async () => {
    const next = !ocrImages;
    setOcrImages(next);
    try {
      await updateSettings({ ocr_images: next });
    } catch (e) {
      setOcrImages(!next);
      toast('保存失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error');
    }
  };

  const handleRecogniseOne = async (path: string) => {
    try {
      const result = await recogniseOne(path);
      if (result.success) {
        toast('认完了，正在重新索引', 'success');
      } else {
        toast('认不了：' + (result.error || '未知错误'), 'error');
      }
      await loadOcr();
      await loadSkipped();
    } catch (e) {
      toast('识别失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error');
    }
  };

  const handleStopOcr = async () => {
    try {
      await stopOcr();
      toast('已停止识别', 'success');
      await loadOcr();
    } catch (e) {
      toast('停止失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error');
    }
  };

  const handleDeleteFile = async (filePath: string) => {
    try {
      await authFetch(`/api/rag/files/${encodeURIComponent(filePath)}`, { method: 'DELETE' });
      setFiles(prev => prev.filter(f => f.file_path !== filePath));
      if (stats) setStats({ ...stats, indexed_count: Math.max(0, stats.indexed_count - 1), vector_count: Math.max(0, stats.vector_count - 1) });
      toast('已删除索引', 'success');
    } catch { toast('删除失败', 'error'); } finally { setConfirmDeleteFile(null); }
  };

  return (
    <div className="flex flex-col h-full bg-slate-50">
      {/* Header */}
      <div className="bg-white border-b border-slate-200 px-4 sm:px-6 py-3 flex items-center justify-between flex-wrap gap-2 flex-shrink-0">
        <div className="hidden md:flex md:flex-nowrap md:gap-3">
          <StatCards
            stats={stats}
            autoStatus={autoStatus}
            skippedCount={skippedCount}
            showSkipped={showSkipped}
            onToggleSkipped={() => setShowSkipped(v => !v)}
          />
        </div>
        <div className="hidden md:flex md:gap-2 md:items-center">
          {autoStatus && (
            <div className="flex items-center gap-2 min-w-0 flex-none">
              <span className="text-xs text-slate-500 truncate flex-1 min-w-0" title="自动索引开关在「设置」页">
                自动索引{autoStatus.enabled ? ` · 每 ${autoStatus.interval}s${autoStatus.last_scan_time ? ` · 上次 ${formatScanTime(autoStatus.last_scan_time)}` : ''}${autoStatus.pending_changes > 0 ? ` · ${autoStatus.pending_changes} 待处理` : ''}` : '（已关闭）'}
                {autoStatus.yielded_for_interaction && (
                  <span className="ml-1 text-indigo-500" title="检测到你正在使用对话或搜索，索引已暂停让出算力，闲置后自动继续">
                    · 已为交互让路
                  </span>
                )}
                {autoStatus.watcher?.watching && (
                  <span
                    className={`ml-1 ${autoStatus.watcher.degraded ? 'text-amber-600' : 'text-emerald-600'}`}
                    title={`内核实时监听 ${autoStatus.watcher.filesystem}，${autoStatus.watcher.directories} 个目录；文件变化即时入索引`}
                  >
                    · 实时监听
                  </span>
                )}
              </span>
              {skipped && skipped.partial_vector && skipped.partial_vector.length > 0 && (
                <span className="text-xs text-indigo-600 truncate" title={skipped.partial_vector.map(p => `${p.path} ${p.done}/${p.total}`).join('\n')}>
                  · 正在嵌入 {skipped.partial_vector.length} 个文件
                </span>
              )}
            </div>
          )}
          {autoStatus && autoStatus.enabled && (
            <ScheduleControl
              status={autoStatus}
              onPause={handlePause}
              onResume={handleResume}
              onChangeHours={(w) => {
                updateSettings({ index_active_hours: w }).then(() => loadAutoStatus()).catch(
                  (e) => toast('保存失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error'));
              }}
            />
          )}
          <button onClick={handleScanNow} disabled={isScanning}
            className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-indigo-600 text-white text-sm font-medium hover:bg-indigo-700 disabled:opacity-50 transition-colors">
            <Icon name="zap" size={15} />{isScanning ? '扫描中...' : '立即扫描'}
          </button>
          {ocr && (
            <button onClick={() => setShowOcrSheet(true)}
              className={`flex items-center gap-1.5 px-3 py-2 rounded-lg text-sm font-medium transition-colors ${
                ocr.running ? 'bg-sky-100 text-sky-700 hover:bg-sky-200' : 'bg-sky-50 text-sky-700 hover:bg-sky-100'
              }`}>
              <Icon name={ocr.running ? 'stop' : 'fileText'} size={15} />
              {ocr.running ? `识别中 ${ocr.pages_done}/${ocr.pages}` : ocr.waiting > 0 ? `待识别 ${ocr.waiting}` : '扫描件识别'}
            </button>
          )}
          <div className="flex gap-2">
            <button onClick={loadIndex}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-slate-100 text-slate-600 text-sm font-medium hover:bg-slate-200 transition-colors"
              title="刷新">
              <Icon name="refresh" size={15} />刷新
            </button>
          </div>
        </div>

        {/* Phone header. The full one above is four rows of counters and
            controls, which on a 390x844 screen is a quarter of the
            viewport before a single indexed file is visible. What stays
            here is the primary action and the auto-index switch — the
            two things that change what the page is doing — and the
            counters move into a sheet one tap away. */}
        <div className="md:hidden w-full space-y-2">
          <div className="flex items-center gap-2">
            <button onClick={handleScanNow} disabled={isScanning}
              className="flex items-center gap-1.5 px-3 py-2 rounded-lg bg-indigo-600 text-white text-sm font-medium hover:bg-indigo-700 disabled:opacity-50 transition-colors flex-shrink-0">
              <Icon name="zap" size={15} />{isScanning ? '扫描中...' : '立即扫描'}
            </button>
            {ocr && (
              <button onClick={() => setShowOcrSheet(true)}
                className="flex items-center gap-1.5 px-2.5 py-2 rounded-lg bg-sky-50 text-sky-700 text-sm font-medium hover:bg-sky-100 transition-colors flex-shrink-0">
                <Icon name={ocr.running ? 'stop' : 'fileText'} size={15} />
                {ocr.running ? '识别中' : '识别'}
              </button>
            )}
            <button
              onClick={() => setShowStatusSheet(true)}
              className="flex-1 min-w-0 flex items-center justify-between gap-2 px-3 py-2 rounded-lg bg-slate-100 text-slate-700 text-sm font-medium hover:bg-slate-200 transition-colors"
            >
              <span className="truncate">
                {stats?.indexed_count ?? '-'} 文件 · 语义 {stats?.semantic_percent ?? 0}%
              </span>
              <Icon name="chevronDown" size={14} className="flex-shrink-0 text-slate-400" />
            </button>
          </div>
          {autoStatus && (
            <div className="flex items-center gap-2 min-w-0">
              <span className="text-xs text-slate-500 truncate flex-1 min-w-0" title="自动索引开关在「设置」页">
                自动索引{autoStatus.enabled ? ` · 每 ${autoStatus.interval}s${autoStatus.last_scan_time ? ` · 上次 ${formatScanTime(autoStatus.last_scan_time)}` : ''}${autoStatus.pending_changes > 0 ? ` · ${autoStatus.pending_changes} 待处理` : ''}` : '（已关闭）'}
                {autoStatus.watcher?.watching && (
                  <span
                    className={`ml-1 ${autoStatus.watcher.degraded ? 'text-amber-600' : 'text-emerald-600'}`}
                    title={`内核实时监听 ${autoStatus.watcher.filesystem}，${autoStatus.watcher.directories} 个目录`}
                  >
                    · 实时监听
                  </span>
                )}
              </span>
            </div>
          )}
        </div>
      </div>

      {/* Without an embedding service the indexer still reads the files
          and builds the keyword index, but nothing becomes a vector:
          the semantic counters would sit at zero forever without a
          word of explanation. */}
      {!embProvidersApi.isLoading && embProvidersApi.providers.length === 0 && (
        <div className="flex-shrink-0 flex items-center gap-2 flex-wrap px-4 sm:px-6 py-2 bg-amber-50 border-b border-amber-200 text-xs text-amber-800">
          <Icon name="alert" size={14} className="text-amber-600" />
          <span>没有向量服务：索引只会建立关键词索引，不会生成向量。</span>
          <Link to="/settings" className="font-medium text-amber-900 underline hover:no-underline">去添加</Link>
        </div>
      )}

      {/* The counters and the secondary controls, one tap away. A sheet
          rather than a centred dialog: on a phone it rises from the
          bottom edge and leaves the page visible above it. */}
      <Sheet open={showStatusSheet} title="索引状态" onClose={() => setShowStatusSheet(false)}>
        <StatCards
          stats={stats}
          autoStatus={autoStatus}
          skippedCount={skippedCount}
          showSkipped={showSkipped}
          onToggleSkipped={() => { setShowSkipped(v => !v); setShowStatusSheet(false); }}
        />
        {autoStatus && autoStatus.enabled && (
          <div className="mt-4 pt-4 border-t border-slate-100">
            <div className="text-xs text-slate-500 mb-2">索引运行时段</div>
            <ScheduleControl
              status={autoStatus}
              onPause={handlePause}
              onResume={handleResume}
              onChangeHours={(w) => {
                updateSettings({ index_active_hours: w }).then(() => loadAutoStatus()).catch(
                  (e) => toast('保存失败: ' + (e instanceof Error ? e.message : '未知错误'), 'error'));
              }}
            />
          </div>
        )}
        <div className="mt-4 pt-4 border-t border-slate-100 flex gap-2">
          <button onClick={loadIndex}
            className="flex-1 items-center justify-center gap-1.5 px-3 py-2.5 rounded-lg bg-slate-100 text-slate-700 text-sm font-medium hover:bg-slate-200 transition-colors">
            <Icon name="refresh" size={15} />刷新
          </button>
        </div>
      </Sheet>

      <Sheet open={showOcrSheet} title="扫描件识别" onClose={() => setShowOcrSheet(false)}>
        <div className="space-y-3">
        {ocr && (
          <div className="bg-white rounded-lg border border-sky-200 mb-4 overflow-hidden">
            <div className="px-4 py-3 border-b border-sky-100 bg-sky-50/60 flex items-center justify-between gap-3">
              <div>
                <div className="text-sm font-medium text-slate-700">扫描件识别</div>
                <div className="text-xs text-slate-500 mt-0.5">
                  扫描件里的字要一个一个认出来。认完的文件就能搜到，助手也能读。
                </div>
              </div>
              {isAdmin && (
                <button
                  onClick={ocr.running ? handleStopOcr : handleStartOcr}
                  className="flex-shrink-0 items-center gap-1.5 px-3 py-1.5 rounded-lg bg-sky-50 text-sky-700 text-xs font-medium hover:bg-sky-100 transition-colors">
                  <Icon name={ocr.running ? 'stop' : 'play'} size={13} />
                  {ocr.running ? '停止' : '开始识别'}
                </button>
              )}
            </div>
            {isAdmin && (
              <div className="px-4 py-3 border-b border-sky-100 bg-white">
                <Toggle
                  checked={ocrImages}
                  onChange={handleToggleOcrImages}
                  label="照片也认"
                  hint="打开后，手机拍的会议纪要、收据也一起认；关掉就只认扫描件 PDF。"
                />
              </div>
            )}
            <div className="px-4 py-3 text-xs text-slate-600 space-y-1.5">
              {!ocr.engine_ready && (
                <div className="text-amber-600">
                  还没有配置 OCR 服务，扫描件认不了。
                  {isAdmin && (
                    // OCR has no entry on the settings page yet: it is
                    // read from the environment only. Say the one thing
                    // that actually works rather than sending people to
                    // a form that does not exist.
                    <>需要部署的人在服务端设置 <span className="font-mono">OCR_BASE_URL</span> 后重启服务。</>
                  )}
                </div>
              )}
              {ocr.running && (
                <div>
                  正在认：{ocr.current ? ocr.current.split('/').pop() : '（排队中）'}
                  <span className="text-slate-400">（{ocr.pages_done}/{ocr.pages} 页）</span>
                </div>
              )}
              {ocr.waiting > 0 && (
                <div>
                  等着认的文件：{ocr.waiting} 个
                  <span className="text-slate-400">（在上面的「未索引的文件」里）</span>
                </div>
              )}
              {ocr.documents_known > 0 && !ocr.running && (
                <div className="text-slate-400">已经认过 {ocr.documents_known} 个文件</div>
              )}
              {ocr.recognised.length > 0 && (
                <div className="pt-1.5 border-t border-slate-100">
                  <div className="text-slate-500 mb-1">认过的（最多列 20 个）</div>
                  <div className="max-h-40 overflow-y-auto divide-y divide-slate-50">
                    {ocr.recognised.map(d => (
                      <div key={d.path} className="py-1 flex items-center gap-2">
                        <span className="text-slate-600 truncate flex-1" title={d.path}>
                          {d.path.split('/').pop()}
                        </span>
                        <span className="flex-shrink-0 text-slate-400">
                          {d.status === 'done'
                            ? `${d.pages} 页 ${d.chars} 字`
                            : d.status === 'poor' ? '字太少'
                            : d.status === 'empty' ? '没认出字'
                            : '没认成'}
                        </span>
                        <button
                          onClick={() => handleLookAtOcr(d.path)}
                          className="flex-shrink-0 px-2 py-0.5 rounded bg-slate-50 text-slate-600 text-xs hover:bg-slate-100 transition-colors">
                          看看
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              )}
              {ocrDoc && (
                <div className="pt-1.5 border-t border-slate-100">
                  <div className="text-slate-500 mb-1 flex items-center gap-2">
                    <span className="truncate">{ocrDoc.path.split('/').pop()}</span>
                    <button
                      onClick={() => setOcrDoc(null)}
                      className="flex-shrink-0 px-2 py-0.5 rounded bg-slate-50 text-slate-500 text-xs hover:bg-slate-100 transition-colors">
                      收起
                    </button>
                  </div>
                  {ocrDocBusy ? (
                    <div className="text-slate-400">正在取…</div>
                  ) : ocrDoc.text ? (
                    <pre className="max-h-56 overflow-y-auto whitespace-pre-wrap break-words rounded bg-slate-50 p-2 text-slate-700 text-xs leading-relaxed">
                      {ocrDoc.text}
                    </pre>
                  ) : (
                    <div className="text-slate-400">
                      {ocrDoc.status === 'poor' ? '认出来的字太少，没往索引里放。'
                        : ocrDoc.status === 'empty' ? '这一份没认出字来。'
                        : ocrDoc.status === 'failed' ? '没认成。'
                        : '还没认过。'}
                    </div>
                  )}
                </div>
              )}
              {ocr.waiting_paths.length > 0 && (
                <div className="pt-1.5 border-t border-slate-100">
                  <div className="text-slate-500 mb-1">等着认的（最多列 20 个）</div>
                  <div className="max-h-40 overflow-y-auto divide-y divide-slate-50">
                    {ocr.waiting_paths.map(p => (
                      <div key={p} className="py-1 flex items-center gap-2">
                        <span className="text-slate-600 truncate flex-1" title={p}>
                          {p.split('/').pop()}
                        </span>
                        {isAdmin && (
                          <button
                            onClick={() => handleRecogniseOne(p)}
                            className="flex-shrink-0 px-2 py-0.5 rounded bg-sky-50 text-sky-700 text-xs hover:bg-sky-100 transition-colors">
                            认这一个
                          </button>
                        )}
                      </div>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </div>
        )}

        </div>
      </Sheet>

      <div className="flex-1 overflow-y-auto p-6">
        {showSkipped && skipped && (
          <div className="bg-white rounded-lg border border-amber-200 mb-4 overflow-hidden">
            <div className="px-4 py-3 border-b border-amber-100 bg-amber-50/60">
              <div className="text-sm font-medium text-slate-700">未索引的文件</div>
              <div className="text-xs text-slate-500 mt-0.5">
                这些文件已正常保存在存储中，但内容无法进入检索，因此搜索时不会命中。
              </div>
            </div>

            {skipped.unsupported.length > 0 && (
              <div className="border-b border-slate-100">
                <div className="px-4 py-2 text-xs font-medium text-slate-500 bg-slate-50">
                  格式不支持（{skipped.unsupported.length}）
                </div>
                <div className="max-h-48 overflow-y-auto divide-y divide-slate-50">
                  {skipped.unsupported.map(f => (
                    <div key={f.path} className="px-4 py-1.5 flex items-center gap-2 text-xs">
                      <code className="text-slate-400 font-mono flex-shrink-0">{f.ext || '无扩展名'}</code>
                      <span className="text-slate-600 truncate">{f.path}</span>
                    </div>
                  ))}
                </div>
              </div>
            )}


            {skipped.oversized.length > 0 && (
              <div className="border-t border-slate-100">
                <div className="px-4 py-2 text-xs font-medium text-slate-500 bg-slate-50">
                  超过大小限制（{skipped.oversized.length}）
                </div>
                <div className="max-h-48 overflow-y-auto divide-y divide-slate-50">
                  {skipped.oversized.map(f => (
                    <div key={f.path} className="px-4 py-1.5 flex items-center gap-2 text-xs">
                      <span className="text-slate-400 flex-shrink-0">{f.size}</span>
                      <span className="text-slate-600 truncate">{f.path}</span>
                    </div>
                  ))}
                </div>
              </div>
            )}

            {skipped.failed.length > 0 && (
              <div>
                <div className="px-4 py-2 text-xs font-medium text-slate-500 bg-slate-50">
                  解析失败（{skipped.failed.length}）
                </div>
                <div className="max-h-48 overflow-y-auto divide-y divide-slate-50">
                  {skipped.failed.map(f => (
                    <div key={f.path} className="px-4 py-1.5 text-xs">
                      <div className="text-slate-600 truncate">{f.path}</div>
                      <div className="text-amber-600 mt-0.5">{f.reason}</div>
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}

        {isLoading ? (
          <div className="flex items-center justify-center h-full text-slate-400">
            <div className="flex gap-1">
              <span className="w-2 h-2 bg-slate-400 rounded-full animate-bounce" style={{ animationDelay: '0ms' }} />
              <span className="w-2 h-2 bg-slate-400 rounded-full animate-bounce" style={{ animationDelay: '150ms' }} />
              <span className="w-2 h-2 bg-slate-400 rounded-full animate-bounce" style={{ animationDelay: '300ms' }} />
            </div>
          </div>
        ) : files.length === 0 ? (
          <div className="text-center py-16 text-slate-400">
            <Icon name="inbox" size={40} className="mx-auto text-slate-300 mb-3" />
            <div className="text-base">暂无索引文件</div>
            <div className="text-sm mt-1">开启自动索引或点击「立即扫描」</div>
          </div>
        ) : (
          <div className="space-y-3">
            <div className="text-sm text-slate-500">已索引文件 ({files.length})</div>
            <div className="text-xs text-slate-400 -mt-2">
              卡片下方的进度条表示语义向量化的进度。
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
              {files.map(file => (
                <div key={file.id} className="bg-white rounded-lg border border-slate-200 p-4 hover:shadow-card transition-shadow">
                  <div className="flex items-start justify-between gap-3 mb-2">
                    <div className="flex items-center gap-2">
                      <Icon name="file" size={18} className="text-slate-400" />
                      <div className="text-sm font-medium text-slate-700 truncate">{file.file_path.split(/[/\\]/).pop()}</div>
                    </div>
                    {isAdmin && (
                      <button onClick={() => setConfirmDeleteFile(file.file_path)}
                        className="p-1.5 rounded-md text-slate-400 hover:text-red-600 hover:bg-red-50 transition-colors flex-shrink-0">
                        <Icon name="trash" size={15} />
                      </button>
                    )}
                  </div>
                  {/* Vectorisation is incremental, so say plainly which part of
                      this file is embedded and which is still queued. */}
                  <div className="flex items-center gap-2 mb-2">
                    <div className="flex-1 h-1.5 rounded-full bg-slate-100 overflow-hidden">
                      <div
                        className={`h-full rounded-full transition-all ${
                          file.percent >= 100 ? 'bg-green-500' : 'bg-indigo-500'
                        }`}
                        style={{ width: `${file.percent}%` }}
                      />
                    </div>
                    <span className={`text-[11px] tabular-nums flex-shrink-0 ${
                      file.percent >= 100 ? 'text-green-600' : 'text-slate-400'
                    }`}>
                      {file.chunk_count}/{file.total_chunks} 块
                      {file.percent >= 100 ? ' ✓' : ` · ${file.percent}%`}
                    </span>
                  </div>
                  {/* Padding lives on the wrapper, not the clamped text.
                      overflow clips at the padding box, so padding on the
                      clamped element itself let the third line bleed into
                      the bottom padding and sit there sliced in half. */}
                  <div className="bg-slate-50 rounded-md p-2">
                    <div className="text-xs text-slate-500 line-clamp-2">{file.content_preview}</div>
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      {confirmDeleteFile && (
        <ConfirmDialog open={!!confirmDeleteFile} title="删除索引" message={`确定要删除 "${confirmDeleteFile.split(/[/\\]/).pop()}" 的索引吗？`} onConfirm={() => handleDeleteFile(confirmDeleteFile)} onCancel={() => setConfirmDeleteFile(null)} danger />
      )}
    </div>
  );
}
