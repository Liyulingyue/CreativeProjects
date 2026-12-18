/**
 * A switch with a label and a line of explanation. It lives in the
 * shared ui folder because more than one page has one: the settings
 * page, the index page's recognition sheet.
 */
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
