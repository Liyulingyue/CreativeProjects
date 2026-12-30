import { useEffect, useMemo, useState, useRef, useCallback } from 'react';
import {
  fetchFileContent, fetchFilePreview, fetchStreamUrl, fetchInlineUrl, downloadFile,
  fetchInspect, writeFileText,
  type FileNode, type FileContent, type FilePreviewData,
} from '../api';
import {
  isImageFile, isTextFile, isDocumentFile, isVideoFile, isAudioFile, formatSize,
} from './FileExplorer/utils';
import { Icon } from './ui/Icon';
import { MarkdownText } from './ui/MarkdownText';
import { useToast } from './ui/Toast';

interface FilePreviewProps {
  node: FileNode;
  /**
   * The other files of the same kind in the same folder: what comes
   * next.
   *
   * A folder of audiobooks is one long thing to listen to, not thirty
   * separate files.  A folder of photographs is one album to look
   * through.  The list is what makes "next" possible.
   */
  playlist?: FileNode[];
  /**
   * The token the server handed out for the thumbnails of this folder.
   *
   * A picture in the strip is fetched by the browser itself, and the
   * browser cannot send an Authorization header -- so it needs an
   * address of its own.
   */
  thumbnailToken?: string | null;
  onClose: () => void;
}

const SEGMENT_CHARS = 50000;

function formatChars(n: number): string {
  if (n >= 10000) return `${(n / 10000).toFixed(1)} 万字`;
  return `${n} 字`;
}

export function FilePreview({ node, playlist, thumbnailToken, onClose }: FilePreviewProps) {
  const { toast } = useToast();
  const [content, setContent] = useState<string | null>(null);
  // The address of the picture on screen: one the browser can open
  // without an Authorization header.
  const [imageUrl, setImageUrl] = useState<string | null>(null);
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
  // ---- 编辑 ----
  // Whether the preview is showing the file or showing it for change.
  const [editing, setEditing] = useState(false);
  // The text as it is in the box now, and the text it was when the
  // box was filled.  The difference between the two is what "there are
  // unsaved changes" means.
  const [draft, setDraft] = useState('');
  const [original, setOriginal] = useState('');
  // The hash of the file as it was when it was read.  It goes back
  // with the write, and the server refuses the write if the file has
  // moved on since -- that is what keeps two people from quietly
  // overwriting one another.
  const [editHash, setEditHash] = useState<string | null>(null);
  // The line ending the file uses, so that saving does not quietly
  // change every line in it.
  const eolRef = useRef<'\r\n' | '\n'>('\n');
  const [saving, setSaving] = useState(false);
  const [editError, setEditError] = useState<string | null>(null);
  // The message from a write that was refused because the file had
  // moved on.  It is kept apart from the other errors because it has
  // its own answers: read it again, or insist.
  const [conflict, setConflict] = useState<string | null>(null);
  // Whether the person asking may change this file.  The server says
  // so; the page does not guess.
  const [mayWrite, setMayWrite] = useState<boolean | null>(null);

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
  const ext = node.extension.toLowerCase();
  const isPdf = ext === '.pdf';
  const isText = isTextFile(node);
  const isDoc = isDocumentFile(node) && !isPdf;
  const isVideo = isVideoFile(node);
  const isAudio = isAudioFile(node);
  const isMedia = isVideo || isAudio;
  // Markdown is text, but it is text with a shape, and the shape is
  // what the reader came for.
  const isMarkdown = ['.md', '.markdown'].includes(ext);
  const loaded = content?.length ?? 0;
  // A file this big in a text box would make the page unusable, and
  // the whole of it would have to travel over the line to be saved.
  const tooBigToEdit = totalChars > 500_000;
  const percent = totalChars > 0 ? Math.min(100, Math.round((loaded / totalChars) * 100)) : 100;

  // The tracks on offer: the files of the same kind in the folder, with
  // the file that was opened among them.
  //
  // A picture belongs to its own album: the pictures of a folder are
  // browsed together, and so are the songs of a folder -- but a song
  // and a picture are not browsed together.
  const tracks = useMemo(() => {
    const list = (playlist ?? []).filter(n => !n.is_dir);
    if (!isMedia && !isImg) return [];
    if (!list.some(n => n.path === node.path)) return [node, ...list];
    return list;
  }, [playlist, node, isMedia, isImg]);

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

    // Editing is about one file.  Another file is another thing, and
    // the box and the hash belong to the one that was open.
    setEditing(false);
    setDraft('');
    setOriginal('');
    setEditHash(null);
    setEditError(null);
    setConflict(null);
    setMayWrite(null);

    // A PDF is checked before the other documents because it is not
    // read as text: the browser's own reader shows it, and the text
    // the server pulled out of it is a second way in.
    if (ext === '.pdf') {
      setLoading(true);
      fetchInlineUrl(node.path)
        .then(url => setInlineUrl(url))
        .catch(e => setError(e instanceof Error ? e.message : '无法打开'))
        .finally(() => setLoading(false));
    } else if (isText) {
      setLoading(true);
      loadSegment(0, false)
        .catch(e => setError(e instanceof Error ? e.message : '读不出来'))
        .finally(() => setLoading(false));
      // Whether this file can be changed is the server's call, not the
      // page's guess: a key may read a folder without being able to
      // write in it, and an account may be held out of one directory.
      fetchInspect(node.path)
        .then(info => setMayWrite(info.access.your_mode === 'write'))
        .catch(() => setMayWrite(null));
    } else if (isDoc) {
      // A document is read on the server, which is the only place the
      // libraries to read them live. A spreadsheet comes back as a
      // grid so the shape survives.
      setLoading(true);
      fetchFilePreview(node.path)
        .then(data => setPreview(data))
        .catch(e => setError(e instanceof Error ? e.message : '无法预览'))
        .finally(() => setLoading(false));
    }
  }, [node.path, ext, isText, isDoc, loadSegment]);

  // A picture is fetched on its own, and not with the rest of the
  // file: in an album the gallery moves from one picture to the next,
  // and each one has to be fetched afresh.
  //
  // It is fetched by the browser rather than by the page, and it is
  // asked for with "inline" so the browser shows it instead of saving
  // it.  The address also carries Range, so a big photo starts
  // showing while the rest of it is still on the way -- which matters
  // when the whole thing has to come over a slow line.
  useEffect(() => {
    if (!isImg) return;
    let alive = true;
    setImageUrl(null);
    setError(null);
    setLoading(true);
    fetchInlineUrl(track.path)
      .then(url => { if (alive) setImageUrl(url); })
      .catch(e => { if (alive) setError(e instanceof Error ? e.message : '读不出来'); })
      .finally(() => { if (alive) setLoading(false); });
    return () => { alive = false; };
  }, [track.path, isImg]);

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

  // ---- 编辑 ----

  /**
   * The whole file, for editing.
   *
   * The reader takes a file a screenful at a time, because a novel
   * does not need to be in memory all at once.  An editor does: the
   * box holds the whole thing, and what is saved is the whole thing.
   */
  const loadWhole = useCallback(async (path: string) => {
    let text = '';
    let offset = 0;
    let hash = '';
    for (;;) {
      const page: FileContent = await fetchFileContent(path, offset, 200000);
      text += page.content;
      hash = page.hash;
      if (page.next_offset === null) break;
      offset = page.next_offset;
    }
    // What kind of line ending the file uses.
    //
    // A text box in a browser turns every line ending into a plain
    // newline, whatever it was: open a file written on Windows, type
    // one character, and saving it would rewrite every line ending in
    // the file.  The file's own style is remembered here so that it
    // can be put back when the text is saved.
    const crlf = (text.match(/\r\n/g) || []).length;
    const lf = (text.match(/\n/g) || []).length - crlf;
    const eol: '\r\n' | '\n' = crlf > lf ? '\r\n' : '\n';
    return { text, hash, eol };
  }, []);

  /** Opens the file for change. */
  const startEditing = useCallback(async () => {
    setEditError(null);
    setConflict(null);
    setSaving(true);
    try {
      const { text, hash, eol } = await loadWhole(node.path);
      setDraft(text);
      setOriginal(text);
      setEditHash(hash);
      eolRef.current = eol;
      setEditing(true);
    } catch (e) {
      setEditError(e instanceof Error ? e.message : '读不出来');
    } finally {
      setSaving(false);
    }
  }, [loadWhole, node.path]);

  /**
   * Puts the text back.
   *
   * The hash of the file as it was when it was read goes with it, so
   * that the server can refuse the write if somebody else has changed
   * the file in the meantime.  `force` is what the person chooses when
   * they are told that happened and want to write anyway.
   */
  const saveDraft = useCallback(async (force = false) => {
    setSaving(true);
    setEditError(null);
    setConflict(null);
    try {
      // The text box turned every line ending into a plain newline.
      // The file's own style goes back on before it is written, so
      // that saving a file does not rewrite every line in it.
      const eol = eolRef.current;
      const text = eol === '\r\n'
        ? draft.replace(/\r\n/g, '\n').replace(/\r/g, '\n').replace(/\n/g, '\r\n')
        : draft.replace(/\r\n/g, '\n');

      const res = await writeFileText(node.path, text, force ? undefined : editHash ?? undefined);
      setEditHash(res.hash);
      // What is on screen is now what is in the file.
      setContent(text);
      setTotalChars(text.length);
      setOriginal(text);
      setDraft(text);
      setEditing(false);
      toast('已保存', 'success');
    } catch (e) {
      const status = (e as { status?: number }).status;
      if (status === 409) {
        // Somebody else got here first.  The message the server wrote
        // says what happened; the two answers are "read it again" and
        // "write it anyway".
        setConflict(e instanceof Error ? e.message : '这个文件被人改过了');
      } else {
        setEditError(e instanceof Error ? e.message : '保存失败');
      }
    } finally {
      setSaving(false);
    }
  }, [draft, editHash, node.path, toast]);

  /**
   * Closing the preview.
   *
   * A file with changes that were not saved is worth a question: the
   * changes are not lost by accident, but they are lost quietly if
   * the person does not know they are there.
   */
  const handleClose = useCallback(() => {
    if (editing && draft !== original) {
      if (!window.confirm('有没保存的改动，丢掉？')) return;
    }
    onClose();
  }, [editing, draft, original, onClose]);

  /** Throws the changes away and goes back to reading. */
  const cancelEditing = useCallback(() => {
    if (draft !== original && !window.confirm('有没保存的改动，确定丢掉？')) return;
    setEditing(false);
    setEditError(null);
    setConflict(null);
  }, [draft, original]);

  // Ctrl+S saves.  It is the one shortcut everybody already knows.
  useEffect(() => {
    if (!editing) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        if (!saving) saveDraft();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [editing, saving, saveDraft]);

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

  /** Goes to the track at `index`, if there is one. */
  const goTo = useCallback((index: number) => {
    const next = tracks[index];
    if (!next) return;
    // Only a song starts playing by itself: a picture has nothing to
    // start, and a song the person picked or that ran out should keep
    // going.
    resumeRef.current = isMedia;
    setTrackChoice({ owner: node.path, path: next.path });
  }, [tracks, node.path, isMedia]);

  // A track that runs out moves on to the next one, the way a record
  // does.
  const handleEnded = useCallback(() => {
    const index = tracks.findIndex(t => t.path === track.path);
    const next = tracks[index + 1];
    if (!next) return;
    resumeRef.current = true;
    setTrackChoice({ owner: node.path, path: next.path });
  }, [tracks, track.path, node.path]);

  // The arrow keys walk through an album.  A song is left alone: the
  // player has its own keys for seeking and volume, and taking those
  // away would be a poor trade.
  useEffect(() => {
    if (!isImg || tracks.length < 2) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable)) return;
      if (e.key === 'ArrowLeft') {
        e.preventDefault();
        goTo(trackNo - 2);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        goTo(trackNo);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [isImg, tracks.length, trackNo, goTo]);

  const handleMediaError = useCallback(() => {
    setMediaError('浏览器放不了这个格式，或者播放地址已经过期了。下载到本地用播放器听吧。');
  }, []);

  // What is being counted: a song is counted in 首, a picture in 张, a
  // video in 段.  Calling a video a 首 is the kind of small wrongness
  // that makes a thing feel not quite finished.
  const unit = isImg ? '张' : isVideo ? '段' : '首';

  const navBar = tracks.length > 1 ? (
    <div className="flex items-center gap-2">
      <button
        onClick={() => goTo(trackNo - 2)}
        disabled={trackNo <= 1}
        className="flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium text-slate-600 hover:bg-slate-100 disabled:opacity-40 disabled:hover:bg-transparent transition-colors"
      >
        <Icon name="arrowLeft" size={14} />{isImg ? '上一张' : isVideo ? '上一段' : '上一首'}
      </button>
      <button
        onClick={() => goTo(trackNo)}
        disabled={trackNo >= tracks.length}
        className="flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-medium text-slate-600 hover:bg-slate-100 disabled:opacity-40 disabled:hover:bg-transparent transition-colors"
      >
        {isImg ? '下一张' : isVideo ? '下一段' : '下一首'}<Icon name="chevronRight" size={14} />
      </button>
      <span className="text-xs text-slate-400">第 {trackNo} / {tracks.length} {unit}</span>
      {isImg && <span className="text-xs text-slate-300">（← → 也能翻）</span>}
    </div>
  ) : null;

  // The strip of small pictures at the bottom: the album at a glance,
  // and the way to jump to any one of them.
  const filmStrip = isImg && tracks.length > 1 ? (
    <div className="w-full max-w-4xl">
      <div className="flex gap-2 overflow-x-auto pb-2">
        {tracks.map((t, i) => (
          <button
            key={t.path}
            onClick={() => goTo(i)}
            title={t.name}
            className={`flex-shrink-0 w-14 h-14 rounded-lg overflow-hidden border-2 transition-colors ${
              t.path === track.path
                ? 'border-indigo-500'
                : 'border-transparent hover:border-slate-300'
            }`}
          >
            <img
              src={`/api/thumbnails?path=${encodeURIComponent(t.path)}&size=256${thumbnailToken ? `&tt=${encodeURIComponent(thumbnailToken)}` : ''}`}
              alt={t.name}
              className="w-full h-full object-cover"
            />
          </button>
        ))}
      </div>
    </div>
  ) : null;

  const trackBar = tracks.length > 1 ? (
    <div className="w-full max-w-lg bg-white rounded-xl border border-slate-200 p-2 shadow-sm">
      <div className="flex items-center gap-2">
        {navBar}
        {!isImg && (
          <button
            onClick={() => setShowTracks(v => !v)}
            className="ml-auto px-2.5 py-1 rounded-lg text-xs font-medium text-indigo-600 hover:bg-indigo-50 transition-colors"
          >
            {showTracks ? '收起列表' : '看列表'}
          </button>
        )}
      </div>
      {showTracks && !isImg && (
        <div className="mt-2 max-h-48 overflow-auto rounded-lg border border-slate-100">
          {tracks.map((t, i) => (
            <button
              key={t.path}
              onClick={() => goTo(i)}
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
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 backdrop-blur-sm" onClick={handleClose}>
      <div className="relative bg-white rounded-xl shadow-popover w-full max-w-4xl mx-2 sm:mx-4 mt-14 sm:mt-0 max-h-[85vh] sm:max-h-[90vh] flex flex-col overflow-hidden" onClick={e => e.stopPropagation()}>
        <div className="flex items-center justify-between px-5 py-3 border-b border-slate-100 flex-shrink-0">
          <div className="flex items-center gap-3 min-w-0">
            <div className="min-w-0">
              <div className="text-sm font-semibold text-slate-800 truncate">
                {isMedia || isImg ? track.name : node.name}
              </div>
              <div className="text-xs text-slate-400">
                {formatSize(isMedia || isImg ? track.size : node.size)}
                {(isMedia || isImg) && tracks.length > 1 && (
                  <span className="ml-1">· 第 {trackNo} / {tracks.length} {unit}</span>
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
            {editing ? (
              <>
                <button
                  onClick={cancelEditing}
                  disabled={saving}
                  className="px-3 py-1.5 rounded-lg bg-slate-100 text-slate-700 text-xs font-medium hover:bg-slate-200 disabled:opacity-50 transition-colors"
                >
                  放弃
                </button>
                <button
                  onClick={() => saveDraft()}
                  disabled={saving}
                  className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-50 transition-colors"
                >
                  {saving ? <div className="loading-spinner" /> : <Icon name="check" size={14} />}
                  {saving ? '保存中...' : '保存'}
                </button>
              </>
            ) : (
              <>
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
                {/* Editing is only offered where the server says it is
                    allowed; a person who may only read a folder is not
                    shown a button that would be refused. */}
                {isText && mayWrite && !tooBigToEdit && (
                  <button
                    onClick={startEditing}
                    disabled={saving}
                    className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-indigo-600 text-white text-xs font-medium hover:bg-indigo-700 disabled:opacity-50 transition-colors"
                  >
                    <Icon name="edit" size={14} />编辑
                  </button>
                )}
              </>
            )}
            {!editing && (
              <button onClick={() => downloadFile(isMedia || isImg ? track.path : node.path).catch(console.error)}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-slate-100 text-slate-700 text-xs font-medium hover:bg-slate-200 transition-colors">
                <Icon name="download" size={14} />下载
              </button>
            )}
            <button onClick={handleClose} className="w-10 h-10 flex items-center justify-center rounded-lg text-slate-400 hover:text-slate-600 hover:bg-slate-100 transition-colors">
              <Icon name="x" size={18} />
            </button>
          </div>
        </div>

        <div ref={scrollRef} onScroll={handleScroll} className="flex-1 overflow-auto bg-slate-50">
          {loading && !isImg && (
            <div className="flex items-center justify-center py-12 text-slate-400">
              <div className="loading-spinner mr-3" /><span>加载中...</span>
            </div>
          )}

          {error && !isImg && <div className="text-center py-12 text-red-500">{error}</div>}

          {isImg && (
            <div className="flex flex-col items-center justify-center gap-3 p-4 min-h-full">
              {loading && (
                <div className="flex items-center justify-center py-8 text-slate-400">
                  <div className="loading-spinner mr-3" /><span>加载中...</span>
                </div>
              )}
              {error && <div className="text-red-500 text-sm">{error}</div>}
              {imageUrl && (
                <img
                  src={imageUrl}
                  alt={track.name}
                  className="max-w-full max-h-[58vh] rounded-lg shadow-lg"
                />
              )}
              {/* The buttons stay while the next picture is on its
                  way: being able to change your mind is the point of
                  an album. */}
              <div className="flex items-center gap-2 bg-white rounded-xl border border-slate-200 px-3 py-1.5 shadow-sm">
                {navBar}
              </div>
              {filmStrip}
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

          {editing && (
            <div className="flex h-full flex-col">
              {conflict && (
                <div className="m-3 mb-0 rounded-lg border border-amber-300 bg-amber-50 p-3">
                  <div className="flex items-start gap-2 text-sm text-amber-800">
                    <Icon name="alert" size={16} className="mt-0.5 flex-shrink-0 text-amber-600" />
                    <div className="min-w-0">
                      <div className="font-medium">有人先你一步改了这个文件</div>
                      <div className="mt-0.5 text-xs break-words">{conflict}</div>
                      <div className="mt-2 flex flex-wrap items-center gap-2">
                        <button
                          onClick={() => {
                            if (!window.confirm('重新读一遍会丢掉你刚才的改动，确定？')) return;
                            startEditing();
                          }}
                          className="px-2.5 py-1 rounded-lg bg-white border border-amber-300 text-amber-800 text-xs font-medium hover:bg-amber-100 transition-colors"
                        >
                          重新读一遍（丢掉我的改动）
                        </button>
                        <button
                          onClick={() => saveDraft(true)}
                          className="px-2.5 py-1 rounded-lg bg-amber-600 text-white text-xs font-medium hover:bg-amber-700 transition-colors"
                        >
                          覆盖他的
                        </button>
                        <span className="text-[11px] text-amber-700">
                          （刚才那一份在「版本历史」里，按时间找，还能还原）
                        </span>
                      </div>
                    </div>
                  </div>
                </div>
              )}
              {editError && (
                <div className="m-3 mb-0 rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-700">
                  {editError}
                </div>
              )}
              <textarea
                value={draft}
                onChange={e => setDraft(e.target.value)}
                spellCheck={false}
                aria-label="文件内容"
                className="flex-1 w-full min-h-[50vh] resize-none border-0 p-4 sm:p-6 font-mono text-sm leading-relaxed text-slate-800 focus:outline-none focus:ring-0 bg-white"
              />
              <div className="flex items-center gap-2 border-t border-slate-100 px-4 py-2 text-[11px] text-slate-400">
                <span>{draft.length} 字</span>
                {draft !== original && (
                  <span className="text-amber-600">有没保存的改动</span>
                )}
                <span className="ml-auto">Ctrl+S 保存</span>
              </div>
            </div>
          )}

          {!editing && !loading && !error && isText && (
            <>
              {isMarkdown && mdMode === 'rendered' ? (
                <article className="bg-white min-h-full">
                  <div className="px-6 sm:px-10 py-6 text-[15px] leading-relaxed text-slate-700">
                    <MarkdownText source="file" diagramName={node.name}>{content ?? ''}</MarkdownText>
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
