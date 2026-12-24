import { useEffect, useRef, useState } from 'react';
import { fetchColdBackupStatus, runColdBackup, stopColdBackup } from '../../api';
import type { AppSettings, ColdBackupStatus } from '../../types';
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

  const start = async () => {
    setIsBusy(true);
    try {
      setStatus(await runColdBackup());
      toast('冷备开始了', 'success');
    } catch (e) {
      toast(e instanceof Error ? e.message : '开始冷备失败', 'error');
    } finally {
      setIsBusy(false);
    }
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
              <button
                onClick={start}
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
        </ul>
        <p className="text-xs text-slate-400 leading-relaxed">
          这里能改的只是允许目录下面的地方。要换一块盘，得在部署里改允许目录，
          再重装单元——那是命令行的事：
          <code className="mx-1 px-1 rounded bg-slate-100 text-slate-600">sudo sfm-rs migrate-backup /新盘/备份</code>
          （先加 <code className="px-1 rounded bg-slate-100 text-slate-600">--dry-run</code> 看一遍）。
        </p>
      </div>
    </div>
  );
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
