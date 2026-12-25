import { useEffect, useRef, useState } from 'react';
import { Icon } from '../ui/Icon';
import { FolderTree } from '../ui/FolderTree';
import { inputClass } from './shared';

interface Props {
  value: string[];
  onChange: (next: string[]) => void;
  /** The Field component ties the label to its control, so the id goes
   *  to the text input inside. */
  id?: string;
}

/**
 * The paths are relative to the storage root: `未归档`, not
 * `/srv/sda/netdisk/未归档`. The leading slash and the trailing one
 * are both dropped, so that a path copied out of the file manager
 * still means the same thing here.
 */
function normalize(raw: string): string {
  return raw.trim().replace(/^\/+/, '').replace(/\/+$/, '');
}

function unacceptable(path: string): string | null {
  if (!path) return null;
  if (path.includes('..')) return '不能带 .. ：那会指到网盘外面去';
  if (path.includes('\\')) return '用 / 分隔目录';
  return null;
}

/**
 * The directories that are kept out of the index.
 *
 * Each one is a tag: it is there, it can be taken away.  The list of
 * directories comes from the netdisk itself, so the paths are picked
 * rather than typed -- but typing still works, for a directory that is
 * deeper than the tree goes.
 *
 * The tree opens one level at a time: a netdisk with a thousand
 * folders in it does not turn into a thousand rows, and the folders
 * nobody is looking for are never read at all.
 */
export function ExcludeDirsField({ value, onChange, id }: Props) {
  const [draft, setDraft] = useState('');
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const boxRef = useRef<HTMLDivElement>(null);

  // Clicking anywhere else closes the list.
  useEffect(() => {
    if (!open) return;
    const onDoc = (e: MouseEvent) => {
      if (!boxRef.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onDoc);
    return () => document.removeEventListener('mousedown', onDoc);
  }, [open]);

  const add = (raw: string) => {
    const path = normalize(raw);
    const problem = unacceptable(path);
    if (problem) {
      setError(problem);
      return;
    }
    if (!path) return;
    if (!value.includes(path)) onChange([...value, path]);
    setDraft('');
    setError(null);
  };

  const remove = (path: string) => onChange(value.filter(v => v !== path));

  return (
    <div className="relative" ref={boxRef}>
      {value.length > 0 && (
        <div className="flex flex-wrap gap-1.5 mb-2">
          {value.map(path => (
            <span
              key={path}
              className="inline-flex items-center gap-1 pl-2 pr-1 py-1 rounded-full bg-indigo-50 text-indigo-700 text-xs">
              <Icon name="folder" size={12} />
              <span className="max-w-[16rem] truncate" title={path}>{path}</span>
              <button
                type="button"
                onClick={() => remove(path)}
                title="去掉这个目录"
                className="p-0.5 rounded-full hover:bg-indigo-100 text-indigo-400 hover:text-indigo-700 transition-colors">
                <Icon name="x" size={12} />
              </button>
            </span>
          ))}
        </div>
      )}

      <div className="flex gap-2">
        <input
          id={id}
          className={inputClass}
          value={draft}
          spellCheck={false}
          placeholder="输入路径后回车，或从右边挑一个"
          onChange={e => { setDraft(e.target.value); setError(null); }}
          onKeyDown={e => {
            if (e.key === 'Enter') {
              e.preventDefault();
              add(draft);
            }
          }} />
        <button
          type="button"
          onClick={() => setOpen(o => !o)}
          className="flex-shrink-0 px-3 py-2 rounded-lg border border-slate-200 bg-white text-sm text-slate-600 hover:bg-slate-50 hover:border-slate-300 transition-colors flex items-center gap-1.5">
          <Icon name="folderOpen" size={14} />
          挑选
          <Icon name="chevronDown" size={12} className={open ? 'rotate-180 transition-transform' : 'transition-transform'} />
        </button>
      </div>

      {open && (
        <div className="absolute z-20 mt-1 w-full max-h-72 overflow-y-auto rounded-lg border border-slate-200 bg-white shadow-lg py-1">
          <FolderTree
            existing={value.map(p => `/${p}`)}
            onPick={path => { add(path); setOpen(false); }}
          />
        </div>
      )}

      {error && <div className="text-xs text-red-500 mt-1">{error}</div>}
    </div>
  );
}
