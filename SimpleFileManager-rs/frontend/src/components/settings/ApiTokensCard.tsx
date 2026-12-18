import { useCallback, useEffect, useState } from 'react';
import { createApiToken, listApiTokens, revokeApiToken, type ApiTokenInfo } from '../../api';
import { copyToClipboard } from '../../clipboard';
import { useToast } from '../ui/Toast';
import { Card, inputClass } from './shared';

const SCOPES: { id: string; label: string; hint: string }[] = [
  { id: 'read', label: '读', hint: '看文件、搜索、下载' },
  { id: 'write', label: '写', hint: '上传、改名、删除（包含读）' },
  { id: 'admin', label: '管理员', hint: '全部权限，只有管理员能签发' },
];

const EXPIRY_OPTIONS = [
  { days: 30, label: '30 天' },
  { days: 90, label: '90 天' },
  { days: 365, label: '一年' },
  { days: 0, label: '永不过期' },
];

function formatDate(seconds: number): string {
  if (!seconds) return '永不过期';
  const d = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function scopeLabel(scope: string): string {
  return SCOPES.find(s => s.id === scope)?.label ?? scope;
}

export function ApiTokensCard({ isAdmin }: { isAdmin: boolean }) {
  const { toast } = useToast();
  const [tokens, setTokens] = useState<ApiTokenInfo[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [showCreate, setShowCreate] = useState(false);
  const [name, setName] = useState('');
  const [scopes, setScopes] = useState<string[]>(['read']);
  const [expiresDays, setExpiresDays] = useState(90);
  const [busy, setBusy] = useState(false);
  // The plaintext exists only in this one response. It is shown here,
  // once, and never asked for again. The id is kept alongside it so
  // that revoking that token takes the secret off the screen too --
  // there is no point showing a token that no longer works.
  const [fresh, setFresh] = useState<{ id: string; token: string } | null>(null);

  const refresh = useCallback(async () => {
    try {
      setTokens(await listApiTokens());
    } catch (e) {
      toast(e instanceof Error ? e.message : '读取 API Token 列表失败', 'error');
    } finally {
      setIsLoading(false);
    }
  }, [toast]);

  useEffect(() => { refresh(); }, [refresh]);

  const toggleScope = (id: string) => {
    setScopes(prev => prev.includes(id) ? prev.filter(s => s !== id) : [...prev, id]);
  };

  const handleCreate = async () => {
    if (scopes.length === 0) {
      toast('至少选一个权限', 'error');
      return;
    }
    setBusy(true);
    try {
      const created = await createApiToken({ name: name.trim(), scopes, expires_days: expiresDays });
      setFresh({ id: created.id, token: created.token });
      setName('');
      setScopes(['read']);
      setShowCreate(false);
      await refresh();
    } catch (e) {
      toast(e instanceof Error ? e.message : '创建失败', 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleRevoke = async (token: ApiTokenInfo) => {
    if (!window.confirm(`吊销「${token.name}」?用它的脚本会立刻失去访问权限。`)) return;
    try {
      await revokeApiToken(token.id);
      setFresh(prev => (prev && prev.id === token.id ? null : prev));
      toast('已吊销', 'success');
      await refresh();
    } catch (e) {
      toast(e instanceof Error ? e.message : '吊销失败', 'error');
    }
  };

  const now = Math.floor(Date.now() / 1000);

  return (
    <Card icon="key" tone="text-indigo-500" title="API Token（给脚本用）">
      <div className="space-y-3">
        <p className="text-xs text-slate-400">
          脚本、命令行、定时任务用这个代替账号密码：拿到「地址 + token」就能调接口，
          权限由下面的勾选决定。完整说明见 <span className="font-mono">docs/api-tokens.md</span>。
        </p>

        {fresh && (
          <div className="rounded-lg border border-amber-200 bg-amber-50 p-3">
            <div className="text-xs font-medium text-amber-800 mb-2">
              这是唯一一次显示完整 token —— 关闭后无法再查看，请现在复制走。
            </div>
            <div className="flex items-center gap-2">
              <code className="flex-1 min-w-0 text-xs font-mono bg-white border border-amber-200 rounded px-2 py-1.5 break-all select-all">
                {fresh.token}
              </code>
              <button
                onClick={async () => {
                  const ok = await copyToClipboard(fresh.token);
                  toast(ok ? '已复制' : '复制失败，请手动选中复制', ok ? 'success' : 'error');
                }}
                className="flex-shrink-0 px-2.5 py-1.5 rounded-lg bg-amber-600 text-white text-xs font-medium hover:bg-amber-700 transition-colors"
              >
                复制
              </button>
              <button
                onClick={() => setFresh(null)}
                className="flex-shrink-0 px-2.5 py-1.5 rounded-lg bg-white text-amber-700 text-xs font-medium border border-amber-200 hover:bg-amber-100 transition-colors"
              >
                我存好了
              </button>
            </div>
          </div>
        )}

        {isLoading ? (
          <div className="text-xs text-slate-400">加载中...</div>
        ) : tokens.length === 0 ? (
          <div className="text-xs text-slate-400 px-1">还没有 token。给脚本用的话，在这里签发一个。</div>
        ) : (
          <div className="space-y-2">
            {tokens.map(token => {
              const expired = token.expires_at !== 0 && token.expires_at < now;
              return (
                <div key={token.id} className="rounded-lg border border-slate-200 bg-white p-3 flex items-start gap-3">
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="font-medium text-sm text-slate-800 truncate">{token.name}</span>
                      {token.scopes.map(scope => (
                        <span
                          key={scope}
                          className={`text-[10px] px-1.5 py-0.5 rounded font-medium ${
                            scope === 'admin'
                              ? 'bg-red-100 text-red-700'
                              : scope === 'write'
                                ? 'bg-amber-100 text-amber-700'
                                : 'bg-slate-100 text-slate-600'
                          }`}
                        >
                          {scopeLabel(scope)}
                        </span>
                      ))}
                      {expired && (
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-200 text-slate-500 font-medium">已过期</span>
                      )}
                    </div>
                    <div className="text-[11px] text-slate-400 font-mono truncate mt-0.5">{token.prefix}…</div>
                    <div className="text-[11px] text-slate-400 mt-0.5">
                      创建于 {formatDate(token.created_at)} · 过期于 {formatDate(token.expires_at)}
                      {token.last_used_at ? ` · 最近使用 ${formatDate(token.last_used_at)}` : ' · 还没用过'}
                    </div>
                  </div>
                  <button
                    onClick={() => handleRevoke(token)}
                    className="flex-shrink-0 px-2 py-1 rounded text-xs text-red-500 hover:bg-red-50 transition-colors"
                  >
                    吊销
                  </button>
                </div>
              );
            })}
          </div>
        )}

        {showCreate ? (
          <div className="rounded-lg border border-dashed border-slate-300 bg-slate-50/50 p-3 space-y-3">
            <div>
              <label className="block text-[11px] font-medium text-slate-500 mb-1">名称</label>
              <input
                className={inputClass}
                placeholder="如 备份脚本"
                value={name}
                onChange={e => setName(e.target.value)}
                autoFocus
              />
            </div>
            <div>
              <div className="text-[11px] font-medium text-slate-500 mb-1.5">权限</div>
              <div className="space-y-1.5">
                {SCOPES.filter(s => s.id !== 'admin' || isAdmin).map(scope => (
                  <label key={scope.id} className="flex items-start gap-2 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={scopes.includes(scope.id)}
                      onChange={() => toggleScope(scope.id)}
                      className="mt-0.5 w-4 h-4 rounded border-slate-300 text-indigo-600 focus:ring-indigo-400"
                    />
                    <span className="text-xs">
                      <span className="font-medium text-slate-700">{scope.label}</span>
                      <span className="text-slate-400"> · {scope.hint}</span>
                    </span>
                  </label>
                ))}
              </div>
            </div>
            <div>
              <div className="text-[11px] font-medium text-slate-500 mb-1.5">有效期</div>
              <div className="flex flex-wrap gap-1.5">
                {EXPIRY_OPTIONS.map(option => (
                  <button
                    key={option.days}
                    onClick={() => setExpiresDays(option.days)}
                    className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                      expiresDays === option.days
                        ? 'bg-indigo-600 text-white'
                        : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                    }`}
                  >
                    {option.label}
                  </button>
                ))}
              </div>
            </div>
            <div className="flex items-center gap-2">
              <button
                onClick={handleCreate}
                disabled={busy}
                className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
              >
                {busy ? '创建中...' : '创建 token'}
              </button>
              <button
                onClick={() => setShowCreate(false)}
                className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors"
              >
                取消
              </button>
            </div>
          </div>
        ) : (
          <button
            onClick={() => setShowCreate(true)}
            className="w-full flex items-center justify-center gap-1.5 px-3 py-2 rounded-lg border border-dashed border-slate-300 text-sm text-slate-500 hover:border-indigo-300 hover:text-indigo-600 transition-colors"
          >
            签发新 token
          </button>
        )}
      </div>
    </Card>
  );
}
