// PocketLLM — Tauri IPC 封装：所有前后端交互的唯一切面
// 事件形状与 src-tauri/src/commands.rs 中的 tagged enum 一一对应

import { invoke, Channel } from "@tauri-apps/api/core";

// ---------- 类型 ----------

export interface CuratedModel {
  id: string;
  repoId: string;
  file: string;
  sizeBytes: number;
  label: string;
  description: string;
  recommended: boolean;
}

export interface RemoteFile {
  name: string;
  sizeBytes: number;
}

export interface LocalModel {
  name: string;
  sizeBytes: number;
}

export interface LoadedInfo {
  name: string;
  arch: string;
  contextLength: number;
  threads: number;
}

export interface ChatMsg {
  role: "system" | "user" | "assistant";
  content: string;
}

export interface GenParams {
  temperature: number;
  maxTokens: number;
  system?: string;
}

export interface GenSummary {
  finish: string; // eos | limit | cancelled | sequence
  tokens: number;
  elapsedMs: number;
  tokPerS: number;
}

// 事件消息: { event: "delta", data: { text } } 等
type ChannelMsg = { event: string; data: any };

// ---------- Commands ----------

export const listCuratedModels = () =>
  invoke<CuratedModel[]>("list_curated_models");

export const listRemoteFiles = (repoId: string) =>
  invoke<RemoteFile[]>("list_remote_files", { repoId });

export const listLocalModels = () => invoke<LocalModel[]>("list_local_models");

export const deleteModel = (name: string) => invoke<void>("delete_model", { name });

export const modelState = () => invoke<LoadedInfo | null>("model_state");

export const unloadModel = () => invoke<boolean>("unload_model");

export const stopGeneration = () => invoke<void>("stop_generation");

export function downloadModel(
  repoId: string,
  file: string,
  onEvent: (msg: ChannelMsg) => void,
): Promise<string> {
  const ch = new Channel<ChannelMsg>();
  ch.onmessage = onEvent;
  return invoke<string>("download_model", { repoId, file, onEvent: ch });
}

export function loadModel(
  name: string,
  threads: number | undefined,
  onEvent: (msg: ChannelMsg) => void,
): Promise<LoadedInfo> {
  const ch = new Channel<ChannelMsg>();
  ch.onmessage = onEvent;
  return invoke<LoadedInfo>("load_model", { name, threads, onEvent: ch });
}

export function chat(
  messages: ChatMsg[],
  params: GenParams,
  onEvent: (msg: ChannelMsg) => void,
): Promise<GenSummary> {
  const ch = new Channel<ChannelMsg>();
  ch.onmessage = onEvent;
  return invoke<GenSummary>("chat", { messages, params, onEvent: ch });
}

export { invoke };
