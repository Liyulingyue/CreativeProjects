import { useState } from 'react';
import type { AppSettings } from '../../types';
import { useProviders } from '../../hooks/useProviders';
import { useEmbeddingProviders } from '../../hooks/useEmbeddingProviders';
import { Icon } from '../ui/Icon';
import { Advanced, Card, Field, InstantNote, inputClass, ProbeBadge, ProbeDetail, type ProbeResult } from './shared';
import {
  AddEmbeddingProviderForm,
  AddProviderForm,
  EmbeddingProviderRow,
  ProviderRow,
} from './Providers';
import { ServiceRows } from './Services';

interface Props {
  settings: AppSettings;
  set: (patch: Partial<AppSettings>) => void;
  probes: Record<string, ProbeResult | null> | null;
  isTesting: boolean;
  onTest: () => void;
}

export function ModelsSection({ settings, set, probes, isTesting, onTest }: Props) {
  const providersApi = useProviders();
  const embProvidersApi = useEmbeddingProviders();
  const [showAddProvider, setShowAddProvider] = useState(false);
  const [showAddEmbProvider, setShowAddEmbProvider] = useState(false);

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">模型服务</h2>
        <div className="flex-1 h-px bg-slate-200" />
        <button onClick={onTest} disabled={isTesting}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-100 text-slate-700 text-xs font-medium hover:bg-slate-200 disabled:opacity-50 transition-colors">
          <Icon name="zap" size={14} />
          {isTesting ? '测试中...' : '测试连接'}
        </button>
      </div>

      {probes && (
        // What the test found, said plainly. A badge alone leaves the
        // reader guessing which service is unhappy and why.
        <div className="rounded-lg border border-slate-200 bg-white px-4 py-3 space-y-1">
          <div className="text-xs font-medium text-slate-500">测试结果</div>
          {(['llm', 'embedding', 'embedding_search', 'ocr', 'image_embedding'] as const)
            .filter(name => probes[name])
            .map(name => (
              <div key={name} className="flex items-start gap-2">
                <span className="text-xs text-slate-400 w-32 flex-shrink-0 pt-0.5">
                  {{ llm: 'LLM', embedding: '向量(Index)', embedding_search: '向量(Search)', ocr: 'OCR', image_embedding: '图片向量' }[name]}
                </span>
                <ProbeDetail result={probes[name]} />
              </div>
            ))}
          {!(['llm', 'embedding', 'embedding_search', 'ocr', 'image_embedding'] as const).some(name => probes[name]) && (
            <div className="text-xs text-slate-400">还没有配置任何服务。</div>
          )}
        </div>
      )}

      <Card
        icon="bot" tone="text-indigo-500"
        title="LLM 服务（对话 / Agent / 日报）"
        action={probes?.llm ? <ProbeBadge result={probes.llm} /> : undefined}
      >
        {providersApi.isLoading ? (
          <div className="text-xs text-slate-400">加载中...</div>
        ) : (
          <div className="space-y-3">
            <p className="text-xs text-slate-400">
              第一个被创建的 provider 自动成为 <strong className="text-slate-500">main</strong>（新对话的默认模型）。
              聊天顶部下拉可逐条消息切换到任意一个。系统始终至少保留一个 main。
            </p>
            <div className="space-y-2">
              {providersApi.providers.map(p => (
                <ProviderRow
                  key={p.id}
                  provider={p}
                  onSave={(patch) => providersApi.update(p.id, patch).then(() => undefined)}
                  onDelete={() => providersApi.remove(p.id).then(() => undefined)}
                  onSetMain={() => providersApi.setMain(p.id).then(() => undefined)}
                  canDelete={!(p.is_main && providersApi.providers.filter(x => x.is_main).length <= 1)}
                />
              ))}
              {providersApi.providers.length === 0 && (
                <div className="text-xs text-slate-400 px-1">还没有任何服务，点击下方「添加 LLM 服务」创建一个。</div>
              )}
            </div>
            {showAddProvider ? (
              <AddProviderForm
                onAdded={async () => { await providersApi.refresh(); setShowAddProvider(false); }}
                onCancel={() => setShowAddProvider(false)}
              />
            ) : (
              <button
                onClick={() => setShowAddProvider(true)}
                className="w-full flex items-center justify-center gap-1.5 px-3 py-2 rounded-lg border border-dashed border-slate-300 text-sm text-slate-500 hover:border-indigo-300 hover:text-indigo-600 transition-colors"
              >
                <Icon name="plus" size={14} />
                添加 LLM 服务
              </button>
            )}
            <InstantNote>这里的改动保存后立刻生效，不用点顶部的「保存设置」。</InstantNote>
          </div>
        )}
      </Card>

      <Card
        icon="database" tone="text-violet-500"
        title="向量服务（语义检索 / 以文搜图）"
        action={
          <div className="flex items-center gap-1.5">
            {probes?.embedding ? <ProbeBadge result={probes.embedding} /> : null}
            {probes?.embedding_search && embProvidersApi.searchProvider && embProvidersApi.indexProvider?.id !== embProvidersApi.searchProvider.id ? (
              <ProbeBadge result={probes.embedding_search} />
            ) : null}
          </div>
        }
      >
        {embProvidersApi.isLoading ? (
          <div className="text-xs text-slate-400">加载中...</div>
        ) : (
          <div className="space-y-3">
            <p className="text-xs text-slate-400">
              每个 row 独立选 <strong className="text-slate-500">Index</strong> / <strong className="text-slate-500">Search</strong> 角色
              （可同时是两者）。系统当前各取一个：Index 给后台索引器，Search 给查询路径；
              Search 留空时回退到 Index。
            </p>
            <div className="space-y-2">
              {embProvidersApi.providers.map(p => (
                <EmbeddingProviderRow
                  key={p.id}
                  provider={p}
                  canDelete={!(p.is_index && embProvidersApi.providers.filter(x => x.is_index).length <= 1)}
                  onSave={(patch) => embProvidersApi.update(p.id, patch).then(() => undefined)}
                  onDelete={() => embProvidersApi.remove(p.id).then(() => undefined)}
                  onSetIndex={() => embProvidersApi.update(p.id, { is_index: true }).then(() => undefined)}
                  onUnsetIndex={() => embProvidersApi.update(p.id, { is_index: false }).then(() => undefined)}
                  onSetSearch={() => embProvidersApi.update(p.id, { is_search: true }).then(() => undefined)}
                  onUnsetSearch={() => embProvidersApi.update(p.id, { is_search: false }).then(() => undefined)}
                />
              ))}
              {embProvidersApi.providers.length === 0 && (
                <div className="text-xs text-slate-400 px-1">还没有任何向量服务，点击下方「添加向量服务」创建一个。</div>
              )}
            </div>
            {showAddEmbProvider ? (
              <AddEmbeddingProviderForm
                onAdded={async () => { await embProvidersApi.refresh(); setShowAddEmbProvider(false); }}
                onCancel={() => setShowAddEmbProvider(false)}
              />
            ) : (
              <button
                onClick={() => setShowAddEmbProvider(true)}
                className="w-full flex items-center justify-center gap-1.5 px-3 py-2 rounded-lg border border-dashed border-slate-300 text-sm text-slate-500 hover:border-indigo-300 hover:text-indigo-600 transition-colors"
              >
                <Icon name="plus" size={14} />
                添加向量服务
              </button>
            )}
            <InstantNote>这里的改动保存后立刻生效，不用点顶部的「保存设置」。</InstantNote>
          </div>
        )}
      </Card>

      <Card
        icon="camera" tone="text-teal-500"
        title="OCR 与图片向量"
        action={
          <div className="flex items-center gap-1.5">
            {probes?.ocr ? <ProbeBadge result={probes.ocr} /> : null}
            {probes?.image_embedding ? <ProbeBadge result={probes.image_embedding} /> : null}
          </div>
        }
      >
        <div className="space-y-3">
          <p className="text-xs text-slate-400">
            这两个服务各只有一个地址，不是可以并列添加的 provider，所以各占一行。
            留空就沿用部署时设置的环境变量。
          </p>
          <ServiceRows onChanged={onTest} />
        </div>
      </Card>

      <Advanced title="回复长度上限" hint="一般不用改">
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <Field label="最大输出 tokens" hint="对话与 Agent 单次回复的默认上限，默认 4096">
            <input type="number" min={512} step={128} className={inputClass} value={settings.max_output_tokens}
              onChange={e => set({ max_output_tokens: Math.max(512, Number(e.target.value)) })} />
          </Field>
          <Field label="日报输出 tokens" hint="日报可更长，默认 4096">
            <input type="number" min={512} step={128} className={inputClass} value={settings.digest_max_tokens}
              onChange={e => set({ digest_max_tokens: Math.max(512, Number(e.target.value)) })} />
          </Field>
        </div>
        <p className="text-xs text-slate-400">
          不限制时模型会一直生成到自然结束，容易挤掉后续对话的上下文空间。
          注意该上限<strong className="text-slate-500">包含模型的思考过程</strong>，设得过小会导致回复空白，建议不低于 1024。
          某个 provider 单独填了「最大生成 tokens」时，以那个为准。
        </p>
      </Advanced>
    </div>
  );
}
