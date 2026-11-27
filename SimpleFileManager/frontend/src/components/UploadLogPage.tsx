import { UploadLogPanel } from './UploadLogPanel';
import { Icon } from './ui/Icon';

/**
 * The upload history, on a page of its own.
 *
 * It used to sit as a card inside the settings, where it was one
 * more thing to scroll past. But it is a history of what people have
 * put on this machine -- a thing one looks at when one wants to know
 * "who put this here, and when", not a setting to be adjusted. A
 * history you have to go hunting for is a history nobody reads.
 */
export function UploadLogPage() {
  return (
    <div className="flex flex-col h-full bg-slate-50">
      <div className="bg-white border-b border-slate-200 px-4 sm:px-6 py-3 flex items-center gap-3 flex-shrink-0">
        <Icon name="upload" size={20} className="text-slate-500 flex-shrink-0" />
        <span className="text-base font-semibold text-slate-800 flex-shrink-0">上传记录</span>
        <span className="hidden sm:block text-xs text-slate-400 truncate">
          谁在什么时候通过本服务上传了什么
        </span>
      </div>

      <div className="flex-1 overflow-y-auto p-4 sm:p-6">
        <div className="max-w-4xl">
          <UploadLogPanel />
        </div>
      </div>
    </div>
  );
}
