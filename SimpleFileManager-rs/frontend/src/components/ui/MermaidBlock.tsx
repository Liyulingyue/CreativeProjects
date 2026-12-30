import { useCallback, useEffect, useState } from 'react';
import { Icon } from './Icon';

/**
 * A mermaid diagram, drawn.
 *
 * Mermaid turns a diagram written in text into an SVG.  The text is
 * what a person writes and what a model writes; the picture is what a
 * person wants to look at.
 *
 * Three things matter here, and they are all about not being a hazard:
 *
 * - **The library is loaded only when a diagram shows up.**  It is a
 *   large library, and a page that has no diagram in it should not
 *   pay for it.  The import is inside the effect, so the download
 *   happens on demand.
 * - **The diagram text is not trusted.**  It comes off a disk, and
 *   whoever could write that file could put something in it.  The
 *   library is put in its strictest mode: no scripts, no click
 *   handlers, no `javascript:` links in the picture it draws.
 * - **A diagram that cannot be drawn is not an error.**  It is shown
 *   as the text it was, which is what the reader would have seen
 *   before.  A malformed diagram is a thing that happens; it must not
 *   take the page down with it.
 */

/** The largest diagram that is worth trying to draw. */
const MAX_SOURCE_CHARS = 200_000;

/** Where the rendered SVG is put in the page, so it can be found again. */
let diagramSeq = 0;

type MermaidApi = {
  render: (id: string, text: string) => Promise<{ svg: string }>;
  initialize: (config: Record<string, unknown>) => void;
};

let mermaidPromise: Promise<MermaidApi> | null = null;

/**
 * The library, loaded once and kept.
 *
 * The import is dynamic, so the code is fetched the first time a
 * diagram appears and never again.  A second diagram waits for the
 * first one instead of asking for the library twice.
 */
function loadMermaid(): Promise<MermaidApi> {
  if (!mermaidPromise) {
    mermaidPromise = import('mermaid')
      .then(mod => {
        const mermaid = mod.default as unknown as MermaidApi;
        mermaid.initialize({
          startOnLoad: false,
          // The strictest of the three levels: the picture cannot
          // carry a script or a click handler, and `javascript:` links
          // are refused.  A diagram is a picture, and a picture on a
          // page is not allowed to act.
          securityLevel: 'strict',
          theme: 'default',
          // The picture is drawn inside a page that already has a
          // width; letting mermaid pick its own makes it overflow.
          useMaxWidth: true,
        });
        return mermaid;
      })
      .catch(err => {
        // A failed import must not be remembered as a success: the
        // next diagram tries again.
        mermaidPromise = null;
        throw err;
      });
  }
  return mermaidPromise;
}

export interface MermaidBlockProps {
  /** The diagram, as written. */
  code: string;
  /** The name of the file it came from, for the "save as" button. */
  name?: string;
  /**
   * Where in the document the diagram is.
   *
   * A document can hold several diagrams, and they all want to be
   * saved under the name of the document -- so the position is part
   * of the name, and no two of them end up with the same one.
   */
  at?: number;
}

export function MermaidBlock({ code, name, at }: MermaidBlockProps) {
  const [svg, setSvg] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [showSource, setShowSource] = useState(false);

  const draw = useCallback(async () => {
    const mermaid = await loadMermaid();
    // Every drawing gets its own id.  Mermaid puts the id into the
    // SVG it produces, and it uses the id to find the scratch element
    // it draws in -- two drawings with the same id on one page fight
    // over it, and the second one fails for no visible reason.
    const { svg: out } = await mermaid.render(`mermaid-${++diagramSeq}`, code);
    return out;
  }, [code]);

  useEffect(() => {
    let alive = true;
    setSvg(null);
    setFailed(null);
    if (code.length > MAX_SOURCE_CHARS) {
      setFailed('这段图太长了，画不出来');
      return;
    }
    draw()
      .then(out => { if (alive) setSvg(out); })
      .catch(err => {
        if (!alive) return;
        // The message is shown to the reader as "this is not a
        // diagram" rather than as a stack trace: the reader wants to
        // know that the picture is not coming, not why the parser
        // gave up.
        setFailed(err instanceof Error ? err.message : '这段不是一张能画的图');
      });
    return () => { alive = false; };
  }, [code, draw]);

  // A diagram that cannot be drawn is shown as the text it was.  That
  // is what the reader saw before, and it is still true.
  if (failed) {
    return (
      <div className="my-3 rounded-lg border border-amber-200 bg-amber-50/60 p-3">
        <div className="mb-2 flex items-center gap-1.5 text-xs text-amber-700">
          <Icon name="alert" size={14} />
          <span>这段画不出来，显示源码：</span>
        </div>
        <pre className="!m-0 !bg-transparent !p-0 text-xs text-slate-700">{code}</pre>
      </div>
    );
  }

  return (
    <div className="my-3">
      <div className="rounded-lg border border-slate-200 bg-white p-3">
        {svg ? (
          <div
            className="mermaid-diagram overflow-x-auto"
            dangerouslySetInnerHTML={{ __html: svg }}
          />
        ) : (
          <div className="flex items-center justify-center py-6 text-xs text-slate-400">
            <div className="loading-spinner mr-2" />
            <span>画图中...</span>
          </div>
        )}
        <div className="mt-2 flex items-center gap-2 border-t border-slate-100 pt-2">
          <button
            onClick={() => setShowSource(v => !v)}
            className="px-2 py-0.5 rounded text-xs text-slate-500 hover:bg-slate-100 transition-colors"
          >
            {showSource ? '收起源码' : '看源码'}
          </button>
          {svg && (
            <button
              onClick={() => saveSvg(svg, name, at)}
              className="flex items-center gap-1 px-2 py-0.5 rounded text-xs text-slate-500 hover:bg-slate-100 transition-colors"
            >
              <Icon name="download" size={12} />存成 SVG
            </button>
          )}
        </div>
      </div>
      {showSource && (
        <pre className="mt-2 overflow-x-auto rounded-lg bg-slate-800 p-3 text-xs leading-relaxed text-slate-200">
          {code}
        </pre>
      )}
    </div>
  );
}

/**
 * Save the drawn picture as a file.
 *
 * A report that goes into Word or PDF needs the picture as a picture,
 * and the drawing that was just made is a picture already.
 */
function saveSvg(svg: string, name?: string, at?: number) {
  try {
    const blob = new Blob([svg], { type: 'image/svg+xml;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    const base = (name || 'diagram').replace(/\.[^.]+$/, '');
    // Several diagrams in one document would otherwise all want the
    // same file name, and each one would quietly replace the last.
    link.download = at ? `${base}-${at}.svg` : `${base}.svg`;
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    // The address is not needed a moment later, but revoking it too
    // early cancels the download in some browsers.
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  } catch {
    // A browser that refuses the download is not worth an error
    // message: the picture is on the screen either way.
  }
}
