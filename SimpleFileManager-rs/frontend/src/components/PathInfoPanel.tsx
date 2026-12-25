import { useEffect, useState } from 'react';
import { fetchBackupStatus, fetchInspect } from '../api';
import type { BackupPathStatus, PathInspection } from '../types';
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
  // The cold backup is asked about separately: it is a comparison
  // with another disk, and it may take a moment for a big folder.
  const [backup, setBackup] = useState<BackupPathStatus | null>(null);

  useEffect(() => {
    let alive = true;
    setInfo(null);
    setError(null);
    fetchInspect(path)
      .then(data => { if (alive) setInfo(data); })
      .catch(e => { if (alive) setError(e instanceof Error ? e.message : '读取失败'); });
    return () => { alive = false; };
  }, [path]);

  useEffect(() => {
    let alive = true;
    setBackup(null);
    fetchBackupStatus(path)
      .then(data => { if (alive) setBackup(data); })
      // A folder that cannot be looked at is not a failure here; the
      // panel above already says what went wrong.
      .catch(() => { if (alive) setBackup(null); });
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

          {backup && (
            <section>
              <h4 className="text-xs font-semibold text-slate-400 uppercase tracking-wider mb-2">冷备</h4>
              {backup.configured ? (
                <div className="space-y-2">
                  <div className="flex items-start gap-2 text-sm text-slate-700">
                    <Icon
                      name={backup.in_scope
                        ? (backup.up_to_date ? 'checkCircle' : 'alert')
                        : 'info'}
                      size={16}
                      className={`flex-shrink-0 mt-0.5 ${
                        !backup.in_scope ? 'text-slate-400'
                          : backup.up_to_date ? 'text-green-600'
                            : 'text-amber-600'
                      }`}
                    />
                    <span>{backupWord(backup)}</span>
                  </div>
                  <div className="space-y-1.5 text-sm">
                    {backup.backed_up && (
                      <Row label="副本位置" value={backup.backup_path || '（在冷备盘上）'} mono />
                    )}
                    {backup.same > 0 && <Row label="一样" value={`${backup.same} 个文件`} />}
                    {backup.changed_since_backup > 0 && (
                      <Row label="备份之后改过" value={`${backup.changed_since_backup} 个文件`} />
                    )}
                    {backup.missing_in_backup > 0 && (
                      <Row
                        label="还没备份"
                        value={`${backup.truncated ? '至少 ' : ''}${backup.missing_in_backup} 个文件`}
                      />
                    )}
                    {backup.only_in_backup > 0 && (
                      <Row label="备份之后删了" value={`${backup.only_in_backup} 个文件（那边还留着）`} />
                    )}
                    {backup.truncated && (
                      <Row label="说明" value="文件太多，只比了一部分" />
                    )}
                    {backup.last_success_at && (
                      <Row label="上次冷备" value={backup.last_success_at} />
                    )}
                    {backup.last_run_at && !backup.last_success_at && (
                      <Row label="上次冷备" value={`${backup.last_run_at}（没成功）`} />
                    )}
                  </div>
                  {backup.last_message && (
                    <p className="text-xs text-slate-400">{backup.last_message}</p>
                  )}
                </div>
              ) : (
                <p className="text-sm text-slate-400">
                  这台机器没有开冷备（或者冷备不备网盘文件），所以这里只有一份。
                  可以在「设置 → 冷备」里打开。
                </p>
              )}
            </section>
          )}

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

/** What the cold backup holds of a place, in words. */
function backupWord(backup: BackupPathStatus): string {
  if (!backup.in_scope) {
    // A directory that is not on the list was never meant to be in
    // the backup; saying it is "missing" would be a lie.
    if (backup.contains.length > 0) {
      return `这个位置不在冷备清单里，但清单上有 ${backup.contains.length} 个目录在里面：${backup.contains.join('、')}。`;
    }
    return '这个位置不在冷备清单里，所以不在冷备盘上——清单管的是哪些目录要备。';
  }
  if (!backup.backed_up) {
    return '冷备盘上还没有这个地方 —— 这里的东西只有一份。';
  }
  if (backup.up_to_date) {
    return '冷备盘上有这个地方，而且和现在一模一样。';
  }
  const parts: string[] = [];
  if (backup.missing_in_backup > 0) {
    parts.push(`${backup.truncated ? '至少 ' : ''}${backup.missing_in_backup} 个文件还没进去`);
  }
  if (backup.changed_since_backup > 0) parts.push(`${backup.changed_since_backup} 个文件备份之后被改过`);
  if (backup.only_in_backup > 0) parts.push(`${backup.only_in_backup} 个文件备份之后被删了（那边还留着）`);
  return `冷备盘上有这个地方，但和现在不完全一样：${parts.join('，')}。`;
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
