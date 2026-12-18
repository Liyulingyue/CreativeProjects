import { useEffect, useState, useCallback } from 'react';
import { fetchServiceHealth, fetchIndexStats } from '../api';
import { Icon } from './ui/Icon';

function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
}

export function ServiceStatus({ collapsed = false }: { collapsed?: boolean }) {
  const [health, setHealth] = useState<{
    llm: boolean;
    llmDetail: string;
    embedding: boolean;
    embeddingDetail: string;
    memoryOk: boolean;
    memoryAvailableMb?: number;
    memoryDetail?: string;
  } | null>(null);
  const [storage, setStorage] = useState<number | null>(null);

  const load = useCallback(async () => {
    try {
      const h = await fetchServiceHealth();
      setHealth({
        llm: h.llm?.ok ?? false,
        llmDetail: h.llm?.detail ?? '',
        embedding: h.embedding?.ok ?? false,
        embeddingDetail: h.embedding?.detail ?? '',
        memoryOk: h.memory?.ok ?? true,
        memoryAvailableMb: h.memory?.available_mb,
        memoryDetail: h.memory?.detail ?? undefined,
      });
    } catch {
      setHealth(null);
    }
    try {
      const stats = await fetchIndexStats();
      setStorage(stats.storage_used);
    } catch {
      // ignore
    }
  }, []);

  useEffect(() => {
    load();
    const timer = setInterval(load, 60000);
    return () => clearInterval(timer);
  }, [load]);

  // A service that was never configured is not a service that is
  // broken. The two are shown differently, so a red light does not
  // send people looking for a fault that is not there.
  const isUnconfigured = (detail: string) => detail.includes('未配置');

  const dot = (ok: boolean, unconfigured: boolean) => (
    <span className={`w-1.5 h-1.5 rounded-full flex-shrink-0 ${
      ok ? 'bg-green-500' : unconfigured ? 'bg-slate-300' : 'bg-red-500'
    }`} />
  );

  const llmTitle = (ok: boolean, detail: string) =>
    ok ? 'LLM 服务正常' : isUnconfigured(detail) ? 'LLM 未配置' : `LLM 服务异常：${detail || '未知原因'}`;
  const embeddingTitle = (ok: boolean, detail: string) =>
    ok ? 'Embedding 服务正常' : isUnconfigured(detail) ? 'Embedding 未配置' : `Embedding 服务异常：${detail || '未知原因'}`;

  // In the icon rail there is no room for labels, so each indicator becomes a
  // bare dot and the meaning moves into its tooltip.
  if (collapsed) {
    return (
      <div className="flex items-center justify-center gap-1.5 pt-2">
        <span title={health ? llmTitle(health.llm, health.llmDetail) : '服务状态未知'}>
          {dot(health?.llm ?? false, isUnconfigured(health?.llmDetail ?? ''))}
        </span>
        <span title={health ? embeddingTitle(health.embedding, health.embeddingDetail) : '服务状态未知'}>
          {dot(health?.embedding ?? false, isUnconfigured(health?.embeddingDetail ?? ''))}
        </span>
      </div>
    );
  }

  return (
    <div className="px-3 pt-2 space-y-1.5">
      <div className="flex items-center gap-2 text-xs text-slate-400">
        {health ? (
          <>
            <span className="flex items-center gap-1" title={llmTitle(health.llm, health.llmDetail)}>
              {dot(health.llm, isUnconfigured(health.llmDetail))} LLM
            </span>
            <span className="flex items-center gap-1" title={embeddingTitle(health.embedding, health.embeddingDetail)}>
              {dot(health.embedding, isUnconfigured(health.embeddingDetail))} Embedding
            </span>
          </>
        ) : (
          <span className="text-slate-300">服务状态未知</span>
        )}
      </div>
      {storage !== null && (
        <div className="flex items-center gap-1.5 text-xs text-slate-400">
          <Icon name="hardDrive" size={12} />
          程序数据 {formatBytes(storage)}
        </div>
      )}
      {health && !health.memoryOk && (
        // The machine is close to the point where the kernel starts
        // killing processes, and it takes this service with it when it
        // does. Say so while there is still time to free something up.
        <div className="text-xs text-amber-600 leading-4"
             title={health.memoryDetail}>
          内存不多了
          {health.memoryAvailableMb !== undefined
            ? `（可用 ${(health.memoryAvailableMb / 1024).toFixed(1)} GB）`
            : ''}
        </div>
      )}
    </div>
  );
}
