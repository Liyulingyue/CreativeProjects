export interface PhotoAnalysis {
  score: number;
  style: string;
  caption: string;
  main_objects: string[];
  blurry: string;
  comments: string;
  recommendations: string;
}

export interface AnalysisResult {
  file_path: string;
  file_name: string;
  success: boolean;
  error: string | null;
  data: PhotoAnalysis | null;
  reasoning: string | null;
}

export interface DirEntry {
  id: string;
  path: string;
  name: string;
  added_at: string;
}

export interface FileNode {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified: string;
  thumbnail_url: string | null;
}

export interface BrowseResult {
  current_path: string;
  parent_path: string | null;
  items: FileNode[];
}

export interface AnalysisJob {
  job_id: string;
  status: "pending" | "running" | "completed" | "failed" | "canceled";
  total: number;
  progress: number;
  current_file: string | null;
  results: AnalysisResult[];
  created_at: string;
  finished_at: string | null;
}

export interface DedupGroup {
  group_id: string;
  items: DedupItem[];
  representative: string | null;
  stage: string;
}

export interface DedupItem {
  path: string;
  file_name: string;
  thumbnail_url: string | null;
  file_size: number;
  similarity: number;
  metadata: Record<string, unknown>;
  siblings: string[];
}

export interface DedupJob {
  job_id: string;
  status: "pending" | "running" | "completed" | "failed";
  total_files: number;
  groups_count: number;
  groups: DedupGroup[];
  stage: string | null;
  created_at: string;
  finished_at: string | null;
}

export interface AppSettings {
  api_key: string;
  base_url: string;
  model: string;
  delay: number;
  storage_mode: "project" | "folder";
  dedup_stages: DedupStageConfig[];
  /** 上传前把长边压到这个像素上限；不填表示不限制，直接发原图 */
  max_image_dim?: number;
  /**
   * 嵌入模型文件的位置，键是模型 id（mobilenet / clip）。
   * 值可以是 .onnx 文件，也可以是存放模型的目录。
   * 不填则用默认缓存目录，缺文件时自动下载。
   */
  embedding_model_paths?: Record<string, string>;
}

export interface DedupStageConfig {
  type: "exif" | "phash" | "embedding";
  enabled: boolean;
  params: Record<string, unknown>;
}

export interface Stats {
  total_photos: number;
  analyzed_photos: number;
  duplicate_groups: number;
  directories: number;
}

export interface FsEntry {
  name: string;
  path: string;
  is_dir: boolean;
  children_count: number | null;
}

export interface FsBrowseResult {
  current_path: string;
  parent_path: string | null;
  entries: FsEntry[];
  home: string;
}

export interface FsSuggestResult {
  suggestions: FsEntry[];
  partial: string;
}

export interface CacheStats {
  [featureType: string]: number;
}

export interface CacheEntry {
  cache_key: string;
  feature_type: string;
  file_path: string;
  mtime: number;
  data: Record<string, unknown>;
}

export interface ThumbnailJob {
  job_id: string;
  status: "pending" | "running" | "completed" | "failed" | "canceled";
  total: number;
  progress: number;
  completed: number;
  failed: number;
  current_file: string | null;
  created_at: string;
  finished_at: string | null;
}

/** 「找相似照片」的结果条目 */
export interface SimilarItem {
  path: string;
  file_name: string;
  thumbnail_url: string | null;
  file_size: number;
  /** 与查询图的余弦相似度，0~1 */
  similarity: number;
}

export interface SimilarSearchResponse {
  query: SimilarItem;
  model: string;
  threshold: number;
  scanned: number;
  results: SimilarItem[];
}

/** 下载嵌入模型的任务 */
export interface ModelJob {
  job_id: string;
  status: "pending" | "running" | "completed" | "failed";
  model: string;
  stage: string | null;
  path: string | null;
  file_size: number | null;
  error: string | null;
  created_at: string;
  finished_at: string | null;
}

export interface SimilarityJob {
  job_id: string;
  status: "pending" | "running" | "completed" | "failed";
  total_files: number;
  processed: number;
  cached: number;
  failed: number;
  model: string;
  stage: string | null;
  created_at: string;
  finished_at: string | null;
}
