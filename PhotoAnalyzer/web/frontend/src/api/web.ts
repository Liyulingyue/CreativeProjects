import { request } from "@/api/client";

/**
 * Web 模式的运行时信息（对应后端 `GET /__web`）。
 *
 * **只有本机能拿到完整内容** —— 后端会检查来源 IP，非回环一律 403。
 * 所以在手机上打开时这个请求拿不到令牌（也拿不到局域网地址），
 * 前端据此判断「我现在是局域网里的访客」。
 */
export interface WebInfo {
  /** 实际监听端口 */
  port: number;
  /** 是否要求访问令牌 */
  requiresToken: boolean;
  /** 访问令牌（仅本机可见） */
  token?: string;
  /** 局域网访问地址（带 #token= 片段，可直接复制到手机） */
  lanUrls: string[];
  /** 本机访问地址 */
  localUrl: string;
}

/**
 * 取 Web 模式信息。
 *
 * 拿不到就返回 null —— 手机上访问时（403）、桌面模式下（没这个服务）都是正常情况。
 */
export async function getWebInfo(): Promise<WebInfo | null> {
  try {
    return await request<WebInfo>("/__web");
  } catch {
    return null;
  }
}
