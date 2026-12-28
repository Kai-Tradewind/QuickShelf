export type MediaType = "video" | "audio" | "graphic" | "lut" | "project" | "doc";

export interface ClipRecord {
  id: string;
  originalFilename: string;
  currentPath: string;
  originalPath: string;
  mediaType: MediaType | string;
  bucket: "inbox" | "client" | "social" | "assets";
  projectOrTopic: string;
  socialFormat: "Reels" | "YouTube" | "B-Roll_Bank" | string;
  tags: string[];
  rating: number;
  status: "unreviewed" | "keep" | "reject";
  width: number;
  height: number;
  fps: number;
  durationSec: number;
  orientation: "horizontal" | "vertical" | "square";
  codec: string;
  pixFmt: string;
  isTenBit: boolean;
  audioChannels: number;
  sampleRate: number;
  artistOrAlbum: string;
  shootDate: string;
  fileSize: number;
  filmstripPath: string | null;
  organized: boolean;
  createdAt: string;
  organizedAt: string | null;
  aiTags: string[];
  aiSummary: string;
  aiRole: string;
  transcript: string;
  aiAnalyzed: boolean;
  similarityScore: number | null;
}

export interface AiStatus {
  modelsReady: boolean;
  modelsDir: string;
  visionModelExists: boolean;
  textModelExists: boolean;
  tokenizerExists: boolean;
  executionProvider: string;
  analyzedCount: number;
  totalClips: number;
  ryzenAiDetected: boolean;
  ryzenAiPythonPath: string | null;
  activeEmbeddingDim: number;
  mismatchedEmbeddings: number;
  clapModelsReady: boolean;
  clapProvider: string;
  audioAnalyzedCount: number;
  totalAudioClips: number;
}

export interface AppSettings {
  destinationRoot: string;
  lutPath: string;
  ffmpegPath: string;
  ffprobePath: string;
  applyClog3Preview: boolean;
  useNvdec: boolean;
  aiDevice: "npu_dml" | "npu_vitisai" | "gpu_high" | "gpu_low" | "cpu" | string;
  ryzenAiPython: string;
  organizeByRole: boolean;
  dudHandling: "subfolder" | "skip" | string;
  includeFpsSubfolders: boolean;
  splitMultidayFootage: boolean;
}

export interface ToolchainStatus {
  ffmpegFound: boolean;
  ffprobeFound: boolean;
  ffmpegVersion: string | null;
  cacheDir: string;
  dbPath: string;
}

export interface ClipMetaPatch {
  bucket?: string;
  projectOrTopic?: string;
  socialFormat?: string;
  tags?: string[];
  addTag?: string;
  removeTag?: string;
  acceptAiTags?: boolean;
  rating?: number;
  status?: string;
  aiRole?: string;
}

export interface DryRunItem {
  clipId: string;
  originalFilename: string;
  mediaType: string;
  sourcePath: string;
  targetPath: string;
  relativeTarget: string;
  targetFolderRel: string;
  roleGroup: string;
  bucket: string;
  hasCollision: boolean;
  skippedReason: string | null;
}

export interface DryRunPlan {
  destinationRoot: string;
  items: DryRunItem[];
  movableCount: number;
  collisionCount: number;
  skippedCount: number;
  aRollCount: number;
  bRollCount: number;
  dudCount: number;
  audioCount: number;
  otherAssetCount: number;
}

export interface MoveBatchSummary {
  id: string;
  createdAt: string;
  movedCount: number;
  undone: boolean;
}

export interface LibraryQuery {
  search?: string;
  mediaType?: string;
  bucket?: string;
  orientation?: string;
  fpsBucket?: string;
  minRating?: number;
  role?: string;
  onlyOrganized?: boolean;
  semantic?: boolean;
}

export interface RemovableDriveInfo {
  rootPath: string;
  label: string;
  looksLikeCameraCard: boolean;
  suggestedScanPath: string;
  mediaFileCount: number;
}

export interface QuickstartRequest {
  bucket: "client" | "social";
  projectOrTopic: string;
  socialFormat: string;
  sdSourcePath: string | null;
}

export interface QuickstartResult {
  projectRoot: string;
  createdFolders: string[];
  copiedCount: number;
  skippedExistingCount: number;
  importedClips: ClipRecord[];
}

export interface ResolveExportRequest {
  clipIds: string[];
  timelineName: string;
  outputPath: string;
  timelineFps: number;
  includeDuds: boolean;
  groupByRole: boolean;
}

export interface ResolveExportResult {
  outputPath: string;
  videoCount: number;
  audioCount: number;
  skippedCount: number;
  totalDurationSec: number;
}
