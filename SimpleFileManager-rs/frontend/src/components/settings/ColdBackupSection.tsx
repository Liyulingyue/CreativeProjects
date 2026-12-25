import { useEffect, useRef, useState } from 'react';
import {
  fetchBackupCoverage,
  fetchColdBackupStatus,
  runColdBackup,
  stopColdBackup,
} from '../../api';
import type { AppSettings, BackupCoverage, ColdBackupStatus } from '../../types';
import { Sheet } from '../ui/Dialog';
import { FolderTree } from '../ui/FolderTree';
import { Icon } from '../ui/Icon';
import { useToast } from '../ui/Toast';
import { Card, Field, Toggle, inputClass } from './shared';

interface Props {
  settings: AppSettings;
  set: (patch: Partial<AppSettings>) => void;
  /** The path as it is saved on the server, so the button can say
   *  that the new one has to be saved first. */
  savedPath: string;
}

/** How long to wait between two looks at the status. */
const POLL_MS = 2000;

export function ColdBackupSection({ settings, set, savedPath }: Props) {
  const { toast } = useToast();
  const [status, setStatus] = useState<ColdBackupStatus | null>(null);
  const [isBusy, setIsBusy] = useState(false);
  // Picking a few folders for one manual run: the list comes from the
  // netdisk itself, and nothing is remembered after the run.
  const [pickerOpen, setPickerOpen] = useState(false);
  const [picked, setPicked] = useState<string[]>([]);
  // The standing list of directories that get backed up, and how each
  // of them is doing over there.
  const [listOpen, setListOpen] = useState(false);
  const [coverage, setCoverage] = useState<BackupCoverage | null>(null);
  const [listPicked, setListPicked] = useState<string[]>([]);
  // The poller is stopped when the page is left, so that a running
  // backup is not watched from a page nobody is looking at.
  const poll = useRef<number | null>(null);

  const refresh = async () => {
    try {
      setStatus(await fetchColdBackupStatus());
    } catch (e) {
      console.error('Failed to read the cold backup status:', e);
    }
  };

  useEffect(() => {
    refresh();
    return () => {
      if (poll.current !== null) window.clearInterval(poll.current);
    };
  }, []);

  // The coverage walks the backup disk, so it is asked for once when
  // the page opens rather than on every change.
  useEffect(() => {
    let alive = true;
    fetchBackupCoverage()
      .then(data => { if (alive) setCoverage(data); })
      .catch(() => { if (alive) setCoverage(null); });
    return () => { alive = false; };
  }, []);

  // While one is running, the page watches it.
  useEffect(() => {
    if (!status?.running) {
      if (poll.current !== null) {
        window.clearInterval(poll.current);
        poll.current = null;
      }
      return;
    }
    if (poll.current === null) {
      poll.current = window.setInterval(() => { refresh(); }, POLL_MS);
    }
    return () => {
      if (poll.current !== null) {
        window.clearInterval(poll.current);
        poll.current = null;
      }
    };
  }, [status?.running]);

  const unsaved = settings.cold_backup_path.trim() !== savedPath.trim();
  const allowed = status?.allowed_root ?? '';

  const start = async (paths?: string[]) => {
    setIsBusy(true);
    try {
      setStatus(await runColdBackup(paths));
      setPickerOpen(false);
      toast(paths && paths.length > 0 ? `开始冷备选中的 ${paths.length} 个目录` : '冷备开始了', 'success');
    } catch (e) {
      toast(e instanceof Error ? e.message : '开始冷备失败', 'error');
    } finally {
      setIsBusy(false);
    }
  };

  const openPicker = () => {
    setPicked([]);
    setPickerOpen(true);
  };

  // Choosing a parent covers what is under it, so the children that
  // were picked before are folded into the parent.
  const togglePicked = (path: string) => {
    setPicked(prev => {
      if (prev.includes(path)) return prev.filter(p => p !== path);
      const kept = prev.filter(p => p !== path && !p.startsWith(`${path}/`));
      return [...kept, path];
    });
  };

  const stop = async () => {
    setIsBusy(true);
    try {
      setStatus(await stopColdBackup());
      toast('正在停下冷备', 'success');
    } catch (e) {
      toast(e instanceof Error ? e.message : '停止冷备失败', 'error');
    } finally {
      setIsBusy(false);
    }
  };

  const report = status?.last_report;

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">冷备</h2>
        <div className="flex-1 h-px bg-slate-200" />
      </div>

      <Card icon="archive" tone="text-indigo-500" title="冷备">
        <div className="space-y-3">
          <Field
            label="冷备目录"
            hint={allowed ? `只能写在这个目录下面：${allowed}` : '这台机器没有允许冷备的目录'}
          >
            <input
              className={inputClass}
              value={settings.cold_backup_path ?? ''}
              placeholder="/srv/sdb/backup"
              disabled={!allowed}
              onChange={e => set({ cold_backup_path: e.target.value })}
            />
          </Field>

          {!allowed && (
            <p className="text-xs text-amber-600">
              这台机器的部署里没有写 SFM_BACKUP_ROOT，服务不许往网盘和数据库以外的地方写东西，
              所以现在做不了冷备。要用的话，在部署的配置文件里写上备份盘的挂载点，再重装单元。
            </p>
          )}

          <Toggle
            checked={settings.cold_backup_enabled}
            onChange={() => set({ cold_backup_enabled: !settings.cold_backup_enabled })}
            label="自动冷备"
            hint="按间隔自己跑一次"
          />

          <div className="space-y-2">
            <div className="text-sm font-medium text-slate-700">备什么</div>
            <Toggle
              checked={settings.cold_backup_data ?? true}
              onChange={() => set({ cold_backup_data: !(settings.cold_backup_data ?? true) })}
              label="网盘文件"
              hint="用户存的东西，包括回收站和旧版本——它们就在网盘目录里面"
            />
            <Toggle
              checked={settings.cold_backup_manager ?? true}
              onChange={() => set({ cold_backup_manager: !(settings.cold_backup_manager ?? true) })}
              label="管理数据"
              hint="账号、设置、索引。只有几兆，但少了它，备回来的网盘没有用户"
            />
            {!(settings.cold_backup_data ?? true) && !(settings.cold_backup_manager ?? true) && (
              <p className="text-xs text-amber-600">
                两样都没选，这一次冷备什么也不做。
              </p>
            )}
          </div>
          <div className="space-y-2">
            <div className="text-sm font-medium text-slate-700">要冷备的目录</div>
            <BackupDirList
              value={settings.cold_backup_include_dirs ?? []}
              onChange={dirs => set({ cold_backup_include_dirs: dirs })}
              coverage={coverage}
              open={listOpen}
              onOpenChange={setListOpen}
              picked={listPicked}
              onPickedChange={setListPicked}
            />
            <p className="text-xs text-slate-400">
              {(settings.cold_backup_include_dirs ?? []).length === 0 ? (
                <>留空就是<strong className="text-slate-600">整个网盘都冷备</strong>。填了以后只备这些目录——
                  一百多 G 的电影没人想要第二份，用一条清单就能把它留在外面。</>
              ) : (
                <>只备清单上的 {settings.cold_backup_include_dirs.length} 个目录，其余的不复制。
                  手动冷备时挑的目录这一次有效，但不改这份清单。</>
              )}
            </p>
            {(settings.cold_backup_include_dirs ?? []).length > 0 && (
              <label className="flex items-start gap-2 cursor-pointer">
                <input
                  type="checkbox"
                  checked={settings.cold_backup_include_service_dirs ?? true}
                  onChange={() => set({
                    cold_backup_include_service_dirs: !(settings.cold_backup_include_service_dirs ?? true),
                  })}
                  className="mt-0.5 w-4 h-4 rounded border-slate-300 text-indigo-600 focus:ring-indigo-400"
                />
                <span className="text-xs">
                  <span className="font-medium text-slate-700">回收站和旧版本跟着备</span>
                  <span className="text-slate-400"> · 它们是出错之后回头路，所以默认跟着；
                    但回收站里放着删掉的东西，也可能很大。</span>
                </span>
              </label>
            )}
          </div>
          <Field label="间隔天数" hint="0 = 只在有人点「立即冷备」的时候才做">
            <input
              type="number"
              min={0}
              className={inputClass}
              value={settings.cold_backup_interval_days ?? 0}
              onChange={e => set({ cold_backup_interval_days: Math.max(0, Number(e.target.value)) })}
            />
          </Field>

          {unsaved && (
            <p className="text-xs text-amber-600">
              改了目录以后，旧目录里的东西不会被自动删掉——新的那份是从零开始的，
              旧的那份要你自己确认之后删。想把旧的那份搬过去，用命令行的
              <code className="mx-1 px-1 rounded bg-slate-100 text-slate-600">sfm-rs migrate-backup</code>
              （要 root）。
            </p>
          )}

          <div className="pt-2 border-t border-slate-100 flex items-center justify-between gap-3">
            <div className="text-xs text-slate-400">
              {unsaved
                ? '冷备目录改了要先按上面的「保存设置」。'
                : status?.running
                  ? '正在做。'
                  : '只复制改过的文件，别的都不动。'}
            </div>
            <div className="flex items-center gap-2">
              {status?.running ? (
                <button
                  onClick={stop}
                  disabled={isBusy}
                  className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 disabled:opacity-40 transition-colors"
                >
                  停止
                </button>
              ) : null}
              {!status?.running && (
                <button
                  onClick={openPicker}
                  disabled={
                    isBusy || !status?.configured || unsaved
                    || !(settings.cold_backup_data ?? true)
                  }
                  title={!(settings.cold_backup_data ?? true) ? '没选「网盘文件」时不能只挑文件夹' : undefined}
                  className="px-3 py-1.5 rounded-lg bg-white border border-slate-200 text-slate-600 text-xs font-medium hover:bg-slate-50 disabled:opacity-40 transition-colors"
                >
                  选择文件夹…
                </button>
              )}
              <button
                onClick={() => start()}
                disabled={
                  isBusy || !status?.configured || unsaved
                  || (!(settings.cold_backup_data ?? true) && !(settings.cold_backup_manager ?? true))
                }
                className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
              >
                {status?.running ? '正在做...' : '立即冷备'}
              </button>
            </div>
          </div>
        </div>
      </Card>

      <Card icon="clock" tone="text-slate-400" title="上次冷备">
        {!status ? (
          <p className="text-sm text-slate-400">读不到状态。</p>
        ) : !status.last_run_at ? (
          <p className="text-sm text-slate-400">还没有做过冷备。</p>
        ) : (
          <div className="space-y-2 text-sm">
            <div className="flex items-center justify-between gap-3">
              <span className="text-slate-500">时间</span>
              <span className="text-slate-700">
                {status.last_run_at}
                {status.last_ok === false ? '（没成功）' : ''}
              </span>
            </div>
            {report && (
              <>
                <div className="flex items-center justify-between gap-3">
                  <span className="text-slate-500">复制</span>
                  <span className="text-slate-700">
                    {report.copied} 个文件（{formatBytes(report.copied_bytes)}）
                  </span>
                </div>
                <div className="flex items-center justify-between gap-3">
                  <span className="text-slate-500">没动</span>
                  <span className="text-slate-700">{report.skipped} 个文件</span>
                </div>
                <div className="flex items-center justify-between gap-3">
                  <span className="text-slate-500">删掉</span>
                  <span className="text-slate-700">{report.deleted} 个（源里没有了，目标里还留着）</span>
                </div>
                {report.scope && (
                  <div className="flex items-center justify-between gap-3">
                    <span className="text-slate-500">范围</span>
                    <span className="text-slate-700">
                      {report.scope === 'full' ? '整个网盘'
                        : report.scope === 'listed' ? `清单上的 ${report.scope_dirs} 个目录`
                          : `这次手动挑的 ${report.scope_dirs} 个目录`}
                    </span>
                  </div>
                )}
              </>
            )}
            {status.last_message && (
              <p className={`text-xs ${status.last_ok === false ? 'text-red-600' : 'text-slate-400'}`}>
                {status.last_message}
              </p>
            )}
            {status.running && status.current && (
              <p className="text-xs text-indigo-600 truncate">正在处理：{status.current}</p>
            )}
          </div>
        )}
      </Card>

      <div className="rounded-lg border border-slate-200 bg-white p-5 space-y-2">
        <h3 className="text-sm font-semibold text-slate-700">冷备是什么</h3>
        <p className="text-xs text-slate-500 leading-relaxed">
          冷备是网盘在另一块盘上的一份同样的东西，隔一段时间做一次，
          这样那块盘坏掉的时候，什么都还在。
        </p>
        <ul className="text-xs text-slate-500 leading-relaxed list-disc pl-4 space-y-1">
          <li>网盘文件：用户存的东西，包括回收站和旧版本——它们就在网盘目录里面，跟着一起走。</li>
          <li>管理数据：账号、设置、索引这些。数据库不是直接拷的，是用 SQLite 自己的备份接口拍一张快照，拷出来的库一定是好的。</li>
          <li>上面两样可以分开备：只想备文件的时候，几兆的管理数据也可以不备。</li>
          <li>只复制改过的文件：大小和时间都对得上的文件不动，所以第二次冷备很快。</li>
          <li>源里删掉的文件，目标里也会删掉——两边始终一样。删的范围只限这两个目录里面，源没读完的时候一个都不删。</li>
          <li>手动冷备时可以只挑几个文件夹：挑中的目录照常镜像，没挑的目录在冷备盘上一动也不动；只备一部分不会让自动冷备以为「刚备过」。</li>
          <li>「要冷备的目录」清单是长期的那一份：填了以后自动冷备和「立即冷备」都只备清单上的目录，其余的不复制。</li>
        </ul>
        <p className="text-xs text-slate-400 leading-relaxed">
          这里能改的只是允许目录下面的地方。要换一块盘，得在部署里改允许目录，
          再重装单元——那是命令行的事：
          <code className="mx-1 px-1 rounded bg-slate-100 text-slate-600">sudo sfm-rs migrate-backup /新盘/备份</code>
          （先加 <code className="px-1 rounded bg-slate-100 text-slate-600">--dry-run</code> 看一遍）。
        </p>
      </div>

      <Sheet open={pickerOpen} title="选要冷备的文件夹" onClose={() => setPickerOpen(false)} size="lg">
        <div className="space-y-3">
          <p className="text-xs text-slate-500 leading-relaxed">
            挑中的文件夹这次会被镜像到冷备盘；没挑的地方在冷备盘上一动也不动。
            挑一个上级目录就包含它下面所有东西。
          </p>
          <div className="border border-slate-200 rounded-lg overflow-hidden">
            <div className="max-h-72 overflow-y-auto">
              <FolderTree multiple selected={picked} onToggle={togglePicked} />
            </div>
          </div>
          <p className="text-[11px] text-slate-400">
            点箭头展开，点名字勾选；勾上一个上级目录就包含它下面所有东西。
          </p>
          {picked.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {picked.map(path => (
                <span
                  key={path}
                  className="inline-flex items-center gap-1 pl-2 pr-1 py-1 rounded-full bg-indigo-50 text-indigo-700 text-xs"
                >
                  <Icon name="folder" size={12} />
                  <span className="max-w-[16rem] truncate" title={path}>{path}</span>
                  <button
                    type="button"
                    onClick={() => togglePicked(path)}
                    title="去掉这个目录"
                    className="p-0.5 rounded-full hover:bg-indigo-100 text-indigo-400 hover:text-indigo-700 transition-colors"
                  >
                    <Icon name="x" size={12} />
                  </button>
                </span>
              ))}
            </div>
          )}
          <div className="flex items-center justify-between gap-3 pt-1">
            <div className="text-xs text-slate-400">不选的话，直接点「立即冷备」就是整个网盘。</div>
            <div className="flex items-center gap-2">
              <button
                onClick={() => setPickerOpen(false)}
                className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors"
              >
                取消
              </button>
              <button
                onClick={() => start(picked)}
                disabled={isBusy || picked.length === 0 || !status?.configured || unsaved}
                className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
              >
                {isBusy ? '正在开始...' : `冷备选中的 ${picked.length} 个目录`}
              </button>
            </div>
          </div>
        </div>
      </Sheet>
    </div>
  );
}

/**
 * The directories the cold backup copies.
 *
 * The list is the scope: leave it empty and the whole netdisk is
 * copied; fill it in and only these directories are.  Each one shows
 * how it is doing over there, so a directory that was never backed
 * up says so instead of looking like a failure.
 */
function BackupDirList({
  value,
  onChange,
  coverage,
  open,
  onOpenChange,
  picked,
  onPickedChange,
}: {
  value: string[];
  onChange: (next: string[]) => void;
  coverage: BackupCoverage | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  picked: string[];
  onPickedChange: (next: string[]) => void;
}) {
  // What the server says about each directory of the list.
  const statusOf = (path: string) =>
    coverage?.dirs.find(dir => dir.path.replace(/^\//, '') === path);

  // The tree speaks in the netdisk's own paths ("/健康档案"), but the
  // list is kept relative to the storage root ("健康档案") -- that is
  // the form the server takes, and the form a person reads.
  const relative = (path: string) => path.replace(/^\/+/, '').replace(/\/+$/, '');

  const toggle = (path: string) => {
    onChange(value.includes(path) ? value.filter(p => p !== path) : [...value, path]);
  };

  const togglePicked = (path: string) => {
    const rel = relative(path);
    onPickedChange(
      picked.includes(rel)
        ? picked.filter(p => p !== rel)
        : [...picked.filter(p => p !== rel && !p.startsWith(`${rel}/`)), rel],
    );
  };

  return (
    <div>
      {value.length > 0 && (
        <div className="flex flex-wrap gap-1.5 mb-2">
          {value.map(path => {
            const st = statusOf(path);
            return (
              <span
                key={path}
                className="inline-flex items-center gap-1 pl-2 pr-1 py-1 rounded-full bg-indigo-50 text-indigo-700 text-xs"
              >
                <Icon name="folder" size={12} />
                <span className="max-w-[16rem] truncate" title={path}>{path}</span>
                {st && (
                  <span
                    title={dirStatusWord(st)}
                    className={`w-1.5 h-1.5 rounded-full flex-shrink-0 ${
                      !st.exists ? 'bg-slate-300'
                        : st.up_to_date ? 'bg-green-500'
                          : st.backed_up ? 'bg-amber-500'
                            : 'bg-red-500'
                    }`}
                  />
                )}
                <button
                  type="button"
                  onClick={() => toggle(path)}
                  title="去掉这个目录"
                  className="p-0.5 rounded-full hover:bg-indigo-100 text-indigo-400 hover:text-indigo-700 transition-colors"
                >
                  <Icon name="x" size={12} />
                </button>
              </span>
            );
          })}
        </div>
      )}

      <button
        type="button"
        onClick={() => { onOpenChange(!open); onPickedChange([]); }}
        className="flex items-center gap-1.5 px-3 py-2 rounded-lg border border-slate-200 bg-white text-sm text-slate-600 hover:bg-slate-50 hover:border-slate-300 transition-colors"
      >
        <Icon name="folderOpen" size={14} />
        挑目录
        <Icon name="chevronDown" size={12} className={open ? 'rotate-180 transition-transform' : 'transition-transform'} />
      </button>

      {open && (
        <div className="mt-2 border border-slate-200 rounded-lg bg-white">
          <div className="max-h-64 overflow-y-auto">
            <FolderTree
              multiple
              selected={picked}
              onToggle={togglePicked}
              existing={value.map(p => `/${p}`)}
            />
          </div>
          <div className="flex items-center justify-between gap-2 px-3 py-2 border-t border-slate-100">
            <span className="text-[11px] text-slate-400">
              点箭头展开，点名字勾上；勾上以后按下面的「加入清单」才算数。
            </span>
            <div className="flex items-center gap-2">
              <button
                onClick={() => onOpenChange(false)}
                className="px-2.5 py-1 rounded-lg text-xs text-slate-600 hover:bg-slate-100 transition-colors"
              >
                取消
              </button>
              <button
                onClick={() => {
                  const next = [...value];
                  for (const path of picked) {
                    const rel = relative(path);
                    if (rel && !next.includes(rel)) next.push(rel);
                  }
                  onChange(next);
                  onPickedChange([]);
                  onOpenChange(false);
                }}
                disabled={picked.length === 0}
                className="px-2.5 py-1 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
              >
                加入清单
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

/** How one directory of the list is doing, in words. */
function dirStatusWord(st: {
  exists: boolean;
  backed_up: boolean;
  up_to_date: boolean;
  missing_in_backup: number;
  changed_since_backup: number;
  truncated: boolean;
}): string {
  if (!st.exists) return '这个目录已经不在网盘里了';
  if (!st.backed_up) {
    return st.missing_in_backup > 0
      ? `冷备盘上还没有它（这里有 ${st.missing_in_backup} 个文件）`
      : '冷备盘上还没有它';
  }
  if (st.up_to_date) return '冷备盘上有它，而且和现在一模一样';
  const parts: string[] = [];
  if (st.missing_in_backup > 0) parts.push(`${st.missing_in_backup} 个文件还没进去`);
  if (st.changed_since_backup > 0) parts.push(`${st.changed_since_backup} 个文件备份之后被改过`);
  return `冷备盘上有它，但和现在不完全一样：${parts.join('，')}`;
}

/** How big a number of bytes is, in words. */
function formatBytes(bytes: number): string {
  if (!bytes) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i += 1;
  }
  return `${value.toFixed(1)} ${units[i]}`;
}
