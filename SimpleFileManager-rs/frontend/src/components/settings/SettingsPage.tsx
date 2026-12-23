import { useEffect, useMemo, useRef, useState } from 'react';
import { fetchCurrentUser, fetchSettings, testConnections, updateSettings } from '../../api';
import { checkAuthStatus } from '../../auth';
import type { AppSettings } from '../../types';
import { Icon } from '../ui/Icon';
import { ModelsSection } from './ModelsSection';
import { IndexSection } from './IndexSection';
import { ColdBackupSection } from './ColdBackupSection';
import { UsersSection } from './UsersSection';
import { SecuritySection } from './SecuritySection';
import { InfoSection } from './InfoSection';
import { AuditSection } from './AuditSection';
import type { ProbeResult } from './shared';

type TabId = 'models' | 'index' | 'backup' | 'users' | 'security' | 'info' | 'audit';

const TABS: { id: TabId; label: string; icon: string; adminOnly: boolean }[] = [
  { id: 'models', label: '模型服务', icon: 'bot', adminOnly: true },
  { id: 'index', label: '索引与自动化', icon: 'database', adminOnly: true },
  { id: 'backup', label: '冷备', icon: 'archive', adminOnly: true },
  { id: 'users', label: '用户与权限', icon: 'shield', adminOnly: true },
  { id: 'security', label: '安全', icon: 'key', adminOnly: false },
  { id: 'info', label: '信息', icon: 'info', adminOnly: true },
  { id: 'audit', label: '审计', icon: 'clock', adminOnly: true },
];

export function SettingsPage() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [isSaving, setIsSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [hasPassword, setHasPassword] = useState(false);
  const [probes, setProbes] = useState<Record<string, ProbeResult | null> | null>(null);
  const [isTesting, setIsTesting] = useState(false);
  const [tab, setTab] = useState<TabId>('models');
  // The service's own settings are the administrator's business. When
  // somebody else opens this page they are told so, rather than being
  // shown a form whose every button is refused.
  const [isAdmin, setIsAdmin] = useState<boolean | null>(null);
  // Snapshot of the settings as loaded from the server, so the save
  // handler can tell which fields actually changed since page open.
  const initialSettingsRef = useRef<AppSettings | null>(null);

  useEffect(() => {
    fetchCurrentUser().then(u => setIsAdmin(u.is_admin)).catch(() => setIsAdmin(false));
  }, []);

  // An ordinary user has nothing to see on the other tabs, so the page
  // starts on the one that is theirs.
  useEffect(() => {
    if (isAdmin === false) setTab('security');
  }, [isAdmin]);

  useEffect(() => {
    (async () => {
      try {
        const s = await fetchSettings();
        setSettings(s);
        initialSettingsRef.current = s;
      } catch (e) { console.error('Failed:', e); }
    })();
    checkAuthStatus().then(s => setHasPassword(s.has_password)).catch(() => {});
  }, []);

  const set = (patch: Partial<AppSettings>) => { if (settings) setSettings({ ...settings, ...patch }); };

  // Fields the admin can change here are few, and every one of them is
  // a plain setting. A page that shows one button that saves "the
  // settings" while other cards save themselves on the spot is the
  // sort of thing people stop trusting, so the button says plainly
  // whether there is anything to save.
  const dirty = useMemo(() => {
    if (!settings || !initialSettingsRef.current) return false;
    return JSON.stringify(settings) !== JSON.stringify(initialSettingsRef.current);
  }, [settings]);

  const handleSave = async () => {
    if (!settings) return;
    setIsSaving(true); setMessage(null);
    try {
      const saved = await updateSettings(settings);
      setSettings(saved);
      initialSettingsRef.current = saved;
      setMessage('已保存并即时生效');
    } catch (e) {
      setMessage(e instanceof Error ? e.message : '保存失败');
    } finally { setIsSaving(false); }
  };

  const handleTestConnection = async () => {
    setIsTesting(true);
    setProbes(null);
    try {
      setProbes(await testConnections());
    } catch (e) {
      console.error('Failed:', e);
    } finally { setIsTesting(false); }
  };

  if (!settings) return <div className="flex items-center justify-center h-full text-slate-400">加载中...</div>;

  const visibleTabs = TABS.filter(t => !t.adminOnly || isAdmin === true);
  // While the admin flag is still being fetched the tab strip is
  // incomplete; fall back to the first tab that is actually there.
  const activeTab = visibleTabs.some(t => t.id === tab) ? tab : visibleTabs[0].id;

  return (
    <div className="flex flex-col h-full bg-slate-50">
      <div className="bg-white border-b border-slate-200 px-4 sm:px-6 py-3 flex items-center justify-between gap-3 flex-shrink-0">
        <div className="flex items-center gap-2">
          <Icon name="settings" size={20} className="text-indigo-600" />
          <span className="text-base font-semibold text-slate-800">设置</span>
        </div>
        {isAdmin === true && (
          <button onClick={handleSave} disabled={isSaving || !dirty}
            className={`px-4 py-2 rounded-lg text-sm font-medium transition-colors disabled:cursor-not-allowed ${
              dirty
                ? 'bg-indigo-600 text-white hover:bg-indigo-700'
                : 'bg-slate-100 text-slate-400'
            }`}>
            {isSaving ? '保存中...' : dirty ? '保存设置' : '已保存'}
          </button>
        )}
      </div>

      {/* The tab strip replaces the one long scroll: the four areas of
          the settings are different kinds of business, and the user
          usually only cares about one of them. */}
      <div className="bg-white border-b border-slate-200 px-4 sm:px-6 flex items-center gap-1 overflow-x-auto flex-shrink-0">
        {visibleTabs.map(t => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            className={`flex items-center gap-1.5 px-3 py-2.5 text-sm font-medium border-b-2 -mb-px transition-colors whitespace-nowrap ${
              activeTab === t.id
                ? 'border-indigo-600 text-indigo-700'
                : 'border-transparent text-slate-500 hover:text-slate-800'
            }`}
          >
            <Icon name={t.icon} size={15} />
            {t.label}
          </button>
        ))}
      </div>

      {message && <div className="px-4 sm:px-6 py-2 bg-indigo-50 text-indigo-700 text-sm">{message}</div>}

      <div className="flex-1 overflow-y-auto p-4 sm:p-6">
        <div className="space-y-4">
          {isAdmin === false && activeTab !== 'security' && (
            <div className="rounded-lg border border-amber-200 bg-amber-50 px-4 py-3 text-sm text-amber-800">
              只有管理员可以修改服务设置。你可以在这里改自己的密码。
            </div>
          )}

          {activeTab === 'models' && isAdmin === true && (
            <ModelsSection
              settings={settings}
              set={set}
              probes={probes}
              isTesting={isTesting}
              onTest={handleTestConnection}
            />
          )}
          {activeTab === 'index' && isAdmin === true && (
            <IndexSection settings={settings} set={set} />
          )}
          {activeTab === 'backup' && isAdmin === true && (
            <ColdBackupSection
              settings={settings}
              set={set}
              savedPath={initialSettingsRef.current?.cold_backup_path ?? ''}
            />
          )}
          {activeTab === 'users' && isAdmin === true && (
            <UsersSection />
          )}
          {activeTab === 'security' && (
            <SecuritySection
              hasPassword={hasPassword}
              isAdmin={isAdmin === true}
              sandboxEnabled={settings.key_sandbox_enabled === true}
              onSandboxEnabled={v => set({ key_sandbox_enabled: v })}
            />
          )}
          {activeTab === 'info' && isAdmin === true && (
            <InfoSection storagePath={settings.storage_path} dataPath={settings.data_path} />
          )}
          {activeTab === 'audit' && isAdmin === true && <AuditSection />}
        </div>
      </div>

      <div className="text-xs text-slate-400 text-center pb-4 pt-2">
        模型服务、向量服务里的改动即时生效；本页其余项目要等顶部的「保存设置」。
      </div>
    </div>
  );
}
