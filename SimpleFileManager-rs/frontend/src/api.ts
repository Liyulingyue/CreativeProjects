import type {
  AgentPlan, AppSettings, AutoIndexStatus, BackupCoverage, BackupPathStatus, ColdBackupStatus,
  LLMProvider, LLMProviderCreate, LLMProviderUpdate,
  EmbeddingProvider, EmbeddingProviderCreate, EmbeddingProviderUpdate,
  PlanActionType, PathInspection,
} from './types';
import { authFetch } from './auth';

const API_BASE = '/api';

export async function fetchBrowse(path?: string): Promise<BrowseResult> {
  const url = path ? `${API_BASE}/fs/browse?path=${encodeURIComponent(path)}` : `${API_BASE}/fs/browse`;
  const res = await authFetch(url);
  if (!res.ok) throw await apiError(res, '读取目录失败');
  return res.json();
}

/**
 * The size of every directory in a listing.
 *
 * Finding the size of a directory means walking everything under it,
 * so it takes a while on a disk with tens of thousands of files.  The
 * listing comes back without those numbers and the page asks for them
 * afterwards; the request is given a signal so that leaving the page
 * stops the walk.
 */
export async function fetchDirSizes(path: string, signal?: AbortSignal): Promise<DirSize[]> {
  const params = new URLSearchParams();
  params.set('path', path);
  const res = await authFetch(`${API_BASE}/fs/dir_sizes?${params}`, { signal });
  if (!res.ok) throw await apiError(res, '算目录大小失败');
  return res.json();
}

export async function fetchTree(path?: string, depth?: number): Promise<TreeNode> {
  const params = new URLSearchParams();
  if (path) params.set('path', path);
  if (depth !== undefined) params.set('depth', String(depth));
  const res = await authFetch(`${API_BASE}/fs/tree?${params}`);
  if (!res.ok) throw await apiError(res, '读取文件树失败');
  return res.json();
}

export async function createFolder(path: string, name: string): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/create_folder`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, name }),
  });
  if (!res.ok) throw await apiError(res, '新建文件夹失败');
  return res.json();
}

export async function deletePath(path: string, permanent = false): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/delete`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, permanent }),
  });
  if (!res.ok) throw await apiError(res, '删除失败');
  return res.json();
}

/** One entry in the recycle bin. */
export interface TrashEntry {
  id: string;
  /** 谁删的。回收站是所有人共用的，靠这个区分各自的东西；管理员能看到全部。 */
  owner?: string;
  name: string;
  original_path: string;
  rel_path: string;
  deleted_at: number;
  deleted_at_human: string;
  is_dir: boolean;
  size: number;
  incomplete?: boolean;
  /** 距离被自动清理还有几天；保留期为 0（永久保留）时没有这个值。 */
  expires_in_days?: number | null;
}

/** 一条被自动清理的记录。 */
export interface TrashLogEntry {
  id: string;
  ts: number;
  entry_id: string;
  name: string;
  rel_path: string;
  size: number;
  reason: string;
}

/** A file somebody starred. */
export interface Favorite {
  path: string;
  name: string;
  is_dir: boolean;
  size: number;
  modified: number;
  created_at: number;
}

export async function fetchFavorites(): Promise<{ favorites: Favorite[]; count: number }> {
  const res = await authFetch(`${API_BASE}/favorites`);
  if (!res.ok) throw await apiError(res, '读取收藏失败');
  return res.json();
}

export async function addFavorite(path: string, name = '', isDir = false): Promise<void> {
  const res = await authFetch(`${API_BASE}/favorites`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, name, is_dir: isDir }),
  });
  if (!res.ok) throw new Error('收藏失败');
}

export async function removeFavorite(path: string): Promise<void> {
  const res = await authFetch(
    `${API_BASE}/favorites?path=${encodeURIComponent(path)}`,
    { method: 'DELETE' },
  );
  if (!res.ok) throw new Error('取消收藏失败');
}

/** One file that is on the machine more than once. */
export interface DuplicateFile {
  path: string;
  name: string;
  size: number;
}

/** A group of files whose contents are identical. */
export interface DuplicateGroup {
  hash: string;
  size: number;
  copies: number;
  wasted: number;
  files: DuplicateFile[];
}

export interface DuplicateListing {
  groups: DuplicateGroup[];
  count: number;
  wasted: number;
}

export async function fetchDuplicates(): Promise<DuplicateListing> {
  const res = await authFetch(`${API_BASE}/fs/duplicates`);
  if (!res.ok) throw await apiError(res, '操作失败');
  return res.json();
}

export interface DuplicateCleanResult {
  kept: string;
  trashed: string[];
  failed: { path: string; error: string }[];
  wasted: number;
}

export async function cleanDuplicates(hash: string, keep = ''): Promise<DuplicateCleanResult> {
  const res = await authFetch(
    `${API_BASE}/fs/duplicates/${encodeURIComponent(hash)}/clean` +
    (keep ? `?keep=${encodeURIComponent(keep)}` : ''),
    { method: 'POST' },
  );
  if (!res.ok) throw await apiError(res, '清理重复文件失败');
  return res.json();
}

export async function scanForDuplicates(): Promise<{ hashed: number; remaining: number }> {
  const res = await authFetch(`${API_BASE}/fs/duplicates/scan`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '扫描失败');
  return res.json();
}

export interface TrashListing {
  entries: TrashEntry[];
  count: number;
  size: number;
  /** 保留天数，0 = 永久保留。 */
  retention_days: number;
}

export async function fetchTrash(): Promise<TrashListing> {
  const res = await authFetch(`${API_BASE}/fs/trash`);
  if (!res.ok) throw await apiError(res, '读取回收站失败');
  return res.json();
}

export async function restoreTrashEntry(id: string): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/trash/${id}/restore`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '还原失败');
  return res.json();
}

export async function purgeTrashEntry(id: string): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/trash/${id}`, { method: 'DELETE' });
  if (!res.ok) throw await apiError(res, '彻底删除失败');
  return res.json();
}

export async function purgeExpiredTrash(): Promise<{
  purged: number;
  retention_days: number;
  message?: string;
  entries: { id: string; name: string; size: number }[];
}> {
  const res = await authFetch(`${API_BASE}/fs/trash/purge-expired`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '清理过期回收站条目失败');
  return res.json();
}

export async function fetchTrashLog(): Promise<{ entries: TrashLogEntry[] }> {
  const res = await authFetch(`${API_BASE}/fs/trash/log`);
  if (!res.ok) throw await apiError(res, '读取清理日志失败');
  return res.json();
}

export async function emptyTrash(): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/trash/empty`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '清空回收站失败');
  return res.json();
}

export interface BatchResult {
  success: boolean;
  action: string;
  succeeded: string[];
  failed: { path: string; error: string }[];
  count: number;
  failed_count: number;
}

/**
 * Do the same thing to a lot of files in one request.
 *
 * The browser used to send a request per file, which for a thousand
 * files is a thousand round trips and a thousand chances to lose
 * track of where it got to.
 */
export async function batchOperation(
  action: 'delete' | 'move' | 'copy',
  paths: string[],
  dest?: string,
  overwrite: 'never' | 'replace' | 'rename' = 'never',
): Promise<BatchResult> {
  const res = await authFetch(`${API_BASE}/fs/batch`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ action, paths, dest: dest ?? '', overwrite }),
  });
  if (!res.ok) {
    let detail = 'Batch failed';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function movePath(src: string, dest: string): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/move`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ src, dest }),
  });
  if (!res.ok) throw await apiError(res, '移动失败');
  return res.json();
}

export async function searchFiles(query: string, path?: string, limit?: number): Promise<SearchResult> {
  const params = new URLSearchParams({ query });
  if (path) params.set('path', path);
  if (limit) params.set('limit', String(limit));
  const res = await authFetch(`${API_BASE}/search/query?${params}`);
  if (!res.ok) throw await apiError(res, '搜索失败');
  return res.json();
}

export async function fetchSettings(): Promise<AppSettings> {
  const res = await authFetch(`${API_BASE}/settings`);
  if (!res.ok) throw await apiError(res, '读取设置失败');
  return res.json();
}

export async function updateSettings(updates: Partial<AppSettings>): Promise<AppSettings> {
  const res = await authFetch(`${API_BASE}/settings`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(updates),
  });
  if (!res.ok) {
    // The backend says what is wrong ("时间窗口格式应为 HH:MM-HH:MM");
    // a generic English sentence would hide it.
    let detail = '保存设置失败';
    try {
      const body = await res.json();
      if (body?.detail) detail = typeof body.detail === 'string' ? body.detail : detail;
    } catch { /* the body was not JSON */ }
    throw new Error(detail);
  }
  return res.json();
}

/** What the service knows about a path: the index and the access. */
export async function fetchInspect(path: string): Promise<PathInspection> {
  const res = await authFetch(`${API_BASE}/fs/inspect?path=${encodeURIComponent(path)}`);
  if (!res.ok) throw await apiError(res, '读取信息失败');
  return res.json();
}

/**
 * How each directory of the cold backup's scope is doing.
 *
 * The list is the scope, so this answers "is what I put on the list
 * really being backed up, and is the copy the same as what I have?".
 */
export async function fetchBackupCoverage(): Promise<BackupCoverage> {
  const res = await authFetch(`${API_BASE}/settings/cold_backup/coverage`);
  if (!res.ok) throw await apiError(res, '读取冷备覆盖情况失败');
  return res.json();
}

/**
 * What the cold backup holds of this place.
 *
 * The cold backup is a mirror on another disk, so the answer is a
 * comparison with the copy over there: is my stuff there, and is it
 * still the same?
 */
export async function fetchBackupStatus(path: string): Promise<BackupPathStatus> {
  const res = await authFetch(`${API_BASE}/fs/backup_status?path=${encodeURIComponent(path)}`);
  if (!res.ok) throw await apiError(res, '读取冷备情况失败');
  return res.json();
}

/** The state of the cold backup. */
export async function fetchColdBackupStatus(): Promise<ColdBackupStatus> {
  const res = await authFetch(`${API_BASE}/settings/cold_backup`);
  if (!res.ok) throw await apiError(res, '读取冷备状态失败');
  return res.json();
}

/**
 * Start a cold backup. It runs in the background.
 *
 * `paths` narrows this run to a few folders (`["/健康档案", "/合同"]`);
 * left out, the whole netdisk is mirrored.
 */
export async function runColdBackup(paths?: string[]): Promise<ColdBackupStatus> {
  const res = await authFetch(`${API_BASE}/settings/cold_backup`, {
    method: 'POST',
    headers: paths && paths.length > 0 ? { 'Content-Type': 'application/json' } : undefined,
    body: paths && paths.length > 0 ? JSON.stringify({ paths }) : undefined,
  });
  if (!res.ok) {
    let detail = '开始冷备失败';
    try {
      const body = await res.json();
      if (body?.detail) detail = typeof body.detail === 'string' ? body.detail : detail;
    } catch { /* the body was not JSON */ }
    throw new Error(detail);
  }
  return res.json();
}

/** Stop the cold backup that is running. */
export async function stopColdBackup(): Promise<ColdBackupStatus> {
  const res = await authFetch(`${API_BASE}/settings/cold_backup/stop`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '停止冷备失败');
  return res.json();
}

/** What the service says about itself: the disk, the databases, the version. */
export interface ServiceHealth {
  status: string;
  app: string;
  version: string;
  checks: {
    database: { ok: boolean };
    search: { ok: boolean };
    llm: { ok: boolean; detail: string };
    disk: {
      ok: boolean;
      total: number;
      used: number;
      free: number;
      used_pct: number;
      detail: string;
    };
  };
}

export async function fetchHealth(): Promise<ServiceHealth> {
  const res = await authFetch(`${API_BASE}/health`);
  if (!res.ok) throw await apiError(res, '读取服务状态失败');
  return res.json();
}

export interface BrowseResult {
  current_path: string;
  parent_path: string | null;
  items: FileNode[];
  total_count: number;
  dirs_count: number;
  files_count: number;
  /** Free space on the disk holding the storage root. */
  disk?: {
    ok: boolean;
    total?: number;
    used?: number;
    free?: number;
    used_pct?: number;
    detail?: string;
  } | null;
  /**
   * A key for the little pictures of this folder. A picture element
   * cannot send an Authorization header, so the key is in the URL --
   * and it opens the pictures of this folder and nothing else.
   */
  thumbnail_token?: string | null;
  /** Which of these files the person has starred. */
  favorite_paths?: string[];
}

export interface FileNode {
  name: string;
  path: string;
  is_dir: boolean;
  /**
   * The size in bytes.  For a directory this is 0 in a listing: the
   * number arrives later, from `fetchDirSizes`.
   */
  size: number;
  modified: string;
  created: string;
  extension: string;
  mime_type: string;
}

/** The size of one directory in a listing. */
export interface DirSize {
  path: string;
  size: number;
}

export interface FileOperation {
  success: boolean;
  message: string;
  path?: string;
}

export interface SearchResult {
  items: FileNode[];
  total: number;
  query: string;
  /** True when the search stopped before it had looked everywhere. */
  truncated?: boolean;
}

export interface TreeNode {
  name: string;
  path: string;
  is_dir: boolean;
  /** Present on leaves, so a tree click can open the preview directly. */
  size?: number;
  modified?: string;
  children?: TreeNode[];
}

export type { AppSettings };

export interface ChatMessage {
  id: string;
  role: 'user' | 'assistant';
  content: string;
  /** Ordered reasoning/tool transcript, persisted so history keeps its shape. */
  activity?: { kind: 'reasoning' | 'tool'; tool?: string; status?: 'running' | 'done' | 'cancelled'; args?: Record<string, unknown>; result?: unknown; text?: string }[];
  /** Flat scratchpad, kept for older messages saved before `activity`. */
  reasoning?: string;
  sources?: { file_path: string; score: number }[];
  timestamp: number;
  /** Per-turn performance, captured by the agent SSE generator and persisted
   *  via the same /chat_history/messages call. Zeros for user messages and
   *  for legacy rows saved before the perf columns existed. */
  ttft_ms?: number;
  total_ms?: number;
  tokens?: number;
  tps?: number;
  /** Which provider actually served this assistant reply. Resolved
   *  server-side from the request override or the session default;
   *  the chat UI looks the provider up to render the "via <name>"
   *  badge. Empty for user messages. */
  provider_id?: string | null;
  /** Plans submitted by the agent during this turn. Drives the
   *  inline approve-and-execute button rendered next to the chat
   *  bubble so the user doesn't have to navigate to the approval
   *  center for a single-turn plan. */
  plans?: AgentPlan[];
  /** Legacy field kept around so old rows (saved before the providers
   *  refactor) still parse. New writes never set it; the chat UI no
   *  longer reads it. */
  use_fast?: boolean;
}

export interface ChatSession {
  id: string;
  title: string;
  messages: ChatMessage[];
  updated_at: number;
  session_type: string;
  /** Default provider for this session. Set on session create from
   *  the main provider, then mutable from the chat UI — picking a
   *  different provider in the dropdown updates this and all
   *  subsequent messages in the session go through it. The agent
   *  endpoint reads this when the request does not override. */
  provider_id?: string | null;
}

export interface ChatHistoryResponse {
  sessions: ChatSession[];
  current_session_id: string | null;
}

export async function fetchChatSessions(sessionType?: string): Promise<ChatHistoryResponse> {
  const params = sessionType ? `?session_type=${sessionType}` : '';
  const res = await authFetch(`${API_BASE}/chat_history/sessions${params}`);
  if (!res.ok) throw await apiError(res, '读取对话列表失败');
  return res.json();
}

export async function createChatSession(sessionType: string = 'chat'): Promise<ChatSession> {
  const res = await authFetch(`${API_BASE}/chat_history/sessions`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ session_type: sessionType }),
  });
  if (!res.ok) throw await apiError(res, '新建对话失败');
  return res.json();
}

export async function deleteChatSession(sessionId: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/chat_history/sessions/${sessionId}`, {
    method: 'DELETE',
  });
  if (!res.ok) throw await apiError(res, '删除对话失败');
}

export async function addChatMessage(
  sessionId: string,
  role: 'user' | 'assistant',
  content: string,
  sources?: { file_path: string; score: number }[],
  reasoning?: string,
  activity?: unknown[],
  perf?: { ttft_ms?: number; total_ms?: number; tokens?: number; tps?: number },
  providerId?: string | null,
  plans?: AgentPlan[]
): Promise<ChatMessage> {
  const res = await authFetch(`${API_BASE}/chat_history/messages`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      session_id: sessionId, role, content,
      sources, reasoning: reasoning ?? '', activity: activity ?? [],
      ...(perf ?? {}),
      // Persist which provider served the reply. The chat bubble reads
      // this to render the "via <name>" badge so the user can tell at a
      // glance which model served the reply, including after a reload.
      provider_id: providerId ?? null,
      // Persist agent plans so the bubble can offer an inline
      // "批准并执行" button without the user navigating to the
      // approval center. None for messages without plans.
      plans: plans ?? null,
    }),
  });
  if (!res.ok) throw await apiError(res, '发送消息失败');
  return res.json();
}

export async function updateChatSessionTitle(sessionId: string, title: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/chat_history/sessions/${sessionId}/title`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ session_id: sessionId, title }),
  });
  if (!res.ok) throw await apiError(res, '重命名对话失败');
}

export interface AgentMessage {
  id: string;
  role: 'user' | 'assistant' | 'tool';
  content: string;
  tool_calls?: Array<{
    name: string;
    arguments: Record<string, unknown>;
    result?: unknown;
  }>;
  timestamp: number;
}

export interface AgentToolDisplay {
  name: string;
  risk_label: string;
  display: {
    title?: string;
    summary?: string;
    risk?: 'read' | 'approval';
    params?: Record<string, string>;
  };
}

export async function getAgentTools(): Promise<{
  tools: string[];
  definitions: AgentToolDefinition[];
  display: AgentToolDisplay[];
}> {
  const res = await authFetch(`${API_BASE}/agent/tools`);
  if (!res.ok) throw await apiError(res, '读取工具列表失败');
  return res.json();
}

// ---- LLM providers ----

export async function listProviders(): Promise<LLMProvider[]> {
  const res = await authFetch(`${API_BASE}/providers`);
  if (!res.ok) throw await apiError(res, '读取模型服务列表失败');
  return res.json();
}

export async function createProvider(input: LLMProviderCreate): Promise<LLMProvider> {
  const res = await authFetch(`${API_BASE}/providers`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(input),
  });
  if (!res.ok) {
    let detail = '添加模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function updateProvider(id: string, patch: LLMProviderUpdate): Promise<LLMProvider> {
  const res = await authFetch(`${API_BASE}/providers/${id}`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(patch),
  });
  if (!res.ok) {
    let detail = '改模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function deleteProvider(id: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/providers/${id}`, { method: 'DELETE' });
  if (!res.ok) {
    let detail = '删模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
}

export async function setMainProvider(id: string): Promise<LLMProvider> {
  const res = await authFetch(`${API_BASE}/providers/${id}/set_main`, { method: 'POST' });
  if (!res.ok) {
    let detail = '设为主模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

// ---- Embedding providers ----

export async function listEmbeddingProviders(): Promise<EmbeddingProvider[]> {
  const res = await authFetch(`${API_BASE}/embedding_providers`);
  if (!res.ok) throw await apiError(res, '读取向量服务列表失败');
  return res.json();
}

export async function createEmbeddingProvider(input: EmbeddingProviderCreate): Promise<EmbeddingProvider> {
  const res = await authFetch(`${API_BASE}/embedding_providers`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(input),
  });
  if (!res.ok) {
    let detail = '添加向量模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function updateEmbeddingProvider(id: string, patch: EmbeddingProviderUpdate): Promise<EmbeddingProvider> {
  const res = await authFetch(`${API_BASE}/embedding_providers/${id}`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(patch),
  });
  if (!res.ok) {
    let detail = '改向量模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function deleteEmbeddingProvider(id: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/embedding_providers/${id}`, { method: 'DELETE' });
  if (!res.ok) {
    let detail = '删向量模型失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
}

// ---- API tokens ----

/**
 * A long-lived token for scripts and other programs. The plaintext is
 * returned exactly once, at creation time; the server keeps only its
 * hash, so the list can never show it again.
 */
export interface ApiTokenInfo {
  id: string;
  name: string;
  /** The first 12 characters of the token, enough to recognise it. */
  prefix: string;
  scopes: string[];
  /**
   * What the key sees where no rule says otherwise: "all" (it sees the
   * whole netdisk) or "none" (it sees nothing until a rule opens
   * something).
   */
  default_mode: string;
  /**
   * The most this key may ever do: "read" or "write".
   *
   * A key whose ceiling is "read" may never change anything, whatever
   * the rules below it say.
   */
  max_mode: string;
  /** How many rules the key has of its own. */
  rule_count: number;
  /**
   * Whether this key may run commands inside the sandbox.
   *
   * Off unless the administrator turns it on for this key: the sandbox
   * gives a command the machine.  What the command sees of the netdisk
   * is the key's own view.
   */
  sandbox: boolean;
  /**
   * Whether this key may delete for good instead of moving things to
   * the trash.  Off unless an administrator turns it on for the key:
   * an agent that can skip the trash can empty the netdisk with one
   * call.
   */
  allow_permanent_delete: boolean;
  /**
   * Whether the plaintext was kept, so this key can be looked at again
   * from the list.  A key signed "shown once" has false here and the
   * server cannot show it -- only its hash was kept.
   */
  revealable: boolean;
  /** Unix seconds. */
  created_at: number;
  /** Unix seconds; 0 means it never expires. */
  expires_at: number;
  /** Unix seconds, or null when it has never been used. */
  last_used_at: number | null;
}

export interface ApiTokenCreated extends ApiTokenInfo {
  token: string;
  warning: string;
}

export async function listApiTokens(): Promise<ApiTokenInfo[]> {
  const res = await authFetch(`${API_BASE}/auth/tokens`);
  if (!res.ok) throw await apiError(res, '读取 API Token 列表失败');
  const body = await res.json();
  return Array.isArray(body?.tokens) ? body.tokens : [];
}

export async function createApiToken(input: { name: string; scopes: string[]; expires_days: number; max_mode?: string; sandbox?: boolean; revealable?: boolean; allow_permanent_delete?: boolean }): Promise<ApiTokenCreated> {
  const res = await authFetch(`${API_BASE}/auth/tokens`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(input),
  });
  if (!res.ok) throw await apiError(res, '创建 API Token 失败');
  return res.json();
}

/**
 * Whether this key may run commands in the sandbox.
 *
 * The sandbox is a place to run commands in, not a prize: it is off
 * for every key until somebody says otherwise, and the view of the
 * netdisk inside it is the key's own.
 */
export async function setTokenSandbox(id: string, enabled: boolean): Promise<void> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}/sandbox`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!res.ok) throw await apiError(res, '设置沙箱失败');
}

/**
 * Whether this key may delete for good instead of moving things to
 * the trash.
 *
 * Off for every key until an administrator says otherwise: a key is
 * what an agent holds, and an agent that can skip the trash can empty
 * the netdisk with one call.
 */
export async function setTokenPermanentDelete(id: string, enabled: boolean): Promise<void> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}/permanent-delete`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!res.ok) throw await apiError(res, '设置永久删除权限失败');
}

export async function revokeApiToken(id: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}`, { method: 'DELETE' });
  if (!res.ok) throw await apiError(res, '吊销 API Token 失败');
}

/**
 * Give a key another name.
 *
 * The name is the only label a key has, and it is what tells two keys
 * apart when somebody is about to revoke one.  It grants nothing and
 * takes nothing away, so it can be changed at any time.
 */
export async function renameApiToken(id: string, name: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ name }),
  });
  if (!res.ok) throw await apiError(res, '改名失败');
}

/**
 * Give a key a new secret.
 *
 * The key keeps its name, its scopes and its visible directories;
 * only the secret changes, and the old one stops working at once.
 * This is the way out of "the copy of the token is lost" without
 * re-doing the whole setup of the key -- the plaintext comes back
 * once, for the same reason it does when a key is created.
 *
 * `revealable` flips whether the new plaintext is kept for viewing
 * again; left out, the key keeps the choice it was signed with.
 */
export async function rotateApiToken(id: string, revealable?: boolean): Promise<{ id: string; token: string; revealable: boolean; warning: string }> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}/rotate`, {
    method: 'POST',
    headers: revealable === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: revealable === undefined ? undefined : JSON.stringify({ revealable }),
  });
  if (!res.ok) throw await apiError(res, '换密钥失败');
  return res.json();
}

/**
 * Look at a key's plaintext again.
 *
 * Only works for a key signed "多次可见"; a "单次可见" key has only
 * its hash, and the server answers with that rather than a secret.
 */
export async function revealApiToken(id: string): Promise<{ id: string; token: string }> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}/secret`);
  if (!res.ok) throw await apiError(res, '查看密钥失败');
  return res.json();
}

/**
 * Stop keeping the plaintext of a key.
 *
 * The secret itself is not touched -- the key keeps working exactly
 * as before; it just cannot be looked at from the list any more.
 */
export async function hideApiToken(id: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(id)}/hide`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '设为单次可见失败');
}

/**
 * One rule of a key's view: what it may do at a path.
 *
 * "none" means the path is not even visible, "read" means it can be
 * looked at but not changed, "write" means it can be changed too.
 */
export interface TokenRule {
  id: string;
  path: string;
  mode: string;
  created_at: number;
  /**
   * Whether the place this rule names is still there.
   *
   * A rule about a folder that has been renamed or removed says
   * nothing about anything, and nobody notices until a key turns out
   * to see something it should not.
   */
  exists?: boolean;
}

/** The view of one key: its own rules, and the rules of every key. */
export interface TokenAcl {
  token_id: string;
  default_mode: string;
  /** The ceiling of the key: "read" or "write". */
  max_mode: string;
  rules: TokenRule[];
  global_rules: TokenRule[];
}

/**
 * Whether the storage root is really there.
 *
 * A disk of its own can be unplugged, and the path stays behind as an
 * empty directory on the system disk.  This says which of the two it
 * is, so that the page can say it out loud instead of showing an
 * empty netdisk as if that were normal.
 */
export interface StorageInfo {
  status: 'ready' | 'missing' | 'not_mounted';
  /** What is wrong, when something is. */
  detail: string;
  path: string;
  filesystem: string;
  /** Whether the disk keeps upper case and lower case apart. */
  case_insensitive: boolean;
  /** Whether the disk keeps Unix permissions. */
  keeps_permissions: boolean;
}

export async function fetchStorageStatus(): Promise<{ storage: StorageInfo; missing_index: number }> {
  const res = await authFetch(`${API_BASE}/fs/storage`);
  if (!res.ok) throw await apiError(res, '读取存储状态失败');
  return res.json();
}

/**
 * The index rows whose files are not there.
 *
 * They are not thrown away on their own: a file that comes back should
 * be found again.  The administrator says when they are gone for good.
 */
export async function fetchMissingIndex(): Promise<{ entries: { path: string; first_seen: number; last_seen: number }[]; count: number }> {
  const res = await authFetch(`${API_BASE}/index/missing`);
  if (!res.ok) throw await apiError(res, '读取索引丢失条目失败');
  return res.json();
}

export async function clearMissingIndex(): Promise<{ removed: number }> {
  const res = await authFetch(`${API_BASE}/index/missing`, { method: 'DELETE' });
  if (!res.ok) throw await apiError(res, '清理索引丢失条目失败');
  return res.json();
}

/**
 * Throw away the audit entries older than a day.
 *
 * The day is written as it is on a calendar: "2026-12-01".  Everything
 * before it goes; the throwing away is written down too.
 */
export async function deleteAuditBefore(before: string): Promise<{ removed: number }> {
  const res = await authFetch(`${API_BASE}/audit?before=${encodeURIComponent(before)}`, {
    method: 'DELETE',
  });
  if (!res.ok) throw await apiError(res, '删除审计日志失败');
  return res.json();
}

/**
 * One line of the audit log: what was done, and by whom.
 */
export interface AuditEntry {
  id: number;
  /** Unix seconds. */
  at: number;
  /** Who did it. */
  actor: string;
  /** What kind of caller it was: a person at a keyboard, or a key. */
  actor_kind: string;
  /** What was done: "file.deleted", "token.created". */
  action: string;
  /** What it was done to. */
  target: string;
  /** Anything else worth remembering about it. */
  detail: string;
}

/**
 * The record of what was done, and by whom.
 *
 * Only an administrator can read it.
 */
export async function fetchAudit(params?: { limit?: number; actor?: string; action?: string }): Promise<{ entries: AuditEntry[]; count: number; total: number }> {
  const query = new URLSearchParams();
  if (params?.limit) query.set('limit', String(params.limit));
  if (params?.actor) query.set('actor', params.actor);
  if (params?.action) query.set('action', params.action);
  const suffix = query.toString() ? `?${query.toString()}` : '';
  const res = await authFetch(`${API_BASE}/audit${suffix}`);
  if (!res.ok) throw await apiError(res, '读取审计日志失败');
  return res.json();
}

export async function fetchTokenAcl(tokenId: string): Promise<TokenAcl> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(tokenId)}/acl`);
  if (!res.ok) throw await apiError(res, '读取密钥可见范围失败');
  return res.json();
}

/**
 * Give a key a rule, or change the one it has.
 *
 * The rule belongs to this key alone.  The rules that hold for every
 * key have their own place: see `setGlobalAclRule`.
 */
export async function setTokenAclRule(
  tokenId: string,
  path: string,
  mode: string,
): Promise<TokenRule> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(tokenId)}/acl`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, mode, scope: 'token' }),
  });
  if (!res.ok) throw await apiError(res, '保存规则失败');
  return res.json();
}

/** The rules that hold for every key. */
export async function fetchGlobalAcl(): Promise<{ rules: TokenRule[] }> {
  const res = await authFetch(`${API_BASE}/auth/acl/global`);
  if (!res.ok) throw await apiError(res, '读取共同规则失败');
  return res.json();
}

/** Give a rule that holds for every key. */
export async function setGlobalAclRule(path: string, mode: string): Promise<TokenRule> {
  const res = await authFetch(`${API_BASE}/auth/acl/global`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, mode }),
  });
  if (!res.ok) throw await apiError(res, '保存共同规则失败');
  return res.json();
}

export async function deleteTokenAclRule(ruleId: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/auth/tokens/acl/${encodeURIComponent(ruleId)}`, { method: 'DELETE' });
  if (!res.ok) throw await apiError(res, '删除规则失败');
}

export async function setTokenAclDefault(tokenId: string, mode: string): Promise<{ default_mode: string }> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(tokenId)}/acl/default`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ mode }),
  });
  if (!res.ok) throw await apiError(res, '保存默认可见范围失败');
  return res.json();
}

/**
 * The scopes of a key: whether it may read, and whether it may write.
 *
 * These used to be fixed when the key was issued, so a key handed out
 * read-only could never be widened -- the only way was a new key and
 * a new secret everywhere.  They are read from the row on every
 * request, so a change takes hold at once and the secret stays the
 * same.
 */
export async function setTokenScopes(tokenId: string, scopes: string[]): Promise<{ scopes: string[] }> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(tokenId)}/scopes`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ scopes }),
  });
  if (!res.ok) throw await apiError(res, '保存读/写失败');
  return res.json();
}

/**
 * The ceiling of a key: how much it may ever do.
 *
 * "read" means the key may never change anything, whatever the rules
 * below it say.
 */
export async function setTokenAclPermission(tokenId: string, mode: string): Promise<{ max_mode: string }> {
  const res = await authFetch(`${API_BASE}/auth/tokens/${encodeURIComponent(tokenId)}/acl/permission`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ mode }),
  });
  if (!res.ok) throw await apiError(res, '保存密钥权限失败');
  return res.json();
}

/**
 * Check that an address and a key actually work together, from the
 * browser's side. The address on the quick-connect page can point at a
 * different host from the one the page was served from -- the public
 * address, say, when the agent runs somewhere else -- so this goes to
 * that address rather than to the API base.
 */
export async function testRemoteAccess(
  address: string,
  token: string,
): Promise<{ ok: boolean; message: string }> {
  try {
    const res = await fetch(`${address}${API_BASE}/fs/browse?path=/`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    if (res.status === 401) return { ok: false, message: '密钥无效或已过期' };
    if (res.status === 403) return { ok: false, message: '密钥的权限不够' };
    if (!res.ok) return { ok: false, message: `服务器返回 ${res.status}` };
    const body = await res.json().catch(() => ({}));
    const count = body?.total_count ?? body?.items?.length ?? 0;
    return { ok: true, message: `连上了，根目录 ${count} 项` };
  } catch {
    return { ok: false, message: '连不上：地址可能填错了，或者这台机器到不了那个地址' };
  }
}

// ---- Agent streaming (SSE) ----

export type AgentStreamEvent =
  | { type: 'meta'; steps_max: number; provider_id?: string; provider_name?: string }
  | { type: 'step'; step: number; of: number }
  | { type: 'reasoning'; text: string }
  | { type: 'token'; text: string }
  | { type: 'tool_start'; tool: string; args?: Record<string, unknown> }
  | { type: 'tool'; tool: string; args?: Record<string, unknown>; result: unknown }
  | { type: 'done'; response: string; reasoning?: string; plans: AgentPlan[]; steps_used: number; ttft_ms?: number; total_ms?: number; tokens?: number; tps?: number; provider_id?: string; provider_name?: string }
  | { type: 'error'; message: string };

export interface AgentToolParam {
  type: string;
  description?: string;
}

export interface AgentToolDefinition {
  function: {
    name: string;
    description: string;
    parameters?: { properties?: Record<string, AgentToolParam> };
  };
}

/**
 * Consume /agent/chat/stream. `signal` lets the caller abort mid-generation;
 * the backend treats the disconnect as a normal stop and keeps the partial text.
 */
/** Tell the server the user stopped a turn, with what had arrived. */
export async function abortAgentChat(
  sessionId: string, content: string,
): Promise<{ success: boolean; saved_message_id?: string | null }> {
  const res = await authFetch(`${API_BASE}/agent/chat/abort`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ session_id: sessionId, content }),
  });
  if (!res.ok) throw await apiError(res, '停止失败');
  return res.json();
}

export async function streamAgentMessage(
  message: string,
  sessionId: string | undefined,
  onEvent: (event: AgentStreamEvent) => void,
  signal?: AbortSignal,
  options?: { providerId?: string | null }
): Promise<void> {
  const res = await authFetch(`${API_BASE}/agent/chat/stream`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      message,
      session_id: sessionId,
      // Per-turn provider override. Resolution precedence on the
      // server: this id > session.provider_id > main. A stale or
      // unknown id falls through silently rather than 400-ing.
      provider_id: options?.providerId ?? null,
    }),
    signal,
  });
  if (!res.ok || !res.body) {
    // The server knows what went wrong -- "模型正忙", "额度用尽了",
    // "这条消息太长了" -- and it says it in Chinese. Keep that
    // sentence; a bare status code throws it away.
    if (res.status === 401) throw new Error('登录已过期');
    throw await apiError(res, `请求失败 (${res.status})`);
  }

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });

    // SSE frames are separated by a blank line
    const frames = buffer.split('\n\n');
    buffer = frames.pop() ?? '';
    for (const frame of frames) {
      let event = 'message';
      const dataLines: string[] = [];
      for (const line of frame.split('\n')) {
        if (line.startsWith('event:')) event = line.slice(6).trim();
        else if (line.startsWith('data:')) dataLines.push(line.slice(5).trim());
      }
      if (!dataLines.length) continue;
      try {
        onEvent({ type: event, ...JSON.parse(dataLines.join('\n')) } as AgentStreamEvent);
      } catch {
        // ignore malformed frame rather than killing the stream
      }
    }
  }
}

// ---- Plans & Approval ----

export async function fetchPlans(status?: string): Promise<AgentPlan[]> {
  const params = status ? `?status=${encodeURIComponent(status)}` : '';
  const res = await authFetch(`${API_BASE}/plans${params}`);
  if (!res.ok) throw await apiError(res, '读取计划失败');
  const data = await res.json();
  return data.plans || [];
}

export async function fetchPlan(planId: string): Promise<AgentPlan> {
  const res = await authFetch(`${API_BASE}/plans/${planId}`);
  if (!res.ok) throw await apiError(res, '读取计划失败');
  return res.json();
}

/** One entry in a plan's execution log: a thing that was tried. */
export interface PlanLogEntry {
  id: string;
  action_id?: string | null;
  action_type: string;
  source_path?: string | null;
  target_path?: string | null;
  success: boolean;
  message?: string | null;
  timestamp: number;
}

export async function fetchPlanLog(planId: string): Promise<PlanLogEntry[]> {
  const res = await authFetch(`${API_BASE}/plans/${planId}/log`);
  if (!res.ok) throw await apiError(res, '读取计划日志失败');
  const data = await res.json();
  return (data.log || []) as PlanLogEntry[];
}

export interface CreatePlanInput {
  title: string;
  summary?: string;
  source?: string;
  actions: Array<{
    action_type: PlanActionType;
    source_path?: string | null;
    target_path?: string | null;
    reason?: string;
  }>;
}

export async function createPlan(input: CreatePlanInput): Promise<AgentPlan> {
  const res = await authFetch(`${API_BASE}/plans`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(input),
  });
  if (!res.ok) throw await apiError(res, '创建计划失败');
  return res.json();
}

/**
 * Turn a non-OK response into an Error carrying the server's own message.
 * The backend explains *why* a call was refused ("Plan is executed, cannot
 * approve", "Plan not found") and that is the part the user needs — a bare
 * "Failed to reject plan" hides both the cause and the difference between a
 * missing plan and a plan in the wrong state.
 */
async function planError(res: Response, fallback: string): Promise<Error> {
  let detail = '';
  try {
    const body = await res.json();
    if (body && typeof body.detail === 'string') detail = body.detail;
  } catch {
    // Not JSON, or the body was already consumed. Keep the fallback.
  }
  if (res.status === 404) return new Error('这个计划已不存在，可能已被删除');
  return new Error(detail || fallback);
}

export async function approvePlan(planId: string): Promise<AgentPlan> {
  const res = await authFetch(`${API_BASE}/plans/${planId}/approve`, { method: 'POST' });
  if (!res.ok) throw await planError(res, '批准计划失败');
  return res.json();
}

export async function rejectPlan(planId: string): Promise<AgentPlan> {
  const res = await authFetch(`${API_BASE}/plans/${planId}/reject`, { method: 'POST' });
  if (!res.ok) throw await planError(res, '驳回计划失败');
  return res.json();
}

export async function executePlan(planId: string): Promise<AgentPlan> {
  const res = await authFetch(`${API_BASE}/plans/${planId}/execute`, { method: 'POST' });
  if (!res.ok) throw await planError(res, '执行计划失败');
  return res.json();
}

export async function deletePlan(planId: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/plans/${planId}`, { method: 'DELETE' });
  if (!res.ok) throw await planError(res, '删除计划失败');
}

// ---- Auto Indexer ----

export async function fetchAutoIndexStatus(): Promise<AutoIndexStatus> {
  const res = await authFetch(`${API_BASE}/settings/auto_index_status`);
  if (!res.ok) throw await apiError(res, '读取自动索引状态失败');
  return res.json();
}

// ---- Service Health ----

export interface ServiceProbe {
  ok: boolean;
  detail?: string;
  latency_ms?: number;
}

/**
 * A probe for a service that has no address is null: there is nothing
 * to test, and a red badge would say "broken" about something that was
 * never switched on.
 */
export type ServiceProbes = Record<string, ServiceProbe | null>;

export interface ServiceHealth {
  ok: boolean;
  detail?: string | null;
  total_mb?: number;
  available_mb?: number;
}

export async function fetchServiceHealth(): Promise<Record<string, ServiceHealth>> {
  const res = await authFetch(`${API_BASE}/settings/service_health`);
  if (!res.ok) throw await apiError(res, '读取服务状态失败');
  return res.json();
}

/**
 * Ask every configured service to do the one thing this program asks of
 * it. A green badge then means "a chat will get an answer", not "an
 * address was typed".
 */
export async function testConnections(): Promise<ServiceProbes> {
  const res = await authFetch(`${API_BASE}/settings/test_connection`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '测试连接失败');
  return res.json();
}

/**
 * The addresses of the OCR and the image-embedding service. Each is one
 * address (and, for OCR, one key), so they are not a list of providers
 * but a single row each.
 */
export interface ServiceEndpoints {
  ocr_base_url: string;
  ocr_api_key: string;
  image_embedding_base_url: string;
  /** The addresses the deployment supplies, shown as the fallback. */
  ocr_env_url: string;
  image_embedding_env_url: string;
}

export async function fetchServiceEndpoints(): Promise<ServiceEndpoints> {
  const res = await authFetch(`${API_BASE}/settings/services`);
  if (!res.ok) throw await apiError(res, '读取服务地址失败');
  return res.json();
}

export async function updateServiceEndpoints(
  patch: Partial<Pick<ServiceEndpoints, 'ocr_base_url' | 'ocr_api_key' | 'image_embedding_base_url'>>,
): Promise<ServiceEndpoints> {
  const res = await authFetch(`${API_BASE}/settings/services`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(patch),
  });
  if (!res.ok) {
    let detail = '保存服务地址失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export interface IndexStats {
  total_files: number;
  total_dirs: number;
  indexed_files: number;
  indexed_dirs: number;
  last_index_time: string | null;
  storage_used: number;
  unsupported_count: number;
  failed_count: number;
}

/** Files present in storage but absent from the index, split by cause. */
export interface IndexSkipped {
  unsupported: { path: string; ext: string }[];
  failed: { path: string; reason: string }[];
  oversized: { path: string; size: string }[];
  /** Keyword-searchable but still being embedded, chunk by chunk. */
  partial_vector: { path: string; done: number; total: number; percent: number }[];
}

export async function fetchIndexStats(): Promise<IndexStats> {
  const res = await authFetch(`${API_BASE}/settings/index_stats`);
  if (!res.ok) throw await apiError(res, '读取索引统计失败');
  return res.json();
}

/** What the OCR is doing, and what it has done. */
export interface OcrStatus {
  running: boolean;
  paused: boolean;
  documents: number;
  documents_done: number;
  documents_failed: number;
  pages: number;
  pages_done: number;
  chars: number;
  current: string;
  waiting: number;
  waiting_paths: string[];
  engine_ready: boolean;
  engine_error: string;
  documents_known: number;
  recognised: OcrDocument[];
}

export interface OcrDocument {
  path: string;
  pages: number;
  chars: number;
  status: string;
  updated_at: number;
}

export interface OcrDocumentText {
  path: string;
  status: string;
  text: string;
  pages: number;
  chars: number;
}

export async function fetchOcrDocument(path: string): Promise<OcrDocumentText> {
  const res = await authFetch(`${API_BASE}/ocr/document?path=${encodeURIComponent(path)}`);
  if (!res.ok) throw await apiError(res, '读取识别结果失败');
  const raw = await res.json() as Partial<OcrDocumentText>;
  return {
    path: raw.path ?? path,
    status: raw.status ?? 'none',
    text: raw.text ?? '',
    pages: raw.pages ?? 0,
    chars: raw.chars ?? 0,
  };
}

export async function fetchOcrStatus(): Promise<OcrStatus> {
  const res = await authFetch(`${API_BASE}/ocr/status`);
  if (!res.ok) throw await apiError(res, '读取识别状态失败');
  const raw = await res.json() as Partial<OcrStatus>;
  return {
    running: raw.running ?? false,
    paused: raw.paused ?? false,
    documents: raw.documents ?? 0,
    documents_done: raw.documents_done ?? 0,
    documents_failed: raw.documents_failed ?? 0,
    pages: raw.pages ?? 0,
    pages_done: raw.pages_done ?? 0,
    chars: raw.chars ?? 0,
    current: raw.current ?? '',
    waiting: raw.waiting ?? 0,
    waiting_paths: raw.waiting_paths ?? [],
    engine_ready: raw.engine_ready ?? false,
    engine_error: raw.engine_error ?? '',
    documents_known: raw.documents_known ?? 0,
    recognised: raw.recognised ?? [],
  };
}

export async function startOcr(limit = 0): Promise<{ started: boolean }> {
  const res = await authFetch(`${API_BASE}/ocr/start`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ limit }),
  });
  if (!res.ok) throw await apiError(res, '开始识别失败');
  return await res.json();
}

export async function recogniseOne(path: string): Promise<{ success: boolean; error?: string }> {
  const res = await authFetch(`${API_BASE}/ocr/recognise`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path }),
  });
  if (!res.ok) throw await apiError(res, '识别失败');
  return await res.json();
}

export async function stopOcr(): Promise<{ running: boolean }> {
  const res = await authFetch(`${API_BASE}/ocr/stop`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '停止识别失败');
  return await res.json();
}

export async function fetchIndexSkipped(): Promise<IndexSkipped> {
  const res = await authFetch(`${API_BASE}/settings/index_skipped`);
  if (!res.ok) throw await apiError(res, '读取跳过列表失败');
  const raw = await res.json() as Partial<IndexSkipped>;
  // Defaults matter: a backend that predates a category returns no key for it,
  // and indexing it as undefined crashed the page into a blank screen.
  return {
    unsupported: raw.unsupported ?? [],
    failed: raw.failed ?? [],
    oversized: raw.oversized ?? [],
    partial_vector: raw.partial_vector ?? [],
  };
}

export async function pauseAutoIndex(seconds: number): Promise<{ paused: boolean; seconds: number }> {
  const res = await authFetch(`${API_BASE}/settings/auto_index/pause`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ seconds }),
  });
  if (!res.ok) throw await apiError(res, '暂停索引失败');
  return res.json();
}

export async function resumeAutoIndex(): Promise<{ paused: boolean }> {
  const res = await authFetch(`${API_BASE}/settings/auto_index/resume`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '继续索引失败');
  return res.json();
}

export async function runAutoIndexNow(): Promise<Record<string, number>> {
  const res = await authFetch(`${API_BASE}/settings/auto_index/run`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '运行自动索引失败');
  return res.json();
}


export interface RagStreamHandlers {
  onSearching?: () => void;
  onSources?: (sources: { file_path: string; score: number }[]) => void;
  onToken?: (text: string) => void;
  /** The model's scratchpad for the summary, kept separate from the answer. */
  onReasoning?: (text: string) => void;
}

/**
 * Stream the grounded answer from /rag/query/stream.
 *
 * Generation runs at roughly 30 tok/s on CPU, so the answer takes over a
 * minute; streaming leaves the user reading it instead of watching a spinner.
 */
export async function streamRagQuery(
  question: string,
  handlers: RagStreamHandlers,
  topK = 5,
  signal?: AbortSignal
): Promise<string> {
  const res = await authFetch(`${API_BASE}/rag/query/stream`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ question, top_k: topK }),
    signal,
  });
  if (!res.ok || !res.body) throw new Error(`请求失败 (${res.status})`);

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  let answer = '';

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    const frames = buffer.split('\n\n');
    buffer = frames.pop() ?? '';
    for (const frame of frames) {
      let event = 'message';
      const dataLines: string[] = [];
      for (const line of frame.split('\n')) {
        if (line.startsWith('event:')) event = line.slice(6).trim();
        else if (line.startsWith('data:')) dataLines.push(line.slice(5).trim());
      }
      if (!dataLines.length) continue;
      try {
        const payload = JSON.parse(dataLines.join('\n'));
        if (event === 'meta') handlers.onSearching?.();
        else if (event === 'sources') handlers.onSources?.(payload.sources || []);
        else if (event === 'reasoning') handlers.onReasoning?.(payload.text || '');
        else if (event === 'token') { answer += payload.text || ''; handlers.onToken?.(payload.text || ''); }
        else if (event === 'done') answer = payload.answer || answer;
        else if (event === 'error') throw new Error(payload.message);
      } catch (e) {
        if (e instanceof Error) throw e;
      }
    }
  }
  return answer;
}

// ---- Hybrid Search ----

export interface HybridSearchResult {
  path: string;
  name: string;
  preview: string;
  score: number;
  sources: string[];
  /** Which chunk matched — the unit both channels index. */
  chunk_idx: number;
  /** Length of the matched chunk, so the snippet can say how much is behind it. */
  text_len?: number;
}

export interface HybridSearchResponse {
  results: HybridSearchResult[];
  keyword_count: number;
  semantic_count: number;
  /**
   * Why the semantic channel did not run, when it did not: no embedding
   * service, or one that did not answer. Without this the page would
   * show "语义命中 0 路" for a search that never happened.
   */
  semantic_error?: string | null;
  query: string;
}

export type SearchMode = 'hybrid' | 'keyword' | 'semantic';

export async function hybridSearch(
  query: string,
  topK: number = 10,
  mode: SearchMode = 'hybrid'
): Promise<HybridSearchResponse> {
  const params = new URLSearchParams({ query, top_k: String(topK), mode });
  const res = await authFetch(`${API_BASE}/search/hybrid?${params}`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '搜索失败');
  return res.json();
}

// ---- Picture search ----

/** A picture the search found. */
export interface ImageHit {
  path: string;
  name: string;
  score: number;
  size: number;
  modified_at: number;
  /** Key for the little picture; a picture element cannot send a header. */
  thumbnail_token?: string;
  /** True for the picture the search started from. */
  is_source?: boolean;
}

export interface ImageSearchResponse {
  results: ImageHit[];
}

/** Find pictures by a description of what they show. */
export async function searchImages(query: string, topK: number = 12): Promise<ImageSearchResponse> {
  const res = await authFetch(`${API_BASE}/images/search`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ query, top_k: topK }),
  });
  if (!res.ok) {
    let detail = '图片检索失败';
    try {
      const body = await res.json();
      if (body?.detail) detail = body.detail;
    } catch { /* the body was not JSON */ }
    throw new Error(detail);
  }
  return res.json();
}

/** Find pictures that look like a given picture. */
export async function searchSimilarImages(path: string, topK: number = 12): Promise<ImageSearchResponse> {
  const res = await authFetch(`${API_BASE}/images/search/similar`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, top_k: topK }),
  });
  if (!res.ok) {
    let detail = '图片检索失败';
    try {
      const body = await res.json();
      if (body?.detail) detail = body.detail;
    } catch { /* the body was not JSON */ }
    throw new Error(detail);
  }
  return res.json();
}

export interface ImageIndexStartResult extends ImageIndexStatus {
  /** False when the server did not start a build (one was already running). */
  started?: boolean;
  /** Why it did not start. */
  reason?: string;
}

export interface ImageIndexStatus {
  running: boolean;
  paused: boolean;
  total: number;
  done: number;
  skipped: number;
  encoded: number;
  /** Pictures that could not have the cores and were put back in the queue. */
  deferred: number;
  failed: number;
  /** Files whose name says picture but whose content is not one. */
  not_pictures?: number;
  current: string;
  /** How long the last picture took to encode, in seconds. */
  last_encode_seconds?: number;
  started_at: number;
  finished_at: number;
  last_error: string;
  indexed: number;
  /** False when no image-embedding service is configured. */
  available?: boolean;
}

export async function fetchImageIndexStatus(): Promise<ImageIndexStatus> {
  const res = await authFetch(`${API_BASE}/images/index/status`);
  if (!res.ok) throw new Error((await detailOf(res)) || '读取图片索引状态失败');
  return res.json();
}

export async function startImageIndex(limit = 0, rebuild = false): Promise<ImageIndexStartResult> {
  const res = await authFetch(`${API_BASE}/images/index/start`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ limit, rebuild }),
  });
  if (!res.ok) throw new Error((await detailOf(res)) || '建立图片索引失败');
  return res.json();
}

export async function pauseImageIndex(): Promise<ImageIndexStartResult> {
  const res = await authFetch(`${API_BASE}/images/index/pause`, { method: 'POST' });
  if (!res.ok) throw new Error((await detailOf(res)) || '暂停图片索引失败');
  return res.json();
}

export async function resumeImageIndex(): Promise<ImageIndexStartResult> {
  const res = await authFetch(`${API_BASE}/images/index/resume`, { method: 'POST' });
  if (!res.ok) throw new Error((await detailOf(res)) || '继续图片索引失败');
  return res.json();
}

// ---- Knowledge Digest ----

export interface DigestMeta {
  date: string;
  files_count: number;
  generated_by: string;
  created_at: number;
}

export interface Digest extends DigestMeta {
  content: string | null;
}

export async function generateDigest(date?: string): Promise<{ success: boolean; message?: string; date?: string; files_count?: number }> {
  const params = date ? `?date=${date}` : '';
  const res = await authFetch(`${API_BASE}/digest/generate${params}`, { method: 'POST' });
  if (!res.ok) throw await apiError(res, '生成日报失败');
  return res.json();
}

export async function fetchLatestDigest(): Promise<Digest> {
  const res = await authFetch(`${API_BASE}/digest/latest`);
  if (!res.ok) throw await apiError(res, '读取最新日报失败');
  return res.json();
}

export async function fetchDigestList(): Promise<DigestMeta[]> {
  const res = await authFetch(`${API_BASE}/digest/list`);
  if (!res.ok) throw await apiError(res, '读取日报列表失败');
  const data = await res.json();
  return data.digests || [];
}

export async function fetchDigest(date: string): Promise<Digest> {
  const res = await authFetch(`${API_BASE}/digest/${date}`);
  if (!res.ok) throw await apiError(res, '读取日报失败');
  return res.json();
}

// ---- File Download / Upload / Content ----

export async function downloadZip(path: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/fs/download-zip?path=${encodeURIComponent(path)}`);
  if (!res.ok) throw await apiError(res, '打包下载失败');
  const name = (path.split(/[/\\]/).pop() || 'archive') + '.zip';

  // A directory can be very large, and the browser's own download
  // machinery writes it to disk as it arrives rather than asking the
  // machine to hold all of it in memory first.
  try {
    const url = await fetchStreamUrl(path, 1800, true);
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    return;
  } catch {
    // No token, no download. The blob is the last resort.
  }

  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
}

/**
 * Download a file.
 *
 * Where the browser can write straight to disk, the file is streamed
 * there as it arrives, so a large one does not have to fit in memory.
 * Everywhere else the response is collected and handed over as a
 * blob, which is how it has always worked and is the only thing
 * available.
 */
export async function downloadFile(
  path: string,
  onProgress?: (loaded: number, total: number) => void,
): Promise<void> {
  const res = await authFetch(`${API_BASE}/fs/download?path=${encodeURIComponent(path)}`);
  if (!res.ok) throw await apiError(res, '下载失败');

  const name = path.split(/[/\\]/).pop() || 'download';
  const total = Number(res.headers.get('content-length') || 0);

  // Chromium can write the bytes to a file the user chooses as they
  // arrive. Everything else gets the blob.
  const picker = (window as unknown as {
    showSaveFilePicker?: (opts: unknown) => Promise<{
      createWritable: () => Promise<{
        write: (data: BufferSource) => Promise<void>;
        close: () => Promise<void>;
        abort?: () => Promise<void>;
      }>;
    }>;
  }).showSaveFilePicker;

  if (picker && res.body) {
    let handle;
    try {
      handle = await picker({ suggestedName: name });
    } catch {
      // The user closed the picker. That is an answer, not a failure.
      return;
    }
    const writable = await handle.createWritable();
    const reader = res.body.getReader();
    let loaded = 0;
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        await writable.write(value);
        loaded += value.byteLength;
        onProgress?.(loaded, total);
      }
      await writable.close();
    } catch (e) {
      await writable.abort?.();
      throw e;
    }
    return;
  }

  // Without the file picker the browser has to be handed the bytes.
  // Collecting them into a blob means a two-gigabyte file needs two
  // gigabytes of memory, which on a NAS is the wrong machine to ask
  // that of. So the browser's own download machinery is given a link
  // instead, and it writes the file to disk as the bytes arrive.
  try {
    const url = await fetchStreamUrl(path, 1800);
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    return;
  } catch {
    // No token, no download. The blob is the last resort.
  }

  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
  onProgress?.(blob.size, blob.size);
}

/** The piece size for a chunked upload. */
export const UPLOAD_CHUNK_SIZE = 4 * 1024 * 1024;

/** What to do when the name is already taken. */
export type OverwritePolicy = 'never' | 'replace' | 'rename';

export interface UploadConflict {
  message: string;
  existing?: { name: string; size: number; modified?: string };
}

/** A file that is already at the destination. */
export class UploadConflictError extends Error {
  conflict: UploadConflict;
  constructor(conflict: UploadConflict) {
    super(conflict.message);
    this.conflict = conflict;
  }
}

/**
 * Upload one file in pieces.
 *
 * The pieces are kept on the server until the file is finished, so a
 * connection that drops part way through resumes instead of starting
 * over -- which is the difference between a 40MB upload working on a
 * bad connection and not.
 */
export async function uploadFileChunked(
  path: string,
  file: File,
  onProgress?: (loaded: number, total: number) => void,
  overwrite: OverwritePolicy = 'never',
  relDir = '',
  signal?: AbortSignal,
): Promise<{ name: string; path: string; size: number }> {
  const total = Math.max(1, Math.ceil(file.size / UPLOAD_CHUNK_SIZE));
  // Which file this is. The size and the time it was last changed are
  // enough to tell one file from another: two files with the same
  // name and the same size but different content are different files,
  // and the server must not join one's pieces onto the other's.
  const fingerprint = `${file.size}:${file.lastModified}`;
  const initRes = await authFetch(
    `${API_BASE}/fs/upload/init?path=${encodeURIComponent(path)}` +
    `&name=${encodeURIComponent(file.name)}&size=${file.size}&total_chunks=${total}` +
    `&fingerprint=${encodeURIComponent(fingerprint)}` +
    (relDir ? `&rel_dir=${encodeURIComponent(relDir)}` : ''),
    { method: 'POST', signal },
  );
  if (!initRes.ok) throw new Error((await detailOf(initRes)) || '无法开始上传');
  const init = await initRes.json();
  const uploadId: string = init.upload_id;
  try {
    return await sendThePieces(init, uploadId, file, total, onProgress, overwrite, signal);
  } catch (err) {
    // The user stopped it. The pieces would sit in the staging area
    // until the sweep comes, so they are taken away now.
    if (signal?.aborted) await abandonUpload(uploadId);
    throw err;
  }
}

/** Send the pieces of one file, skipping the ones already on the server. */
async function sendThePieces(
  init: { received?: number[] },
  uploadId: string,
  file: File,
  total: number,
  onProgress: ((loaded: number, total: number) => void) | undefined,
  overwrite: OverwritePolicy,
  signal?: AbortSignal,
): Promise<{ name: string; path: string; size: number }> {

  // Pieces that are already on the server -- from a try that lost its
  // connection -- are not sent again. The server hands back the same
  // upload when the same file is going to the same place.
  const have = new Set<number>(Array.isArray(init.received) ? init.received : []);
  const sizeOf = (index: number) => {
    const start = index * UPLOAD_CHUNK_SIZE;
    return Math.min(start + UPLOAD_CHUNK_SIZE, file.size) - start;
  };

  let sent = 0;
  for (let index = 0; index < total; index++) {
    if (have.has(index)) {
      sent += sizeOf(index);
      onProgress?.(sent, file.size);
      continue;
    }
    const start = index * UPLOAD_CHUNK_SIZE;
    const blob = file.slice(start, Math.min(start + UPLOAD_CHUNK_SIZE, file.size));
    const res = await authFetch(
      `${API_BASE}/fs/upload/chunk?upload_id=${uploadId}&index=${index}`,
      { method: 'POST', headers: { 'Content-Type': 'application/octet-stream' }, body: blob, signal },
    );
    if (!res.ok) {
      // The server is still holding the pieces, so the upload can be
      // picked up again rather than thrown away.
      throw new Error((await detailOf(res)) || `第 ${index + 1} 块上传失败`);
    }
    sent += blob.size;
    onProgress?.(sent, file.size);
  }

  const doneRes = await authFetch(
    `${API_BASE}/fs/upload/complete?upload_id=${uploadId}&overwrite=${overwrite}`,
    { method: 'POST', signal },
  );
  if (doneRes.status === 409) {
    const body = await doneRes.json().catch(() => ({}));
    const detail = body?.detail ?? {};
    throw new UploadConflictError({
      message: detail.message || '同名文件已存在',
      existing: detail.existing,
    });
  }
  if (!doneRes.ok) throw new Error((await detailOf(doneRes)) || '上传失败');
  return doneRes.json();
}

async function detailOf(res: Response): Promise<string> {
  try {
    const body = await res.json();
    const d = body?.detail;
    if (typeof d === 'string') return d;
    if (d?.message) return d.message;
    // FastAPI's validation errors are a list of objects; the first one
    // says what was wrong.
    if (Array.isArray(d) && d.length && typeof d[0]?.msg === 'string') {
      return d[0].msg;
    }
  } catch { /* the body was not json */ }
  return '';
}

/**
 * The message to show when a request failed.
 *
 * The server says what went wrong in Chinese, and that is the message
 * worth showing: "存储根读不了" says more than "Failed to fetch
 * directory". The fallback is only used when the server said nothing
 * useful -- and it is Chinese too, because the rest of the page is.
 */
export async function apiError(res: Response, fallback: string): Promise<Error> {
  const detail = await detailOf(res);
  const err = new Error(detail || fallback);
  // The status matters in some places: a write refused because the
  // file moved on (409) is a different thing from one refused because
  // the place is read-only (403), and the caller has to be able to
  // tell them apart.
  (err as Error & { status?: number }).status = res.status;
  return err;
}

/** Throw away an upload that will not be finished, so the server
 *  does not keep its pieces around for a day. */
export async function abandonUpload(uploadId: string): Promise<void> {
  await authFetch(`${API_BASE}/fs/upload?upload_id=${uploadId}`, { method: 'DELETE' }).catch(() => {});
}


export interface Share {
  id: string;
  path?: string;
  name: string;
  is_dir: boolean;
  size: number;
  created_at: number;
  expires_at: number;
  has_password: boolean;
  max_downloads: number;
  downloads: number;
  last_access: number;
  revoked: boolean;
  expired: boolean;
  used_up: boolean;
  active: boolean;
}

/** Who the current session belongs to. */
export interface CurrentUser {
  username: string;
  role: string;
  is_admin: boolean;
  authenticated: boolean;
}

export async function fetchCurrentUser(): Promise<CurrentUser> {
  const res = await authFetch(`${API_BASE}/users/me`);
  if (!res.ok) {
    // Not an administrator. Every page hides its administrator-only
    // buttons behind this flag, so "assume admin" would show them to
    // everybody for as long as the request keeps failing; the server
    // still refuses, but the interface would be offering buttons that
    // cannot work. Unknown means least privilege.
    return { username: '', role: '', is_admin: false, authenticated: false };
  }
  return res.json();
}

// ---- Skills ----

import type { Skill, SkillsState } from './types';

export async function fetchSkills(): Promise<SkillsState> {
  const res = await authFetch(`${API_BASE}/skills`);
  if (!res.ok) throw new Error('加载技能失败');
  return res.json();
}

export async function setSkillsMaster(enabled: boolean): Promise<{ master: boolean }> {
  const res = await authFetch(`${API_BASE}/skills/master`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!res.ok) throw new Error('更新技能总开关失败');
  return res.json();
}

export async function toggleSkill(skillId: string, enabled: boolean): Promise<{ id: string; enabled: boolean }> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}/toggle`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!res.ok) throw new Error('更新技能失败');
  return res.json();
}

export async function addSkill(input: { id: string; label: string; instruction: string; description?: string }): Promise<Skill> {
  const res = await authFetch(`${API_BASE}/skills`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(input),
  });
  if (!res.ok) {
    const b = await res.json().catch(() => ({}));
    throw new Error(typeof b?.detail === 'string' ? b.detail : '添加技能失败');
  }
  return res.json();
}

export async function removeSkill(skillId: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}`, { method: 'DELETE' });
  if (!res.ok) throw new Error('删除技能失败');
}

export async function updateSkill(
  skillId: string,
  payload: { label?: string; description?: string; instruction?: string },
): Promise<Skill> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '更新技能失败');
  }
  return res.json();
}

function encodeSkillPath(path: string): string {
  return path.split('/').map(encodeURIComponent).join('/');
}

export async function getSkillResource(
  skillId: string, path: string,
): Promise<{ path: string; content: string; size: number }> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}/files/${encodeSkillPath(path)}`);
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '读取资源失败');
  }
  return res.json();
}

export async function putSkillResource(
  skillId: string, path: string, content: string,
): Promise<{ path: string; size: number }> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}/files/${encodeSkillPath(path)}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content }),
  });
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '保存资源失败');
  }
  return res.json();
}

export async function downloadSkillResource(skillId: string, path: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}/download/${encodeSkillPath(path)}`);
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '下载失败');
  }
  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = path.split('/').pop() || 'download';
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

export async function uploadSkillResources(
  skillId: string, files: File[],
): Promise<{ files: string[]; count: number }> {
  const form = new FormData();
  files.forEach(f => form.append('files', f, (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name));
  const res = await authFetch(`${API_BASE}/skills/${skillId}/files`, { method: 'POST', body: form });
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '上传资源失败');
  }
  return res.json();
}

export async function deleteSkillResource(
  skillId: string, path: string,
): Promise<{ deleted: string }> {
  const res = await authFetch(`${API_BASE}/skills/${skillId}/files/${encodeSkillPath(path)}`, {
    method: 'DELETE',
  });
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '删除资源失败');
  }
  return res.json();
}

export async function importSkillZip(file: File, skillId = ''): Promise<Skill> {
  const form = new FormData();
  form.append('file', file);
  if (skillId) form.append('skill_id', skillId);
  const res = await authFetch(`${API_BASE}/skills/import/zip`, { method: 'POST', body: form });
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '导入 ZIP 失败');
  }
  return res.json();
}

export async function importSkillFiles(files: File[], skillId = ''): Promise<Skill> {
  const form = new FormData();
  files.forEach(f => form.append('files', f, (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name));
  if (skillId) form.append('skill_id', skillId);
  const res = await authFetch(`${API_BASE}/skills/import/files`, { method: 'POST', body: form });
  if (!res.ok) {
    const body = await res.json().catch(() => null);
    throw new Error(body?.detail || '导入文件失败');
  }
  return res.json();
}

export async function toggleTool(toolName: string, enabled: boolean): Promise<{ name: string; enabled: boolean }> {
  const res = await authFetch(`${API_BASE}/skills/tools/${toolName}/toggle`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!res.ok) throw new Error('更新工具失败');
  return res.json();
}

export async function setToolExecutable(
  toolName: string, executable: boolean,
): Promise<{ name: string; executable: boolean }> {
  const res = await authFetch(`${API_BASE}/skills/tools/${toolName}/executable`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ executable }),
  });
  if (!res.ok) throw new Error('更新工具执行权限失败');
  return res.json();
}

export async function toggleAllTools(enabled: boolean): Promise<{ all_enabled: boolean; skipped?: string[] }> {
  const res = await authFetch(`${API_BASE}/skills/tools/all`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
  if (!res.ok) throw new Error('更新工具失败');
  return res.json();
}


/** One earlier version of a file. */
export interface FileVersion {
  id: number;
  size: number;
  created_at: number;
  note: string;
  human: string;
}

export async function fetchVersions(path: string): Promise<{ path: string; versions: FileVersion[] }> {
  const res = await authFetch(`${API_BASE}/fs/versions?path=${encodeURIComponent(path)}`);
  if (!res.ok) throw new Error('读取历史版本失败');
  return res.json();
}

export async function restoreVersion(id: number, path?: string): Promise<{ path: string; size: number }> {
  const q = path ? `?path=${encodeURIComponent(path)}` : '';
  const res = await authFetch(`${API_BASE}/fs/versions/${id}/restore${q}`, { method: 'POST' });
  if (!res.ok) {
    let detail = '还原失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function deleteVersion(id: number): Promise<void> {
  const res = await authFetch(`${API_BASE}/fs/versions/${id}`, { method: 'DELETE' });
  if (!res.ok) throw new Error('删除版本失败');
}

/** Make a file or directory reachable by link. */
export async function createShare(
  path: string,
  expiryDays: number,
  password = '',
  maxDownloads = 0,
): Promise<Share> {
  const res = await authFetch(`${API_BASE}/shares`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, expiry_days: expiryDays, password, max_downloads: maxDownloads }),
  });
  if (!res.ok) {
    let detail = '创建分享失败';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function fetchShares(): Promise<{ shares: Share[]; count: number }> {
  const res = await authFetch(`${API_BASE}/shares`);
  if (!res.ok) throw new Error('加载分享列表失败');
  return res.json();
}

export async function purgeShares(ids?: string[]): Promise<number> {
  // POST, not DELETE: the request carries a body, and a body on DELETE
  // is dropped by more than one HTTP client.
  const res = await authFetch(`${API_BASE}/shares/purge`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(ids ? { ids } : {}),
  });
  if (!res.ok) throw new Error('清理失败');
  const body = await res.json() as { removed?: number };
  return body.removed ?? 0;
}

export async function revokeShare(id: string): Promise<void> {
  const res = await authFetch(`${API_BASE}/shares/${id}`, { method: 'DELETE' });
  if (!res.ok) throw new Error('停止分享失败');
}

export async function setShareExpiry(id: string, expiryDays: number): Promise<void> {
  const res = await authFetch(`${API_BASE}/shares/${id}`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ expiry_days: expiryDays }),
  });
  if (!res.ok) throw new Error('修改有效期失败');
}

/** What a visitor sees when they open a share link. */
export interface PublicShareInfo {
  name: string;
  is_dir: boolean;
  size: number;
  has_password: boolean;
  expires_at: number;
  downloads: number;
  max_downloads: number;
  locked: boolean;
}

/**
 * The public side of a share.
 *
 * These calls carry no token on purpose: the point of a share is that
 * someone without a login can open it.
 */
export async function fetchPublicShare(id: string): Promise<PublicShareInfo> {
  const res = await fetch(`${API_BASE}/share/${encodeURIComponent(id)}`);
  if (!res.ok) {
    let detail = '链接无效';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

export async function unlockPublicShare(id: string, password: string): Promise<void> {
  const res = await fetch(`${API_BASE}/share/${encodeURIComponent(id)}/unlock`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ password }),
  });
  if (!res.ok) {
    let detail = '密码不正确';
    try { const body = await res.json(); if (typeof body?.detail === 'string') detail = body.detail; } catch { /* keep default */ }
    throw new Error(detail);
  }
}

export async function fetchPublicShareListing(id: string, path = ''): Promise<{
  name: string;
  path: string;
  items: { name: string; is_dir: boolean; size: number; modified: string }[];
  count: number;
}> {
  const query = path ? `?path=${encodeURIComponent(path)}` : '';
  const res = await fetch(`${API_BASE}/share/${encodeURIComponent(id)}/list${query}`);
  if (!res.ok) throw await apiError(res, '无法读取目录');
  return res.json();
}

/** A file rendered for reading in the browser. */
export interface FilePreviewData {
  name: string;
  kind: 'text' | 'document';
  content: string;
  truncated: boolean;
  /** A spreadsheet's first sheet, as a grid. */
  rows?: string[][] | null;
}

/** The content of a document, extracted on the server. */
export async function fetchFilePreview(path: string): Promise<FilePreviewData> {
  const res = await authFetch(`${API_BASE}/fs/preview?path=${encodeURIComponent(path)}`);
  if (!res.ok) {
    let detail = '无法预览这个文件';
    try {
      const body = await res.json();
      if (typeof body?.detail === 'string') detail = body.detail;
    } catch { /* keep the default */ }
    throw new Error(detail);
  }
  return res.json();
}

/**
 * A short-lived URL for a media file.
 *
 * A <video> or <audio> element cannot send an Authorization header,
 * so the server issues a token that is good for this one file for a
 * few hours. The player then streams the file, rather than the
 * browser holding all of it in memory first.
 *
 * The hours matter: an audiobook track runs longer than a short
 * token would last, and seeking in it asks for the file again -- with
 * a token that had expired, the seek would fail in the middle of a
 * sentence.
 */
export async function fetchStreamUrl(path: string, ttl = 4 * 3600, archive = false): Promise<string> {
  const res = await authFetch(`${API_BASE}/fs/stream-token`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, ttl, archive }),
  });
  if (!res.ok) throw new Error('无法播放这个文件');
  const data = await res.json();
  return data.url;
}

/**
 * A short-lived URL for showing a file rather than saving it.
 *
 * A PDF put in an iframe is saved to disk when the server says
 * "attachment", and the page comes up blank.  This URL says "inline"
 * instead, so the browser shows it.
 *
 * The hours matter for a picture too: a big photo comes over the
 * network slowly, and the browser asks for the rest of it by range --
 * with an address that had run out, the picture would stop halfway.
 */
export async function fetchInlineUrl(path: string, ttl = 4 * 3600): Promise<string> {
  const res = await authFetch(`${API_BASE}/fs/stream-token`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path, ttl, inline: true }),
  });
  if (!res.ok) throw new Error('无法打开这个文件');
  const data = await res.json();
  return data.url;
}

export interface FileContent {
  path: string;
  name: string;
  content: string;
  offset: number;
  /** null once the whole file has been served. */
  next_offset: number | null;
  total_chars: number;
  size: number;
  /**
   * The hash of the file as it is now.  Send it back when writing, and
   * the server refuses the write if the file has moved on since.
   */
  hash: string;
  mime_type: string;
}

export async function fetchFileContent(path: string, offset = 0, limit = 50000): Promise<FileContent> {
  const params = new URLSearchParams({ path, offset: String(offset), limit: String(limit) });
  const res = await authFetch(`${API_BASE}/fs/content?${params}`);
  if (!res.ok) {
    // Surface the server's reason (e.g. too large) instead of a generic line.
    let detail = '取文件内容失败';
    try {
      const body = await res.json();
      if (typeof body?.detail === 'string') detail = body.detail;
    } catch { /* keep default */ }
    throw new Error(detail);
  }
  return res.json();
}

/** What a write did. */
export interface ContentWrite {
  path: string;
  /** The hash of the file as it is after the write. */
  hash: string;
  bytes: number;
  chars: number;
}

/**
 * Replace a whole text file in one go -- or create it, if there is no
 * file at that path yet.
 *
 * The server counts a write to a path that does not exist as a new
 * file, so this is also how a new text file is made.
 */
export async function writeFileText(path: string, text: string, ifMatch?: string): Promise<ContentWrite> {
  const params = new URLSearchParams({ path });
  const res = await authFetch(`${API_BASE}/fs/content?${params}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, if_match: ifMatch }),
  });
  if (!res.ok) throw await apiError(res, '写入失败');
  return res.json();
}

/**
 * Replace a range of characters of a text file.
 *
 * The range is counted in characters, the same way the reading
 * interface counts them.  Without a length it runs to the end of the
 * file.
 */
export async function writeFileRange(
  path: string,
  offset: number,
  length: number | undefined,
  text: string,
  ifMatch?: string,
): Promise<ContentWrite> {
  const params = new URLSearchParams({ path, offset: String(offset) });
  if (length !== undefined) params.set('length', String(length));
  const res = await authFetch(`${API_BASE}/fs/content?${params}`, {
    method: 'PATCH',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, if_match: ifMatch }),
  });
  if (!res.ok) throw await apiError(res, '改这一段失败');
  return res.json();
}

/** Put text at the end of a file. */
export async function appendFile(path: string, text: string, ifMatch?: string): Promise<ContentWrite> {
  const params = new URLSearchParams({ path });
  const res = await authFetch(`${API_BASE}/fs/content/append?${params}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, if_match: ifMatch }),
  });
  if (!res.ok) throw await apiError(res, '追加失败');
  return res.json();
}

/** One piece of a text file: a section of a markdown document, or a line. */
export interface FileUnit {
  id: number;
  /** How deep it sits.  Markdown only; a line has no depth. */
  level: number;
  /** The title of the heading.  Markdown only. */
  heading: string;
  /** Where it sits among the headings, for a person to read. */
  address: string;
  start: number;
  end: number;
  body_start: number;
  body_end: number;
  chars: number;
  /** The hash of the piece, for a write that says "only if it is still this". */
  hash: string;
}

export interface FileUnitList {
  path: string;
  /** "markdown" or "lines". */
  format: string;
  hash: string;
  total_chars: number;
  units: FileUnit[];
}

export interface FileUnitDetail {
  path: string;
  format: string;
  hash: string;
  unit: FileUnit;
  /** The whole piece, heading included. */
  text: string;
  /** The text under the heading, which is what a write replaces. */
  body: string;
}

export async function fetchFileUnits(path: string): Promise<FileUnitList> {
  const params = new URLSearchParams({ path });
  const res = await authFetch(`${API_BASE}/fs/units?${params}`);
  if (!res.ok) throw await apiError(res, '取不出这个文件有几块');
  return res.json();
}

export async function fetchFileUnit(path: string, id: number): Promise<FileUnitDetail> {
  const params = new URLSearchParams({ path, id: String(id) });
  const res = await authFetch(`${API_BASE}/fs/unit?${params}`);
  if (!res.ok) throw await apiError(res, '取不出这一块');
  return res.json();
}

/** Replace the text under a piece, leaving the heading alone. */
export async function writeFileUnit(
  path: string,
  id: number,
  text: string,
  ifMatch?: string,
): Promise<ContentWrite> {
  const params = new URLSearchParams({ path, id: String(id) });
  const res = await authFetch(`${API_BASE}/fs/unit?${params}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, if_match: ifMatch }),
  });
  if (!res.ok) throw await apiError(res, '改这一块失败');
  return res.json();
}

/** Put text at the end of the text under a piece. */
export async function appendFileUnit(
  path: string,
  id: number,
  text: string,
  ifMatch?: string,
): Promise<ContentWrite> {
  const params = new URLSearchParams({ path, id: String(id) });
  const res = await authFetch(`${API_BASE}/fs/unit?${params}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ text, if_match: ifMatch }),
  });
  if (!res.ok) throw await apiError(res, '追加失败');
  return res.json();
}

export async function copyPath(src: string, dest: string): Promise<FileOperation> {
  const res = await authFetch(`${API_BASE}/fs/copy`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ src, dest }),
  });
  if (!res.ok) throw await apiError(res, '复制失败');
  return res.json();
}
