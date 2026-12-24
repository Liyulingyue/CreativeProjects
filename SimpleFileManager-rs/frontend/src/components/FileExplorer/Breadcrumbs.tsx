import { Fragment } from 'react';
import type { DragEvent } from 'react';
import type { DropTarget } from '../../dropFiles';
import { Icon } from '../ui/Icon';

interface BreadcrumbProps {
  path: string;
  onNavigate: (path: string) => void;
  /** Move a dragged file into one of the folders along the path. */
  onDrop: (e: DragEvent, folder: string) => void;
  /** Where a dragged file would land, so the right crumb can light up. */
  dropTarget: DropTarget | null;
  setDropTarget: (target: DropTarget | null) => void;
}

export function Breadcrumb({ path, onNavigate, onDrop, dropTarget, setDropTarget }: BreadcrumbProps) {
  if (!path) return null;
  const parts = path.split(/[/\\]/).filter(Boolean);
  const last = parts.length - 1;
  // On a phone a deep path squeezes every crumb down to a few pixels.
  // Middle segments collapse first -- the current directory is the one
  // worth keeping legible.
  const hiddenAt = (i: number) => i !== last && i - parts.length + 1 < -1;

  const isTarget = (folder: string) => dropTarget?.kind === 'crumb' && dropTarget.path === folder;

  /**
   * A crumb takes the file and puts it in that folder.
   *
   * The last crumb is where the file already is, so it is not a target.
   * The drive icon at the front stands for the root, which is not one of
   * the parts and so needs a target of its own.
   */
  const dropProps = (folder: string) => ({
    onDragOver: (e: DragEvent) => {
      // Without preventDefault the browser would navigate to the file
      // that was dropped instead of letting the page handle it.
      e.preventDefault();
      setDropTarget({ path: folder, kind: 'crumb' });
    },
    onDragLeave: () => setDropTarget(null),
    onDrop: (e: DragEvent) => {
      setDropTarget(null);
      onDrop(e, folder);
    },
  });

  return (
    <div className="flex items-center gap-0.5 px-4 py-2 text-sm overflow-x-auto flex-shrink-0">
      <span
        {...(parts.length > 0 ? dropProps('/') : {})}
        title={parts.length > 0 ? '拖到这里移到最上层' : undefined}
        className={`flex-shrink-0 flex items-center rounded px-0.5 -ml-0.5 transition-colors ${
          isTarget('/') ? 'bg-indigo-50 text-indigo-600' : ''
        }`}
      >
        <Icon name="hardDrive" size={14} className={`mr-1 ${isTarget('/') ? 'text-indigo-500' : 'text-slate-400'}`} />
      </span>
      {parts.length === 0 && (
        <span className="font-medium text-slate-700">/</span>
      )}
      {parts.map((part, index) => {
        const partPath = '/' + parts.slice(0, index + 1).join('/');
        const isLast = index === last;
        const hideOnMobile = hiddenAt(index);
        // The separator belongs between two crumbs. When a crumb is hidden
        // on mobile its separator has to go too, or the path reads as a
        // run of empty chevrons: "home > > > > backend > data".
        const showSeparator = index > 0 && !hideOnMobile && !hiddenAt(index - 1);
        return (
          <Fragment key={partPath}>
            {showSeparator && <Icon name="chevronRight" size={14} className="text-slate-300 mx-0.5 flex-shrink-0" />}
            {isLast ? (
              <span className="font-medium text-slate-700 whitespace-nowrap truncate min-w-0">{part}</span>
            ) : (
              <button
                onClick={() => onNavigate(partPath)}
                {...dropProps(partPath)}
                title={`拖到这里移到「${part}」`}
                className={`text-slate-500 hover:text-indigo-600 whitespace-nowrap py-2 sm:py-1.5 transition-colors flex-shrink-0 rounded ${
                  isTarget(partPath) ? 'bg-indigo-50 text-indigo-700' : ''
                } ${hideOnMobile ? 'hidden sm:inline' : ''}`}
              >
                {part}
              </button>
            )}
          </Fragment>
        );
      })}
    </div>
  );
}
