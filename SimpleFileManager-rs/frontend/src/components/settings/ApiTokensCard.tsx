import { useCallback, useEffect, useRef, useState } from 'react';
import {
  createApiToken,
  deleteTokenAclRule,
  fetchGlobalAcl,
  fetchTokenAcl,
  hideApiToken,
  listApiTokens,
  renameApiToken,
  revealApiToken,
  revokeApiToken,
  rotateApiToken,
  setGlobalAclRule,
  setTokenAclDefault,
  setTokenAclPermission,
  setTokenAclRule,
  setTokenPermanentDelete,
  setTokenScopes,
  setTokenSandbox,
  type ApiTokenInfo,
  type TokenAcl,
  type TokenRule,
} from '../../api';
import { copyToClipboard } from '../../clipboard';
import { defaultTokenName } from '../../tokenNames';
import { MenuButton } from '../ui/MenuButton';
import { ConfirmDialog } from '../ui/Dialog';
import { Icon } from '../ui/Icon';
import { useToast } from '../ui/Toast';
import { FolderPicker } from '../ui/FolderPicker';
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

/**
 * The three kinds of directory a key can be given.
 *
 * A key's view of the netdisk is written as three lists: the folders
 * it may see and change, the folders it may only look at, and the
 * folders it may not see at all.  Which list a folder is in says
 * what the key may do with it -- there is no separate "mode" to
 * remember, because the list is the mode.
 */
const LISTS = [
  {
    mode: 'write',
    title: '可见目录',
    keyHint: '这把 key 看得见、也改得动的地方',
    allHint: '每把 key 都看得见、也改得动',
    example: '/合同',
    tone: 'text-emerald-700 bg-emerald-50 border-emerald-200',
    chip: 'bg-emerald-50 text-emerald-700',
  },
  {
    mode: 'read',
    title: '只读目录',
    keyHint: '看得见，但不能改',
    allHint: '每把 key 都看得见，但不能改',
    example: '/合同/2026',
    tone: 'text-amber-700 bg-amber-50 border-amber-200',
    chip: 'bg-amber-50 text-amber-700',
  },
  {
    mode: 'none',
    title: '不可见目录',
    keyHint: '连目录都列不出来，直接访问返回 403',
    allHint: '每把 key 都看不见，连目录都列不出来',
    example: '/私密',
    tone: 'text-slate-600 bg-slate-100 border-slate-200',
    chip: 'bg-slate-100 text-slate-600',
  },
] as const;

function formatDate(seconds: number): string {
  if (!seconds) return '永不过期';
  const d = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function scopeLabel(scope: string): string {
  return SCOPES.find(s => s.id === scope)?.label ?? scope;
}

/**
 * What a key can actually do.
 *
 * There are two switches, and both have to be open for the key to
 * write: the scope (does it have the write capability at all) and the
 * ceiling (密钥权限, may it ever do that much).  A key with the write
 * scope but a read-only ceiling cannot write anything -- so saying
 * only "写" on the card would be a lie, and saying only "可读" would
 * leave out half of it.
 */
function effectiveScopes(scopes: string[], maxMode: string): { read: boolean; write: boolean } {
  const has = (scope: string) =>
    scopes.includes(scope) || scopes.includes('admin') || (scope === 'read' && scopes.includes('write'));
  const read = has('read');
  // The ceiling is the last word: a key that may only read stays that
  // way whatever its scope says.
  const write = has('write') && maxMode !== 'read';
  return { read, write };
}

/**
 * One list of paths, with a way to add to it and a way to take away.
 *
 * The list is the mode: a path in 可见目录 is writable, a path in
 * 只读目录 is not, and a path in 不可见目录 cannot be seen at all.
 */
function PathList({
  title,
  hint,
  placeholder,
  tone,
  chip,
  paths,
  onAdd,
  onRemove,
}: {
  title: string;
  hint: string;
  placeholder: string;
  tone: string;
  /** The bubble the path sits in -- same shape as 不索引的目录的标签. */
  chip: string;
  paths: TokenRule[];
  onAdd: (path: string) => void;
  onRemove: (rule: TokenRule) => void;
}) {
  const [path, setPath] = useState('');
  const [picking, setPicking] = useState(false);

  return (
    <div className="rounded-lg border border-slate-200 bg-white p-2.5 space-y-1.5">
      <div className="flex items-baseline gap-2 flex-wrap">
        <span className={`text-[11px] px-1.5 py-0.5 rounded border font-medium ${tone}`}>
          {title}
        </span>
        <span className="text-[11px] text-slate-400">{hint}</span>
      </div>

      {paths.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {paths.map(rule => (
            <span
              key={rule.id}
              className={`inline-flex items-center gap-1 pl-2 pr-1 py-1 rounded-full text-xs ${chip}`}
            >
              <Icon name="folder" size={12} className="flex-shrink-0" />
              <span className="max-w-[16rem] truncate font-mono" title={rule.path || '/'}>
                {rule.path || '/'}
              </span>
              {rule.exists === false && (
                <span
                  title="这个位置已经不在了，所以这条规则什么也没说"
                  className="text-amber-600 flex items-center flex-shrink-0"
                >
                  <Icon name="alert" size={12} />
                </span>
              )}
              <button
                type="button"
                onClick={() => onRemove(rule)}
                title="去掉这个目录"
                className="p-0.5 rounded-full opacity-60 hover:opacity-100 hover:bg-black/5 transition-colors flex-shrink-0"
              >
                <Icon name="x" size={12} />
              </button>
            </span>
          ))}
        </div>
      )}

      <div className="flex items-center gap-1.5">
        <input
          className={`${inputClass} flex-1 min-w-[8rem]`}
          placeholder={placeholder}
          value={path}
          onChange={e => setPath(e.target.value)}
          onKeyDown={e => {
            if (e.key === 'Enter') {
              e.preventDefault();
              if (path.trim()) {
                onAdd(path.trim());
                setPath('');
              }
            }
          }}
        />
        <button
          onClick={() => setPicking(true)}
          title="从网盘里挑一个"
          className="px-2 py-1.5 rounded-lg bg-white border border-slate-200 text-slate-500 hover:bg-slate-50 hover:text-slate-700 transition-colors flex-shrink-0"
        >
          挑一个
        </button>
        <button
          onClick={() => {
            if (!path.trim()) return;
            onAdd(path.trim());
            setPath('');
          }}
          className="px-2.5 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors flex-shrink-0"
        >
          加一条
        </button>
      </div>

      <FolderPicker
        open={picking}
        onClose={() => setPicking(false)}
        onPick={picked => setPath(picked)}
        existing={paths.map(rule => rule.path)}
      />
    </div>
  );
}

/**
 * The rules that hold for every key.
 *
 * "No key may see this folder" is one thing, not one thing per key,
 * so it gets its own place rather than a choice on every rule of
 * every key.
 */
function GlobalRules({
  rules,
  onChanged,
}: {
  rules: TokenRule[];
  onChanged: () => void;
}) {
  const { toast } = useToast();
  // 三张表 + 每张表两排输入框，展开时很占地方；它又不是每天改的东西，
  // 折叠起来只留一行摘要，要用时点开。
  const [open, setOpen] = useState(false);

  const add = async (mode: string, path: string) => {
    try {
      await setGlobalAclRule(path, mode);
      toast('共同规则已保存', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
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

  const summary = LISTS
    .map(list => ({ title: list.title, count: rules.filter(rule => rule.mode === list.mode).length }))
    .filter(entry => entry.count > 0)
    .map(entry => `${entry.title} ${entry.count}`)
    .join(' · ');

  return (
    <div className="rounded-lg border border-slate-200 bg-slate-50">
      <button
        type="button"
        onClick={() => setOpen(v => !v)}
        aria-expanded={open}
        className="w-full flex items-start gap-2 px-3 py-2.5 text-left rounded-lg hover:bg-slate-100/70 transition-colors"
      >
        <Icon
          name={open ? 'chevronDown' : 'chevronRight'}
          size={14}
          className="mt-0.5 flex-shrink-0 text-slate-400"
        />
        <span className="flex-1 min-w-0">
          <span className="text-xs font-medium text-slate-700">
            所有 key 共同的规则
            <span className="text-slate-400 font-normal">
              （对每把 key 都生效；某把 key 在同一个路径上有自己的规则时，以它自己的为准）
            </span>
          </span>
          <span className="block text-[11px] text-slate-400 mt-0.5">
            {rules.length > 0 ? `已设 ${rules.length} 条：${summary}` : '还没设共同规则'}
          </span>
        </span>
      </button>

      {open && (
        <div className="px-3 pb-3 space-y-2">
          {LISTS.map(list => (
            <PathList
              key={list.mode}
              title={list.title}
              hint={list.allHint}
              placeholder={`所有 key 都算，如 ${list.example}`}
              tone={list.tone}
              chip={list.chip}
              paths={rules.filter(rule => rule.mode === list.mode)}
              onAdd={path => add(list.mode, path)}
              onRemove={remove}
            />
          ))}
        </div>
      )}
    </div>
  );
}

/**
 * The view of one key: what it may see, and what it may change.
 *
 * A key is a delegation of the account it belongs to, and a delegation
 * can be narrower than the account.  So the key has a ceiling --
 * 密钥权限, 可读 or 可读写 -- and three lists of directories that say
 * where that ceiling applies.
 *
 * Everything the key sees is governed by the lists; what it sees of
 * the rest of the netdisk is what 默认可见性 says.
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
  const [busy, setBusy] = useState(false);

  const rules = acl?.rules ?? [];
  const globalRules = acl?.global_rules ?? [];

  const add = async (mode: string, path: string) => {
    setBusy(true);
    try {
      await setTokenAclRule(token.id, path, mode);
      toast('已保存', 'success');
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
      toast('已删掉', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '删除失败', 'error');
    }
  };

  const setPermission = async (value: string) => {
    try {
      await setTokenAclPermission(token.id, value);
      toast('密钥权限已改', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
    }
  };

  // The scopes used to be fixed when the key was issued, so a key
  // handed out read-only could never be widened without issuing a new
  // one.  They can be changed here now, and the change takes hold at
  // once -- the secret stays the same.
  const setScopes = async (next: string[]) => {
    try {
      await setTokenScopes(token.id, next);
      toast('读/写已改', 'success');
      onChanged();
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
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

  const maxMode = acl?.max_mode ?? token.max_mode ?? 'write';
  const defaultMode = acl?.default_mode ?? token.default_mode ?? 'all';
  const scopes = token.scopes;
  const canWrite = scopes.includes('write') || scopes.includes('admin');

  return (
    <div className="mt-3 pt-3 border-t border-slate-100 space-y-3">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex items-center gap-1.5">
          <span className="text-[11px] text-slate-500">这把 key 能写吗</span>
          {[
            { id: 'read', label: '只读' },
            { id: 'write', label: '可读写' },
          ].map(option => (
            <button
              key={option.id}
              onClick={() => setScopes([option.id === 'write' ? 'read' : 'read', ...(option.id === 'write' ? ['write'] : [])])}
              disabled={(option.id === 'write') === canWrite || busy}
              className={`px-2 py-0.5 rounded text-[11px] font-medium transition-colors ${
                (option.id === 'write') === canWrite
                  ? 'bg-indigo-600 text-white'
                  : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
              }`}
            >
              {option.label}
            </button>
          ))}
        </div>
        <span className="text-[11px] text-slate-400">
          （有没有写的能力。能写的 key 一定能读——读是最低的。）
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="flex items-center gap-1.5">
          <span className="text-[11px] text-slate-500">密钥权限（上限）</span>
          {[
            { id: 'read', label: '可读' },
            { id: 'write', label: '可读写' },
          ].map(option => (
            <button
              key={option.id}
              onClick={() => setPermission(option.id)}
              disabled={maxMode === option.id || busy}
              className={`px-2 py-0.5 rounded text-[11px] font-medium transition-colors ${
                maxMode === option.id
                  ? 'bg-indigo-600 text-white'
                  : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
              }`}
            >
              {option.label}
            </button>
          ))}
        </div>
        <span className="text-[11px] text-slate-400">
          {maxMode === 'read'
            ? '（就算上面说它能写，这里是「可读」，它也改不了任何东西）'
            : '（在可见目录里可以改）'}
        </span>
      </div>

      <div className="flex items-center gap-1.5">
        <span className="text-[11px] text-slate-500">默认可见范围</span>
        {[
          { id: 'all', label: '整个网盘' },
          { id: 'none', label: '只有下面列出的' },
        ].map(option => (
          <button
            key={option.id}
            onClick={() => setDefault(option.id)}
            disabled={defaultMode === option.id || busy}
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
          {defaultMode === 'all'
            ? '（下面三张表说的是例外）'
            : '（看不到没列出来的目录）'}
        </span>
      </div>

      <div className="space-y-2">
        {LISTS.map(list => (
          <PathList
            key={list.mode}
            title={list.title}
            hint={list.keyHint}
            placeholder={`这把 key 的${list.title}，如 ${list.example}`}
            tone={list.tone}
            chip={list.chip}
            paths={rules.filter(rule => rule.mode === list.mode)}
            onAdd={path => add(list.mode, path)}
            onRemove={remove}
          />
        ))}
      </div>

      {globalRules.length > 0 && (
        <div className="text-[11px] text-slate-400">
          「所有 key 共同的规则」在上面，这些是这把 key 自己的。
        </div>
      )}
    </div>
  );
}

/**
 * A key's name, editable where it is shown.
 *
 * The name is the only label a key carries, so the place where
 * somebody is deciding which key to revoke is exactly the place
 * where they need to fix a name that was typed carelessly.  Nothing
 * about the key itself moves when the name changes -- the same key,
 * the same powers, a better label.
 */
function TokenName({ token, onRenamed }: { token: ApiTokenInfo; onRenamed: () => void }) {
  const { toast } = useToast();
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState(token.name);
  const inputRef = useRef<HTMLInputElement>(null);
  // Escape throws the edit away; the blur that follows the edit box
  // disappearing must not save it.
  const cancelled = useRef(false);

  useEffect(() => {
    if (editing) inputRef.current?.focus();
  }, [editing]);

  const save = async () => {
    if (cancelled.current) {
      cancelled.current = false;
      return;
    }
    const next = value.trim();
    setEditing(false);
    if (!next || next === token.name) {
      setValue(token.name);
      return;
    }
    try {
      await renameApiToken(token.id, next);
      toast('已改名', 'success');
      onRenamed();
    } catch (e) {
      setValue(token.name);
      toast(e instanceof Error ? e.message : '改名失败', 'error');
    }
  };

  if (!editing) {
    return (
      <button
        type="button"
        onClick={() => {
          cancelled.current = false;
          setValue(token.name);
          setEditing(true);
        }}
        title="点一下改名字（回车保存，Esc 取消）"
        className="font-medium text-sm text-slate-800 truncate text-left hover:text-indigo-600 transition-colors"
      >
        {token.name}
      </button>
    );
  }

  return (
    <input
      ref={inputRef}
      className="font-medium text-sm text-slate-800 border border-indigo-300 rounded px-1.5 py-0.5 focus:outline-none focus:ring-2 focus:ring-indigo-400/30 max-w-[220px]"
      value={value}
      maxLength={100}
      onChange={e => setValue(e.target.value)}
      onKeyDown={e => {
        if (e.key === 'Enter') {
          e.preventDefault();
          void save();
        } else if (e.key === 'Escape') {
          e.preventDefault();
          cancelled.current = true;
          setValue(token.name);
          setEditing(false);
        }
      }}
      onBlur={() => void save()}
    />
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
  // The ceiling of the new key: 可读 or 可读写.  A key that is born
  // read-only stays read-only.
  const [maxMode, setMaxMode] = useState('write');
  // Whether the plaintext is kept so the key can be viewed again from
  // the list.  Off by default: a key that only has a hash is a key a
  // copy of the database cannot leak.
  const [revealable, setRevealable] = useState(false);
  // Whether the new key may delete for good.  Off by default: an agent
  // that can skip the trash can empty the netdisk with one call.
  const [allowPermanentDelete, setAllowPermanentDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  // The plaintext comes back once from the server, at creation or
  // rotation; a key signed "多次可见" can also be asked for again
  // later. The id is kept alongside it so that revoking that token
  // takes the secret off the screen too -- there is no point showing
  // a token that no longer works.
  const [fresh, setFresh] = useState<{ id: string; token: string; kind: 'created' | 'rotated' | 'revealed' } | null>(null);
  // Which key has its rules open, and what they are.
  const [openId, setOpenId] = useState<string | null>(null);
  const [acl, setAcl] = useState<TokenAcl | null>(null);
  // The rules that hold for every key. They are shown once, above the
  // list, because they are not about any one key.
  const [globalRules, setGlobalRules] = useState<TokenRule[]>([]);
  // One dialog for the three actions that cannot be undone from the
  // list: revoke, rotate and hiding the plaintext.  They used to be
  // the browser's native confirm(), which is a box that does not match
  // the app and cannot say what is about to happen.
  const [confirm, setConfirm] = useState<{
    title: string;
    message: string;
    confirmText: string;
    danger?: boolean;
    run: () => void | Promise<void>;
  } | null>(null);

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
    } catch (e) {
      toast(e instanceof Error ? e.message : '读取密钥可见范围失败', 'error');
    }
  }, [toast]);

  const loadGlobal = useCallback(async () => {
    try {
      const loaded = await fetchGlobalAcl();
      setGlobalRules(loaded.rules);
    } catch (e) {
      toast(e instanceof Error ? e.message : '读取共同规则失败', 'error');
    }
  }, [toast]);

  useEffect(() => { refresh(); }, [refresh]);
  useEffect(() => { if (isAdmin) loadGlobal(); }, [isAdmin, loadGlobal]);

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
      const created = await createApiToken({
        // A name nobody gave is a name nobody can tell apart.  When
        // the field is left empty it gets the moment of signing
        // instead, which is unique and sorts.
        name: name.trim() || defaultTokenName(),
        scopes,
        expires_days: expiresDays,
        max_mode: maxMode,
        revealable,
        allow_permanent_delete: allowPermanentDelete,
      });
      setFresh({ id: created.id, token: created.token, kind: 'created' });
      setName('');
      setScopes(['read']);
      setMaxMode('write');
      setRevealable(false);
      setAllowPermanentDelete(false);
      setShowCreate(false);
      await refresh();
    } catch (e) {
      toast(e instanceof Error ? e.message : '创建失败', 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleRevoke = (token: ApiTokenInfo) => {
    setConfirm({
      title: `吊销「${token.name}」`,
      message: '用这把 key 的脚本会立刻失去访问权限。这个动作没法撤回。',
      confirmText: '吊销',
      danger: true,
      run: async () => {
        try {
          await revokeApiToken(token.id);
          setFresh(prev => (prev && prev.id === token.id ? null : prev));
          toast('已吊销', 'success');
          await refresh();
        } catch (e) {
          toast(e instanceof Error ? e.message : '吊销失败', 'error');
        }
      },
    });
  };

  // The way out of "the copy of the token is gone".  The key keeps
  // its name, its scopes and its visible directories; only the
  // secret changes, and the old one stops working at once.
  //
  // A key signed "单次可见" can become "多次可见" this way and only
  // this way: the old secret is a hash and cannot be turned back into
  // a string, so a fresh secret is what makes it viewable again.
  const handleRotate = (token: ApiTokenInfo, revealAfter?: boolean) => {
    const extra =
      revealAfter === true ? '新密钥会设成「多次可见」，以后还能再看。' : '';
    setConfirm({
      title: `给「${token.name}」换一把新密钥`,
      message:
        `名字、权限、可见目录都不变。旧的密钥立刻失效 —— 正在用它的脚本要换成新的一把。${extra}`,
      confirmText: '换一把',
      run: async () => {
        try {
          const rotated = await rotateApiToken(token.id, revealAfter);
          setFresh({ id: rotated.id, token: rotated.token, kind: 'rotated' });
          toast('已换一把 —— 旧密钥已经失效', 'success');
          await refresh();
        } catch (e) {
          toast(e instanceof Error ? e.message : '换密钥失败', 'error');
        }
      },
    });
  };

  // Look at a key that was signed "多次可见".
  const handleReveal = async (token: ApiTokenInfo) => {
    try {
      const secret = await revealApiToken(token.id);
      setFresh({ id: secret.id, token: secret.token, kind: 'revealed' });
    } catch (e) {
      toast(e instanceof Error ? e.message : '查看密钥失败', 'error');
    }
  };

  // Turn "多次可见" back into "单次可见".  The secret is untouched --
  // the key keeps working exactly as before; only the stored copy is
  // dropped.
  const handleHide = (token: ApiTokenInfo) => {
    setConfirm({
      title: `把「${token.name}」改成「单次可见」`,
      message: '密钥本身不变，正在用它的脚本照常工作；只是以后不能再从列表里查看它了。',
      confirmText: '改为单次可见',
      run: async () => {
        try {
          await hideApiToken(token.id);
          setFresh(prev => (prev && prev.id === token.id ? null : prev));
          toast('以后不再留存明文，密钥本身没变', 'success');
          await refresh();
        } catch (e) {
          toast(e instanceof Error ? e.message : '设为单次可见失败', 'error');
        }
      },
    });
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

  // Whether this key may delete for good.  Off for every key until an
  // administrator says otherwise: skipping the trash is how an agent
  // empties a netdisk.
  const togglePermanentDelete = async (token: ApiTokenInfo) => {
    try {
      await setTokenPermanentDelete(token.id, !token.allow_permanent_delete);
      toast(token.allow_permanent_delete ? '以后只能删进回收站' : '已允许这把 key 永久删除', 'success');
      await refresh();
    } catch (e) {
      toast(e instanceof Error ? e.message : '设置永久删除权限失败', 'error');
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
    await loadGlobal();
    if (openId) await loadAcl(openId);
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
            <div className="text-xs font-medium text-amber-800 mb-1">
              {fresh.kind === 'rotated'
                ? '这是新的密钥，旧的已经失效了。'
                : fresh.kind === 'revealed'
                  ? '这就是这把 key 的完整密钥。'
                  : '这是新签发的密钥。'}
            </div>
            <div className="text-xs text-amber-700 mb-2 leading-relaxed">
              {fresh.kind === 'rotated'
                ? '正在用旧密钥的脚本要换成这一把，否则它们会开始收到 401。'
                : fresh.kind === 'revealed'
                  ? '这把 key 签发时选了「多次可见」，明文存在服务器上，所以能再看一次。'
                  : '完整内容只显示这一次 —— 签发时选了「单次可见」，服务器只留哈希，给不出来。'}
              副本弄丢了不要紧：在列表里点「换一把」，名字、权限、可见目录都保留，
              只是换一个密钥（旧的会立刻失效）。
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

        {isAdmin && (
          <GlobalRules rules={globalRules} onChanged={reloadAcl} />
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
                        <TokenName token={token} onRenamed={refresh} />
                        {/* What the key can actually do -- not what it
                            was handed.  A key with the write scope but
                            a read-only ceiling cannot write, and
                            saying "写" there would be a lie. */}
                        {(() => {
                          const effective = effectiveScopes(token.scopes, token.max_mode);
                          const blockedWrite =
                            token.scopes.includes('write') && !effective.write;
                          return (
                            <>
                              {effective.read && (
                                <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-600 font-medium">
                                  读
                                </span>
                              )}
                              {effective.write && (
                                <span className="text-[10px] px-1.5 py-0.5 rounded bg-amber-100 text-amber-700 font-medium">
                                  写
                                </span>
                              )}
                              {token.scopes.includes('admin') && (
                                <span
                                  title="管理员 scope 对一把 key 没有意义：它拿不到管理员身份"
                                  className="text-[10px] px-1.5 py-0.5 rounded bg-red-100 text-red-700 font-medium"
                                >
                                  {scopeLabel('admin')}
                                </span>
                              )}
                              {blockedWrite && (
                                <span
                                  title="这把 key 有写的权限，但密钥权限是「可读」，所以它现在改不了任何东西"
                                  className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-400 font-medium"
                                >
                                  写（已被密钥权限挡住）
                                </span>
                              )}
                            </>
                          );
                        })()}
                        {expired && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-200 text-slate-500 font-medium">已过期</span>
                        )}
                      </div>
                      <div className="text-[11px] text-slate-400 mt-1 flex items-center gap-2 flex-wrap">
                        <span className="font-mono">{token.prefix}…</span>
                        {token.revealable ? (
                          <>
                            <span className="text-[10px] px-1.5 py-0.5 rounded bg-indigo-50 text-indigo-600 font-medium">
                              多次可见
                            </span>
                            <button
                              onClick={() => handleReveal(token)}
                              className="text-[11px] text-indigo-600 hover:underline"
                            >
                              查看密钥
                            </button>
                          </>
                        ) : (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 font-medium">
                            单次可见
                          </span>
                        )}
                        {token.sandbox && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-indigo-50 text-indigo-600 font-medium">
                            沙箱
                          </span>
                        )}
                        {token.allow_permanent_delete && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-red-50 text-red-600 font-medium">
                            可永久删除
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] text-slate-400 mt-1">
                        创建于 {formatDate(token.created_at)} · 过期于 {formatDate(token.expires_at)}
                        {token.last_used_at ? ` · 最近使用 ${formatDate(token.last_used_at)}` : ' · 还没用过'}
                      </div>
                    </div>
                    <div className="flex flex-shrink-0 items-center gap-1">
                      {/* 可见范围是常做的一件事，留在外面做开关；
                          其余的都收进 ⋯，免得一行五个按钮堆成一堵墙。 */}
                      {isAdmin && (
                        <button
                          onClick={() => toggleOpen(token)}
                          className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                            isOpen
                              ? 'bg-indigo-50 text-indigo-600'
                              : 'text-indigo-600 hover:bg-indigo-50'
                          }`}
                        >
                          {isOpen ? '收起' : '可见范围'}
                          {token.rule_count > 0 && !isOpen ? `（${token.rule_count}）` : ''}
                        </button>
                      )}
                      <MenuButton
                        label="更多操作"
                        items={[
                          {
                            label: '换一把新密钥',
                            icon: 'refresh',
                            hint: '名字、权限、可见目录都不变，旧密钥立刻失效',
                            onClick: () => handleRotate(token),
                          },
                          token.revealable
                            ? {
                                label: '改为单次可见',
                                icon: 'eye',
                                hint: '不再留存明文，密钥本身不变',
                                onClick: () => handleHide(token),
                              }
                            : {
                                label: '改为多次可见',
                                icon: 'eye',
                                hint: '会换一把新密钥，新的明文留存',
                                onClick: () => handleRotate(token, true),
                              },
                          ...(isAdmin
                            ? [
                                {
                                  label: token.sandbox ? '关闭沙箱' : '打开沙箱',
                                  icon: 'shield',
                                  hint: sandboxEnabled ? '允许这把 key 在沙箱里跑命令' : '总开关没开',
                                  disabled: !sandboxEnabled,
                                  onClick: () => toggleSandbox(token),
                                },
                                {
                                  label: token.allow_permanent_delete ? '禁止永久删除' : '允许永久删除',
                                  icon: 'alert',
                                  hint: token.allow_permanent_delete
                                    ? '以后只能删进回收站'
                                    : '允许跳过回收站直接删文件',
                                  onClick: () => togglePermanentDelete(token),
                                },
                              ]
                            : []),
                          {
                            label: '吊销',
                            icon: 'trash',
                            danger: true,
                            divider: true,
                            onClick: () => handleRevoke(token),
                          },
                        ]}
                      />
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
                placeholder={`如 备份脚本（留空则用 ${defaultTokenName()}）`}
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
              <div className="text-[11px] font-medium text-slate-500 mb-1.5">密钥权限</div>
              <div className="flex flex-wrap gap-1.5">
                {[
                  { id: 'read', label: '可读' },
                  { id: 'write', label: '可读写' },
                ].map(option => (
                  <button
                    key={option.id}
                    onClick={() => setMaxMode(option.id)}
                    className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                      maxMode === option.id
                        ? 'bg-indigo-600 text-white'
                        : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                    }`}
                  >
                    {option.label}
                  </button>
                ))}
              </div>
              <div className="text-[11px] text-slate-400 mt-1">
                {maxMode === 'read'
                  ? '这把 key 只能看，改不了任何东西。'
                  : '在「可见目录」里可以改。'}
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
            <div>
              <div className="text-[11px] font-medium text-slate-500 mb-1.5">明文可见性</div>
              <div className="flex flex-wrap gap-1.5">
                {[
                  { id: false, label: '单次可见（默认）' },
                  { id: true, label: '多次可见' },
                ].map(option => (
                  <button
                    key={String(option.id)}
                    onClick={() => setRevealable(option.id)}
                    className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                      revealable === option.id
                        ? 'bg-indigo-600 text-white'
                        : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                    }`}
                  >
                    {option.label}
                  </button>
                ))}
              </div>
              <div className="text-[11px] text-slate-400 mt-1">
                {revealable
                  ? '明文会存在服务器上，随时能再从列表里查看。'
                  : '只显示这一次：服务器只留哈希。副本丢了可以「换一把」，规则不用重配。'}
              </div>
            </div>
            {isAdmin && (
              <div>
                <div className="text-[11px] font-medium text-slate-500 mb-1.5">永久删除</div>
                <div className="flex flex-wrap gap-1.5">
                  {[
                    { id: false, label: '不允许（默认）' },
                    { id: true, label: '允许' },
                  ].map(option => (
                    <button
                      key={String(option.id)}
                      onClick={() => setAllowPermanentDelete(option.id)}
                      className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                        allowPermanentDelete === option.id
                          ? 'bg-indigo-600 text-white'
                          : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                      }`}
                    >
                      {option.label}
                    </button>
                  ))}
                </div>
                <div className="text-[11px] text-slate-400 mt-1">
                  {allowPermanentDelete
                    ? '这把 key 可以跳过回收站直接删文件。只给确实需要清空间的脚本开。'
                    : '删除只会进回收站；回收站里的东西要管理员来清。'}
                </div>
              </div>
            )}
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

      <ConfirmDialog
        open={!!confirm}
        title={confirm?.title ?? ''}
        message={confirm?.message ?? ''}
        confirmText={confirm?.confirmText}
        danger={confirm?.danger}
        onConfirm={() => {
          const pending = confirm;
          setConfirm(null);
          void pending?.run();
        }}
        onCancel={() => setConfirm(null)}
      />
    </Card>
  );
}
