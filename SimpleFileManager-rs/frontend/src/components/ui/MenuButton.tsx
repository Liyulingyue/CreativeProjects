import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { Icon } from './Icon';

export interface MenuItem {
  label: string;
  icon?: string;
  /** Red text, for the one item that cannot be undone. */
  danger?: boolean;
  disabled?: boolean;
  /** A line of explanation, shown under the label. */
  hint?: string;
  /** A hairline above this item, to set the destructive one apart. */
  divider?: boolean;
  onClick: () => void;
}

/**
 * A small anchored menu -- the ⋯ button on a row.
 *
 * A row that had one action is fine with a button; a row with five
 * actions is not: five buttons stacked in a column turn one line into
 * a wall.  The primary action stays visible and the rest go in here,
 * behind one ⋯, with the destructive one at the bottom in red.
 *
 * The menu is positioned fixed and clamped to the viewport, because
 * the card it belongs to scrolls inside a container that would clip
 * an absolutely-positioned child.
 */
export function MenuButton({
  items,
  label = '更多操作',
  ariaLabel,
  trigger,
  triggerClassName,
}: {
  items: MenuItem[];
  /** The ⋯ itself has no text; this is the tooltip. */
  label?: string;
  ariaLabel?: string;
  /** What the trigger looks like.  Without it the trigger is the ⋯. */
  trigger?: ReactNode;
  /** The trigger's classes, for a trigger that is a full button. */
  triggerClassName?: string;
}) {
  const [open, setOpen] = useState(false);
  const btnRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    if (!open) return;
    const btn = btnRef.current;
    const menu = menuRef.current;
    if (!btn || !menu) return;
    const b = btn.getBoundingClientRect();
    const m = menu.getBoundingClientRect();
    const margin = 8;
    // Right-aligned with the trigger, clamped inside the viewport so a
    // menu opened near the bottom edge does not fall off the screen.
    const left = Math.max(margin, Math.min(b.right - m.width, window.innerWidth - m.width - margin));
    let top = b.bottom + 4;
    if (top + m.height > window.innerHeight - margin) {
      top = Math.max(margin, b.top - m.height - 4);
    }
    setPos({ left, top });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (menuRef.current?.contains(e.target as Node)) return;
      if (btnRef.current?.contains(e.target as Node)) return;
      setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('mousedown', onDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  return (
    <>
      <button
        ref={btnRef}
        type="button"
        aria-label={ariaLabel ?? label}
        aria-haspopup="menu"
        aria-expanded={open}
        title={label}
        onClick={() => {
          setPos(null);
          setOpen(v => !v);
        }}
        className={
          triggerClassName ??
          `w-7 h-7 flex items-center justify-center rounded-lg transition-colors ${
            open ? 'bg-slate-100 text-slate-600' : 'text-slate-400 hover:bg-slate-100 hover:text-slate-600'
          }`
        }
      >
        {trigger ?? <Icon name="more" size={16} />}
      </button>
      {open && (
        <div
          ref={menuRef}
          role="menu"
          style={{
            left: pos?.left ?? 0,
            top: pos?.top ?? 0,
            visibility: pos ? 'visible' : 'hidden',
          }}
          className="fixed z-50 min-w-[176px] bg-white rounded-xl shadow-popover border border-slate-200 py-1"
        >
          {items.map((item, index) => (
            <div key={index}>
              {item.divider && <div className="my-1 border-t border-slate-100" />}
              <button
                type="button"
                role="menuitem"
                disabled={item.disabled}
                onClick={() => {
                  if (item.disabled) return;
                  setOpen(false);
                  item.onClick();
                }}
                className={`w-full flex items-start gap-2.5 px-3 py-2 text-left text-[13px] transition-colors ${
                  item.disabled
                    ? 'text-slate-300 cursor-not-allowed'
                    : item.danger
                      ? 'text-red-600 hover:bg-red-50'
                      : 'text-slate-700 hover:bg-slate-50'
                }`}
              >
                {item.icon && <Icon name={item.icon} size={15} className="mt-0.5 flex-shrink-0" />}
                <span className="min-w-0">
                  <span className="block leading-snug">{item.label}</span>
                  {item.hint && (
                    <span className="block text-[11px] text-slate-400 leading-snug mt-0.5">{item.hint}</span>
                  )}
                </span>
              </button>
            </div>
          ))}
        </div>
      )}
    </>
  );
}
