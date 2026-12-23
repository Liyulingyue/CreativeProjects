import { useState } from 'react';
import { changePassword } from '../../auth';
import { useToast } from '../ui/Toast';
import { Card, Field, inputClass } from './shared';
import { ApiTokensCard } from './ApiTokensCard';

export function SecuritySection({
  hasPassword,
  isAdmin,
  sandboxEnabled = false,
  onSandboxEnabled,
}: {
  hasPassword: boolean;
  isAdmin: boolean;
  /** The master switch for the sandbox. */
  sandboxEnabled?: boolean;
  onSandboxEnabled?: (enabled: boolean) => void;
}) {
  const { toast } = useToast();
  const [oldPwd, setOldPwd] = useState('');
  const [newPwd, setNewPwd] = useState('');
  const [isChangingPwd, setIsChangingPwd] = useState(false);

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">安全</h2>
        <div className="flex-1 h-px bg-slate-200" />
      </div>

      <Card icon="shield" tone="text-green-500" title={hasPassword ? '修改密码' : '设置密码'}>
        <div className="space-y-3">
          {!hasPassword && (
            <div className="text-xs text-slate-500 bg-amber-50 rounded-lg px-3 py-2">
              当前未设置密码，所有人可直接访问。设置后所有 API 请求需要登录 token。
            </div>
          )}
          {hasPassword && (
            <Field label="旧密码">
              <input type="password" className={inputClass} value={oldPwd} onChange={e => setOldPwd(e.target.value)} />
            </Field>
          )}
          <Field label={hasPassword ? '新密码' : '密码'} hint="至少 4 个字符">
            <input type="password" className={inputClass} value={newPwd} onChange={e => setNewPwd(e.target.value)} />
          </Field>
          <button
            onClick={async () => {
              if (newPwd.length < 4) { toast('密码至少 4 个字符', 'error'); return; }
              setIsChangingPwd(true);
              try {
                const result = await changePassword(oldPwd, newPwd);
                setOldPwd(''); setNewPwd('');
                toast(result.message || '密码已设置', 'success');
              } catch (e) {
                toast(e instanceof Error ? e.message : '操作失败', 'error');
              } finally { setIsChangingPwd(false); }
            }}
            disabled={isChangingPwd || newPwd.length < 4 || (hasPassword && !oldPwd)}
            className="px-4 py-2 rounded-lg bg-indigo-600 text-white text-sm font-medium hover:bg-indigo-700 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
          >
            {isChangingPwd ? '保存中...' : hasPassword ? '更新密码' : '设置密码'}
          </button>
        </div>
      </Card>

      <ApiTokensCard
        isAdmin={isAdmin}
        sandboxEnabled={sandboxEnabled}
        onSandboxEnabled={onSandboxEnabled}
      />
    </div>
  );
}
