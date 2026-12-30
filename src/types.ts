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
  bpm: number;
  waveformPeaks: number[];
  isOffline: boolean;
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
  whisperModelsReady: boolean;
  whisperProvider: string;
  transcribedCount: number;
  llmEndpoint: string;
  llmModel: string;
  llmAvailable: boolean;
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
  clientRawFolder: string;
  clientAudioFolder: string;
  clientGraphicsFolder: string;
  clientProjectFolder: string;
  clientExportsFolder: string;
  clientDocsFolder: string;
  dudsFolder: string;
  extraProjectFolders: string;
  resolveTemplatePath: string;
  llmEndpoint: string;
  llmModel: string;
  llmCreativity: number;
  useVisionFilmstrips: boolean;
}

export interface ToolchainStatus {
  ffmpegFound: boolean;
  ffprobeFound: boolean;
  ffmpegVersion: string | null;
  cacheDir: string;
  dbPath: string;
  cacheSizeMb?: number;
  cacheFileCount?: number;
}

export interface CacheClearResult {
  removedFiles: number;
  freedMb: number;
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
  transcript?: string;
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
  sampleTarget: string;
}

export interface LibraryQuery {
  search?: string;
  mediaType?: string;
  bucket?: string;
  orientation?: string;
  fpsBucket?: string;
  bpmBucket?: string;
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

export interface ResolveChapterMarker {
  title: string;
  offsetSec: number;
  note: string;
}

export interface ResolveRoughCutItem {
  clipId: string;
  inSec: number;
  outSec: number;
  speedPercent: number;
  beatTitle: string;
  note: string;
}

export interface ResolveExportRequest {
  clipIds: string[];
  timelineName: string;
  outputPath: string;
  timelineFps: number;
  includeDuds: boolean;
  groupByRole: boolean;
  selectsMinRating?: number;
  exportMode?: "timeline" | "selects_bin";
  chapterMarkers?: ResolveChapterMarker[];
  roughCutItems?: ResolveRoughCutItem[];
}

export interface ResolveExportResult {
  outputPath: string;
  videoCount: number;
  audioCount: number;
  skippedCount: number;
  totalDurationSec: number;
}

export interface CleanupEmptyResult {
  removedCount: number;
  removedPaths: string[];
}

export interface DriveRelinkResult {
  updatedCount: number;
  oldPrefix: string;
  newPrefix: string;
}

export interface DuplicateGroup {
  id: string;
  reason: string;
  similarity: number;
  clips: ClipRecord[];
}

export interface AudioMatchRequest {
  clipIds: string[];
  projectName?: string | null;
  vibePrompt: string;
  targetBpm?: number | null;
  maxResults?: number;
}

export interface AudioRecommendation {
  clip: ClipRecord;
  score: number;
  role: string;
  reason: string;
}

export interface AudioMatchResponse {
  inferredMood: string;
  targetBpmRange: string;
  searchQueriesUsed: string[];
  musicMatches: AudioRecommendation[];
  sfxMatches: AudioRecommendation[];
  stockKeywords: string[];
}

export interface BrainstormRequest {
  clipIds: string[];
  projectName?: string | null;
  editStyle: "reel" | "corporate_recap" | "documentary" | "cinematic_montage" | "youtube_vlog";
  creativeGoal: string;
  userQuestion?: string | null;
  useLocalLlm?: boolean;
}

export interface EditBeat {
  title: string;
  timeRange: string;
  pacingNote: string;
  recommendedClips: ClipRecord[];
  audioCue: string;
}

export interface BrainstormResponse {
  engineUsed: string;
  summary: string;
  moodProfile: string;
  targetBpm: string;
  hookIdeas: string[];
  pacingTips: string[];
  transitionIdeas: string[];
  beats: EditBeat[];
  recommendedMusic: AudioRecommendation[];
  recommendedSfx: AudioRecommendation[];
  stockAudioPrompts: string[];
  briefHighlights: string[];
  llmNotes: string | null;
  visionClipsSeen: string[];
  orderedClipIds: string[];
  chapterMarkers: ResolveChapterMarker[];
}

export interface LocalLlmStatus {
  available: boolean;
  endpoint: string;
  detectedModels: string[];
  activeModel: string;
  loadedModel?: string;
  vramUsedMb?: number;
  contextLength?: number;
}

export interface BrainstormChatMessage {
  role: "user" | "assistant";
  content: string;
}

export interface BrainstormChatRequest {
  history: BrainstormChatMessage[];
  currentBlueprint: BrainstormResponse | null;
  clipIds: string[];
  projectName?: string | null;
  editStyle: string;
  userMessage: string;
  applyToBlueprint: boolean;
}

export interface BrainstormChatResponse {
  reply: string;
  updatedBlueprint: BrainstormResponse | null;
  engineUsed: string;
}

export interface OllamaPullResult {
  model: string;
  status: string;
}

export interface EditorialMemoryRule {
  id: string;
  scope: string;
  category: string;
  ruleText: string;
  source: string;
  weight: number;
  enabled: boolean;
  createdAt: string;
}

export interface AgentTraceStep {
  step: number;
  tool: string;
  accelerator: string;
  inputSummary: string;
  outputSummary: string;
  durationMs: number;
}

export interface RoughCutClip {
  clip: ClipRecord;
  beatTitle: string;
  inSec: number;
  outSec: number;
  speedPercent: number;
  whySelected: string;
  transitionNote: string;
}

export interface AgentRoughCutRequest {
  clipIds: string[];
  projectName?: string | null;
  editStyle: "reel" | "corporate_recap" | "documentary" | "cinematic_montage" | "youtube_vlog";
  targetDurationSec: number;
  creativeGoal: string;
  useLocalLlm: boolean;
  maxSteps?: number;
}

export interface AgentRoughCutResponse {
  engineUsed: string;
  hardwarePlan: string[];
  summary: string;
  moodProfile: string;
  targetBpm: string;
  estimatedDurationSec: number;
  criticNotes: string[];
  learnedRulesApplied: string[];
  trace: AgentTraceStep[];
  roughCut: RoughCutClip[];
  recommendedMusic: AudioRecommendation[];
  recommendedSfx: AudioRecommendation[];
  stockAudioPrompts: string[];
  chapterMarkers: ResolveChapterMarker[];
}

export interface RoughCutFeedbackRequest {
  clipId: string;
  projectName?: string | null;
  editStyle: string;
  signal: "approve" | "reject" | "exported";
  note?: string | null;
}

export interface PrintPhotoCandidate {
  filePath: string;
  filename: string;
  width: number;
  height: number;
  exifOrientation: number;
  dhash: string;
  fileSize: number;
  effectiveDpi: number;
}

export interface PrintTrayItem {
  id: string;
  filePath: string;
  filename: string;
  width: number;
  height: number;
  exifOrientation: number;
  dhash: string;
  focalX: number;
  focalY: number;
  rotationDeg: number;
  fitMode: "fill" | "fit" | string;
  copies: number;
  sortOrder: number;
  addedAt: string;
  effectiveDpi: number;
  nearDuplicateNames: string[];
}

export interface PrintTrayPatch {
  focalX?: number;
  focalY?: number;
  rotationDeg?: number;
  fitMode?: "fill" | "fit";
  copies?: number;
  sortOrder?: number;
}

export interface PrintBatchExportRequest {
  outputDir: string;
  batchName: string;
  exportPdf: boolean;
  exportJpegs: boolean;
  duplicateJpegCopies: boolean;
  autoRotateForTray: boolean;
}

export interface PrintBatchExportResult {
  pdfPath: string | null;
  jpegsDir: string | null;
  totalPages: number;
  uniquePhotos: number;
  jpegFilesWritten: number;
}

export interface PrinterDeviceInfo {
  name: string;
  isDefault: boolean;
  hasSavedPreset: boolean;
  presetSummary: string;
}

export interface PrinterPresetResult {
  printerName: string;
  saved: boolean;
  summary: string;
}

export interface PrinterOptionItem {
  name: string;
  displayName: string;
  namespaceUri: string;
}

export interface PrinterCapabilities {
  printerName: string;
  mediaTypes: PrinterOptionItem[];
  paperSizes: PrinterOptionItem[];
  borderlessOptions: PrinterOptionItem[];
  qualityOptions: PrinterOptionItem[];
  defaultGlossyMedia: string;
  default4x6Size: string;
  defaultBorderless: string;
  defaultHighQuality: string;
  fromCache: boolean;
}

export interface PrintJobOptions {
  mediaType: string;
  mediaTypeNs: string;
  paperSize: string;
  paperSizeNs: string;
  borderless: string;
  borderlessNs: string;
  outputQuality: string;
  outputQualityNs: string;
}

export interface VerifiedPrintSettings {
  printerName: string;
  confirmedMediaType: string;
  confirmedPaperSize: string;
  confirmedBorderless: string;
  confirmedQuality: string;
  glossyConfirmed: boolean;
  summary: string;
}

export interface NativePrintResult {
  printerName: string;
  pagesSpooled: number;
  usedSavedPreset: boolean;
  summary: string;
  confirmedMediaType?: string;
  confirmedPaperSize?: string;
  glossyConfirmed?: boolean;
}
