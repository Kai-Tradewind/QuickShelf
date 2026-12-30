import { invoke } from "@tauri-apps/api/core";
import type {
  AgentRoughCutRequest,
  AgentRoughCutResponse,
  AiStatus,
  AppSettings,
  AudioMatchRequest,
  AudioMatchResponse,
  BrainstormChatRequest,
  BrainstormChatResponse,
  BrainstormRequest,
  BrainstormResponse,
  CacheClearResult,
  CleanupEmptyResult,
  ClipMetaPatch,
  ClipRecord,
  DriveRelinkResult,
  DryRunPlan,
  DuplicateGroup,
  EditorialMemoryRule,
  LibraryQuery,
  LocalLlmStatus,
  MoveBatchSummary,
  OllamaPullResult,
  NativePrintResult,
  PrintBatchExportRequest,
  PrintBatchExportResult,
  PrintJobOptions,
  PrintPhotoCandidate,
  PrintTrayItem,
  PrintTrayPatch,
  PrinterCapabilities,
  PrinterDeviceInfo,
  PrinterPresetResult,
  QuickstartRequest,
  QuickstartResult,
  RemovableDriveInfo,
  ResolveExportRequest,
  ResolveExportResult,
  RoughCutFeedbackRequest,
  ToolchainStatus,
  VerifiedPrintSettings,
} from "./types";

export const api = {
  getToolchainStatus: () => invoke<ToolchainStatus>("get_toolchain_status"),
  clearPreviewCache: () => invoke<CacheClearResult>("clear_preview_cache"),
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<boolean>("save_settings", { settings }),
  scanFolder: (folderPath: string) => invoke<ClipRecord[]>("scan_folder", { folderPath }),
  generatePreview: (clipId: string) => invoke<string>("generate_preview", { clipId }),
  generateVideoProxy: (clipId: string) => invoke<string>("generate_video_proxy", { clipId }),
  extractAudioFeatures: (clipId: string) =>
    invoke<ClipRecord>("extract_audio_features", { clipId }),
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
  listMoveBatches: () => invoke<MoveBatchSummary[]>("list_move_batches"),
  undoLastBatch: () => invoke<number>("undo_last_batch"),
  undoBatchById: (batchId: string) => invoke<number>("undo_batch_by_id", { batchId }),
  cleanupEmptyFolders: (folderPath: string) =>
    invoke<CleanupEmptyResult>("cleanup_empty_folders", { folderPath }),
  relinkDrivePrefix: (oldPrefix: string, newPrefix: string) =>
    invoke<DriveRelinkResult>("relink_drive_prefix", { oldPrefix, newPrefix }),
  findDuplicateClips: (clipIds?: string[]) =>
    invoke<DuplicateGroup[]>("find_duplicate_clips", { clipIds: clipIds ?? null }),
  queryLibrary: (query: LibraryQuery) => invoke<ClipRecord[]>("query_library", { query }),
  getAiStatus: () => invoke<AiStatus>("get_ai_status"),
  resetMismatchedAi: () => invoke<number>("reset_mismatched_ai"),
  downloadAiModels: () => invoke<AiStatus>("download_ai_models"),
  downloadClapModels: () => invoke<AiStatus>("download_clap_models"),
  downloadWhisperModels: () => invoke<AiStatus>("download_whisper_models"),
  transcribeClip: (clipId: string) => invoke<ClipRecord>("transcribe_clip", { clipId }),
  analyzeClip: (clipId: string) => invoke<ClipRecord>("analyze_clip", { clipId }),
  probeLocalLlm: () => invoke<LocalLlmStatus>("probe_local_llm"),
  pullOllamaModel: (modelName: string) =>
    invoke<OllamaPullResult>("pull_ollama_model", { modelName }),
  chatBrainstorm: (req: BrainstormChatRequest) =>
    invoke<BrainstormChatResponse>("chat_brainstorm", { req }),
  matchAudioForVibe: (req: AudioMatchRequest) =>
    invoke<AudioMatchResponse>("match_audio_for_vibe", { req }),
  generateEditBlueprint: (req: BrainstormRequest) =>
    invoke<BrainstormResponse>("generate_edit_blueprint", { req }),
  runEditorialAgent: (req: AgentRoughCutRequest) =>
    invoke<AgentRoughCutResponse>("run_editorial_agent", { req }),
  listEditorialMemory: (projectScope?: string | null) =>
    invoke<EditorialMemoryRule[]>("list_editorial_memory", {
      projectScope: projectScope ?? null,
    }),
  addEditorialMemory: (scope: string, category: string, ruleText: string) =>
    invoke<EditorialMemoryRule>("add_editorial_memory", { scope, category, ruleText }),
  toggleEditorialMemory: (id: string, enabled: boolean) =>
    invoke<void>("toggle_editorial_memory", { id, enabled }),
  deleteEditorialMemory: (id: string) => invoke<void>("delete_editorial_memory", { id }),
  recordRoughCutFeedback: (req: RoughCutFeedbackRequest) =>
    invoke<EditorialMemoryRule | null>("record_rough_cut_feedback", { req }),
  listRemovableDrives: () => invoke<RemovableDriveInfo[]>("list_removable_drives"),
  runProjectQuickstart: (req: QuickstartRequest) =>
    invoke<QuickstartResult>("run_project_quickstart", { req }),
  exportResolveFcpxml: (req: ResolveExportRequest) =>
    invoke<ResolveExportResult>("export_resolve_fcpxml", { req }),
  scanPrintFolder: (folderPath: string) =>
    invoke<PrintPhotoCandidate[]>("scan_print_folder", { folderPath }),
  listPrintTray: () => invoke<PrintTrayItem[]>("list_print_tray"),
  addToPrintTray: (filePaths: string[]) =>
    invoke<PrintTrayItem[]>("add_to_print_tray", { filePaths }),
  updatePrintTrayItem: (id: string, patch: PrintTrayPatch) =>
    invoke<PrintTrayItem>("update_print_tray_item", { id, patch }),
  removeFromPrintTray: (id: string) => invoke<void>("remove_from_print_tray", { id }),
  clearPrintTray: () => invoke<void>("clear_print_tray"),
  prepareDirectPrintSheets: (autoRotateForTray: boolean) =>
    invoke<string[]>("prepare_direct_print_sheets", { autoRotateForTray }),
  exportPrintBatch: (req: PrintBatchExportRequest) =>
    invoke<PrintBatchExportResult>("export_print_batch", { req }),
  listWindowsPrinters: () => invoke<PrinterDeviceInfo[]>("list_windows_printers"),
  getPrinterCapabilities: (printerName: string, forceRefresh = false) =>
    invoke<PrinterCapabilities>("get_printer_capabilities", { printerName, forceRefresh }),
  verifyPrinterOptions: (printerName: string, options: PrintJobOptions) =>
    invoke<VerifiedPrintSettings>("verify_printer_options", { printerName, options }),
  configurePrinterPreset: (printerName: string, seedOptions?: PrintJobOptions | null) =>
    invoke<PrinterPresetResult>("configure_printer_preset", {
      printerName,
      seedOptions: seedOptions ?? null,
    }),
  clearPrinterPreset: (printerName: string) =>
    invoke<void>("clear_printer_preset", { printerName }),
  printBatchNative: (
    printerName: string,
    autoRotateForTray: boolean,
    options?: PrintJobOptions | null
  ) =>
    invoke<NativePrintResult>("print_batch_native", {
      printerName,
      autoRotateForTray,
      options: options ?? null,
    }),
  revealInExplorer: (path: string) => invoke<void>("reveal_in_explorer", { path }),
};
