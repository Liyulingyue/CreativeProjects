import { useEffect, useState } from 'react';
import { fetchServiceEndpoints, updateServiceEndpoints } from '../../api';
import { useToast } from '../ui/Toast';
import { Icon } from '../ui/Icon';
import { inputClass, ProviderField } from './shared';

/**
 * One service that lives at a single address: OCR, and the
 * image-embedding service behind "search pictures with a sentence".
 *
 * These are not provider lists. There is one OCR service and one image
 * service, each with one address, so a row with two fields is the whole
 * thing. The values are saved on the spot, like the provider rows.
 */
export function ServiceRow({
  label,
  hint,
  value,
  envValue,
  onSave,
  placeholder,
  apiKeyValue,
  onSaveApiKey,
}: {
  label: string;
  hint: string;
  value: string;
  /** What the deployment supplies, used when the field is left empty. */
  envValue: string;
  onSave: (address: string) => Promise<void>;
  placeholder: string;
  /** The OCR service also has a key. The image one does not. */
  apiKeyValue?: string;
  onSaveApiKey?: (key: string) => Promise<void>;
}) {
  const { toast } = useToast();
  const [editing, setEditing] = useState(false);
  const [address, setAddress] = useState(value);
  const [apiKey, setApiKey] = useState(apiKeyValue ?? '');
  const [busy, setBusy] = useState(false);

  // The row shows what the server has. When the value changes under it
  // (the page was reloaded, another admin saved), the draft follows.
  useEffect(() => { setAddress(value); }, [value]);
  useEffect(() => { setApiKey(apiKeyValue ?? ''); }, [apiKeyValue]);

  const effective = value.trim() || envValue.trim();

  const handleSave = async () => {
    setBusy(true);
    try {
      await onSave(address.trim());
      if (onSaveApiKey) await onSaveApiKey(apiKey);
      setEditing(false);
      toast(`${label}已保存`, 'success');
    } catch (e) {
      toast(e instanceof Error ? e.message : '保存失败', 'error');
    } finally { setBusy(false); }
  };

  if (editing) {
    return (
      <div className="rounded-lg border border-slate-200 bg-white p-3 space-y-2.5">
        <ProviderField label="服务地址" hint="只填到端口或路径，不要填 /ocr 这类接口名">
          <input className={inputClass} placeholder={placeholder} value={address}
            onChange={e => setAddress(e.target.value)} />
        </ProviderField>
        {onSaveApiKey && (
          <ProviderField label="API Key" hint="本地服务可以留空">
            <input type="password" className={inputClass} placeholder="留空" value={apiKey}
              onChange={e => setApiKey(e.target.value)} />
          </ProviderField>
        )}
        <div className="flex items-center gap-2 pt-0.5">
          <button onClick={handleSave} disabled={busy}
            className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-40 transition-colors">
            {busy ? '保存中...' : '保存'}
          </button>
          <button onClick={() => { setEditing(false); setAddress(value); setApiKey(apiKeyValue ?? ''); }}
            className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-600 text-xs font-medium hover:bg-slate-200 transition-colors">
            取消
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="rounded-lg border border-slate-200 bg-white p-3 flex items-start gap-3">
      <div className="flex-1 min-w-0">
        <div className="flex items-center gap-2">
          <span className="font-medium text-sm text-slate-800">{label}</span>
          {effective ? (
            <span className="text-[10px] px-1.5 py-0.5 rounded bg-green-50 text-green-700 font-medium flex-shrink-0">已配置</span>
          ) : (
            <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 font-medium flex-shrink-0">未配置</span>
          )}
        </div>
        <div className="text-[11px] text-slate-400 font-mono truncate mt-0.5">
          {effective || '还没有地址'}
        </div>
        <div className="text-[11px] text-slate-400 mt-0.5">{hint}</div>
        {!value.trim() && envValue.trim() && (
          <div className="text-[11px] text-slate-400 mt-0.5">
            现在用的是部署时设置的环境变量，改成别的地址就会用这里填的。
          </div>
        )}
      </div>
      <div className="flex items-center gap-1 flex-shrink-0">
        <button onClick={() => setEditing(true)}
          className="px-2 py-1 rounded text-xs text-slate-600 hover:bg-slate-100 transition-colors">
          编辑
        </button>
        {effective && (
          <button onClick={async () => {
            try {
              await onSave('');
              if (onSaveApiKey) await onSaveApiKey('');
              toast(`${label}已清空`, 'success');
            } catch (e) {
              toast(e instanceof Error ? e.message : '清空失败', 'error');
            }
          }}
            className="px-2 py-1 rounded text-xs text-slate-400 hover:bg-red-50 hover:text-red-600 transition-colors"
            title="清空后回退到部署时设置的环境变量">
            清除
          </button>
        )}
      </div>
    </div>
  );
}

/**
 * The two single-address services. They live on the same page as the
 * model providers, because from the user's side they are the same kind
 * of thing: somewhere else that this program asks for work.
 */
export function ServiceRows({
  onChanged,
}: {
  /** Called after a save, so the caller can re-run the probes. */
  onChanged?: () => void;
}) {
  const { toast } = useToast();
  const [endpoints, setEndpoints] = useState<{
    ocr_base_url: string;
    ocr_api_key: string;
    image_embedding_base_url: string;
    ocr_env_url: string;
    image_embedding_env_url: string;
  } | null>(null);

  useEffect(() => {
    fetchServiceEndpoints()
      .then(setEndpoints)
      .catch(e => toast(e instanceof Error ? e.message : '读取服务地址失败', 'error'));
  }, [toast]);

  if (!endpoints) {
    return <div className="text-xs text-slate-400">加载中...</div>;
  }

  const save = async (patch: Parameters<typeof updateServiceEndpoints>[0]) => {
    const saved = await updateServiceEndpoints(patch);
    setEndpoints(current => (current ? { ...current, ...saved } : current));
    onChanged?.();
  };

  return (
    <div className="space-y-2">
      <ServiceRow
        label="OCR 识别服务"
        hint="把扫描件 PDF 和照片里的字读出来，在「索引管理」页手动触发。"
        placeholder="http://192.168.0.10:9000"
        value={endpoints.ocr_base_url}
        envValue={endpoints.ocr_env_url}
        apiKeyValue={endpoints.ocr_api_key}
        onSave={address => save({ ocr_base_url: address })}
        onSaveApiKey={key => save({ ocr_api_key: key })}
      />
      <ServiceRow
        label="图片向量服务"
        hint="给图片算向量，用一句话搜照片；没有它，「以文搜图」用不了。"
        placeholder="http://192.168.0.10:8000"
        value={endpoints.image_embedding_base_url}
        envValue={endpoints.image_embedding_env_url}
        onSave={address => save({ image_embedding_base_url: address })}
      />
      <p className="text-xs text-slate-400 flex items-center gap-1.5">
        <Icon name="zap" size={12} />
        这里的改动保存后立刻生效，不用点顶部的「保存设置」。
      </p>
    </div>
  );
}
