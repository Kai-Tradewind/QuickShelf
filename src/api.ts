import { invoke } from "@tauri-apps/api/core";
import type {
  AiStatus,
  AppSettings,
  ClipMetaPatch,
  ClipRecord,
  DryRunPlan,
  LibraryQuery,
  MoveBatchSummary,
  QuickstartRequest,
  QuickstartResult,
  RemovableDriveInfo,
  ResolveExportRequest,
  ResolveExportResult,
  ToolchainStatus,
} from "./types";

export const api = {
  getToolchainStatus: () => invoke<ToolchainStatus>("get_toolchain_status"),
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<boolean>("save_settings", { settings }),
  scanFolder: (folderPath: string) => invoke<ClipRecord[]>("scan_folder", { folderPath }),
  generatePreview: (clipId: string) => invoke<string>("generate_preview", { clipId }),
  generateVideoProxy: (clipId: string) => invoke<string>("generate_video_proxy", { clipId }),
  updateClipMeta: (clipId: string, patch: ClipMetaPatch) =>
    invoke<ClipRecord>("update_clip_meta", { clipId, patch }),
  bulkUpdateClips: (clipIds: string[], patch: ClipMetaPatch) =>
    invoke<ClipRecord[]>("bulk_update_clips", { clipIds, patch }),
  getDistinctProjects: () => invoke<string[]>("get_distinct_projects"),
  previewClipTarget: (clipId: string) => invoke<string | null>("preview_clip_target", { clipId }),
  computeDryRun: (clipIds: string[]) => invoke<DryRunPlan>("compute_dry_run", { clipIds }),
  executeOrganize: (clipIds: string[]) =>
    invoke<MoveBatchSummary>("execute_organize", { clipIds }),
  getLastBatch: () => invoke<MoveBatchSummary | null>("get_last_batch"),
  undoLastBatch: () => invoke<number>("undo_last_batch"),
  queryLibrary: (query: LibraryQuery) => invoke<ClipRecord[]>("query_library", { query }),
  getAiStatus: () => invoke<AiStatus>("get_ai_status"),
  resetMismatchedAi: () => invoke<number>("reset_mismatched_ai"),
  downloadAiModels: () => invoke<AiStatus>("download_ai_models"),
  downloadClapModels: () => invoke<AiStatus>("download_clap_models"),
  analyzeClip: (clipId: string) => invoke<ClipRecord>("analyze_clip", { clipId }),
  listRemovableDrives: () => invoke<RemovableDriveInfo[]>("list_removable_drives"),
  runProjectQuickstart: (req: QuickstartRequest) =>
    invoke<QuickstartResult>("run_project_quickstart", { req }),
  exportResolveFcpxml: (req: ResolveExportRequest) =>
    invoke<ResolveExportResult>("export_resolve_fcpxml", { req }),
  revealInExplorer: (path: string) => invoke<void>("reveal_in_explorer", { path }),
};
