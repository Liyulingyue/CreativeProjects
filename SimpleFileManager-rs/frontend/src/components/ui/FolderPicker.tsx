import { useEffect, useState } from 'react';
import { fetchTree, type TreeNode } from '../../api';
import { Icon } from './Icon';
import { Sheet } from './Dialog';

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
 * The list is read one level at a time, so a netdisk with a thousand
 * folders in it does not turn into a thousand rows.
 */
export function FolderPicker({
  open,
  title = '选一个目录',
  onClose,
  onPick,
  existing = [],
}: FolderPickerProps) {
  const [path, setPath] = useState('/');
  const [entries, setEntries] = useState<TreeNode[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setPath('/');
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setLoading(true);
    setError(null);
    fetchTree(path, 1)
      .then(node => {
        if (!alive) return;
        setEntries(node.children ?? []);
      })
      .catch(e => {
        if (!alive) return;
        setEntries([]);
        setError(e instanceof Error ? e.message : '读不出来');
      })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [open, path]);

  if (!open) return null;

  const up = path === '/' ? null : path.replace(/\/[^/]*$/, '') || '/';
  const pick = (target: string) => {
    onPick(target);
    onClose();
  };

  return (
    <Sheet open title={title} onClose={onClose} size="lg">
      <div className="space-y-3">
        <div className="flex items-center gap-2">
          <button
            onClick={() => up && setPath(up)}
            disabled={!up}
            className="px-2.5 py-1.5 rounded-lg border border-slate-200 text-xs text-slate-600 hover:bg-slate-50 disabled:opacity-40 disabled:cursor-not-allowed transition-colors flex-shrink-0"
          >
            上一级
          </button>
          <code className="flex-1 min-w-0 text-xs font-mono bg-slate-50 border border-slate-200 rounded px-2 py-1.5 truncate">
            {path}
          </code>
        </div>

        <div className="border border-slate-200 rounded-lg overflow-hidden">
          {loading && (
            <div className="px-3 py-4 text-xs text-slate-400 text-center">读中...</div>
          )}
          {!loading && error && (
            <div className="px-3 py-4 text-xs text-red-600 text-center">{error}</div>
          )}
          {!loading && !error && entries.length === 0 && (
            <div className="px-3 py-4 text-xs text-slate-400 text-center">这里没有东西</div>
          )}
          {!loading && !error && entries.length > 0 && (
            <div className="max-h-72 overflow-y-auto divide-y divide-slate-100">
              {entries.map(entry => {
                const already = existing.includes(entry.path);
                return (
                  <div key={entry.path} className="flex items-center gap-2 px-3 py-2 hover:bg-slate-50">
                    <button
                      onClick={() => entry.is_dir && setPath(entry.path)}
                      disabled={!entry.is_dir}
                      className="flex items-center gap-2 flex-1 min-w-0 text-left disabled:cursor-default"
                    >
                      <Icon
                        name={entry.is_dir ? 'folder' : 'file'}
                        size={16}
                        className={entry.is_dir ? 'text-amber-500 flex-shrink-0' : 'text-slate-400 flex-shrink-0'}
                      />
                      <span className="text-sm text-slate-700 truncate">{entry.name}</span>
                      {already && (
                        <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 flex-shrink-0">
                          已经有一条
                        </span>
                      )}
                    </button>
                    <button
                      onClick={() => pick(entry.path)}
                      className="px-2 py-1 rounded text-[11px] text-indigo-600 hover:bg-indigo-50 transition-colors flex-shrink-0"
                    >
                      选它
                    </button>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between gap-2">
          <span className="text-[11px] text-slate-400">
            选中的会填到上面的输入框里，你自己决定加到哪张表
          </span>
          <div className="flex gap-2">
            <button
              onClick={onClose}
              className="px-3 py-1.5 rounded-lg text-xs text-slate-600 hover:bg-slate-100 transition-colors"
            >
              取消
            </button>
            <button
              onClick={() => pick(path)}
              className="px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 transition-colors"
            >
              选现在这个目录
            </button>
          </div>
        </div>
      </div>
    </Sheet>
  );
}
