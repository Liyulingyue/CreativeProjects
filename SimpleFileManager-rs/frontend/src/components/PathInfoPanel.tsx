import { useEffect, useState } from 'react';
import { fetchInspect } from '../api';
import type { PathInspection } from '../types';
import { Icon } from './ui/Icon';
import { Sheet } from './ui/Dialog';

/**
 * What the service knows about a path.
 *
 * Two things are asked of a folder and neither of them can be seen
 * from the outside: will the index read it, and who else may look at
 * it.  A folder that is kept out of the index looks exactly like a
 * folder whose files cannot be read; a folder that a key cannot see
 * looks exactly like one that is simply empty.
 */
export function PathInfoPanel({ path, onClose }: { path: string; onClose: () => void }) {
  const [info, setInfo] = useState<PathInspection | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    setInfo(null);
    setError(null);
    fetchInspect(path)
      .then(data => { if (alive) setInfo(data); })
      .catch(e => { if (alive) setError(e instanceof Error ? e.message : '读取失败'); });
    return () => { alive = false; };
  }, [path]);

  return (
    <Sheet open title="信息" onClose={onClose} size="lg">
      {error && (
        <p className="text-sm text-red-600">{error}</p>
      )}
      {!info && !error && (
        <p className="text-sm text-slate-400">读取中...</p>
      )}
      {info && (
        <div className="space-y-5">
          <section>
            <h4 className="text-xs font-semibold text-slate-400 uppercase tracking-wider mb-2">基本</h4>
            <div className="space-y-1.5 text-sm">
              <Row label="名称" value={info.name} />
              <Row label="位置" value={info.path} mono />
              <Row label="类型" value={info.is_dir ? '文件夹' : (info.extension ? `${info.extension} 文件` : '文件')} />
              {!info.is_dir && <Row label="大小" value={formatBytes(info.size)} />}
              <Row label="修改" value={info.modified} />
            </div>
          </section>

          <section>
            <h4 className="text-xs font-semibold text-slate-400 uppercase tracking-wider mb-2">索引</h4>
            <div className="space-y-2">
              {info.index.will_index ? (
                <div className="flex items-start gap-2 text-sm text-slate-700">
                  <Icon name="checkCircle" size={16} className="text-green-600 flex-shrink-0 mt-0.5" />
                  <span>会被索引：搜索能按内容找到这里面的文件。</span>
                </div>
              ) : (
                <div className="flex items-start gap-2 text-sm text-amber-700">
                  <Icon name="alert" size={16} className="text-amber-600 flex-shrink-0 mt-0.5" />
                  <span>
                    {info.index.excluded_by
                      ? `不会索引：这个目录在「不索引的目录」里（${info.index.excluded_by}）。文件照常能浏览、能下载、能按名字找到，只是内容不进搜索索引。`
                      : !info.index.supported_type
                        ? '不会索引：这种文件的内容读不出来（只有文本和文档会进索引）。'
                        : '不会索引。'}
                  </span>
                </div>
              )}
              {info.index.indexed_files > 0 && (
                <Row label="已在索引里" value={`${info.index.indexed_files} 个文件`} />
              )}
              {!info.is_dir && info.index.indexed && (
                <Row label="状态" value="已经在索引里" />
              )}
            </div>
          </section>

          <section>
            <h4 className="text-xs font-semibold text-slate-400 uppercase tracking-wider mb-2">权限</h4>
            <div className="space-y-2">
              <div className="flex items-start gap-2 text-sm text-slate-700">
                <Icon name="eye" size={16} className="text-slate-400 flex-shrink-0 mt-0.5" />
                <span>
                  你在这里：{modeWord(info.access.your_mode)}
                  {info.access.your_rule ? `（规则：${info.access.your_rule}）` : ''}
                  {info.access.your_source === 'default' ? '（没有规则说你不能，默认就是全部可见）' : ''}
                </span>
              </div>
            </div>
          </section>

          {info.access.keys.length > 0 && (
            <section>
              <h4 className="text-xs font-semibold text-slate-400 uppercase tracking-wider mb-2">API Key</h4>
              <div className="space-y-1.5">
                {info.access.keys.map(key => (
                  <div key={key.id} className="flex items-center justify-between gap-3 text-sm py-1.5 px-3 bg-slate-50 rounded-lg">
                    <div className="min-w-0">
                      <div className="text-slate-700 truncate">
                        {key.name || key.prefix}
                        <span className="text-slate-400 text-xs ml-2">({key.owner})</span>
                      </div>
                      {key.rule && (
                        <div className="text-xs text-slate-400 truncate">规则：{key.rule}</div>
                      )}
                    </div>
                    <span className={`flex-shrink-0 text-xs px-2 py-0.5 rounded-md ${
                      key.mode === 'write' ? 'bg-green-50 text-green-700'
                        : key.mode === 'read' ? 'bg-amber-50 text-amber-700'
                          : 'bg-slate-200 text-slate-600'
                    }`}>
                      {modeWord(key.mode)}
                    </span>
                  </div>
                ))}
              </div>
            </section>
          )}

          {info.access.users.length > 0 && (
            <section>
              <h4 className="text-xs font-semibold text-slate-400 uppercase tracking-wider mb-2">用户</h4>
              <div className="space-y-1.5">
                {info.access.users.map(u => (
                  <div key={u.id} className="flex items-center justify-between gap-3 text-sm py-1.5 px-3 bg-slate-50 rounded-lg">
                    <div className="min-w-0">
                      <div className="text-slate-700 truncate">{u.username}</div>
                      {u.rule && (
                        <div className="text-xs text-slate-400 truncate">限制：{u.rule}</div>
                      )}
                    </div>
                    <span className={`flex-shrink-0 text-xs px-2 py-0.5 rounded-md ${
                      u.mode === 'write' ? 'bg-green-50 text-green-700'
                        : u.mode === 'read' ? 'bg-amber-50 text-amber-700'
                          : 'bg-slate-200 text-slate-600'
                    }`}>
                      {modeWord(u.mode)}
                    </span>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>
      )}
    </Sheet>
  );
}

function Row({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <span className="text-slate-400 flex-shrink-0">{label}</span>
      <span className={`text-slate-700 truncate ${mono ? 'font-mono text-xs' : ''}`}>{value}</span>
    </div>
  );
}

/** A permission, in words. */
function modeWord(mode: string): string {
  if (mode === 'write') return '可读可写';
  if (mode === 'read') return '只读';
  return '看不见';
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
