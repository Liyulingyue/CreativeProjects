import { useCallback, useEffect, useState } from 'react';
import {
  createApiToken,
  deleteTokenAclRule,
  fetchTokenAcl,
  listApiTokens,
  revokeApiToken,
  setTokenAclDefault,
  setTokenAclRule,
  setTokenSandbox,
  type ApiTokenInfo,
  type TokenAcl,
  type TokenRule,
} from '../../api';
import { copyToClipboard } from '../../clipboard';
import { useToast } from '../ui/Toast';
import { Card, inputClass } from './shared';

const SCOPES: { id: string; label: string; hint: string }[] = [
  { id: 'read', label: '读', hint: '看文件、搜索、下载' },
  { id: 'write', label: '写', hint: '上传、改名、删除（包含读）' },
  { id: 'admin', label: '管理员', hint: '对 key 无效：一把 key 拿不到管理员身份' },
];

const EXPIRY_OPTIONS = [
  { days: 30, label: '30 天' },
  { days: 90, label: '90 天' },
  { days: 365, label: '一年' },
  { days: 0, label: '永不过期' },
];

const MODES: { id: string; label: string; hint: string }[] = [
  { id: 'none', label: '不可见', hint: '连目录都列不出来' },
  { id: 'read', label: '只读', hint: '能看，不能改' },
  { id: 'write', label: '可读写', hint: '和平时一样' },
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

function modeLabel(mode: string): string {
  return MODES.find(m => m.id === mode)?.label ?? mode;
}

/** One rule, with a way to take it away. */
function RuleRow({ rule, onDelete }: { rule: TokenRule; onDelete: () => void }) {
  return (
    <div className="flex items-center gap-2 text-xs bg-slate-50 border border-slate-200 rounded px-2 py-1.5">
      <code className="font-mono text-slate-700 truncate flex-1 min-w-0">{rule.path || '/'}</code>
      <span className="text-[10px] px-1.5 py-0.5 rounded bg-white border border-slate-200 text-slate-600 flex-shrink-0">
        {modeLabel(rule.mode)}
      </span>
      <button
        onClick={onDelete}
        className="flex-shrink-0 text-[11px] text-red-500 hover:text-red-700 transition-colors"
      >
        删掉
      </button>
    </div>
  );
}

/**
 * The view of one key: what it may see and what it may change.
 *
 * A key is a delegation of the account it belongs to, and a delegation
 * can be narrower than the account.  So the key has a default -- all of
 * the netdisk, or nothing of it -- and a list of rules that say
 * otherwise.
 *
 * A rule can be about this key alone, or about every key.  The second
 * kind is how a folder that no key may see is written down once
 * instead of once per key; a key may still override it by having a
 * rule of its own at the same path.
 */
function AclEditor({
  token,
  acl,
  onChanged,
}: {
  token: ApiTokenInfo;
  acl: TokenAcl | null;
  onChanged: () => void;
}) {
  const { toast } = useToast();
  const [path, setPath] = useState('');
  const [mode, setMode] = useState('none');
  const [scope, setScope] = useState('token');
  const [busy, setBusy] = useState(false);

  const add = async () => {
    if (!path.trim()) {
      toast('先写一个路径', 'error');
      return;
    }
    setBusy(true);
    try {
      await setTokenAclRule(token.id, path.trim(), mode, scope);
      setPath('');
      toast('规则已保存', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (rule: TokenRule) => {
    try {
      await deleteTokenAclRule(rule.id);
      toast('规则已删掉', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '删除失败', 'error');
    }
  };

  const setDefault = async (value: string) => {
    try {
      await setTokenAclDefault(token.id, value);
      toast('默认可见范围已改', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
    }
  };

  const defaultMode = acl?.default_mode ?? token.default_mode ?? 'all';

  return (
    <div className="mt-2 pt-2 border-t border-slate-100 space-y-2">
      <div className="flex items-center gap-2 flex-wrap">
        <span className="text-[11px] text-slate-500">默认能看到</span>
        {[
          { id: 'all', label: '全部' },
          { id: 'none', label: '什么都没有' },
        ].map(option => (
          <button
            key={option.id}
            onClick={() => setDefault(option.id)}
            disabled={defaultMode === option.id}
            className={`px-2 py-0.5 rounded text-[11px] font-medium transition-colors ${
              defaultMode === option.id
                ? 'bg-indigo-600 text-white'
                : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
            }`}
          >
            {option.label}
          </button>
        ))}
        <span className="text-[11px] text-slate-400">
          {defaultMode === 'all' ? '（除非下面有规则挡住）' : '（只有规则放行的路径才看得见）'}
        </span>
      </div>

      {acl && acl.rules.length > 0 && (
        <div className="space-y-1">
          <div className="text-[11px] text-slate-400">这把 key 自己的规则</div>
          {acl.rules.map(rule => (
            <RuleRow key={rule.id} rule={rule} onDelete={() => remove(rule)} />
          ))}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-1.5">
        <input
          className={`${inputClass} flex-1 min-w-[8rem]`}
          placeholder="路径，如 /合同 或 /合同/2026"
          value={path}
          onChange={e => setPath(e.target.value)}
        />
        <select
          className={`${inputClass} w-auto`}
          value={mode}
          onChange={e => setMode(e.target.value)}
        >
          {MODES.map(m => (
            <option key={m.id} value={m.id}>{m.label}</option>
          ))}
        </select>
        <select
          className={`${inputClass} w-auto`}
          value={scope}
          onChange={e => setScope(e.target.value)}
        >
          <option value="token">只对这把 key</option>
          <option value="all">对所有 key</option>
        </select>
        <button
          onClick={add}
          disabled={busy}
          className="px-2.5 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors"
        >
          {busy ? '保存中...' : '加一条'}
        </button>
      </div>
    </div>
  );
}

export function ApiTokensCard({
  isAdmin,
  sandboxEnabled = false,
  onSandboxEnabled,
}: {
  isAdmin: boolean;
  /** The master switch: whether any key may use the sandbox at all. */
  sandboxEnabled?: boolean;
  onSandboxEnabled?: (enabled: boolean) => void;
}) {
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
  // Which key has its rules open, and what they are.
  const [openId, setOpenId] = useState<string | null>(null);
  const [acl, setAcl] = useState<TokenAcl | null>(null);
  // The rules that hold for every key. They are shown once, above the
  // list, because they are not about any one key.
  const [globalRules, setGlobalRules] = useState<TokenRule[]>([]);

  const refresh = useCallback(async () => {
    try {
      setTokens(await listApiTokens());
    } catch (e) {
      toast(e instanceof Error ? e.message : '读取 API Token 列表失败', 'error');
    } finally {
      setIsLoading(false);
    }
  }, [toast]);

  const loadAcl = useCallback(async (tokenId: string) => {
    try {
      const loaded = await fetchTokenAcl(tokenId);
      setAcl(loaded);
      setGlobalRules(loaded.global_rules);
    } catch (e) {
      toast(e instanceof Error ? e.message : '读取密钥可见范围失败', 'error');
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

  // The sandbox gives a command the machine.  It is off for every key
  // until somebody says otherwise, for that key.
  const toggleSandbox = async (token: ApiTokenInfo) => {
    try {
      await setTokenSandbox(token.id, !token.sandbox);
      toast(token.sandbox ? '沙箱已关闭' : '沙箱已打开', 'success');
      await refresh();
    } catch (e) {
      toast(e instanceof Error ? e.message : '设置沙箱失败', 'error');
    }
  };

  const toggleOpen = async (token: ApiTokenInfo) => {
    if (openId === token.id) {
      setOpenId(null);
      setAcl(null);
      return;
    }
    setOpenId(token.id);
    setAcl(null);
    await loadAcl(token.id);
  };

  const reloadAcl = async () => {
    await refresh();
    if (openId) await loadAcl(openId);
  };

  const removeGlobal = async (rule: TokenRule) => {
    try {
      await deleteTokenAclRule(rule.id);
      toast('规则已删掉', 'success');
      await reloadAcl();
    } catch (e) {
      toast(e instanceof Error ? e.message : '删除失败', 'error');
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

        {isAdmin && onSandboxEnabled && (
          <label className="flex items-start gap-2 cursor-pointer rounded-lg border border-slate-200 bg-slate-50 p-3">
            <input
              type="checkbox"
              className="mt-0.5"
              checked={sandboxEnabled}
              onChange={e => onSandboxEnabled(e.target.checked)}
            />
            <span>
              <span className="text-sm font-medium text-slate-700">允许 key 使用沙箱（总开关）</span>
              <span className="block text-xs text-slate-400 mt-0.5">
                沙箱让命令能在这台机器上跑起来，本来是给坐在键盘前的人用的权宜之计，
                外接 agent 一般用不着。开着也只是把钥匙递出去：每把 key 还要单独打开，
                而且它在沙箱里能看到的，只有那把 key 自己能看到的那些目录。
              </span>
            </span>
          </label>
        )}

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

        {globalRules.length > 0 && (
          <div className="rounded-lg border border-slate-200 bg-slate-50 p-3 space-y-1.5">
            <div className="text-xs font-medium text-slate-700">
              所有 key 共同的规则
              <span className="text-slate-400 font-normal">
                （对每把 key 都生效，除非那把 key 在同一个路径上有自己的规则）
              </span>
            </div>
            {globalRules.map(rule => (
              <RuleRow key={rule.id} rule={rule} onDelete={() => removeGlobal(rule)} />
            ))}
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
              const isOpen = openId === token.id;
              return (
                <div key={token.id} className="rounded-lg border border-slate-200 bg-white p-3">
                  <div className="flex items-start gap-3">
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
                    <div className="flex flex-shrink-0 flex-col items-end gap-1">
                      {isAdmin && (
                        <button
                          onClick={() => toggleSandbox(token)}
                          disabled={!sandboxEnabled}
                          title={sandboxEnabled ? '让这把 key 可以在沙箱里执行命令' : '总开关没开'}
                          className={`px-2 py-1 rounded text-xs transition-colors ${
                            !sandboxEnabled
                              ? 'text-slate-300 cursor-not-allowed'
                              : token.sandbox
                                ? 'text-indigo-600 hover:bg-indigo-50'
                                : 'text-slate-400 hover:bg-slate-50'
                          }`}
                        >
                          沙箱{token.sandbox ? '（开）' : '（关）'}
                        </button>
                      )}
                      {isAdmin && (
                        <button
                          onClick={() => toggleOpen(token)}
                          className="px-2 py-1 rounded text-xs text-indigo-600 hover:bg-indigo-50 transition-colors"
                        >
                          {isOpen ? '收起可见范围' : '可见范围'}
                          {token.rule_count > 0 && !isOpen ? `（${token.rule_count}）` : ''}
                        </button>
                      )}
                      <button
                        onClick={() => handleRevoke(token)}
                        className="px-2 py-1 rounded text-xs text-red-500 hover:bg-red-50 transition-colors"
                      >
                        吊销
                      </button>
                    </div>
                  </div>
                  {isOpen && (
                    <AclEditor token={token} acl={acl} onChanged={reloadAcl} />
                  )}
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
                {SCOPES.filter(s => s.id !== 'admin').map(scope => (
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
