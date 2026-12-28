// API 客户端。
//
// 三种运行形态，API 基址各不相同：
//
// | 形态 | 基址 | 说明 |
// |---|---|---|
// | 开发（vite dev） | `/api` | vite 代理到 127.0.0.1:8001 |
// | 桌面（Tauri 窗口） | `inproc` | 进程内直接调 Rust 路由，不走网络 |
// | 网页（浏览器） | `/api` | **同源** —— 页面和 API 同一个 origin |
//
// 网页形态必须用同源相对路径：之前这里写死 `http://127.0.0.1:8001/api`，
// 手机上打开网页时请求会打到**手机自己的** localhost —— 直接「Failed to fetch」。
// 同源就顺带绕开了 CORS 和混合内容（http 页面调 https 接口）的问题。
let apiBase = "/api";
let apiBaseInitialized = false;
let invokeFn: (<T>(cmd: string, args?: Record<string, unknown>) => Promise<T>) | null = null;

type InProcessResponse = [number, string, string | null];

// ---------------------------------------------------------------- 访问令牌

/** 令牌在 sessionStorage 里的键（关掉标签页就没了，不留在磁盘上）。 */
const TOKEN_STORAGE_KEY = "photoanalyzer.accessToken";

/**
 * 服务端拒绝「没带令牌的局域网请求」时，错误文案的开头。
 *
 * 页面靠它区分「后端没起来」和「令牌不对」—— 这两种情况的处理方式完全不同。
 */
export const AUTH_ERROR_PREFIX = "需要访问令牌";

/**
 * 从网址的 `#` 片段里取令牌。
 *
 * 局域网设备用 `http://<局域网IP>:<端口>/#token=xxx` 打开 ——
 * `#` 之后的内容浏览器**不会**发给服务器，所以令牌不会出现在访问日志里，
 * 只出现在用户亲手点开的那个链接中。
 */
function readTokenFromHash(): string | null {
  if (typeof window === "undefined") return null;
  const match = /(?:^|[#&])token=([^&]+)/.exec(window.location.hash);
  if (!match) return null;
  try {
    return decodeURIComponent(match[1]);
  } catch {
    return match[1];
  }
}

/**
 * 把网址片段里的令牌收进 sessionStorage。
 *
 * @returns true = 这次确实收到一个新令牌
 */
function captureTokenFromHash(): boolean {
  const fromHash = readTokenFromHash();
  if (!fromHash) return false;
  try {
    sessionStorage.setItem(TOKEN_STORAGE_KEY, fromHash);
  } catch {
    /* 隐私模式下可能写不了 —— 反正每次请求都会重新从片段里读 */
  }
  return true;
}

/** 当前生效的访问令牌（没有就是 null —— 本机访问不需要令牌）。 */
export function getAccessToken(): string | null {
  if (typeof window === "undefined") return null;
  const fromHash = readTokenFromHash();
  if (fromHash) {
    try {
      sessionStorage.setItem(TOKEN_STORAGE_KEY, fromHash);
    } catch {
      /* 隐私模式下可能写不了，忽略即可 */
    }
    return fromHash;
  }
  try {
    return sessionStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

/** 带令牌的请求头。 */
function authHeaders(): Record<string, string> {
  const token = getAccessToken();
  return token ? { "X-Photo-Token": token } : {};
}

/**
 * 给 URL 拼上令牌。
 *
 * `<img src="...">` 没法带自定义头，所以图片这类子资源只能走查询参数。
 */
function withToken(url: string): string {
  const token = getAccessToken();
  if (!token) return url;
  const separator = url.includes("?") ? "&" : "?";
  return `${url}${separator}token=${encodeURIComponent(token)}`;
}

// ---------------------------------------------------------------- 基址

export async function initApiBase(): Promise<void> {
  if (apiBaseInitialized) return;
  apiBaseInitialized = true;

  // 先把网址片段里的令牌收进来 —— 必须在第一次请求之前，
  // 否则首屏就会因为「没带令牌」而报 401。
  captureTokenFromHash();

  // 用户在已经打开的页面上手动粘了个新令牌 → 重新加载，
  // 让整个界面用新令牌重新取数据。
  //（只改 `#fragment` 不会触发页面重载，React 那边根本不知道。）
  window.addEventListener("hashchange", () => {
    if (captureTokenFromHash()) {
      window.location.reload();
    }
  });

  if (import.meta.env.DEV) {
    return;
  }

  const tauriWindow = typeof window !== "undefined" ? (window as { __TAURI_INTERNALS__?: unknown }) : undefined;
  if (!tauriWindow?.__TAURI_INTERNALS__) {
    // 纯浏览器（网页模式）：同源相对路径。
    return;
  }

  try {
    const { invoke } = await import("@tauri-apps/api/core");
    invokeFn = invoke;
    const runtimeApiBase = await invoke<string>("get_api_base");
    if (runtimeApiBase === "inproc") {
      apiBase = "inproc";
      return;
    }
    if (runtimeApiBase && (runtimeApiBase.startsWith("http://") || runtimeApiBase.startsWith("https://"))) {
      apiBase = runtimeApiBase;
    }
  } catch {
    // Keep fallback API base when command is unavailable.
  }
}

function isInProcessApi(): boolean {
  return apiBase === "inproc";
}

/** 是否运行在网页模式（浏览器里，不是 Tauri 窗口）。 */
export function isWebMode(): boolean {
  if (import.meta.env.DEV) return false;
  const tauriWindow = typeof window !== "undefined" ? (window as { __TAURI_INTERNALS__?: unknown }) : undefined;
  return !tauriWindow?.__TAURI_INTERNALS__;
}

async function getInvoke() {
  if (invokeFn) return invokeFn;
  const { invoke } = await import("@tauri-apps/api/core");
  invokeFn = invoke;
  return invoke;
}

function apiOrigin(): string {
  if (apiBase.startsWith("http://") || apiBase.startsWith("https://")) {
    return apiBase.endsWith("/api") ? apiBase.slice(0, -4) : apiBase;
  }
  return "";
}

async function request<T>(
  endpoint: string,
  options: RequestInit = {}
): Promise<T> {
  if (isInProcessApi()) {
    const [path, query] = endpoint.split("?", 2);
    const method = options.method ?? "GET";
    const body = typeof options.body === "string" ? options.body : undefined;
    const invoke = await getInvoke();
    const [status, bodyText] = await invoke<InProcessResponse>("api_request", {
      method,
      path: `/api${path}`,
      query: query ?? null,
      body: body ?? null,
    });

    if (status < 200 || status >= 300) {
      const error = (() => {
        try {
          return JSON.parse(bodyText || "{}");
        } catch {
          return { detail: bodyText || `HTTP ${status}` };
        }
      })();
      throw new Error(error.detail || `HTTP ${status}`);
    }

    return JSON.parse(bodyText || "null") as T;
  }

  const url = `${apiBase}${endpoint}`;
  const response = await fetch(url, {
    headers: {
      "Content-Type": "application/json",
      ...authHeaders(),
      ...options.headers,
    },
    ...options,
  });

  if (!response.ok) {
    const error = await response.json().catch(() => ({ detail: response.statusText }));
    throw new Error(error.detail || `HTTP ${response.status}`);
  }

  return response.json();
}

export function apiUrl(path: string): string {
  if (isInProcessApi()) {
    return `/api${path}`;
  }
  return `${apiBase}${path}`;
}

export function resolveApiUrl(pathOrUrl: string): string {
  if (!pathOrUrl) return pathOrUrl;
  if (pathOrUrl.startsWith("http://") || pathOrUrl.startsWith("https://")) {
    return pathOrUrl;
  }
  if (pathOrUrl.startsWith("/api")) {
    const origin = apiOrigin();
    const url = origin ? `${origin}${pathOrUrl}` : pathOrUrl;
    return withToken(url);
  }
  return pathOrUrl;
}

function decodePathFromThumbnailUrl(thumbnailUrl: string): string | null {
  const match = thumbnailUrl.match(/[?&]path=([^&]+)/);
  if (!match) return null;
  try {
    return decodeURIComponent(match[1]);
  } catch {
    return null;
  }
}

export async function getThumbnailSrc(
  path: string,
  full = false,
  size?: number,
): Promise<string> {
  if (isInProcessApi()) {
    const invoke = await getInvoke();
    return invoke<string>("get_thumbnail_data_url", { path, full, size: size ?? null });
  }
  const sizeParam = size ? `&size=${size}` : "";
  return withToken(
    apiUrl(
      `/thumbnails?path=${encodeURIComponent(path)}${full ? "&full=1" : ""}${sizeParam}`,
    ),
  );
}

export async function resolveThumbnailUrl(
  thumbnailUrl: string,
  path?: string,
  size?: number,
): Promise<string> {
  if (isInProcessApi()) {
    const resolvedPath = path ?? decodePathFromThumbnailUrl(thumbnailUrl);
    if (!resolvedPath) return "";
    return getThumbnailSrc(resolvedPath, false, size);
  }
  if (size) {
    const resolvedPath = path ?? decodePathFromThumbnailUrl(thumbnailUrl);
    if (resolvedPath) return getThumbnailSrc(resolvedPath, false, size);
  }
  return resolveApiUrl(thumbnailUrl);
}

export { request, isInProcessApi };
