import { useState } from 'react';
import type { DragEvent } from 'react';
import type { TreeNode } from '../api';
import type { DropTarget } from '../dropFiles';
import { Icon } from './ui/Icon';

interface SidebarProps {
  tree: TreeNode | null;
  onNavigate: (path: string) => void;
  currentPath: string;
  mobileOpen?: boolean;
  /** Mobile drawer only: the scrim is not an obvious dismiss target. */
  onClose?: () => void;
  collapsed?: boolean;
  onToggleCollapse?: () => void;
  /** Tree leaves are files; opening them means previewing, not browsing. */
  onOpenFile?: (node: TreeNode) => void;
  /** Move a dragged file into a folder of the tree. */
  onDrop?: (e: DragEvent, folder: string) => void;
  dropTarget?: DropTarget | null;
  setDropTarget?: (target: DropTarget | null) => void;
}

interface TreeItemProps {
  node: TreeNode;
  level: number;
  currentPath: string;
  onNavigate: (path: string) => void;
  onOpenFile?: (node: TreeNode) => void;
  onDrop?: (e: DragEvent, folder: string) => void;
  dropTarget?: DropTarget | null;
  setDropTarget?: (target: DropTarget | null) => void;
}

function TreeItem({ node, level, currentPath, onNavigate, onOpenFile, onDrop, dropTarget, setDropTarget }: TreeItemProps) {
  // The tree starts folded: a wide tree on a slow disk is a lot of
  // reading for something nobody asked for yet.
  const [expanded, setExpanded] = useState(false);
  const isActive = currentPath === node.path;
  const hasChildren = node.children && node.children.length > 0;
  // A folder in the tree is a place to put a file, so it takes drops.
  const isTarget = !!onDrop && node.is_dir && dropTarget?.kind === 'tree' && dropTarget.path === node.path;

  const handleClick = () => {
    if (node.is_dir) {
      if (hasChildren) setExpanded(!expanded);
      onNavigate(node.path);
    } else if (onOpenFile) {
      onOpenFile(node);
    }
  };

  return (
    <div>
      <div
        className={`flex items-center gap-1 py-1.5 pr-2 rounded-md cursor-pointer text-sm transition-colors ${
          isTarget ? 'bg-indigo-50 text-indigo-700 font-medium' : isActive ? 'bg-indigo-50 text-indigo-700 font-medium' : 'text-slate-600 hover:bg-slate-100'
        }`}
        style={{ paddingLeft: `${level * 10 + 8}px` }}
        onClick={handleClick}
        onDragOver={(e) => {
          if (!onDrop || !node.is_dir) return;
          e.preventDefault();
          setDropTarget?.({ path: node.path, kind: 'tree' });
        }}
        onDragLeave={() => setDropTarget?.(null)}
        onDrop={(e) => {
          if (!onDrop || !node.is_dir) return;
          e.preventDefault();
          e.stopPropagation();
          setDropTarget?.(null);
          onDrop(e, node.path);
        }}
      >
        {hasChildren ? (
          <button
            onClick={(e) => { e.stopPropagation(); setExpanded(!expanded); }}
            className="w-4 -my-2 py-2 flex items-center justify-center text-slate-400 flex-shrink-0 hover:text-slate-600"
          >
            <Icon name={expanded ? 'chevronDown' : 'chevronRight'} size={14} />
          </button>
        ) : (
          <span className="w-4 flex-shrink-0" />
        )}
        <Icon name="folder" size={16} className={isActive ? 'text-indigo-500 flex-shrink-0' : 'text-amber-500 flex-shrink-0'} />
        <span className="flex-1 min-w-0 truncate">{node.name}</span>
      </div>
      {hasChildren && expanded && (
        <div>
          {node.children!.map((child) => (
            <TreeItem key={child.path} node={child} level={level + 1} currentPath={currentPath} onNavigate={onNavigate} onOpenFile={onOpenFile} onDrop={onDrop} dropTarget={dropTarget} setDropTarget={setDropTarget} />
          ))}
        </div>
      )}
    </div>
  );
}

export function Sidebar({ tree, onNavigate, currentPath, mobileOpen = false, onClose, collapsed = false, onToggleCollapse, onOpenFile, onDrop, dropTarget, setDropTarget }: SidebarProps) {
  return (
    <>
      {/* Desktop: collapses to a narrow handle so the folder tree does not
          compete with the app nav rail for width on 1280px screens. */}
      {collapsed ? (
        <button
          onClick={onToggleCollapse}
          title="展开文件夹栏"
          aria-label="展开文件夹栏"
          className="hidden lg:flex flex-shrink-0 w-7 items-start justify-center pt-3 text-slate-400 hover:text-indigo-600 transition-colors"
        >
          <Icon name="chevronRight" size={16} />
        </button>
      ) : (
        <div className="hidden lg:flex w-56 bg-white border-r border-slate-200 flex-col overflow-hidden flex-shrink-0">
          <SidebarContent
            tree={tree}
            onNavigate={onNavigate}
            currentPath={currentPath}
            onToggleCollapse={onToggleCollapse}
            onOpenFile={onOpenFile}
            onDrop={onDrop}
            dropTarget={dropTarget}
            setDropTarget={setDropTarget}
          />
        </div>
      )}

      {/* Mobile drawer */}
      {mobileOpen && (
        <div className="fixed left-0 top-0 bottom-0 z-40 w-72 max-w-[85vw] bg-white border-r border-slate-200 flex flex-col lg:hidden shadow-popover">
          {/* Tapping the scrim is not an obvious way to dismiss a drawer, so
              give it a real close button. */}
          <div className="flex items-center justify-end px-2 pt-2 lg:hidden">
            <button
              onClick={onClose}
              aria-label="关闭文件夹栏"
              className="p-2.5 -mr-1 rounded-lg text-slate-400 hover:text-slate-600 hover:bg-slate-100 transition-colors"
            >
              <Icon name="x" size={18} />
            </button>
          </div>
          <SidebarContent tree={tree} onNavigate={onNavigate} currentPath={currentPath} onOpenFile={onOpenFile} onDrop={onDrop} dropTarget={dropTarget} setDropTarget={setDropTarget} />
        </div>
      )}
    </>
  );
}

function SidebarContent({ tree, onNavigate, currentPath, onToggleCollapse, onOpenFile, onDrop, dropTarget, setDropTarget }: { tree: TreeNode | null; onNavigate: (p: string) => void; currentPath: string; onToggleCollapse?: () => void; onOpenFile?: (node: TreeNode) => void; onDrop?: (e: DragEvent, folder: string) => void; dropTarget?: DropTarget | null; setDropTarget?: (t: DropTarget | null) => void }) {
  return (
    <>
      <div className="px-4 py-2.5 text-xs font-semibold text-slate-400 uppercase tracking-wider border-b border-slate-100 flex items-center gap-2">
        <Icon name="folder" size={14} />
        <span className="flex-1">文件夹</span>
        {onToggleCollapse && (
          <button
            onClick={onToggleCollapse}
            title="收起文件夹栏"
            aria-label="收起文件夹栏"
            className="hidden lg:flex p-1.5 rounded-lg hover:bg-slate-100 hover:text-indigo-600 transition-colors"
          >
            <Icon name="chevronRight" size={16} className="rotate-180" />
          </button>
        )}
      </div>
      <div className="flex-1 overflow-y-auto px-2 py-1.5">
        {!tree ? (
          <div className="flex items-center justify-center py-8 text-slate-400 text-sm">加载中...</div>
        ) : (
          <TreeItem node={tree} level={0} currentPath={currentPath} onNavigate={onNavigate} onOpenFile={onOpenFile} onDrop={onDrop} dropTarget={dropTarget} setDropTarget={setDropTarget} />
        )}
      </div>
    </>
  );
}

