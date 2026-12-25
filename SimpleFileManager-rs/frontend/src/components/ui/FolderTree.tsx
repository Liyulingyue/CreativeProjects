import { useCallback, useEffect, useState } from 'react';
import { fetchTree, type TreeNode } from '../../api';
import { Icon } from './Icon';

export interface FolderTreeProps {
  /** The paths that are already chosen. */
  selected?: string[];
  /** Several at a time: clicking a row adds or takes it away. */
  multiple?: boolean;
  /** One at a time: clicking a row picks it. */
  onPick?: (path: string) => void;
  /** Several at a time: clicking a row toggles it. */
  onToggle?: (path: string) => void;
  /** Paths that are used somewhere else, so the same folder is not
   *  added twice. */
  existing?: string[];
  /** What to say when the netdisk has no folders at all. */
  emptyHint?: string;
  /** Whether the top of the netdisk itself can be picked. */
  includeRoot?: boolean;
}

/**
 * The folders of the netdisk, opened one level at a time.
 *
 * A netdisk with ten thousand folders is not something to show all at
 * once: the list of everything is long, and most of it is not what
 * the person opening it is looking for.  So the tree starts at the
 * top, and a folder is only read when it is opened -- the arrow next
 * to a folder fetches that folder's own children and shows them
 * underneath.
 *
 * Opening and choosing are two different things: the arrow opens a
 * folder, the name picks it.
 */
export function FolderTree({
  selected = [],
  multiple = false,
  onPick,
  onToggle,
  existing = [],
  emptyHint = '网盘里还没有子文件夹。',
  includeRoot = false,
}: FolderTreeProps) {
  // What each opened folder holds, by the folder's path.  Kept after
  // it is closed, so opening the same folder again is instant.
  const [childrenOf, setChildrenOf] = useState<Record<string, TreeNode[]>>({});
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [loading, setLoading] = useState<Record<string, boolean>>({});
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (path: string) => {
    setLoading(prev => ({ ...prev, [path]: true }));
    try {
      const node = await fetchTree(path, 1);
      const dirs = (node.children ?? []).filter(child => child.is_dir);
      setChildrenOf(prev => ({ ...prev, [path]: dirs }));
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : '读不出来');
    } finally {
      setLoading(prev => {
        const next = { ...prev };
        delete next[path];
        return next;
      });
    }
  }, []);

  useEffect(() => { void load('/'); }, [load]);

  const toggle = (path: string) => {
    if (expanded[path]) {
      setExpanded(prev => ({ ...prev, [path]: false }));
      return;
    }
    setExpanded(prev => ({ ...prev, [path]: true }));
    if (!childrenOf[path]) void load(path);
  };

  const level = (parent: string, depth: number) => {
    const kids = childrenOf[parent];
    if (!kids) return null;
    if (kids.length === 0) {
      return depth > 0 ? (
        <div className="pl-6 py-1 text-[11px] text-slate-400">这个文件夹里没有子文件夹</div>
      ) : null;
    }
    return (
      <div className={depth > 0 ? 'ml-4 border-l border-slate-100 pl-1' : ''}>
        {kids.map(node => {
          const isSelected = selected.includes(node.path);
          // A folder under one that is already chosen comes along with
          // it, so it shows as chosen and cannot be un-chosen on its
          // own -- taking the parent away takes this one too.
          const covered = selected.some(
            other => other !== node.path && node.path.startsWith(`${other}/`),
          );
          const isExisting = existing.includes(node.path);
          const open = !!expanded[node.path];
          const known = childrenOf[node.path];
          const hasChildren = known ? known.length > 0 : true;
          return (
            <div key={node.path}>
              <div
                className={`flex items-center gap-1 px-1.5 py-1 rounded-lg transition-colors ${
                  isSelected || covered ? 'bg-indigo-50' : 'hover:bg-slate-50'
                }`}
              >
                <button
                  onClick={() => toggle(node.path)}
                  title={open ? '收起' : '展开'}
                  className="w-5 h-5 flex items-center justify-center rounded text-slate-400 hover:text-slate-600 hover:bg-slate-100 flex-shrink-0 transition-colors"
                >
                  {loading[node.path] ? (
                    <span className="text-[10px] leading-none">…</span>
                  ) : hasChildren ? (
                    <Icon name={open ? 'chevronDown' : 'chevronRight'} size={13} />
                  ) : (
                    <span className="w-[13px]" />
                  )}
                </button>
                <button
                  onClick={() => {
                    if (covered) return;
                    if (multiple) onToggle?.(node.path);
                    else onPick?.(node.path);
                  }}
                  className={`flex items-center gap-1.5 flex-1 min-w-0 text-left text-sm ${
                    isSelected || covered ? 'text-indigo-700 font-medium' : 'text-slate-700'
                  }`}
                >
                  <Icon
                    name={open ? 'folderOpen' : 'folder'}
                    size={14}
                    className="text-amber-500 flex-shrink-0"
                  />
                  <span className="truncate" title={node.path}>{node.name}</span>
                  {isExisting && (
                    <span className="text-[10px] px-1.5 py-0.5 rounded bg-slate-100 text-slate-500 flex-shrink-0">
                      已经有一条
                    </span>
                  )}
                </button>
                {(isSelected || covered) && (
                  <Icon name="check" size={14} className="text-indigo-600 flex-shrink-0" />
                )}
              </div>
              {open && level(node.path, depth + 1)}
            </div>
          );
        })}
      </div>
    );
  };

  if (error) {
    return <div className="px-3 py-4 text-xs text-red-600 text-center">{error}</div>;
  }
  if (!childrenOf['/']) {
    return <div className="px-3 py-4 text-xs text-slate-400 text-center">正在读目录…</div>;
  }
  const rootRow = includeRoot ? (
    <div
      className={`flex items-center gap-1 px-1.5 py-1 rounded-lg mb-1 transition-colors ${
        selected.includes('/') ? 'bg-indigo-50' : 'hover:bg-slate-50'
      }`}
    >
      <span className="w-5 h-5 flex-shrink-0" />
      <button
        onClick={() => {
          if (multiple) onToggle?.('/');
          else onPick?.('/');
        }}
        className={`flex items-center gap-1.5 flex-1 min-w-0 text-left text-sm ${
          selected.includes('/') ? 'text-indigo-700 font-medium' : 'text-slate-700'
        }`}
      >
        <Icon name="folderOpen" size={14} className="text-amber-500 flex-shrink-0" />
        <span className="truncate">网盘根目录</span>
      </button>
      {selected.includes('/') && <Icon name="check" size={14} className="text-indigo-600 flex-shrink-0" />}
    </div>
  ) : null;

  if (childrenOf['/'].length === 0) {
    return (
      <div className="py-1">
        {rootRow}
        <div className="px-3 py-4 text-xs text-slate-400 text-center">{emptyHint}</div>
      </div>
    );
  }
  return (
    <div className="py-1">
      {rootRow}
      {level('/', 0)}
    </div>
  );
}
