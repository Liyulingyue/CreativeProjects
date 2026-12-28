import type { WebInfo } from "@/api/web";

/**
 * 调桌面壳（exe）的 Tauri 命令。
 *
 * 网页模式里没有 Tauri，调用会失败 —— 一律返回 null，不抛错。
 */
async function invokeSafe<T>(cmd: string, args?: Record<string, unknown>): Promise<T | null> {
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<T>(cmd, args);
  } catch {
    return null;
  }
}

/** 当前是否开着 Web 模式（开着就返回服务信息）。 */
export async function getWebServerInfo(): Promise<WebInfo | null> {
  return invokeSafe<WebInfo | null>("get_web_server_info");
}

/**
 * 开启 / 关闭 Web 模式。
 *
 * @param enabled 是否开启
 * @param port    监听端口（0 = 随机）
 * @param lan     是否允许局域网访问（否则只有本机能连）
 */
export async function setWebMode(
  enabled: boolean,
  port: number,
  lan: boolean,
): Promise<WebInfo | null> {
  return invokeSafe<WebInfo | null>("set_web_mode", { enabled, port, lan });
}
