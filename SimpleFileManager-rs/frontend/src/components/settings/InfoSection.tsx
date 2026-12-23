import { useEffect, useState } from 'react';
import {
  fetchHealth,
  fetchMissingIndex,
  clearMissingIndex,
  type ServiceHealth,
  type StorageInfo,
} from '../../api';
import { useToast } from '../ui/Toast';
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

/** Whether the storage root is on the disk it should be. */
function StorageStatus({ storage }: { storage: StorageInfo | null }) {
  if (!storage) {
    return <div className="text-sm text-slate-400">读取中...</div>;
  }
  const ready = storage.status === 'ready';
  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between text-sm">
        <span className="text-slate-600">存储根所在的盘</span>
        <span className={`text-xs px-2 py-0.5 rounded-full ${
          ready ? 'bg-green-50 text-green-700' : 'bg-amber-50 text-amber-700'
        }`}>
          {ready ? '在' : '没在'}
        </span>
      </div>
      {!ready && (
        <div className="text-xs text-amber-700 bg-amber-50 rounded-lg px-3 py-2">
          {storage.detail}。文件还在盘上，没有丢；插回去就会自己好。
        </div>
      )}
      <div className="flex items-center justify-between text-sm">
        <span className="text-slate-600">文件系统</span>
        <span className="text-xs text-slate-500 font-mono">{storage.filesystem || '未知'}</span>
      </div>
      <div className="flex items-center justify-between text-sm">
        <span className="text-slate-600">区分大小写</span>
        <span className="text-xs text-slate-500">
          {storage.case_insensitive ? '不区分（Windows 常见的盘）' : '区分'}
        </span>
      </div>
      <div className="flex items-center justify-between text-sm">
        <span className="text-slate-600">Unix 权限</span>
        <span className="text-xs text-slate-500">
          {storage.keeps_permissions ? '保留' : '不保留（挂载参数决定谁能写）'}
        </span>
      </div>
    </div>
  );
}

/**
 * The index rows whose files are not there.
 *
 * They are not thrown away on their own: a file that comes back
 * should be found again.  The administrator says when they are gone
 * for good.
 */
function MissingIndex({
  entries,
  onCleared,
  onToast,
}: {
  entries: { path: string; last_seen: number }[];
  onCleared: () => void;
  onToast: (message: string, kind: 'success' | 'error') => void;
}) {
  const [busy, setBusy] = useState(false);
  if (entries.length === 0) {
    return <div className="text-sm text-slate-400">没有。索引里的每一条都还指着一个在的文件。</div>;
  }
  return (
    <div className="space-y-3">
      <div className="text-xs text-slate-500">
        有 {entries.length} 条索引指向的文件现在不在了。文件可能真的被删了，也可能只是盘没插上；
        这些条目没有自动删掉，等着人来看一眼。
      </div>
      <div className="max-h-40 overflow-auto divide-y divide-slate-100 rounded-lg border border-slate-200">
        {entries.slice(0, 50).map(entry => (
          <div key={entry.path} className="px-3 py-1.5 text-xs font-mono text-slate-600 break-all">
            {entry.path}
          </div>
        ))}
      </div>
      <button
        onClick={async () => {
          if (!window.confirm(`把这 ${entries.length} 条索引条目删掉？文件回来的话会重新索引。`)) return;
          setBusy(true);
          try {
            const body = await clearMissingIndex();
            onToast(`清掉了 ${body.removed} 条`, 'success');
            onCleared();
          } catch (e) {
            onToast(e instanceof Error ? e.message : '清理失败', 'error');
          } finally { setBusy(false); }
        }}
        disabled={busy}
        className="px-3 py-1.5 rounded-lg text-xs text-amber-700 bg-amber-50 hover:bg-amber-100 disabled:opacity-40 transition-colors"
      >
        {busy ? '清理中...' : '这些文件确实没了，清掉这些条目'}
      </button>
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
  const { toast } = useToast();
  const [health, setHealth] = useState<ServiceHealth | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [storage, setStorage] = useState<StorageInfo | null>(null);
  const [missing, setMissing] = useState<{ path: string; last_seen: number }[]>([]);

  useEffect(() => {
    fetchHealth()
      .then(setHealth)
      .catch(e => setError(e instanceof Error ? e.message : '读取失败'));
  }, []);

  useEffect(() => {
    const load = () => {
      import('../../api')
        .then(m => m.fetchStorageStatus())
        .then(body => setStorage(body.storage))
        .catch(() => {});
      fetchMissingIndex()
        .then(body => setMissing(body.entries ?? []))
        .catch(() => {});
    };
    load();
    const timer = setInterval(load, 20000);
    return () => clearInterval(timer);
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
        <StorageStatus storage={storage} />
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

      <Card icon="alert" tone="text-amber-500" title="索引里指向丢失文件的条目">
        <MissingIndex entries={missing} onCleared={() => {
          fetchMissingIndex().then(body => setMissing(body.entries ?? [])).catch(() => {});
        }} onToast={(m, kind) => toast(m, kind)} />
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
