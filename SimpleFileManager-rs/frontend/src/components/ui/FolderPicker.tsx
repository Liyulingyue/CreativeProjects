import { Sheet } from './Dialog';
import { FolderTree } from './FolderTree';

interface FolderPickerProps {
  open: boolean;
  title?: string;
  onClose: () => void;
  /** Called with the path that was picked. */
  onPick: (path: string) => void;
  /**
   * The paths that are already in use, so the same folder is not
   * added twice.
   */
  existing?: string[];
}

/**
 * Pick a place in the netdisk.
 *
 * Writing the path by hand is a way of getting it wrong: a typo
 * becomes a rule about a place that does not exist, and a rule like
 * that says nothing about anything without anybody noticing.  Here
 * the folders are the ones that are really there.
 *
 * The tree opens one level at a time: a netdisk with a thousand
 * folders in it does not turn into a thousand rows, and the folders
 * nobody is looking for are never even read.
 */
export function FolderPicker({
  open,
  title = '选一个目录',
  onClose,
  onPick,
  existing = [],
}: FolderPickerProps) {
  if (!open) return null;

  const pick = (target: string) => {
    onPick(target);
    onClose();
  };

  return (
    <Sheet open title={title} onClose={onClose} size="lg">
      <div className="space-y-3">
        <div className="border border-slate-200 rounded-lg overflow-hidden max-h-96 overflow-y-auto">
          <FolderTree onPick={pick} existing={existing} includeRoot />
        </div>

        <div className="flex items-center justify-between gap-2">
          <span className="text-[11px] text-slate-400">
            点箭头展开，点名字选中；选中的会填到上面的输入框里。
          </span>
          <button
            onClick={onClose}
            className="px-3 py-1.5 rounded-lg text-xs text-slate-600 hover:bg-slate-100 transition-colors"
          >
            取消
          </button>
        </div>
      </div>
    </Sheet>
  );
}
