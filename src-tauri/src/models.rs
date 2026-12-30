use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipRecord {
    pub id: String,
    pub original_filename: String,
    pub current_path: String,
    pub original_path: String,
    pub media_type: String, // "video" | "audio" | "graphic" | "lut" | "project" | "doc"
    pub bucket: String,     // "inbox" | "client" | "social" | "assets"
    pub project_or_topic: String,
    pub social_format: String, // "Reels" | "YouTube" | "B-Roll_Bank"
    pub tags: Vec<String>,
    pub rating: i32,
    pub status: String, // "unreviewed" | "keep" | "reject"
    pub width: i32,
    pub height: i32,
    pub fps: f64,
    pub duration_sec: f64,
    pub orientation: String, // "horizontal" | "vertical" | "square"
    pub codec: String,
    pub pix_fmt: String,
    pub is_ten_bit: bool,
    pub audio_channels: i32,
    pub sample_rate: i32,
    pub artist_or_album: String,
    pub shoot_date: String, // YYYY-MM-DD
    pub file_size: i64,
    pub filmstrip_path: Option<String>,
    pub organized: bool,
    pub created_at: String,
    pub organized_at: Option<String>,
    // Phase 2: Local AI fields (CLIP for video, CLAP for audio, Whisper/Docs for text)
    pub ai_tags: Vec<String>,
    pub ai_summary: String,
    pub ai_role: String, // Video: "A-Roll" | "B-Roll" | "Dud" | "Export"; Audio: "SFX" | "Music" | "Dialogue_VO"
    pub transcript: String,
    pub ai_analyzed: bool,
    pub similarity_score: Option<f32>,
    // Audio analysis & offline drive status
    #[serde(default)]
    pub bpm: i32,
    #[serde(default)]
    pub waveform_peaks: Vec<u8>,
    #[serde(default)]
    pub is_offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub models_ready: bool,
    pub models_dir: String,
    pub vision_model_exists: bool,
    pub text_model_exists: bool,
    pub tokenizer_exists: bool,
    pub execution_provider: String,
    pub analyzed_count: usize,
    pub total_clips: usize,
    pub ryzen_ai_detected: bool,
    pub ryzen_ai_python_path: Option<String>,
    pub active_embedding_dim: usize,
    pub mismatched_embeddings: usize,
    // Tier 2: CLAP local audio AI status
    pub clap_models_ready: bool,
    pub clap_provider: String,
    pub audio_analyzed_count: usize,
    pub total_audio_clips: usize,
    // Local Whisper Speech-to-Text status
    pub whisper_models_ready: bool,
    pub whisper_provider: String,
    pub transcribed_count: usize,
    // Optional Local LLM (Ollama / LM Studio) status for Creative Studio
    pub llm_endpoint: String,
    pub llm_model: String,
    pub llm_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub destination_root: String,
    pub lut_path: String,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    pub apply_clog3_preview: bool,
    pub use_nvdec: bool,
    pub ai_device: String, // "npu_dml" | "npu_vitisai" | "gpu_high" | "gpu_low" | "cpu"
    pub ryzen_ai_python: String,
    // Folder management rules
    pub organize_by_role: bool,
    pub dud_handling: String, // "subfolder" | "skip"
    pub include_fps_subfolders: bool,
    pub split_multiday_footage: bool,
    // Customizable folder template names & Resolve starter template
    #[serde(default = "default_client_raw")]
    pub client_raw_folder: String,
    #[serde(default = "default_client_audio")]
    pub client_audio_folder: String,
    #[serde(default = "default_client_graphics")]
    pub client_graphics_folder: String,
    #[serde(default = "default_client_project")]
    pub client_project_folder: String,
    #[serde(default = "default_client_exports")]
    pub client_exports_folder: String,
    #[serde(default = "default_client_docs")]
    pub client_docs_folder: String,
    #[serde(default = "default_duds_folder")]
    pub duds_folder: String,
    #[serde(default)]
    pub extra_project_folders: String,
    #[serde(default)]
    pub resolve_template_path: String,
    // Optional Local LLM (Ollama / LM Studio) for Creative Brainstorming
    #[serde(default = "default_llm_endpoint")]
    pub llm_endpoint: String,
    #[serde(default)]
    pub llm_model: String,
    #[serde(default = "default_llm_creativity")]
    pub llm_creativity: f32,
    #[serde(default = "default_true")]
    pub use_vision_filmstrips: bool,
}

fn default_llm_creativity() -> f32 {
    0.6
}
fn default_true() -> bool {
    true
}

fn default_client_raw() -> String {
    "01_RAW".to_string()
}
fn default_client_audio() -> String {
    "02_Audio".to_string()
}
fn default_client_graphics() -> String {
    "03_Graphics_LUTs".to_string()
}
fn default_client_project() -> String {
    "04_Project".to_string()
}
fn default_client_exports() -> String {
    "05_Exports".to_string()
}
fn default_client_docs() -> String {
    "00_Docs".to_string()
}
fn default_duds_folder() -> String {
    "99_Duds_Review".to_string()
}
fn default_llm_endpoint() -> String {
    "http://127.0.0.1:11434".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            destination_root: String::new(),
            lut_path: String::new(),
            ffmpeg_path: String::new(),
            ffprobe_path: String::new(),
            apply_clog3_preview: true,
            use_nvdec: true,
            ai_device: "gpu_high".to_string(),
            ryzen_ai_python: String::new(),
            organize_by_role: true,
            dud_handling: "subfolder".to_string(),
            include_fps_subfolders: true,
            split_multiday_footage: true,
            client_raw_folder: default_client_raw(),
            client_audio_folder: default_client_audio(),
            client_graphics_folder: default_client_graphics(),
            client_project_folder: default_client_project(),
            client_exports_folder: default_client_exports(),
            client_docs_folder: default_client_docs(),
            duds_folder: default_duds_folder(),
            extra_project_folders: String::new(),
            resolve_template_path: String::new(),
            llm_endpoint: default_llm_endpoint(),
            llm_model: String::new(),
            llm_creativity: default_llm_creativity(),
            use_vision_filmstrips: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainStatus {
    pub ffmpeg_found: bool,
    pub ffprobe_found: bool,
    pub ffmpeg_version: Option<String>,
    pub cache_dir: String,
    pub db_path: String,
    #[serde(default)]
    pub cache_size_mb: f64,
    #[serde(default)]
    pub cache_file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheClearResult {
    pub removed_files: usize,
    pub freed_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClipMetaPatch {
    pub bucket: Option<String>,
    pub project_or_topic: Option<String>,
    pub social_format: Option<String>,
    pub tags: Option<Vec<String>>,
    pub add_tag: Option<String>,
    pub remove_tag: Option<String>,
    pub accept_ai_tags: Option<bool>,
    pub rating: Option<i32>,
    pub status: Option<String>,
    pub ai_role: Option<String>,
    pub transcript: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunItem {
    pub clip_id: String,
    pub original_filename: String,
    pub media_type: String,
    pub source_path: String,
    pub target_path: String,
    pub relative_target: String,
    pub target_folder_rel: String,
    pub role_group: String,
    pub bucket: String,
    pub has_collision: bool,
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunPlan {
    pub destination_root: String,
    pub items: Vec<DryRunItem>,
    pub movable_count: usize,
    pub collision_count: usize,
    pub skipped_count: usize,
    pub a_roll_count: usize,
    pub b_roll_count: usize,
    pub dud_count: usize,
    pub audio_count: usize,
    pub other_asset_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveBatchSummary {
    pub id: String,
    pub created_at: String,
    pub moved_count: usize,
    pub undone: bool,
    #[serde(default)]
    pub sample_target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQuery {
    pub search: Option<String>,
    pub media_type: Option<String>, // "all" | "video" | "audio" | "graphic" | "lut" | "project" | "doc"
    pub bucket: Option<String>,
    pub orientation: Option<String>,
    pub fps_bucket: Option<String>,
    pub bpm_bucket: Option<String>, // "all" | "slow" | "mid" | "upbeat"
    pub min_rating: Option<i32>,
    pub role: Option<String>,
    pub only_organized: Option<bool>,
    pub semantic: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovableDriveInfo {
    pub root_path: String,
    pub label: String,
    pub looks_like_camera_card: bool,
    pub suggested_scan_path: String,
    pub media_file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickstartRequest {
    pub bucket: String, // "client" | "social"
    pub project_or_topic: String,
    pub social_format: String, // "Reels" | "YouTube" | "B-Roll_Bank"
    pub sd_source_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickstartResult {
    pub project_root: String,
    pub created_folders: Vec<String>,
    pub copied_count: usize,
    pub skipped_existing_count: usize,
    pub imported_clips: Vec<ClipRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveChapterMarker {
    pub title: String,
    pub offset_sec: f64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveRoughCutItem {
    pub clip_id: String,
    pub in_sec: f64,
    pub out_sec: f64,
    pub speed_percent: i32,
    pub beat_title: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveExportRequest {
    pub clip_ids: Vec<String>,
    pub timeline_name: String,
    pub output_path: String,
    pub timeline_fps: f64,
    pub include_duds: bool,
    pub group_by_role: bool,
    #[serde(default)]
    pub selects_min_rating: i32,
    #[serde(default = "default_export_mode")]
    pub export_mode: String, // "timeline" | "selects_bin"
    #[serde(default)]
    pub chapter_markers: Vec<ResolveChapterMarker>,
    #[serde(default)]
    pub rough_cut_items: Vec<ResolveRoughCutItem>,
}

fn default_export_mode() -> String {
    "timeline".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveExportResult {
    pub output_path: String,
    pub video_count: usize,
    pub audio_count: usize,
    pub skipped_count: usize,
    pub total_duration_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupEmptyResult {
    pub removed_count: usize,
    pub removed_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveRelinkResult {
    pub updated_count: usize,
    pub old_prefix: String,
    pub new_prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub id: String,
    pub reason: String,
    pub similarity: f32,
    pub clips: Vec<ClipRecord>,
}

// ── Creative Studio: Local AI Brainstorming & Audio Matcher ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioMatchRequest {
    pub clip_ids: Vec<String>,
    pub project_name: Option<String>,
    pub vibe_prompt: String,
    pub target_bpm: Option<i32>,
    #[serde(default = "default_max_audio_matches")]
    pub max_results: usize,
}

fn default_max_audio_matches() -> usize {
    8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioRecommendation {
    pub clip: ClipRecord,
    pub score: f32,
    pub role: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioMatchResponse {
    pub inferred_mood: String,
    pub target_bpm_range: String,
    pub search_queries_used: Vec<String>,
    pub music_matches: Vec<AudioRecommendation>,
    pub sfx_matches: Vec<AudioRecommendation>,
    pub stock_keywords: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainstormRequest {
    pub clip_ids: Vec<String>,
    pub project_name: Option<String>,
    pub edit_style: String, // "reel" | "corporate_recap" | "documentary" | "cinematic_montage" | "youtube_vlog"
    pub creative_goal: String,
    pub user_question: Option<String>,
    #[serde(default)]
    pub use_local_llm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditBeat {
    pub title: String,
    pub time_range: String,
    pub pacing_note: String,
    pub recommended_clips: Vec<ClipRecord>,
    pub audio_cue: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainstormResponse {
    pub engine_used: String,
    pub summary: String,
    pub mood_profile: String,
    pub target_bpm: String,
    pub hook_ideas: Vec<String>,
    pub pacing_tips: Vec<String>,
    pub transition_ideas: Vec<String>,
    pub beats: Vec<EditBeat>,
    pub recommended_music: Vec<AudioRecommendation>,
    pub recommended_sfx: Vec<AudioRecommendation>,
    pub stock_audio_prompts: Vec<String>,
    pub brief_highlights: Vec<String>,
    pub llm_notes: Option<String>,
    #[serde(default)]
    pub vision_clips_seen: Vec<String>,
    pub ordered_clip_ids: Vec<String>,
    pub chapter_markers: Vec<ResolveChapterMarker>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLlmStatus {
    pub available: bool,
    pub endpoint: String,
    pub detected_models: Vec<String>,
    pub active_model: String,
    #[serde(default)]
    pub loaded_model: String,
    #[serde(default)]
    pub vram_used_mb: u64,
    #[serde(default)]
    pub context_length: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainstormChatMessage {
    pub role: String, // "user" | "assistant"
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainstormChatRequest {
    pub history: Vec<BrainstormChatMessage>,
    pub current_blueprint: Option<BrainstormResponse>,
    pub clip_ids: Vec<String>,
    pub project_name: Option<String>,
    pub edit_style: String,
    pub user_message: String,
    #[serde(default)]
    pub apply_to_blueprint: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrainstormChatResponse {
    pub reply: String,
    pub updated_blueprint: Option<BrainstormResponse>,
    pub engine_used: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaPullResult {
    pub model: String,
    pub status: String,
}

// ── Agentic Local Editorial Studio & Persistent Learning Memory ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorialMemoryRule {
    pub id: String,
    pub scope: String,    // "global" or specific project/client name
    pub category: String, // "pacing" | "audio" | "visual" | "story" | "feedback"
    pub rule_text: String,
    pub source: String, // "user" | "learned"
    pub weight: f32,
    pub enabled: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTraceStep {
    pub step: usize,
    pub tool: String,
    pub accelerator: String, // "NPU / CLIP" | "RTX 5050 / VLM" | "CPU / CLAP" | "SQLite / Whisper" | "Editorial Critic"
    pub input_summary: String,
    pub output_summary: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoughCutClip {
    pub clip: ClipRecord,
    pub beat_title: String,
    pub in_sec: f64,
    pub out_sec: f64,
    pub speed_percent: i32,
    pub why_selected: String,
    pub transition_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRoughCutRequest {
    pub clip_ids: Vec<String>,
    pub project_name: Option<String>,
    pub edit_style: String,
    #[serde(default = "default_target_duration")]
    pub target_duration_sec: i32,
    pub creative_goal: String,
    #[serde(default = "default_true")]
    pub use_local_llm: bool,
    #[serde(default = "default_agent_steps")]
    pub max_steps: usize,
}

fn default_target_duration() -> i32 {
    45
}
fn default_agent_steps() -> usize {
    6
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRoughCutResponse {
    pub engine_used: String,
    pub hardware_plan: Vec<String>,
    pub summary: String,
    pub mood_profile: String,
    pub target_bpm: String,
    pub estimated_duration_sec: f64,
    pub critic_notes: Vec<String>,
    pub learned_rules_applied: Vec<String>,
    pub trace: Vec<AgentTraceStep>,
    pub rough_cut: Vec<RoughCutClip>,
    pub recommended_music: Vec<AudioRecommendation>,
    pub recommended_sfx: Vec<AudioRecommendation>,
    pub stock_audio_prompts: Vec<String>,
    pub chapter_markers: Vec<ResolveChapterMarker>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoughCutFeedbackRequest {
    pub clip_id: String,
    pub project_name: Option<String>,
    pub edit_style: String,
    pub signal: String, // "approve" | "reject" | "exported"
    pub note: Option<String>,
}

// ── 04 · Print: 4x6 Borderless Photo Staging & Export ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintPhotoCandidate {
    pub file_path: String,
    pub filename: String,
    pub width: u32,
    pub height: u32,
    pub exif_orientation: u16,
    pub dhash: String,
    pub file_size: i64,
    pub effective_dpi: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintTrayItem {
    pub id: String,
    pub file_path: String,
    pub filename: String,
    pub width: u32,
    pub height: u32,
    pub exif_orientation: u16,
    pub dhash: String,
    pub focal_x: f64,
    pub focal_y: f64,
    pub rotation_deg: i32,
    pub fit_mode: String, // "fill" | "fit"
    pub copies: i32,
    pub sort_order: i32,
    pub added_at: String,
    #[serde(default)]
    pub effective_dpi: u32,
    #[serde(default)]
    pub near_duplicate_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrintTrayPatch {
    pub focal_x: Option<f64>,
    pub focal_y: Option<f64>,
    pub rotation_deg: Option<i32>,
    pub fit_mode: Option<String>,
    pub copies: Option<i32>,
    pub sort_order: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintBatchExportRequest {
    pub output_dir: String,
    pub batch_name: String,
    pub export_pdf: bool,
    pub export_jpegs: bool,
    pub duplicate_jpeg_copies: bool,
    pub auto_rotate_for_tray: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintBatchExportResult {
    pub pdf_path: Option<String>,
    pub jpegs_dir: Option<String>,
    pub total_pages: usize,
    pub unique_photos: usize,
    pub jpeg_files_written: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrinterDeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub has_saved_preset: bool,
    pub preset_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrinterPresetResult {
    pub printer_name: String,
    pub saved: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrinterOptionItem {
    pub name: String,          // e.g. "ns0001:PhotographicGlossy" or "psk:NorthAmerica4x6"
    pub display_name: String,  // e.g. "Photo paper (glossy)" or "North America 4x 6"
    pub namespace_uri: String, // e.g. "http://schemas.microsoft.com/windows/2018/04/printing/printschemakeywords/Ipp"
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrinterCapabilities {
    pub printer_name: String,
    pub media_types: Vec<PrinterOptionItem>,
    pub paper_sizes: Vec<PrinterOptionItem>,
    pub borderless_options: Vec<PrinterOptionItem>,
    pub quality_options: Vec<PrinterOptionItem>,
    pub default_glossy_media: String,
    pub default_4x6_size: String,
    pub default_borderless: String,
    pub default_high_quality: String,
    #[serde(default)]
    pub from_cache: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrintJobOptions {
    #[serde(default)]
    pub media_type: String, // PrintTicket Option name (e.g. "ns0001:PhotographicGlossy")
    #[serde(default)]
    pub media_type_ns: String, // Namespace URI for media_type prefix
    #[serde(default)]
    pub paper_size: String, // e.g. "psk:NorthAmerica4x6"
    #[serde(default)]
    pub paper_size_ns: String,
    #[serde(default)]
    pub borderless: String, // e.g. "psk:Borderless" | "psk:None"
    #[serde(default)]
    pub borderless_ns: String,
    #[serde(default)]
    pub output_quality: String, // e.g. "psk:High" | "psk:Normal"
    #[serde(default)]
    pub output_quality_ns: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedPrintSettings {
    pub printer_name: String,
    pub confirmed_media_type: String,
    pub confirmed_paper_size: String,
    pub confirmed_borderless: String,
    pub confirmed_quality: String,
    pub glossy_confirmed: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePrintResult {
    pub printer_name: String,
    pub pages_spooled: usize,
    pub used_saved_preset: bool,
    pub summary: String,
    #[serde(default)]
    pub confirmed_media_type: String,
    #[serde(default)]
    pub confirmed_paper_size: String,
    #[serde(default)]
    pub glossy_confirmed: bool,
}
