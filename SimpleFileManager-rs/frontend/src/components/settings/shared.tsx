import { cloneElement, isValidElement, useId } from 'react';
import { Icon } from '../ui/Icon';
import type { ServiceProbe } from '../../api';

/** What the server reports when a service is probed. */
export type ProbeResult = ServiceProbe;

export const inputClass =
  'w-full px-3 py-2 rounded-lg border border-slate-200 bg-slate-50 text-sm focus:outline-none focus:ring-2 focus:ring-indigo-400/30 focus:border-indigo-400 transition-all';

export function Field({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  // The label is tied to the control, not merely printed above it, so
  // clicking the text focuses the field and a screen reader announces
  // the two together.
  const id = useId();
  const control = isValidElement(children)
    ? cloneElement(children as React.ReactElement<{ id?: string }>, { id })
    : children;
  return (
    <div>
      <label htmlFor={id} className="block text-sm font-medium text-slate-700 mb-1">{label}</label>
      {control}
      {hint && <div className="text-xs text-slate-400 mt-1">{hint}</div>}
    </div>
  );
}

export function Toggle({ checked, onChange, label, hint }: { checked: boolean; onChange: () => void; label: string; hint: string }) {
  return (
    <div className="flex items-center justify-between gap-3 p-3 bg-slate-50 rounded-lg">
      <div className="min-w-0">
        <div className="text-sm font-medium text-slate-700">{label}</div>
        <div className="text-xs text-slate-400">{hint}</div>
      </div>
      <button
        onClick={onChange}
        role="switch"
        aria-checked={checked}
        aria-label={label}
        className={`relative flex-shrink-0 rounded-full transition-colors
          after:content-[''] after:absolute after:-inset-y-2.5 after:-inset-x-2.5 ${checked ? 'bg-indigo-600' : 'bg-slate-300'}`}
        style={{ width: '40px', height: '22px' }}
      >
        <span
          className="absolute top-0.5 left-0.5 w-4 h-4 rounded-full bg-white shadow transition-transform"
          style={{ transform: checked ? 'translateX(18px)' : 'translateX(0)' }}
        />
      </button>
    </div>
  );
}

export function Card({ icon, tone, title, children, action }: {
  icon: string; tone: string; title: string; children: React.ReactNode; action?: React.ReactNode;
}) {
  return (
    <section className="bg-white rounded-lg border border-slate-200 p-5">
      <div className="flex items-center justify-between gap-3 mb-4">
        <div className="text-base font-semibold text-slate-700 flex items-center gap-2">
          <Icon name={icon} size={18} className={tone} />
          {title}
        </div>
        {action}
      </div>
      {children}
    </section>
  );
}

/**
 * A labelled field for the provider forms. The main Field component is
 * sized for a settings page, which is too tall for a row that expands
 * in place, so this one is compact. The label is always there: a
 * placeholder disappears the moment the field is focused, which leaves
 * a filled-in form with nothing to tell the fields apart.
 */
export function ProviderField({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <label className="block">
      <span className="block text-[11px] font-medium text-slate-500 mb-1">{label}</span>
      {children}
      {hint && <span className="block text-[10px] text-slate-400 mt-0.5 leading-snug">{hint}</span>}
    </label>
  );
}

export function ProbeBadge({ result }: { result: ProbeResult }) {
  return (
    <div className={`flex items-center gap-1.5 px-2 py-1 rounded-md text-xs ${result.ok ? 'bg-green-50 text-green-700' : 'bg-red-50 text-red-700'}`}
         title={result.detail || (result.ok ? '正常' : '异常')}>
      <Icon name={result.ok ? 'checkCircle' : 'alert'} size={13} />
      <span>{result.ok ? '正常' : '异常'}</span>
      {result.ok && result.latency_ms !== undefined && (
        <span className="text-slate-400">{result.latency_ms}ms</span>
      )}
    </div>
  );
}

/**
 * A collapsed block for the knobs nobody touches every day. The
 * details/summary pair is used instead of a JS toggle so the block
 * keeps its state through a page reload without another piece of
 * persisted UI state.
 */
export function Advanced({ title, hint, children }: { title: string; hint?: string; children: React.ReactNode }) {
  return (
    <details className="group rounded-lg border border-slate-200 bg-slate-50/60">
      <summary
        className="flex items-center gap-2 px-3 py-2.5 cursor-pointer list-none text-sm font-medium text-slate-600 hover:text-slate-900 [&::-webkit-details-marker]:hidden"
      >
        <Icon name="chevronRight" size={14} className="transition-transform group-open:rotate-90" />
        {title}
        {hint && <span className="text-xs font-normal text-slate-400">{hint}</span>}
      </summary>
      <div className="px-3 pb-3 pt-1 space-y-3">{children}</div>
    </details>
  );
}

/**
 * The note that says "these settings are different from the others":
 * they take effect the moment you change them, so they do not wait for
 * the save button.
 */
export function InstantNote({ children }: { children: React.ReactNode }) {
  return (
    <p className="text-xs text-slate-400 flex items-center gap-1.5">
      <Icon name="zap" size={12} />
      {children}
    </p>
  );
}
