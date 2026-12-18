import { UsersPanel } from '../UsersPanel';
import { Card } from './shared';

export function UsersSection() {
  return (
    <div className="space-y-4">
      <div className="flex items-center gap-3">
        <h2 className="text-xs font-semibold text-slate-400 uppercase tracking-wider">用户与权限</h2>
        <div className="flex-1 h-px bg-slate-200" />
      </div>

      <Card icon="shield" tone="text-indigo-500" title="用户与目录权限">
        <p className="text-xs text-slate-400 mb-3">
          每个人有自己的账号和密码。默认情况下大家都能查看和修改全部文件；
          对某个目录设置限制后，它下面的所有内容都跟着受限，最精确的那条算数。
          管理员不受任何限制，所以总有办法改回来。
        </p>
        <UsersPanel />
      </Card>
    </div>
  );
}
