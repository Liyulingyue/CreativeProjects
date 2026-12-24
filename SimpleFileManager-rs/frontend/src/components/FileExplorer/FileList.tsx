import type { MouseEvent, DragEvent } from 'react';
import type { FileNode } from '../../api';
import type { DropTarget } from '../../dropFiles';
import { formatSize, formatDate } from './utils';
import { FileIcon, Icon } from '../ui/Icon';

interface FileListProps {
  items: FileNode[];
  /** A key for the little pictures of this folder. */
  thumbnailToken?: string | null;
  selectedPaths: Set<string>;
  onSelect: (node: FileNode, e: MouseEvent) => void;
  onDoubleClick: (node: FileNode) => void;
  onContextMenu: (e: MouseEvent, node: FileNode) => void;
  onDragStart: (e: DragEvent, node: FileNode) => void;
  onDrop: (e: DragEvent, targetFolder: string) => void;
  onRename: (node: FileNode) => void;
  onDelete: (node: FileNode) => void;
  onDownload: (node: FileNode) => void;
  /** Where a dragged thing would land if it were let go right now. */
  dropTarget: DropTarget | null;
  setDropTarget: (target: DropTarget | null) => void;
  onBack: () => void;
  /** The folder above this one, if there is one. */
  parentPath: string | null;
}

export default function FileList({
  items, thumbnailToken, selectedPaths, onSelect, onDoubleClick, onContextMenu,
  onDragStart, onDrop, onRename, onDelete, onDownload, dropTarget, setDropTarget,
  onBack, parentPath
}: FileListProps) {
  const folders = items.filter(i => i.is_dir);
  const files = items.filter(i => !i.is_dir);
  const isCardTarget = (p: string) => dropTarget?.kind === 'card' && dropTarget.path === p;
  const hoverBtn = 'p-2.5 sm:p-1.5 rounded-md text-slate-400 hover:text-slate-700 hover:bg-slate-100 transition-colors';
  const hoverBtnDanger = 'p-2.5 sm:p-1.5 rounded-md text-slate-400 hover:text-red-600 hover:bg-red-50 transition-colors';

  return (
    <div className="flex flex-col p-3 gap-1">
      {/* Header */}
      <div className="flex items-center px-3 py-2 text-xs font-medium text-slate-400 uppercase tracking-wider border-b border-slate-200">
        <div className="flex-1 ml-9">名称</div>
        <div className="w-24 text-right hidden sm:block">大小</div>
        <div className="w-36 text-right hidden md:block">修改时间</div>
        <div className="w-24 text-right pr-1 hidden sm:block">操作</div>
      </div>

      {/* Back.  The ".." row is also a drop target: dragging a file onto
          it moves that file up one level. */}
      {parentPath && (
        <div
          onClick={onBack}
          onDragOver={(e) => { e.preventDefault(); setDropTarget({ path: parentPath, kind: 'card' }); }}
          onDragLeave={() => setDropTarget(null)}
          onDrop={(e) => { setDropTarget(null); onDrop(e, parentPath); }}
          title="拖到这里移到上一层"
          className={`flex items-center min-h-[44px] px-3 py-2 rounded-lg cursor-pointer transition-colors group border ${
            isCardTarget(parentPath)
              ? 'bg-indigo-50 border-indigo-300'
              : 'border-transparent hover:bg-slate-100'
          }`}
        >
          <div className="w-9 flex items-center"><Icon name="arrowLeft" size={16} className="text-slate-400" /></div>
          <div className="flex-1 text-sm text-slate-500">..</div>
        </div>
      )}

      {/* Folders */}
      {folders.map(folder => {
        const isDragOver = isCardTarget(folder.path);
        const isSelected = selectedPaths.has(folder.path);

        return (
          <div
            key={folder.path}
            draggable
            onDragStart={(e) => onDragStart(e, folder)}
            onDragOver={(e) => { e.preventDefault(); setDropTarget({ path: folder.path, kind: 'card' }); }}
            onDragLeave={() => setDropTarget(null)}
            onDrop={(e) => { setDropTarget(null); onDrop(e, folder.path); }}
            onClick={(e) => onSelect(folder, e)}
            onDoubleClick={() => onDoubleClick(folder)}
            onContextMenu={(e) => onContextMenu(e, folder)}
            className={`group flex items-center px-3 py-2 rounded-lg transition-colors border cursor-pointer ${
              isDragOver
                ? 'bg-indigo-50 border-indigo-300'
                : isSelected
                  ? 'bg-indigo-50 border-transparent'
                  : 'border-transparent hover:bg-slate-50'
            }`}
          >
            <div className="w-9 flex items-center"><FileIcon node={folder} size={20} /></div>
            <div className="flex-1 text-sm text-slate-700 truncate min-w-0">{folder.name}</div>
            <div className="w-24 text-xs text-slate-400 text-right hidden sm:block">—</div>
            <div className="w-36 text-xs text-slate-400 text-right hidden md:block">{formatDate(folder.modified)}</div>
            <div className="w-24 flex justify-end gap-0.5 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 transition-opacity hidden sm:flex">
              <button onClick={(e) => { e.stopPropagation(); onRename(folder); }} className={hoverBtn}><Icon name="edit" size={15} /></button>
              <button onClick={(e) => { e.stopPropagation(); onDelete(folder); }} className={hoverBtnDanger}><Icon name="trash" size={15} /></button>
            </div>
          </div>
        );
      })}

      {/* Files */}
      {files.map(file => {
        const isSelected = selectedPaths.has(file.path);

        return (
          <div
            key={file.path}
            draggable
            // The name is on the element itself so that a test (or a
            // person with a script) can point at a file without
            // guessing from the text.
            data-file-name={file.name}
            data-file-path={file.path}
            onDragStart={(e) => onDragStart(e, file)}
            onClick={(e) => onSelect(file, e)}
            onDoubleClick={() => onDoubleClick(file)}
            onContextMenu={(e) => onContextMenu(e, file)}
            className={`group flex items-center px-3 py-2 rounded-lg transition-colors border ${
              isSelected
                ? 'bg-indigo-50 border-transparent'
                : 'border-transparent hover:bg-slate-50'
            }`}
          >
            <div className="w-9 flex items-center justify-center"><FileIcon node={file} size={20} thumbnail token={thumbnailToken} /></div>
            <div className="flex-1 text-sm text-slate-700 truncate min-w-0">{file.name}</div>
            <div className="w-24 text-xs text-slate-500 text-right hidden sm:block">{formatSize(file.size)}</div>
            <div className="w-36 text-xs text-slate-400 text-right hidden md:block">{formatDate(file.modified)}</div>
            <div className="w-24 flex justify-end gap-0.5 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 transition-opacity hidden sm:flex">
              <button onClick={(e) => { e.stopPropagation(); onDownload(file); }} className={hoverBtn}><Icon name="download" size={15} /></button>
              <button onClick={(e) => { e.stopPropagation(); onRename(file); }} className={hoverBtn}><Icon name="edit" size={15} /></button>
              <button onClick={(e) => { e.stopPropagation(); onDelete(file); }} className={hoverBtnDanger}><Icon name="trash" size={15} /></button>
            </div>
          </div>
        );
      })}
    </div>
  );
}
