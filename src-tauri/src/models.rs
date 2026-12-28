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
    // Phase 2: Local AI fields (CLIP for video, CLAP for audio)
    pub ai_tags: Vec<String>,
    pub ai_summary: String,
    pub ai_role: String, // Video: "A-Roll" | "B-Roll" | "Dud" | "Export"; Audio: "SFX" | "Music" | "Dialogue_VO"
    pub transcript: String,
    pub ai_analyzed: bool,
    pub similarity_score: Option<f32>,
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
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQuery {
    pub search: Option<String>,
    pub media_type: Option<String>, // "all" | "video" | "audio" | "graphic" | "lut" | "project" | "doc"
    pub bucket: Option<String>,
    pub orientation: Option<String>,
    pub fps_bucket: Option<String>,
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
pub struct ResolveExportRequest {
    pub clip_ids: Vec<String>,
    pub timeline_name: String,
    pub output_path: String,
    pub timeline_fps: f64,
    pub include_duds: bool,
    pub group_by_role: bool,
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
