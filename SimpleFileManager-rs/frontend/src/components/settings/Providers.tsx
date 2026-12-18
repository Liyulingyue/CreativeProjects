import { useState } from 'react';
import {
  createProvider as apiCreateProvider,
  createEmbeddingProvider as apiCreateEmbProvider,
} from '../../api';
import { useToast } from '../ui/Toast';
import type {
  EmbeddingProvider,
  EmbeddingProviderCreate,
  EmbeddingProviderUpdate,
  LLMProvider,
  LLMProviderCreate,
  LLMProviderUpdate,
} from '../../types';
import { inputClass, ProviderField } from './shared';

/**
 * Inline editor for one provider row. Keeps its own draft so the user
 * can cancel mid-edit without polluting the list state. The "Set as
 * main" / "Delete" actions live on the row outside the form so the
 * user can always reach them, even while editing.
 */
export function ProviderRow({
  provider, onSave, onDelete, onSetMain, canDelete,
}: {
  provider: LLMProvider;
  onSave: (patch: LLMProviderUpdate) => Promise<void>;
  onDelete: () => Promise<void>;
  onSetMain: () => Promise<void>;
  canDelete: boolean;
}) {
  const { toast } = useToast();
  const [editing, setEditing] = useState<boolean>(false);
  const [draft, setDraft] = useState({
    name: provider.name,
    base_url: provider.base_url,
    model: provider.model,
    api_key: provider.api_key,
    max_tokens: provider.max_tokens ?? '',
    // The input hands back a string while the user types, so the draft
    // holds either; it is turned back into a number on save.
    reasoning_budget: provider.reasoning_budget as number | string,
  });
  const [busy, setBusy] = useState(false);

  const handleSave = async () => {
    if (!draft.name.trim() || !draft.base_url.trim() || !draft.model.trim()) {
      toast('名称 / Base URL / 模型名称 不能为空', 'error');
      return;
    }
    setBusy(true);
    try {
      const payload: Parameters<typeof onSave>[0] = {
        name: draft.name.trim(),
        base_url: draft.base_url.trim(),
        model: draft.model.trim(),
        api_key: draft.api_key,
      };
      if (draft.max_tokens !== '') payload.max_tokens = Number(draft.max_tokens);
      if (draft.reasoning_budget !== '') payload.reasoning_budget = Number(draft.reasoning_budget);
      await onSave(payload);
      setEditing(false);
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
    } finally { setBusy(false); }
  };

  return (
    <div className={`rounded-lg border ${provider.is_main ? 'border-indigo-300 bg-indigo-50/30' : 'border-slate-200 bg-white'} p-3`}>
      {editing ? (
        <div className="space-y-2.5">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <ProviderField label="名称" hint="仅显示用">
              <input className={inputClass} placeholder="如 Main / 350M" value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} />
            </ProviderField>
            <ProviderField label="模型名称" hint="发给接口的 model 字段">
              <input className={inputClass} placeholder="如 LFM2.5-24B-A2B-Q4_K_M" value={draft.model} onChange={e => setDraft({ ...draft, model: e.target.value })} />
            </ProviderField>
          </div>
          <ProviderField label="Base URL" hint="OpenAI 兼容接口">
            <input className={inputClass} placeholder="https://api.example.com/v1" value={draft.base_url} onChange={e => setDraft({ ...draft, base_url: e.target.value })} />
          </ProviderField>
          <ProviderField label="API Key" hint="本地服务可留空">
            <input type="password" className={inputClass} placeholder="留空" value={draft.api_key} onChange={e => setDraft({ ...draft, api_key: e.target.value })} />
          </ProviderField>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <ProviderField label="最大生成 tokens" hint="留空使用系统上限">
              <input type="number" className={inputClass} placeholder="留空" value={draft.max_tokens} onChange={e => setDraft({ ...draft, max_tokens: e.target.value })} min={1} />
            </ProviderField>
            <ProviderField label="思考预算" hint="模型思考的 token 上限，-1 不限">
              <input type="number" className={inputClass} placeholder="1024" value={draft.reasoning_budget} onChange={e => setDraft({ ...draft, reasoning_budget: e.target.value })} min={-1} />
            </ProviderField>
          </div>
          <div className="flex items-center gap-2 pt-0.5">
            <button onClick={handleSave} disabled={busy}
              className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors">
              {busy ? '保存中...' : '保存'}
            </button>
            <button onClick={() => { setEditing(false); setDraft({ name: provider.name, base_url: provider.base_url, model: provider.model, api_key: provider.api_key, max_tokens: provider.max_tokens ?? '', reasoning_budget: provider.reasoning_budget }); }}
              className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors">
              取消
            </button>
          </div>
        </div>
      ) : (
        <div className="flex items-start gap-3">
          <div className="flex-1 min-w-0">
            <div className="flex items-center gap-2">
              <span className="font-medium text-sm text-slate-800 truncate">{provider.name}</span>
              {provider.is_main && (
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-indigo-100 text-indigo-700 font-medium flex-shrink-0">MAIN</span>
              )}
              {provider.max_tokens && (
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 font-medium flex-shrink-0" title={`上限 ${provider.max_tokens} tokens`}>
                  max {provider.max_tokens}
                </span>
              )}
              {provider.reasoning_budget < 0 ? (
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 font-medium flex-shrink-0" title="思考预算：不限制">
                  思考不限
                </span>
              ) : (
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 font-medium flex-shrink-0"
                  title={`思考预算 ${provider.reasoning_budget} tokens`}>
                  思考 {provider.reasoning_budget}
                </span>
              )}
            </div>
            <div className="text-xs text-slate-500 font-mono truncate mt-0.5">{provider.model}</div>
            <div className="text-[11px] text-slate-400 font-mono truncate mt-0.5">{provider.base_url}</div>
          </div>
          <div className="flex items-center gap-1 flex-shrink-0">
            {!provider.is_main && (
              <button onClick={async () => { try { await onSetMain(); toast(`已将 ${provider.name} 设为 main`, 'success'); } catch (e) { toast(e instanceof Error ? e.message : '操作失败', 'error'); } }}
                className="px-2 py-1 rounded text-xs text-indigo-600 hover:bg-indigo-50 transition-colors">
                设为 main
              </button>
            )}
            <button onClick={() => setEditing(true)} className="px-2 py-1 rounded text-xs text-slate-600 hover:bg-slate-100 transition-colors">
              编辑
            </button>
            <button
              onClick={async () => {
                if (!canDelete) {
                  toast('这是唯一的 provider，不能删除', 'error');
                  return;
                }
                if (!window.confirm(`删除 provider "${provider.name}"?关联的会话会回退到 main。`)) return;
                try { await onDelete(); toast('已删除', 'success'); } catch (e) { toast(e instanceof Error ? e.message : '删除失败', 'error'); }
              }}
              disabled={!canDelete}
              className="px-2 py-1 rounded text-xs text-red-500 hover:bg-red-50 disabled:opacity-30 disabled:cursor-not-allowed transition-colors"
              title={canDelete ? '删除' : '唯一的 provider 不能删除'}
            >
              删除
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

export function AddProviderForm({ onAdded, onCancel }: { onAdded: (p: LLMProvider) => void; onCancel: () => void }) {
  const { toast } = useToast();
  const [draft, setDraft] = useState<LLMProviderCreate>({ name: '', base_url: '', model: '', api_key: '', max_tokens: null as number | null, reasoning_budget: 1024 });
  const [busy, setBusy] = useState(false);

  const handleAdd = async () => {
    if (!draft.name.trim() || !draft.base_url.trim() || !draft.model.trim()) {
      toast('名称 / Base URL / 模型名称 不能为空', 'error');
      return;
    }
    setBusy(true);
    try {
      const created = await apiCreateProvider({
        name: draft.name.trim(), base_url: draft.base_url.trim(), model: draft.model.trim(), api_key: draft.api_key, max_tokens: draft.max_tokens,
        reasoning_budget: draft.reasoning_budget,
      });
      onAdded(created);
    } catch (e) {
      toast(e instanceof Error ? e.message : '创建失败', 'error');
    } finally { setBusy(false); }
  };

  return (
    <div className="rounded-lg border border-dashed border-slate-300 bg-slate-50/50 p-3 space-y-2.5">
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
        <ProviderField label="名称" hint="仅显示用">
          <input className={inputClass} placeholder="如 Main / 350M" value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} autoFocus />
        </ProviderField>
        <ProviderField label="模型名称" hint="发给接口的 model 字段">
          <input className={inputClass} placeholder="如 LFM2.5-24B-A2B-Q4_K_M" value={draft.model} onChange={e => setDraft({ ...draft, model: e.target.value })} />
        </ProviderField>
      </div>
      <ProviderField label="Base URL" hint="OpenAI 兼容接口">
        <input className={inputClass} placeholder="https://api.example.com/v1" value={draft.base_url} onChange={e => setDraft({ ...draft, base_url: e.target.value })} />
      </ProviderField>
      <ProviderField label="API Key" hint="本地服务可留空">
        <input type="password" className={inputClass} placeholder="留空" value={draft.api_key} onChange={e => setDraft({ ...draft, api_key: e.target.value })} />
      </ProviderField>
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
        <ProviderField label="最大生成 tokens" hint="留空使用系统上限">
          <input type="number" className={inputClass} placeholder="留空" value={draft.max_tokens ?? ''} onChange={e => setDraft({ ...draft, max_tokens: e.target.value ? Number(e.target.value) : null })} min={1} />
        </ProviderField>
        <ProviderField label="思考预算" hint="模型思考的 token 上限，-1 不限">
          <input type="number" className={inputClass} placeholder="1024" value={draft.reasoning_budget ?? ''} onChange={e => setDraft({ ...draft, reasoning_budget: e.target.value ? Number(e.target.value) : 1024 })} min={-1} />
        </ProviderField>
      </div>
      <div className="flex items-center gap-2 pt-0.5">
        <button onClick={handleAdd} disabled={busy}
          className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors">
          {busy ? '创建中...' : '创建'}
        </button>
        <button onClick={onCancel} className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors">
          取消
        </button>
      </div>
    </div>
  );
}

/**
 * One embedding provider row. Two role buttons ("Set as Index" /
 * "Set as Search") sit on the row next to Edit / Delete, mirroring
 * the LLM ProviderRow's "Set as main" pattern. Both roles can be
 * on at once (a single endpoint that serves both the indexer and
 * the search path); Index is required and refused-by-server when
 * the row is the only is_index, while Search is genuinely optional.
 */
export function EmbeddingProviderRow({
  provider, canDelete, onSave, onDelete, onSetIndex, onUnsetIndex, onSetSearch, onUnsetSearch,
}: {
  provider: EmbeddingProvider;
  canDelete: boolean;
  onSave: (patch: EmbeddingProviderUpdate) => Promise<void>;
  onDelete: () => Promise<void>;
  onSetIndex: () => Promise<void>;
  onUnsetIndex: () => Promise<void>;
  onSetSearch: () => Promise<void>;
  onUnsetSearch: () => Promise<void>;
}) {
  const { toast } = useToast();
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState({
    name: provider.name,
    base_url: provider.base_url,
    model: provider.model,
    dim: provider.dim,
    api_key: provider.api_key,
  });
  const [busy, setBusy] = useState(false);

  const handleSave = async () => {
    if (!draft.name.trim() || !draft.base_url.trim() || !draft.model.trim()) {
      toast('名称 / Base URL / 模型名称 不能为空', 'error');
      return;
    }
    setBusy(true);
    try {
      await onSave({
        name: draft.name.trim(),
        base_url: draft.base_url.trim(),
        model: draft.model.trim(),
        dim: draft.dim.trim() || 'AUTO',
        api_key: draft.api_key,
      });
      setEditing(false);
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
    } finally { setBusy(false); }
  };

  const runRole = async (label: string, fn: () => Promise<void>) => {
    try { await fn(); toast(`${provider.name} → ${label}`, 'success'); }
    catch (e) { toast(e instanceof Error ? e.message : '操作失败', 'error'); }
  };

  return (
    <div className={`rounded-lg border ${provider.is_index ? 'border-violet-300 bg-violet-50/30' : 'border-slate-200 bg-white'} p-3`}>
      {editing ? (
        <div className="space-y-2.5">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <ProviderField label="名称" hint="仅显示用">
              <input className={inputClass} placeholder="如 Indexer / Search" value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} />
            </ProviderField>
            <ProviderField label="模型名称" hint="发给接口的 model 字段">
              <input className={inputClass} placeholder="如 bge-m3" value={draft.model} onChange={e => setDraft({ ...draft, model: e.target.value })} />
            </ProviderField>
          </div>
          <ProviderField label="Base URL" hint="OpenAI 兼容接口">
            <input className={inputClass} placeholder="https://api.example.com/v1/embeddings" value={draft.base_url} onChange={e => setDraft({ ...draft, base_url: e.target.value })} />
          </ProviderField>
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <ProviderField label="维度" hint="AUTO 由服务端探测，改维度要重建索引">
              <input className={inputClass} placeholder="AUTO 或 768" value={draft.dim} onChange={e => setDraft({ ...draft, dim: e.target.value })} />
            </ProviderField>
            <ProviderField label="API Key" hint="本地服务可留空">
              <input type="password" className={inputClass} placeholder="留空" value={draft.api_key} onChange={e => setDraft({ ...draft, api_key: e.target.value })} />
            </ProviderField>
          </div>
          <div className="flex items-center gap-2 pt-0.5">
            <button onClick={handleSave} disabled={busy}
              className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors">
              {busy ? '保存中...' : '保存'}
            </button>
            <button onClick={() => { setEditing(false); setDraft({ name: provider.name, base_url: provider.base_url, model: provider.model, dim: provider.dim, api_key: provider.api_key }); }}
              className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors">
              取消
            </button>
          </div>
        </div>
      ) : (
        <div className="flex items-start gap-3">
          <div className="flex-1 min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <span className="font-medium text-sm text-slate-800 truncate">{provider.name}</span>
              {provider.is_index && (
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-violet-100 text-violet-700 font-medium flex-shrink-0">INDEX</span>
              )}
              {provider.is_search && (
                <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-200 text-slate-700 font-medium flex-shrink-0">SEARCH</span>
              )}
            </div>
            <div className="text-xs text-slate-500 font-mono truncate mt-0.5">{provider.model} <span className="text-slate-400">· dim {provider.dim}</span></div>
            <div className="text-[11px] text-slate-400 font-mono truncate mt-0.5">{provider.base_url}</div>
          </div>
          <div className="flex items-center gap-1 flex-shrink-0 flex-wrap justify-end">
            {provider.is_index ? (
              <button onClick={() => runRole('取消 Index', onUnsetIndex)} className="px-2 py-1 rounded text-xs text-violet-700 hover:bg-violet-50 transition-colors">
                取消 Index
              </button>
            ) : (
              <button onClick={() => runRole('设为 Index', onSetIndex)} className="px-2 py-1 rounded text-xs text-violet-700 hover:bg-violet-50 transition-colors">
                设为 Index
              </button>
            )}
            {provider.is_search ? (
              <button onClick={() => runRole('取消 Search', onUnsetSearch)} className="px-2 py-1 rounded text-xs text-slate-600 hover:bg-slate-100 transition-colors">
                取消 Search
              </button>
            ) : (
              <button onClick={() => runRole('设为 Search', onSetSearch)} className="px-2 py-1 rounded text-xs text-slate-600 hover:bg-slate-100 transition-colors">
                设为 Search
              </button>
            )}
            <button onClick={() => setEditing(true)} className="px-2 py-1 rounded text-xs text-slate-600 hover:bg-slate-100 transition-colors">
              编辑
            </button>
            <button
              onClick={async () => {
                if (!canDelete) {
                  toast('这是唯一的 INDEX provider，不能删除', 'error');
                  return;
                }
                if (!window.confirm(`删除 embedding provider "${provider.name}"?`)) return;
                try { await onDelete(); toast('已删除', 'success'); } catch (e) { toast(e instanceof Error ? e.message : '删除失败', 'error'); }
              }}
              disabled={!canDelete}
              className="px-2 py-1 rounded text-xs text-red-500 hover:bg-red-50 disabled:opacity-30 disabled:cursor-not-allowed transition-colors"
              title={canDelete ? '删除' : '唯一的 INDEX provider 不能删除'}
            >
              删除
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

export function AddEmbeddingProviderForm({ onAdded, onCancel }: { onAdded: (p: EmbeddingProvider) => void; onCancel: () => void }) {
  const { toast } = useToast();
  const [draft, setDraft] = useState<EmbeddingProviderCreate>({ name: '', base_url: '', model: '', dim: 'AUTO', api_key: '' });
  const [busy, setBusy] = useState(false);

  const handleAdd = async () => {
    if (!draft.name.trim() || !draft.base_url.trim() || !draft.model.trim()) {
      toast('名称 / Base URL / 模型名称 不能为空', 'error');
      return;
    }
    setBusy(true);
    try {
      const created = await apiCreateEmbProvider({
        name: draft.name.trim(), base_url: draft.base_url.trim(), model: draft.model.trim(),
        dim: (draft.dim ?? 'AUTO').trim() || 'AUTO', api_key: draft.api_key,
      });
      onAdded(created);
    } catch (e) {
      toast(e instanceof Error ? e.message : '创建失败', 'error');
    } finally { setBusy(false); }
  };

  return (
    <div className="rounded-lg border border-dashed border-slate-300 bg-slate-50/50 p-3 space-y-2.5">
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
        <ProviderField label="名称" hint="仅显示用">
          <input className={inputClass} placeholder="如 Indexer / Search" value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} autoFocus />
        </ProviderField>
        <ProviderField label="模型名称" hint="发给接口的 model 字段">
          <input className={inputClass} placeholder="如 bge-m3" value={draft.model} onChange={e => setDraft({ ...draft, model: e.target.value })} />
        </ProviderField>
      </div>
      <ProviderField label="Base URL" hint="OpenAI 兼容接口">
        <input className={inputClass} placeholder="https://api.example.com/v1/embeddings" value={draft.base_url} onChange={e => setDraft({ ...draft, base_url: e.target.value })} />
      </ProviderField>
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
        <ProviderField label="维度" hint="AUTO 由服务端探测，改维度要重建索引">
          <input className={inputClass} placeholder="AUTO 或 768" value={draft.dim} onChange={e => setDraft({ ...draft, dim: e.target.value })} />
        </ProviderField>
        <ProviderField label="API Key" hint="本地服务可留空">
          <input type="password" className={inputClass} placeholder="留空" value={draft.api_key} onChange={e => setDraft({ ...draft, api_key: e.target.value })} />
        </ProviderField>
      </div>
      <div className="flex items-center gap-2 pt-0.5">
        <button onClick={handleAdd} disabled={busy}
          className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors">
          {busy ? '创建中...' : '创建'}
        </button>
        <button onClick={onCancel} className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors">
          取消
        </button>
      </div>
    </div>
  );
}
