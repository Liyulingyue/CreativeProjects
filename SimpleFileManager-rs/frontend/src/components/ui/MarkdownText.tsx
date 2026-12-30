import { memo } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { MermaidBlock } from './MermaidBlock';

/**
 * Renders model output as markdown, without ever mangling raw content.
 *
 * The distinction matters: LLM replies legitimately contain `**`, `##` and
 * `- `, but a text file preview or a JSON tool result that happens to contain
 * a stray asterisk must be shown verbatim -- rendering it would silently
 * change what the file actually says.
 *
 * `force` pins the decision for call sites that know the source: `model` for
 * generated prose, `plain` for anything read back from disk or a tool payload,
 * `file` for a file whose extension says it is markdown.
 */
export type TextSource = 'auto' | 'model' | 'plain' | 'file';

/**
 * Models wrap their answer in a ```markdown fence when a prompt merely says
 * "use markdown format". Rendering that verbatim shows a code block containing
 * markdown source, which is the bug this unwraps.
 */
function stripFence(text: string): string {
  const m = text.match(/^\s*```(?:markdown|md)?[ \t]*\r?\n([\s\S]*?)\r?\n?```\s*$/i);
  return m ? m[1] : text;
}

/** Heuristic for `auto`: does this look like markdown rather than plain prose? */
export function looksLikeMarkdown(text: string): boolean {
  const t = stripFence(text);
  if (/^\s*```/.test(t)) return true;
  return [
    /^#{1,6}\s+\S/m, // heading
    /^\s*[-*+]\s+\S/m, // bullet
    /^\s*\d+\.\s+\S/m, // ordered list
    /^\s*>\s+\S/m, // blockquote
    /^\s*\|.+\|\s*$/m, // table
    /\*\*.+?\*\*/s, // bold
    /`[^`\n]+`/, // inline code
    /\[[^\]]+\]\([^)]+\)/, // link
  ].some((re) => re.test(t));
}

/**
 * The text of a markdown node, walked all the way down.
 *
 * The html of a code block is the text it holds, but the tree it sits in
 * has the text broken into pieces -- one per line, usually -- and they
 * have to be put back together in order.
 */
function textOf(node: unknown): string {
  if (!node || typeof node !== 'object') return '';
  const n = node as { type?: string; value?: string; children?: unknown[] };
  if (n.type === 'text') return n.value ?? '';
  if (n.type === 'code') return n.value ?? '';
  if (!n.children) return '';
  return n.children.map(textOf).join('');
}

/** Whether a node is a code block marked as mermaid. */
function isMermaidCode(node: unknown): boolean {
  if (!node || typeof node !== 'object') return false;
  const n = node as { type?: string; tagName?: string; properties?: Record<string, unknown> };
  if (n.type !== 'element' || n.tagName !== 'code') return false;
  const className = n.properties?.className;
  const classes = Array.isArray(className) ? className : [];
  return classes.includes('language-mermaid');
}

export interface MarkdownTextProps {
  children: string;
  source?: TextSource;
  className?: string;
  /**
   * The name a saved diagram gets.
   *
   * It is the name of the file the text came from, so that a diagram
   * saved as SVG is called after the document it belongs to.
   */
  diagramName?: string;
}

function MarkdownTextImpl({
  children,
  source = 'auto',
  className = '',
  diagramName,
}: MarkdownTextProps) {
  const useMarkdown =
    source === 'model' ||
    source === 'file' ||
    (source === 'auto' && looksLikeMarkdown(children));

  if (!useMarkdown) {
    return <div className={`whitespace-pre-wrap break-words ${className}`}>{children}</div>;
  }

  // A model wrapping its answer in a fence is a habit to undo. A file
  // that happens to contain a fence is content, and unwrapping it would
  // show the reader something the file does not say.
  const body = source === 'file' ? children : stripFence(children);

  return (
    <div className={`markdown-body break-words ${className}`}>
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        components={{
          // Links must not navigate the app away, and user content is
          // untrusted: no raw HTML, no javascript: targets.
          a: ({ href, children: kids }) => (
            <a href={href} target="_blank" rel="noopener noreferrer">
              {kids}
            </a>
          ),
          // A fenced ```mermaid block is a diagram, and a diagram is
          // meant to be looked at.
          //
          // It is caught at the `pre` rather than at the `code`,
          // because a fenced block arrives wrapped in a `pre` -- and a
          // `pre` around a picture is a picture in a monospaced box
          // with a dark background.  The library is loaded only when
          // a diagram turns up; a block that cannot be drawn shows its
          // own source instead.
          pre: ({ node, children: kids }) => {
            const first = node?.children?.[0];
            if (isMermaidCode(first)) {
              return (
                <MermaidBlock
                  code={textOf(first).replace(/\n$/, '')}
                  name={diagramName}
                  at={node?.position?.start?.line}
                />
              );
            }
            return <pre>{kids}</pre>;
          },
        }}
      >
        {body}
      </ReactMarkdown>
    </div>
  );
}

export const MarkdownText = memo(MarkdownTextImpl);
