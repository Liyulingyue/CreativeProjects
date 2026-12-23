import { useEffect, useState } from 'react';
import { fetchHealth, type ServiceHealth } from '../../api';
import { Card } from './shared';

/** A number of bytes a person can read. */
function human(bytes: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${bytes} B` : `${value.toFixed(1)} ${units[unit]}`;
}

/** A path, in a box, so it can be picked out from the text around it. */
function PathBox({ path }: { path: string }) {
  return (
    <div className="font-mono text-xs text-slate-700 bg-slate-50 border border-slate-200 rounded-lg px-3 py-2 break-all">
      {path || '（未设置）'}
    </div>
  );
}

function Check({ ok, label, detail }: { ok: boolean; label: string; detail?: string }) {
  return (
    <div className="flex items-center justify-between gap-3 py-1.5">
      <span className="text-sm text-slate-600">{label}</span>
      <span className={`text-xs px-2 py-0.5 rounded-full ${ok ? 'bg-green-50 text-green-700' : 'bg-amber-50 text-amber-700'}`}>
        {ok ? '正常' : detail || '未就绪'}
      </span>
    </div>
  );
}

/**
 * What the service is and where it keeps things.
 *
 * The two paths belong to the deployment, not to the page: they say
 * where the service reads and writes, and a page that could change
 * them would be changing the deployment behind the administrator's
 * back.  So they are shown, read-only, and the way to move them is
 * spelled out rather than offered as a button.
 */
export function InfoSection({
  storagePath,
  dataPath,
}: {
  storagePath: string;
  dataPath: string;
}) {
  const [health, setHealth] = useState<ServiceHealth | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    fetchHealth()
      .then(setHealth)
      .catch(e => setError(e instanceof Error ? e.message : '读取失败'));
  }, []);

  const disk = health?.checks.disk;

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">信息</h2>
        <div className="flex-1 h-px bg-slate-200" />
      </div>

      <Card icon="folder" tone="text-indigo-500" title="存储位置">
        <div className="space-y-4">
          <div>
            <div className="text-sm font-medium text-slate-700 mb-1.5">存储根</div>
            <PathBox path={storagePath} />
            <div className="text-xs text-slate-400 mt-1.5">
              用户的文件、回收站、版本快照都在这里。
            </div>
          </div>
          <div>
            <div className="text-sm font-medium text-slate-700 mb-1.5">管理目录</div>
            <PathBox path={dataPath} />
            <div className="text-xs text-slate-400 mt-1.5">
              数据库、设置、缩略图在这里。它和存储根是分开的，所以文件搬到别的盘时，
              数据库可以留在原地。
            </div>
          </div>
          <div className="text-xs text-slate-500 bg-slate-50 rounded-lg px-3 py-2.5 leading-relaxed">
            这两个位置由部署决定，页面改不了。要搬走用命令：
            <div className="font-mono text-slate-700 mt-1.5 break-all">
              sudo sfm-rs migrate-root --to &lt;新存储根&gt; --manager &lt;新管理目录&gt; --systemd sfm-rs
            </div>
            <div className="mt-1.5">
              它会先检查目标、停服务、搬文件并逐个校验哈希，然后改配置和单元；出错就还原。
            </div>
          </div>
        </div>
      </Card>

      <Card icon="database" tone="text-blue-500" title="磁盘">
        {disk ? (
          <div className="space-y-2">
            <div className="flex items-center justify-between text-sm">
              <span className="text-slate-600">存储根所在的磁盘</span>
              <span className="text-slate-500">
                {human(disk.used)} / {human(disk.total)}
              </span>
            </div>
            <div className="h-2 rounded-full bg-slate-100 overflow-hidden">
              <div
                className={`h-full ${disk.used_pct > 90 ? 'bg-red-500' : disk.used_pct > 75 ? 'bg-amber-500' : 'bg-blue-500'}`}
                style={{ width: `${Math.min(100, Math.max(0, disk.used_pct))}%` }}
              />
            </div>
            <div className="flex items-center justify-between text-xs text-slate-400">
              <span>已用 {disk.used_pct.toFixed(1)}%</span>
              <span>剩余 {human(disk.free)}</span>
            </div>
            {!disk.ok && (
              <div className="text-xs text-amber-700 bg-amber-50 rounded-lg px-3 py-2">{disk.detail}</div>
            )}
          </div>
        ) : (
          <div className="text-sm text-slate-400">{error || '读取中...'}</div>
        )}
      </Card>

      <Card icon="info" tone="text-slate-500" title="运行状态">
        {health ? (
          <div className="divide-y divide-slate-100">
            <Check ok={health.checks.database.ok} label="主数据库" />
            <Check ok={health.checks.search.ok} label="全文索引" />
            <Check ok={health.checks.llm.ok} label="大模型服务" detail={health.checks.llm.detail} />
            <div className="flex items-center justify-between gap-3 py-1.5">
              <span className="text-sm text-slate-600">版本</span>
              <span className="text-xs text-slate-400 font-mono">
                {health.app} {health.version}
              </span>
            </div>
          </div>
        ) : (
          <div className="text-sm text-slate-400">{error || '读取中...'}</div>
        )}
      </Card>
    </div>
  );
}
