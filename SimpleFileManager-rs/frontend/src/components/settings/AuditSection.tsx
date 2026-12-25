import { useCallback, useEffect, useState } from 'react';
import { deleteAuditBefore, fetchAudit, type AuditEntry } from '../../api';
import { useToast } from '../ui/Toast';
import { Card, inputClass } from './shared';

/** A time, said the way a person would say it. */
function when(at: number): string {
  if (!at) return '';
  const d = new Date(at * 1000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

/** What an action name means in words. */
const ACTION_WORDS: Record<string, string> = {
  'auth.login': '登录',
  'auth.login_failed': '登录失败',
  'auth.logout': '登出',
  'auth.password_changed': '改了密码',
  'token.created': '签发了密钥',
  'token.renamed': '给密钥改了名',
  'token.rotated': '给密钥换了新密钥',
  'token.hidden': '把密钥改成单次可见',
  'token.revoked': '吊销了密钥',
  'token.rule_set': '改了可见范围',
  'token.rule_deleted': '删了规则',
  'token.default_changed': '改了默认可见范围',
  'token.sandbox_changed': '改了沙箱开关',
  'token.permanent_delete_set': '改了密钥能否永久删除',
  'settings.updated': '改了设置',
  'file.created': '新建了文件夹',
  'file.moved': '移动了文件',
  'file.copied': '复制了文件',
  'file.deleted': '删除了文件',
  'file.restored': '取回了文件',
  'file.purged': '彻底销毁了文件',
  'trash.emptied': '清空了回收站',
  'trash.purged_expired': '清掉了过期的东西',
  'user.created': '新建了用户',
  'user.deleted': '删了用户',
  'user.password_changed': '改了用户密码',
  'user.restricted': '限制了用户',
  'user.unrestricted': '解除了限制',
  'user.disabled': '停用了用户',
  'user.enabled': '启用了用户',
  'share.created': '建了共享链接',
  'share.revoked': '收了共享链接',
  'index.run': '跑了索引',
  'index.cleared': '清了索引',
  'sandbox.command': '在沙箱里执行了命令',
};

function actionWord(action: string): string {
  return ACTION_WORDS[action] ?? action;
}

/**
 * What was done, and by whom.
 *
 * The other logs say what is there; this one says what happened.  It
 * is the record the person in charge of the netdisk has to answer
 * with: who deleted this file, who was given which key, who changed
 * which rule.
 */
export function AuditSection() {
  const { toast } = useToast();
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [total, setTotal] = useState(0);
  const [actor, setActor] = useState('');
  const [action, setAction] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  // The day before which the log may be thrown away.
  const [before, setBefore] = useState(() => {
    const d = new Date();
    d.setDate(d.getDate() - 30);
    return d.toISOString().slice(0, 10);
  });
  const [pruning, setPruning] = useState(false);

  const load = useCallback(() => {
    setLoading(true);
    fetchAudit({
      limit: 200,
      actor: actor.trim() || undefined,
      action: action.trim() || undefined,
    })
      .then(body => {
        setEntries(body.entries ?? []);
        setTotal(body.total ?? 0);
        setError(null);
      })
      .catch(e => setError(e instanceof Error ? e.message : '读取失败'))
      .finally(() => setLoading(false));
  }, [actor, action]);

  useEffect(() => { load(); }, [load]);

  // Throwing the log away is the administrator's own hand, so it asks
  // first, and says what it is about to do.
  const prune = async () => {
    if (!window.confirm(`把 ${before} 之前的记录都删掉？删了就找不回来了。`)) return;
    setPruning(true);
    try {
      const body = await deleteAuditBefore(before);
      toast(`删掉了 ${body.removed} 条`, 'success');
      await load();
    } catch (e) {
      toast(e instanceof Error ? e.message : '删除失败', 'error');
    } finally { setPruning(false); }
  };

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">审计</h2>
        <div className="flex-1 h-px bg-slate-200" />
      </div>

      <Card icon="clock" tone="text-slate-500" title="做过的事">
        <div className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <input
              className={`${inputClass} max-w-[10rem]`}
              placeholder="按人过滤"
              value={actor}
              onChange={e => setActor(e.target.value)}
            />
            <input
              className={`${inputClass} max-w-[10rem]`}
              placeholder="按动作过滤"
              value={action}
              onChange={e => setAction(e.target.value)}
            />
            <button
              onClick={load}
              className="px-3 py-2 rounded-lg text-sm text-slate-600 bg-slate-100 hover:bg-slate-200"
            >
              刷新
            </button>
            <span className="text-xs text-slate-400">
              共 {total} 条，现在显示 {entries.length} 条
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2 border-t border-slate-100 pt-3">
            <span className="text-xs text-slate-500">删掉这之前的：</span>
            <input
              type="date"
              className="px-2.5 py-1.5 rounded-lg border border-slate-200 bg-slate-50 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-400/30"
              value={before}
              onChange={e => setBefore(e.target.value)}
            />
            <button
              onClick={prune}
              disabled={pruning || !before}
              className="px-3 py-1.5 rounded-lg text-xs text-red-600 bg-red-50 hover:bg-red-100 disabled:opacity-40 transition-colors"
            >
              {pruning ? '删除中...' : '删除旧记录'}
            </button>
            <span className="text-xs text-slate-400">
              记录是留底的，不能一直攒着；删除这件事本身也会记下来。
            </span>
          </div>

          {error && (
            <div className="text-xs text-red-700 bg-red-50 rounded-lg px-3 py-2">{error}</div>
          )}

          {entries.length === 0 && !loading && (
            <div className="text-sm text-slate-400">还没有记录。</div>
          )}

          <div className="divide-y divide-slate-100">
            {entries.map(entry => (
              <div key={entry.id} className="py-2">
                <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1">
                  <span className="text-xs text-slate-400 font-mono">{when(entry.at)}</span>
                  <span className="text-sm text-slate-700">{entry.actor}</span>
                  <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500">
                    {entry.actor_kind === 'key' ? 'key' : '人'}
                  </span>
                  <span className="text-sm text-slate-700">{actionWord(entry.action)}</span>
                  {entry.target && (
                    <span className="text-xs font-mono text-slate-500 break-all">{entry.target}</span>
                  )}
                </div>
                {entry.detail && (
                  <div className="text-xs text-slate-400 mt-0.5 break-all">{entry.detail}</div>
                )}
              </div>
            ))}
          </div>
        </div>
      </Card>
    </div>
  );
}
