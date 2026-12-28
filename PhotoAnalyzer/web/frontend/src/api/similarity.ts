import { request } from "./client";
import type { ModelJob, SimilarSearchResponse, SimilarityJob } from "./types";

/**
 * 建立嵌入索引。
 *
 * 索引落在照片目录下的 `.photoanalyzer/embeddings/`，和去重阶段共用，
 * 所以建过一次就不用重复建了（缓存命中直接跳过）。
 */
export async function startSimilarityIndex(options?: {
  dirIds?: string[];
  model?: string;
}): Promise<SimilarityJob> {
  return request<SimilarityJob>("/similarity/index", {
    method: "POST",
    body: JSON.stringify({
      dir_ids: options?.dirIds ?? null,
      model: options?.model ?? null,
    }),
  });
}

export async function getSimilarityJob(jobId: string): Promise<SimilarityJob> {
  return request<SimilarityJob>(`/similarity/index/${jobId}`);
}

export async function searchSimilar(options: {
  path: string;
  model?: string;
  threshold?: number;
  limit?: number;
  dirId?: string;
}): Promise<SimilarSearchResponse> {
  return request<SimilarSearchResponse>("/similarity/search", {
    method: "POST",
    body: JSON.stringify({
      path: options.path,
      model: options.model ?? null,
      threshold: options.threshold ?? null,
      limit: options.limit ?? null,
      dir_id: options.dirId ?? null,
    }),
  });
}

/**
 * 手动触发模型下载。
 *
 * 模型几百 MB，有些网络环境下载不动 —— 让用户能明确地触发一次，
 * 而不是被动等到跑去重时才阻塞。
 */
export async function downloadModel(model: string): Promise<ModelJob> {
  return request<ModelJob>("/similarity/models/download", {
    method: "POST",
    body: JSON.stringify({ model }),
  });
}

export async function getModelJob(jobId: string): Promise<ModelJob> {
  return request<ModelJob>(`/similarity/models/download/${jobId}`);
}
