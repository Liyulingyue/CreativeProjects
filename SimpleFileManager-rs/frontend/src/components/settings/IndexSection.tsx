import { useState } from 'react';
import { authFetch } from '../../auth';
import type { AppSettings } from '../../types';
import { useToast } from '../ui/Toast';
import { ConfirmDialog } from '../ui/Dialog';
import { Advanced, Card, Field, Toggle, inputClass } from './shared';
import { ExcludeDirsField } from './ExcludeDirsField';

interface Props {
  settings: AppSettings;
  set: (patch: Partial<AppSettings>) => void;
}

export function IndexSection({ settings, set }: Props) {
  const { toast } = useToast();
  const [confirmClearIndex, setConfirmClearIndex] = useState(false);
  const [isClearingIndex, setIsClearingIndex] = useState(false);

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">索引与自动化</h2>
        <div className="flex-1 h-px bg-slate-200" />
      </div>

      <Card icon="clipboard" tone="text-amber-500" title="自动索引">
        <div className="space-y-3">
          <Toggle
            checked={settings.auto_index_enabled}
            onChange={() => set({ auto_index_enabled: !settings.auto_index_enabled })}
            label="自动索引"
            hint="后台轮询扫描并自动向量化新文件"
          />
          <p className="text-xs text-slate-400">
            关掉也可以用：在「索引管理」页点「立即扫描」手动跑一次。
            扫描件识别同样是手动触发，照片要不要一起认在那个弹层里设置。
          </p>
          <Field label="回收站保留天数" hint="0 = 永不自动删除（默认）">
            <div className="flex flex-wrap items-center gap-2">
              <input type="number" min={0} className={`${inputClass} w-28`} value={settings.trash_retention_days ?? 0}
                onChange={e => set({ trash_retention_days: Math.max(0, Number(e.target.value)) })} />
              <div className="flex flex-wrap gap-1.5">
                {[
                  { days: 0, label: '永不删除' },
                  { days: 7, label: '7 天' },
                  { days: 30, label: '30 天' },
                  { days: 90, label: '90 天' },
                ].map(option => (
                  <button
                    key={option.days}
                    onClick={() => set({ trash_retention_days: option.days })}
                    className={`px-2.5 py-1 rounded-lg text-xs font-medium transition-colors ${
                      (settings.trash_retention_days ?? 0) === option.days
                        ? 'bg-indigo-600 text-white'
                        : 'bg-white border border-slate-200 text-slate-600 hover:bg-slate-50'
                    }`}
                  >
                    {option.label}
                  </button>
                ))}
              </div>
            </div>
          </Field>
          <Field label="不索引的目录" hint="存储根里的相对路径">
            <ExcludeDirsField
              value={settings.index_exclude_dirs ?? []}
              onChange={dirs => set({ index_exclude_dirs: dirs })} />
          </Field>
          <p className="text-xs text-slate-400">
            这些目录里的文件照常在网盘里，能浏览、能下载、能按文件名找到；
            只是不会被读进搜索索引——扫描时连目录都不进，省的是时间和盘上的 IO。
          </p>
          <p className="text-xs text-slate-400">
            默认是<strong className="text-slate-600">永不删除</strong>：回收站里的东西一直留着，
            要清空得自己去回收站点「清空回收站」。填了天数之后，超过期限的文件会被后台自动清理，
            清理记录写在回收站页面底部。
          </p>
          <div className="pt-2 border-t border-slate-100 flex items-center justify-between gap-3">
            <div className="text-xs text-slate-400">只删除索引，不删除文件；下次扫描会重新建立。</div>
            <button
              onClick={() => setConfirmClearIndex(true)}
              disabled={isClearingIndex}
              className="flex-shrink-0 px-3 py-1.5 rounded-lg bg-red-50 text-red-600 text-xs font-medium hover:bg-red-100 disabled:opacity-40 transition-colors">
              {isClearingIndex ? '清空中...' : '清空索引'}
            </button>
          </div>
        </div>
      </Card>

      <Advanced title="索引与 Agent 的内部参数" hint="一般不用改">
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <Field label="扫描间隔" hint="秒，最低 30">
            <input type="number" min={30} className={inputClass} value={settings.index_interval}
              onChange={e => set({ index_interval: Number(e.target.value) })} />
          </Field>
          <Field label="防抖窗口" hint="秒">
            <input type="number" min={0} className={inputClass} value={settings.index_debounce_seconds}
              onChange={e => set({ index_debounce_seconds: Number(e.target.value) })} />
          </Field>
          <Field label="Agent 步数" hint="单次最大循环">
            <input type="number" min={1} className={inputClass} value={settings.max_agent_steps}
              onChange={e => set({ max_agent_steps: Number(e.target.value) })} />
          </Field>
          <Field label="上下文窗口" hint="tokens">
            <input type="number" min={2000} step={1000} className={inputClass} value={settings.max_context_tokens}
              onChange={e => set({ max_context_tokens: Math.max(2000, Number(e.target.value)) })} />
          </Field>
        </div>
        <p className="text-xs text-slate-400">
          上下文窗口请填模型实际支持的值（32768 / 131072 / 1048576 …）。系统会预留一部分 token 给模型回复，
          超出后自动把最旧的对话压缩为摘要。
        </p>
      </Advanced>

      <ConfirmDialog
        open={confirmClearIndex}
        title="清空所有索引"
        message="确定要清空所有索引吗？此操作不可恢复，但不会删除任何文件。"
        onConfirm={async () => {
          setIsClearingIndex(true);
          try {
            const res = await authFetch('/api/rag/clear', { method: 'DELETE' });
            if (!res.ok) throw new Error('清空失败');
            toast('索引已清空', 'success');
          } catch (e) {
            toast(e instanceof Error ? e.message : '清空失败', 'error');
          } finally {
            setIsClearingIndex(false);
            setConfirmClearIndex(false);
          }
        }}
        onCancel={() => setConfirmClearIndex(false)}
        danger
      />
    </div>
  );
}
