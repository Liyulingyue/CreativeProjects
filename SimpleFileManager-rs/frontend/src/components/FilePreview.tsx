import { useEffect, useMemo, useState, useRef, useCallback } from 'react';
import {
  fetchFileContent, fetchFilePreview, fetchStreamUrl, fetchInlineUrl, downloadFile,
  type FileNode, type FileContent, type FilePreviewData,
} from '../api';
import {
  isImageFile, isTextFile, isDocumentFile, isMediaFile, isVideoFile, isAudioFile, formatSize,
} from './FileExplorer/utils';
import { authFetch } from '../auth';
import { Icon } from './ui/Icon';
import { MarkdownText } from './ui/MarkdownText';

interface FilePreviewProps {
  node: FileNode;
  /**
   * The other media files of the same folder: what plays next.
   *
   * A folder of audiobooks is one long thing to listen to, not thirty
   * separate files.  The list is what makes "next" possible.
   */
  playlist?: FileNode[];
  onClose: () => void;
}

const SEGMENT_CHARS = 50000;

function formatChars(n: number): string {
  if (n >= 10000) return `${(n / 10000).toFixed(1)} 万字`;
  return `${n} 字`;
}

export function FilePreview({ node, playlist, onClose }: FilePreviewProps) {
  const [content, setContent] = useState<string | null>(null);
  const [blobUrl, setBlobUrl] = useState<string | null>(null);
  const blobUrlRef = useRef<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [nextOffset, setNextOffset] = useState<number | null>(null);
  const [totalChars, setTotalChars] = useState(0);
  // A document the server extracted, and a spreadsheet's grid.
  const [preview, setPreview] = useState<FilePreviewData | null>(null);
  // A URL the media player can fetch without an Authorization header.
  const [mediaUrl, setMediaUrl] = useState<string | null>(null);
  // A file the browser cannot play: a codec it does not know, or a
  // playback address that has run out.  The player says so instead of
  // sitting there with a broken control bar.
  const [mediaError, setMediaError] = useState<string | null>(null);
  // Which track is playing.  It is remembered together with the file
  // that was opened, so opening another file starts over from it.
  const [trackChoice, setTrackChoice] = useState<{ owner: string; path: string } | null>(null);
  // Whether the list of tracks is showing.
  const [showTracks, setShowTracks] = useState(false);
  // A PDF is shown by the browser's own reader. The URL is the one
  // that says "show it" rather than "save it" -- with the other one
  // the browser saves the file and the page stays blank.
  const [inlineUrl, setInlineUrl] = useState<string | null>(null);
  // The text the server pulled out of a PDF, for when the reader is
  // not what is wanted.
  const [pdfText, setPdfText] = useState<string | null>(null);
  const [pdfMode, setPdfMode] = useState<'reader' | 'text'>('reader');
  // A markdown file can be read or shown as it is. People open one to
  // read it, so reading is the default, but the source is one click
  // away for the times when the source is the point -- checking a
  // command in a README, or a fence that did not render the way it
  // was meant to.
  const [mdMode, setMdMode] = useState<'rendered' | 'raw'>('rendered');

  const scrollRef = useRef<HTMLDivElement>(null);
  const nextOffsetRef = useRef<number | null>(null);
  const loadingMoreRef = useRef(false);
  const pathRef = useRef(node.path);
  // The player element, so a new track can be started on its own.
  const mediaRef = useRef<HTMLAudioElement | HTMLVideoElement | null>(null);
  // Whether the next track should start playing by itself: it should
  // when the last one ran to its end, or when the user picked it.
  const resumeRef = useRef(false);

  nextOffsetRef.current = nextOffset;

  const isImg = isImageFile(node);
  const isPdf = node.extension.toLowerCase() === '.pdf';
  const isText = isTextFile(node);
  const isDoc = isDocumentFile(node) && !isPdf;
  const isVideo = isVideoFile(node);
  const isAudio = isAudioFile(node);
  const isMedia = isVideo || isAudio;
  // Markdown is text, but it is text with a shape, and the shape is
  // what the reader came for.
  const isMarkdown = ['.md', '.markdown'].includes(node.extension.toLowerCase());
  const loaded = content?.length ?? 0;
  const percent = totalChars > 0 ? Math.min(100, Math.round((loaded / totalChars) * 100)) : 100;

  // The tracks on offer: the media files of the folder, with the file
  // that was opened among them.
  const tracks = useMemo(() => {
    const list = (playlist ?? []).filter(n => !n.is_dir && isMediaFile(n));
    if (!isMedia) return [];
    if (!list.some(n => n.path === node.path)) return [node, ...list];
    return list;
  }, [playlist, node, isMedia]);

  // The track that is playing.  A choice made here only counts while
  // the same file is open; opening another file starts over from it.
  const chosenPath = trackChoice && trackChoice.owner === node.path ? trackChoice.path : null;
  const track = tracks.find(t => t.path === chosenPath)
    ?? tracks.find(t => t.path === node.path)
    ?? node;
  const trackNo = Math.max(1, tracks.findIndex(t => t.path === track.path) + 1);

  // Appends a segment. `append` is false for the first load so a file switch
  // never leaves the previous file's text on screen.
  const loadSegment = useCallback(async (offset: number, append: boolean) => {
    const path = pathRef.current;
    const data: FileContent = await fetchFileContent(path, offset, SEGMENT_CHARS);
    // A late response for a file the user already navigated away from.
    if (pathRef.current !== path) return data;
    setContent(prev => (append && prev !== null ? prev + data.content : data.content));
    setNextOffset(data.next_offset);
    setTotalChars(data.total_chars);
    return data;
  }, []);

  useEffect(() => {
    pathRef.current = node.path;
    setBlobUrl(null);
    setContent(null);
    setError(null);
    setNextOffset(null);
    setTotalChars(0);
    loadingMoreRef.current = false;

    setPreview(null);
    setMediaUrl(null);
    setInlineUrl(null);
    setPdfText(null);
    setPdfMode('reader');

    // A PDF is checked before the other documents because it is not
    // read as text: the browser's own reader shows it, and the text
    // the server pulled out of it is a second way in.
    if (node.extension.toLowerCase() === '.pdf') {
      setLoading(true);
      fetchInlineUrl(node.path)
        .then(url => setInlineUrl(url))
        .catch(e => setError(e instanceof Error ? e.message : '无法打开'))
        .finally(() => setLoading(false));
    } else if (isTextFile(node)) {
      setLoading(true);
      loadSegment(0, false)
        .catch(e => setError(e instanceof Error ? e.message : '读不出来'))
        .finally(() => setLoading(false));
    } else if (isDocumentFile(node)) {
      // A document is read on the server, which is the only place the
      // libraries to read them live. A spreadsheet comes back as a
      // grid so the shape survives.
      setLoading(true);
      fetchFilePreview(node.path)
        .then(data => setPreview(data))
        .catch(e => setError(e instanceof Error ? e.message : '无法预览'))
        .finally(() => setLoading(false));
    } else if (isImageFile(node)) {
      setLoading(true);
      authFetch(`/api/fs/download?path=${encodeURIComponent(node.path)}`)
        .then(res => res.blob())
        .then(blob => { blobUrlRef.current = URL.createObjectURL(blob); setBlobUrl(blobUrlRef.current); })
        .catch(e => setError(e instanceof Error ? e.message : '读不出来'))
        .finally(() => setLoading(false));
    }

    return () => { if (blobUrlRef.current) URL.revokeObjectURL(blobUrlRef.current); };
  }, [node.path, node, loadSegment]);

  // The player fetches the file itself, so it needs a URL it can open
  // without an Authorization header.  A fresh one is asked for every
  // track: the address is good for one file.
  useEffect(() => {
    if (!isMedia) return;
    let alive = true;
    setMediaUrl(null);
    setMediaError(null);
    setLoading(true);
    fetchStreamUrl(track.path)
      .then(url => { if (alive) setMediaUrl(url); })
      .catch(e => { if (alive) setMediaError(e instanceof Error ? e.message : '拿不到播放地址'); })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [track.path, isMedia]);

  // A track that was picked or that ran to its end starts playing on
  // its own.  The browser allows it because the person already pressed
  // play once on this page.
  useEffect(() => {
    // The address is empty while the next one is being fetched, and
    // the player is taken down then.  The wish to carry on has to
    // survive that: it is spent only when there is something to play.
    if (!mediaUrl) return;
    const el = mediaRef.current;
    if (!el || !resumeRef.current) return;
    resumeRef.current = false;
    el.play().catch(() => { /* the browser may still refuse; the control bar is there */ });
  }, [mediaUrl]);

  // The text of a PDF is only wanted when the reader is not, so it is
  // read then and not before.
  const loadPdfText = useCallback(async () => {
    if (pdfText !== null) return;
    try {
      const data = await fetchFilePreview(pathRef.current);
      setPdfText(data.content);
    } catch (e) {
      setPdfText('');
      setError(e instanceof Error ? e.message : '读不出文字');
    }
  }, [pdfText]);

  const loadMore = useCallback(async () => {
    const offset = nextOffsetRef.current;
    if (offset === null || loadingMoreRef.current) return;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      await loadSegment(offset, true);
    } catch (e) {
      setError(e instanceof Error ? e.message : '加载更多失败');
    } finally {
      loadingMoreRef.current = false;
      setLoadingMore(false);
    }
  }, [loadSegment]);

  // Reading a novel should not require clicking "more" every screenful.
  const handleScroll = () => {
    const el = scrollRef.current;
    if (!el || nextOffsetRef.current === null || loadingMoreRef.current) return;
    const remaining = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (remaining < 600) loadMore();
  };

  /** Plays the track at `index`, if there is one. */
  const playIndex = useCallback((index: number) => {
    const next = tracks[index];
    if (!next) return;
    resumeRef.current = true;
    setTrackChoice({ owner: node.path, path: next.path });
  }, [tracks, node.path]);

  // A track that runs out moves on to the next one, the way a record
  // does.
  const handleEnded = useCallback(() => {
    const index = tracks.findIndex(t => t.path === track.path);
    const next = tracks[index + 1];
    if (!next) return;
    resumeRef.current = true;
    setTrackChoice({ owner: node.path, path: next.path });
  }, [tracks, track.path, node.path]);

  const handleMediaError = useCallback(() => {
    setMediaError('浏览器放不了这个格式，或者播放地址已经过期了。下载到本地用播放器听吧。');
  }, []);

  const trackBar = tracks.length > 1 ? (
    <div className="w-full max-w-lg bg-white rounded-xl border border-slate-200 p-2 shadow-sm">
      <div className="flex items-center gap-2">
        <button
          onClick={() => playIndex(trackNo - 2)}
          disabled={trackNo <= 1}
          className="flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium text-slate-600 hover:bg-slate-100 disabled:opacity-40 disabled:hover:bg-transparent transition-colors"
        >
          <Icon name="arrowLeft" size={14} />上一首
        </button>
        <button
          onClick={() => playIndex(trackNo)}
          disabled={trackNo >= tracks.length}
          className="flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium text-slate-600 hover:bg-slate-100 disabled:opacity-40 disabled:hover:bg-transparent transition-colors"
        >
          下一首<Icon name="chevronRight" size={14} />
        </button>
        <span className="text-xs text-slate-400">第 {trackNo} / {tracks.length} 首</span>
        <button
          onClick={() => setShowTracks(v => !v)}
          className="ml-auto px-2.5 py-1 rounded-lg text-xs font-medium text-indigo-600 hover:bg-indigo-50 transition-colors"
        >
          {showTracks ? '收起列表' : '看列表'}
        </button>
      </div>
      {showTracks && (
        <div className="mt-2 max-h-48 overflow-auto rounded-lg border border-slate-100">
          {tracks.map((t, i) => (
            <button
              key={t.path}
              onClick={() => playIndex(i)}
              className={`w-full flex items-center gap-2 px-2.5 py-1.5 text-left text-xs transition-colors ${
                t.path === track.path
                  ? 'bg-indigo-50 text-indigo-800 font-medium'
                  : 'text-slate-600 hover:bg-slate-50'
              }`}
            >
              <span className="w-5 flex-shrink-0 text-right text-slate-300">{i + 1}</span>
              <span className="flex-1 truncate">{t.name}</span>
              <span className="flex-shrink-0 text-slate-400">{formatSize(t.size)}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  ) : null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-sm" onClick={onClose}>
      <div className="relative bg-white rounded-xl shadow-popover w-full max-w-4xl mx-2 sm:mx-4 mt-14 sm:mt-0 max-h-[85vh] sm:max-h-[90vh] flex flex-col overflow-hidden" onClick={e => e.stopPropagation()}>
        <div className="flex items-center justify-between px-5 py-3 border-b border-slate-100 flex-shrink-0">
          <div className="flex items-center gap-3 min-w-0">
            <div className="min-w-0">
              <div className="text-sm font-semibold text-slate-800 truncate">{isMedia ? track.name : node.name}</div>
              <div className="text-xs text-slate-400">
                {formatSize(isMedia ? track.size : node.size)}
                {isMedia && tracks.length > 1 && (
                  <span className="ml-1">· 第 {trackNo} / {tracks.length} 首</span>
                )}
                {isText && totalChars > loaded && (
                  <span className="ml-1">· 已读 {percent}%（{formatChars(loaded)} / {formatChars(totalChars)}）</span>
                )}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-2 flex-shrink-0">
            {isPdf && (
              <div className="flex items-center rounded-lg bg-slate-100 p-0.5" role="group" aria-label="显示方式">
                {(['reader', 'text'] as const).map(mode => (
                  <button
                    key={mode}
                    onClick={() => {
                      setPdfMode(mode);
                      if (mode === 'text') loadPdfText();
                    }}
                    aria-pressed={pdfMode === mode}
                    className={`px-2.5 py-1 rounded-md text-xs font-medium transition-colors ${
                      pdfMode === mode
                        ? 'bg-white text-indigo-700 shadow-sm'
                        : 'text-slate-500 hover:text-slate-700'
                    }`}
                  >
                    {mode === 'reader' ? '原件' : '文字'}
                  </button>
                ))}
              </div>
            )}
            {isMarkdown && (
              <div className="flex items-center rounded-lg bg-slate-100 p-0.5" role="group" aria-label="显示方式">
                {(['rendered', 'raw'] as const).map(mode => (
                  <button
                    key={mode}
                    onClick={() => setMdMode(mode)}
                    aria-pressed={mdMode === mode}
                    className={`px-2.5 py-1 rounded-md text-xs font-medium transition-colors ${
                      mdMode === mode
                        ? 'bg-white text-indigo-700 shadow-sm'
                        : 'text-slate-500 hover:text-slate-700'
                    }`}
                  >
                    {mode === 'rendered' ? '渲染' : '原文'}
                  </button>
                ))}
              </div>
            )}
            <button onClick={() => downloadFile(isMedia ? track.path : node.path).catch(console.error)}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-100 text-slate-700 text-xs font-medium hover:bg-slate-200 transition-colors">
              <Icon name="download" size={14} />下载
            </button>
            <button onClick={onClose} className="w-10 h-10 flex items-center justify-center rounded-lg text-slate-400 hover:text-slate-600 hover:bg-slate-100 transition-colors">
              <Icon name="x" size={18} />
            </button>
          </div>
        </div>

        <div ref={scrollRef} onScroll={handleScroll} className="flex-1 overflow-auto bg-slate-50">
          {loading && (
            <div className="flex items-center justify-center py-12 text-slate-400">
              <div className="loading-spinner mr-3" /><span>加载中...</span>
            </div>
          )}

          {error && <div className="text-center py-12 text-red-500">{error}</div>}

          {!loading && !error && isImg && blobUrl && (
            <div className="flex items-center justify-center p-8 min-h-full">
              <img src={blobUrl} alt={node.name} className="max-w-full max-h-[70vh] rounded-lg shadow-lg" />
            </div>
          )}

          {!loading && !error && isPdf && inlineUrl && pdfMode === 'reader' && (
            <iframe src={inlineUrl} className="w-full h-[70vh] border-0" title={node.name} />
          )}

          {!loading && !error && isPdf && pdfMode === 'text' && (
            <div className="p-4 sm:p-6">
              {pdfText ? (
                <pre className="text-sm text-slate-700 whitespace-pre-wrap break-words leading-relaxed">{pdfText}</pre>
              ) : (
                <div className="flex items-center justify-center py-12 text-slate-400">
                  <div className="loading-spinner mr-3" /><span>读文字中...</span>
                </div>
              )}
              {pdfText === '' && (
                <div className="text-xs text-amber-600 mt-4">
                  这个 PDF 里没有能取出来的文字（多半是扫描出来的图片）。
                </div>
              )}
            </div>
          )}

          {!loading && !error && isDoc && preview && (
            <div className="p-4 sm:p-6">
              {preview.rows && preview.rows.length > 0 ? (
                <div className="overflow-auto bg-white rounded-lg border border-slate-200">
                  <table className="w-full text-sm border-collapse">
                    <tbody>
                      {preview.rows.map((row, i) => (
                        <tr key={i} className={i === 0 ? 'bg-slate-50' : ''}>
                          {row.map((cell, j) => (
                            <td key={j} className="border border-slate-200 px-3 py-1.5 whitespace-nowrap">
                              {i === 0 ? <span className="font-medium text-slate-700">{cell}</span> : cell}
                            </td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              ) : (
                <pre className="text-sm text-slate-700 whitespace-pre-wrap break-words leading-relaxed">{preview.content}</pre>
              )}
              {preview.truncated && (
                <div className="mt-4 text-xs text-amber-600">内容较长，这里只显示了一部分，下载可看全文。</div>
              )}
            </div>
          )}

          {!loading && !error && isMedia && (
            <div className={`flex flex-col items-center gap-4 p-6 min-h-full ${isVideo ? 'bg-slate-900' : ''}`}>
              {mediaError ? (
                <>
                  <Icon name="alert" size={40} className="text-amber-500" />
                  <div className="text-sm font-medium text-slate-700">这个文件放不了</div>
                  <div className="text-xs text-slate-400 max-w-sm text-center">{mediaError}</div>
                  <button onClick={() => downloadFile(track.path).catch(console.error)}
                    className="flex items-center gap-1.5 px-4 py-2 rounded-lg bg-indigo-600 text-white text-sm font-medium hover:bg-indigo-700 transition-colors">
                    <Icon name="download" size={16} />下载文件
                  </button>
                </>
              ) : isAudio ? (
                <>
                  <Icon name="music" size={48} className="text-slate-300" />
                  <div className="text-sm font-medium text-slate-700 text-center max-w-lg truncate">{track.name}</div>
                  {mediaUrl && (
                    <audio
                      ref={el => { mediaRef.current = el; }}
                      src={mediaUrl}
                      controls
                      onEnded={handleEnded}
                      onError={handleMediaError}
                      className="w-full max-w-lg"
                    />
                  )}
                  {trackBar}
                </>
              ) : (
                <>
                  {mediaUrl && (
                    <video
                      ref={el => { mediaRef.current = el; }}
                      src={mediaUrl}
                      controls
                      onEnded={handleEnded}
                      onError={handleMediaError}
                      className="max-w-full max-h-[65vh] rounded-lg"
                    />
                  )}
                  {trackBar}
                </>
              )}
            </div>
          )}

          {!loading && !error && isText && (
            <>
              {isMarkdown && mdMode === 'rendered' ? (
                <article className="bg-white min-h-full">
                  <div className="px-6 sm:px-10 py-6 text-[15px] leading-relaxed text-slate-700">
                    <MarkdownText source="file">{content ?? ''}</MarkdownText>
                  </div>
                </article>
              ) : (
                <pre className="p-4 text-sm text-slate-700 font-mono whitespace-pre-wrap break-words">{content}</pre>
              )}
              {nextOffset !== null && (
                <div className="px-4 pb-6 flex flex-col items-center gap-2">
                  <button
                    onClick={loadMore}
                    disabled={loadingMore}
                    className="flex items-center gap-1.5 px-4 py-2 rounded-lg bg-indigo-600 text-white text-sm font-medium hover:bg-indigo-700 disabled:opacity-50 transition-colors"
                  >
                    {loadingMore ? <div className="loading-spinner" /> : <Icon name="chevronDown" size={15} />}
                    {loadingMore ? '加载中...' : '加载更多'}
                  </button>
                  <div className="text-xs text-slate-400">
                    已显示 {percent}%（{formatChars(loaded)} / {formatChars(totalChars)}），向下滚动会自动续载
                    {isMarkdown && mdMode === 'rendered' && nextOffset !== null && (
                      <span className="block mt-0.5 text-amber-600">
                        上面渲染的是已读到的部分，文件读完后会自动补上
                      </span>
                    )}
                  </div>
                </div>
              )}
              {nextOffset === null && loaded > 0 && (
                <div className="px-4 pb-6 text-center text-xs text-slate-400">
                  已读完，共 {formatChars(totalChars)}
                </div>
              )}
            </>
          )}

          {!loading && !error && !isImg && !isPdf && !isText && !isDoc && !isMedia && (
            <div className="flex flex-col items-center justify-center py-16 text-slate-400">
              <Icon name="file" size={48} className="text-slate-300 mb-3" />
              <div className="text-sm font-medium text-slate-600">{node.name}</div>
              <div className="text-xs mt-1">此文件类型不支持预览</div>
              <button onClick={() => downloadFile(node.path).catch(console.error)}
                className="mt-4 flex items-center gap-1.5 px-4 py-2 rounded-lg bg-indigo-600 text-white text-sm font-medium hover:bg-indigo-700 transition-colors">
                <Icon name="download" size={16} />下载文件
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
