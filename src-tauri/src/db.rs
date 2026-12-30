use crate::models::{
    AppSettings, ClipMetaPatch, ClipRecord, EditorialMemoryRule, LibraryQuery, MoveBatchSummary,
    PrintTrayItem, PrintTrayPatch, PrinterCapabilities,
};
use chrono::Utc;
use rusqlite::{params, Connection, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub struct Database {
    conn: Connection,
    pub path: PathBuf,
}

impl Database {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path)?;
        let db = Self {
            conn,
            path: db_path.to_path_buf(),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -32000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS clips (
                id TEXT PRIMARY KEY,
                original_filename TEXT NOT NULL,
                current_path TEXT NOT NULL UNIQUE,
                original_path TEXT NOT NULL,
                bucket TEXT NOT NULL DEFAULT 'inbox',
                project_or_topic TEXT NOT NULL DEFAULT '',
                social_format TEXT NOT NULL DEFAULT 'Reels',
                tags_json TEXT NOT NULL DEFAULT '[]',
                rating INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'unreviewed',
                width INTEGER NOT NULL DEFAULT 0,
                height INTEGER NOT NULL DEFAULT 0,
                fps REAL NOT NULL DEFAULT 0,
                duration_sec REAL NOT NULL DEFAULT 0,
                orientation TEXT NOT NULL DEFAULT 'horizontal',
                codec TEXT NOT NULL DEFAULT '',
                pix_fmt TEXT NOT NULL DEFAULT '',
                is_ten_bit INTEGER NOT NULL DEFAULT 0,
                shoot_date TEXT NOT NULL DEFAULT '',
                file_size INTEGER NOT NULL DEFAULT 0,
                filmstrip_path TEXT,
                organized INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                organized_at TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_clips_bucket ON clips(bucket);
            CREATE INDEX IF NOT EXISTS idx_clips_organized ON clips(organized);
            CREATE INDEX IF NOT EXISTS idx_clips_project ON clips(project_or_topic);

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS move_batches (
                id TEXT PRIMARY KEY,
                created_at TEXT NOT NULL,
                moved_count INTEGER NOT NULL DEFAULT 0,
                undone INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS move_entries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                batch_id TEXT NOT NULL,
                clip_id TEXT NOT NULL,
                from_path TEXT NOT NULL,
                to_path TEXT NOT NULL,
                FOREIGN KEY (batch_id) REFERENCES move_batches(id)
            );

            CREATE TABLE IF NOT EXISTS clip_embeddings (
                clip_id TEXT PRIMARY KEY,
                embedding BLOB NOT NULL,
                updated_at TEXT NOT NULL,
                FOREIGN KEY (clip_id) REFERENCES clips(id)
            );

            CREATE TABLE IF NOT EXISTS editorial_memory (
                id TEXT PRIMARY KEY,
                scope TEXT NOT NULL DEFAULT 'global',
                category TEXT NOT NULL DEFAULT 'story',
                rule_text TEXT NOT NULL,
                source TEXT NOT NULL DEFAULT 'user',
                weight REAL NOT NULL DEFAULT 1.0,
                enabled INTEGER NOT NULL DEFAULT 1,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS clip_feedback (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                clip_id TEXT NOT NULL,
                project_name TEXT NOT NULL DEFAULT '',
                edit_style TEXT NOT NULL DEFAULT '',
                signal TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS clip_visual_notes (
                clip_id TEXT PRIMARY KEY,
                model TEXT NOT NULL DEFAULT '',
                note TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS print_tray_items (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL UNIQUE,
                filename TEXT NOT NULL,
                width INTEGER NOT NULL DEFAULT 0,
                height INTEGER NOT NULL DEFAULT 0,
                exif_orientation INTEGER NOT NULL DEFAULT 1,
                dhash TEXT NOT NULL DEFAULT '',
                focal_x REAL NOT NULL DEFAULT 0.5,
                focal_y REAL NOT NULL DEFAULT 0.5,
                rotation_deg INTEGER NOT NULL DEFAULT 0,
                fit_mode TEXT NOT NULL DEFAULT 'fill',
                copies INTEGER NOT NULL DEFAULT 1,
                sort_order INTEGER NOT NULL DEFAULT 0,
                added_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS print_presets (
                printer_name TEXT PRIMARY KEY,
                devmode_blob BLOB NOT NULL,
                summary TEXT NOT NULL DEFAULT '',
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS printer_capabilities_cache (
                printer_name TEXT PRIMARY KEY,
                caps_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_clip_feedback_clip_id ON clip_feedback(clip_id);
            CREATE INDEX IF NOT EXISTS idx_editorial_memory_scope ON editorial_memory(scope, enabled);
            CREATE INDEX IF NOT EXISTS idx_print_tray_sort ON print_tray_items(sort_order, added_at);
            ",
        )?;

        // Additive migrations (safe on existing DBs)
        let migrations = [
            "ALTER TABLE clips ADD COLUMN ai_tags_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE clips ADD COLUMN ai_summary TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE clips ADD COLUMN ai_role TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE clips ADD COLUMN transcript TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE clips ADD COLUMN ai_analyzed INTEGER NOT NULL DEFAULT 0",
            // Tier 1 & Tier 2 multi-asset + audio AI columns
            "ALTER TABLE clips ADD COLUMN media_type TEXT NOT NULL DEFAULT 'video'",
            "ALTER TABLE clips ADD COLUMN audio_channels INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE clips ADD COLUMN sample_rate INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE clips ADD COLUMN artist_or_album TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE clip_embeddings ADD COLUMN modality TEXT NOT NULL DEFAULT 'vision'",
            // Waveforms & BPM analysis columns
            "ALTER TABLE clips ADD COLUMN bpm INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE clips ADD COLUMN waveform_json TEXT NOT NULL DEFAULT '[]'",
            // Secondary indexes added after additive columns exist
            "CREATE INDEX IF NOT EXISTS idx_clips_media_type ON clips(media_type)",
            "CREATE INDEX IF NOT EXISTS idx_clips_ai_role ON clips(ai_role)",
            "CREATE INDEX IF NOT EXISTS idx_clip_embeddings_modality ON clip_embeddings(modality)",
        ];
        for sql in migrations {
            let _ = self.conn.execute(sql, []);
        }

        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        let mut stmt = self.conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        let mut settings = AppSettings::default();
        for row in rows.flatten() {
            match row.0.as_str() {
                "destination_root" => settings.destination_root = row.1,
                "lut_path" => settings.lut_path = row.1,
                "ffmpeg_path" => settings.ffmpeg_path = row.1,
                "ffprobe_path" => settings.ffprobe_path = row.1,
                "apply_clog3_preview" => settings.apply_clog3_preview = row.1 == "true",
                "use_nvdec" => settings.use_nvdec = row.1 == "true",
                "ai_device" => settings.ai_device = row.1,
                "ryzen_ai_python" => settings.ryzen_ai_python = row.1,
                "organize_by_role" => settings.organize_by_role = row.1 == "true",
                "dud_handling" => settings.dud_handling = row.1,
                "include_fps_subfolders" => settings.include_fps_subfolders = row.1 == "true",
                "split_multiday_footage" => settings.split_multiday_footage = row.1 == "true",
                "client_raw_folder" => settings.client_raw_folder = row.1,
                "client_audio_folder" => settings.client_audio_folder = row.1,
                "client_graphics_folder" => settings.client_graphics_folder = row.1,
                "client_project_folder" => settings.client_project_folder = row.1,
                "client_exports_folder" => settings.client_exports_folder = row.1,
                "client_docs_folder" => settings.client_docs_folder = row.1,
                "duds_folder" => settings.duds_folder = row.1,
                "extra_project_folders" => settings.extra_project_folders = row.1,
                "resolve_template_path" => settings.resolve_template_path = row.1,
                "llm_endpoint" => settings.llm_endpoint = row.1,
                "llm_model" => settings.llm_model = row.1,
                "llm_creativity" => {
                    settings.llm_creativity = row.1.parse::<f32>().unwrap_or(0.6).clamp(0.1, 1.0);
                }
                "use_vision_filmstrips" => settings.use_vision_filmstrips = row.1 == "true",
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let pairs = [
            ("destination_root", settings.destination_root.clone()),
            ("lut_path", settings.lut_path.clone()),
            ("ffmpeg_path", settings.ffmpeg_path.clone()),
            ("ffprobe_path", settings.ffprobe_path.clone()),
            (
                "apply_clog3_preview",
                settings.apply_clog3_preview.to_string(),
            ),
            ("use_nvdec", settings.use_nvdec.to_string()),
            ("ai_device", settings.ai_device.clone()),
            ("ryzen_ai_python", settings.ryzen_ai_python.clone()),
            ("organize_by_role", settings.organize_by_role.to_string()),
            ("dud_handling", settings.dud_handling.clone()),
            (
                "include_fps_subfolders",
                settings.include_fps_subfolders.to_string(),
            ),
            (
                "split_multiday_footage",
                settings.split_multiday_footage.to_string(),
            ),
            ("client_raw_folder", settings.client_raw_folder.clone()),
            ("client_audio_folder", settings.client_audio_folder.clone()),
            (
                "client_graphics_folder",
                settings.client_graphics_folder.clone(),
            ),
            (
                "client_project_folder",
                settings.client_project_folder.clone(),
            ),
            (
                "client_exports_folder",
                settings.client_exports_folder.clone(),
            ),
            ("client_docs_folder", settings.client_docs_folder.clone()),
            ("duds_folder", settings.duds_folder.clone()),
            (
                "extra_project_folders",
                settings.extra_project_folders.clone(),
            ),
            (
                "resolve_template_path",
                settings.resolve_template_path.clone(),
            ),
            ("llm_endpoint", settings.llm_endpoint.clone()),
            ("llm_model", settings.llm_model.clone()),
            ("llm_creativity", settings.llm_creativity.to_string()),
            (
                "use_vision_filmstrips",
                settings.use_vision_filmstrips.to_string(),
            ),
        ];

        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let res = (|| -> Result<()> {
            for (k, v) in pairs {
                self.conn.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![k, v],
                )?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => self.conn.execute_batch("COMMIT"),
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Atomically upserts a batch of newly scanned clips inside a single SQLite transaction
    /// (20–50x faster than individual fsync commits on 200+ clip folders).
    pub fn upsert_scanned_clips_batch(&self, clips: &[ClipRecord]) -> Result<Vec<ClipRecord>> {
        if clips.is_empty() {
            return Ok(Vec::new());
        }
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let res = (|| -> Result<Vec<ClipRecord>> {
            let mut saved = Vec::with_capacity(clips.len());
            for clip in clips {
                saved.push(self.upsert_scanned_clip(clip)?);
            }
            Ok(saved)
        })();
        match res {
            Ok(list) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(list)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// Atomically applies a metadata patch to many clips inside a single SQLite transaction.
    pub fn bulk_update_clips_batch(
        &self,
        clip_ids: &[String],
        patch: &ClipMetaPatch,
    ) -> Result<Vec<ClipRecord>> {
        if clip_ids.is_empty() {
            return Ok(Vec::new());
        }
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let mut updated = Vec::with_capacity(clip_ids.len());
        for id in clip_ids {
            if let Ok(rec) = self.update_clip_meta(id, patch) {
                updated.push(rec);
            }
        }
        self.conn.execute_batch("COMMIT")?;
        Ok(updated)
    }

    pub fn save_visual_note(&self, clip_id: &str, model: &str, note: &str) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO clip_visual_notes (clip_id, model, note, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(clip_id) DO UPDATE SET model = excluded.model, note = excluded.note, updated_at = excluded.updated_at",
            params![clip_id, model, note.trim(), now],
        )?;
        Ok(())
    }

    pub fn get_visual_notes(&self) -> Result<HashMap<String, String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT clip_id, note FROM clip_visual_notes")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.flatten().collect())
    }

    // ── 04 · Print Tray CRUD ──

    pub fn list_print_tray(&self) -> Result<Vec<PrintTrayItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, file_path, filename, width, height, exif_orientation, dhash,
                    focal_x, focal_y, rotation_deg, fit_mode, copies, sort_order, added_at
             FROM print_tray_items
             ORDER BY sort_order ASC, added_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PrintTrayItem {
                id: row.get(0)?,
                file_path: row.get(1)?,
                filename: row.get(2)?,
                width: row.get::<_, i64>(3)?.max(0) as u32,
                height: row.get::<_, i64>(4)?.max(0) as u32,
                exif_orientation: row.get::<_, i64>(5)?.clamp(1, 8) as u16,
                dhash: row.get(6)?,
                focal_x: row.get(7)?,
                focal_y: row.get(8)?,
                rotation_deg: row.get(9)?,
                fit_mode: row.get(10)?,
                copies: row.get::<_, i32>(11)?.clamp(1, 99),
                sort_order: row.get(12)?,
                added_at: row.get(13)?,
                effective_dpi: 0,
                near_duplicate_names: Vec::new(),
            })
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn upsert_print_tray_items(&self, items: &[PrintTrayItem]) -> Result<Vec<PrintTrayItem>> {
        if items.is_empty() {
            return self.list_print_tray();
        }
        let max_order: i32 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(sort_order), -1) FROM print_tray_items",
                [],
                |r| r.get(0),
            )
            .unwrap_or(-1);

        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let res = (|| -> Result<()> {
            for (idx, item) in items.iter().enumerate() {
                let next_order = max_order + 1 + idx as i32;
                self.conn.execute(
                    "INSERT INTO print_tray_items (
                        id, file_path, filename, width, height, exif_orientation, dhash,
                        focal_x, focal_y, rotation_deg, fit_mode, copies, sort_order, added_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                     ON CONFLICT(file_path) DO UPDATE SET
                        width = excluded.width,
                        height = excluded.height,
                        exif_orientation = excluded.exif_orientation,
                        dhash = excluded.dhash",
                    params![
                        item.id,
                        item.file_path,
                        item.filename,
                        item.width as i64,
                        item.height as i64,
                        item.exif_orientation as i64,
                        item.dhash,
                        item.focal_x.clamp(0.0, 1.0),
                        item.focal_y.clamp(0.0, 1.0),
                        item.rotation_deg.rem_euclid(360),
                        if item.fit_mode == "fit" { "fit" } else { "fill" },
                        item.copies.clamp(1, 99),
                        next_order,
                        item.added_at,
                    ],
                )?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.conn.execute_batch("COMMIT")?;
                self.list_print_tray()
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    pub fn update_print_tray_item(&self, id: &str, patch: &PrintTrayPatch) -> Result<PrintTrayItem> {
        let mut cur = self.conn.query_row(
            "SELECT id, file_path, filename, width, height, exif_orientation, dhash,
                    focal_x, focal_y, rotation_deg, fit_mode, copies, sort_order, added_at
             FROM print_tray_items WHERE id = ?1",
            params![id],
            |row| {
                Ok(PrintTrayItem {
                    id: row.get(0)?,
                    file_path: row.get(1)?,
                    filename: row.get(2)?,
                    width: row.get::<_, i64>(3)?.max(0) as u32,
                    height: row.get::<_, i64>(4)?.max(0) as u32,
                    exif_orientation: row.get::<_, i64>(5)?.clamp(1, 8) as u16,
                    dhash: row.get(6)?,
                    focal_x: row.get(7)?,
                    focal_y: row.get(8)?,
                    rotation_deg: row.get(9)?,
                    fit_mode: row.get(10)?,
                    copies: row.get::<_, i32>(11)?.clamp(1, 99),
                    sort_order: row.get(12)?,
                    added_at: row.get(13)?,
                    effective_dpi: 0,
                    near_duplicate_names: Vec::new(),
                })
            },
        )?;

        if let Some(fx) = patch.focal_x {
            cur.focal_x = fx.clamp(0.0, 1.0);
        }
        if let Some(fy) = patch.focal_y {
            cur.focal_y = fy.clamp(0.0, 1.0);
        }
        if let Some(rot) = patch.rotation_deg {
            cur.rotation_deg = (rot.rem_euclid(360) / 90) * 90;
        }
        if let Some(ref fm) = patch.fit_mode {
            cur.fit_mode = if fm == "fit" {
                "fit".to_string()
            } else {
                "fill".to_string()
            };
        }
        if let Some(cp) = patch.copies {
            cur.copies = cp.clamp(1, 99);
        }
        if let Some(ord) = patch.sort_order {
            cur.sort_order = ord;
        }

        self.conn.execute(
            "UPDATE print_tray_items
             SET focal_x = ?2, focal_y = ?3, rotation_deg = ?4, fit_mode = ?5, copies = ?6, sort_order = ?7
             WHERE id = ?1",
            params![
                cur.id,
                cur.focal_x,
                cur.focal_y,
                cur.rotation_deg,
                cur.fit_mode,
                cur.copies,
                cur.sort_order,
            ],
        )?;
        Ok(cur)
    }

    pub fn remove_from_print_tray(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM print_tray_items WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn clear_print_tray(&self) -> Result<()> {
        self.conn.execute("DELETE FROM print_tray_items", [])?;
        Ok(())
    }

    pub fn save_print_preset(
        &self,
        printer_name: &str,
        devmode_blob: &[u8],
        summary: &str,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO print_presets (printer_name, devmode_blob, summary, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(printer_name) DO UPDATE SET
                devmode_blob = excluded.devmode_blob,
                summary = excluded.summary,
                updated_at = excluded.updated_at",
            params![printer_name, devmode_blob, summary, now],
        )?;
        Ok(())
    }

    pub fn get_print_preset(&self, printer_name: &str) -> Result<Option<(Vec<u8>, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT devmode_blob, summary FROM print_presets WHERE printer_name = ?1",
        )?;
        let mut rows = stmt.query(params![printer_name])?;
        if let Some(row) = rows.next()? {
            Ok(Some((row.get(0)?, row.get(1)?)))
        } else {
            Ok(None)
        }
    }

    pub fn list_print_preset_summaries(&self) -> Result<HashMap<String, String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT printer_name, summary FROM print_presets")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn delete_print_preset(&self, printer_name: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM print_presets WHERE printer_name = ?1",
            params![printer_name],
        )?;
        Ok(())
    }

    pub fn save_printer_capabilities(&self, caps: &PrinterCapabilities) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let json = serde_json::to_string(caps).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "INSERT INTO printer_capabilities_cache (printer_name, caps_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(printer_name) DO UPDATE SET
                caps_json = excluded.caps_json,
                updated_at = excluded.updated_at",
            params![caps.printer_name, json, now],
        )?;
        Ok(())
    }

    pub fn get_cached_printer_capabilities(
        &self,
        printer_name: &str,
    ) -> Result<Option<PrinterCapabilities>> {
        let mut stmt = self.conn.prepare(
            "SELECT caps_json FROM printer_capabilities_cache WHERE printer_name = ?1",
        )?;
        let mut rows = stmt.query(params![printer_name])?;
        if let Some(row) = rows.next()? {
            let json: String = row.get(0)?;
            if let Ok(mut caps) = serde_json::from_str::<PrinterCapabilities>(&json) {
                caps.from_cache = true;
                return Ok(Some(caps));
            }
        }
        Ok(None)
    }

    pub fn get_known_paths(&self) -> Result<std::collections::HashMap<String, i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT current_path, file_size FROM clips WHERE width > 0 OR media_type != 'video'",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn upsert_scanned_clip(&self, clip: &ClipRecord) -> Result<ClipRecord> {
        if let Ok(mut existing) = self.get_clip_by_path(&clip.current_path) {
            let needs_backfill = (existing.media_type == "video" && existing.width == 0 && clip.width > 0)
                || (existing.media_type == "audio" && existing.duration_sec == 0.0 && clip.duration_sec > 0.0);
            if needs_backfill {
                self.conn.execute(
                    "UPDATE clips
                     SET width = ?2, height = ?3, fps = ?4, duration_sec = ?5,
                         orientation = ?6, codec = ?7, pix_fmt = ?8, is_ten_bit = ?9,
                         shoot_date = ?10, file_size = ?11, audio_channels = ?12,
                         sample_rate = ?13, artist_or_album = ?14
                     WHERE id = ?1",
                    params![
                        existing.id,
                        clip.width,
                        clip.height,
                        clip.fps,
                        clip.duration_sec,
                        clip.orientation,
                        clip.codec,
                        clip.pix_fmt,
                        clip.is_ten_bit as i32,
                        clip.shoot_date,
                        clip.file_size,
                        clip.audio_channels,
                        clip.sample_rate,
                        clip.artist_or_album,
                    ],
                )?;
                existing.width = clip.width;
                existing.height = clip.height;
                existing.fps = clip.fps;
                existing.duration_sec = clip.duration_sec;
                existing.orientation = clip.orientation.clone();
                existing.codec = clip.codec.clone();
                existing.pix_fmt = clip.pix_fmt.clone();
                existing.is_ten_bit = clip.is_ten_bit;
                existing.shoot_date = clip.shoot_date.clone();
                existing.file_size = clip.file_size;
                existing.audio_channels = clip.audio_channels;
                existing.sample_rate = clip.sample_rate;
                existing.artist_or_album = clip.artist_or_album.clone();
            }
            return Ok(existing);
        }

        let tags_json = serde_json::to_string(&clip.tags).unwrap_or_else(|_| "[]".to_string());
        let ai_tags_json = serde_json::to_string(&clip.ai_tags).unwrap_or_else(|_| "[]".to_string());
        let waveform_json =
            serde_json::to_string(&clip.waveform_peaks).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT INTO clips (
                id, original_filename, current_path, original_path, media_type, bucket, project_or_topic,
                social_format, tags_json, rating, status, width, height, fps, duration_sec,
                orientation, codec, pix_fmt, is_ten_bit, audio_channels, sample_rate, artist_or_album,
                shoot_date, file_size, filmstrip_path, organized, created_at, organized_at,
                ai_tags_json, ai_summary, ai_role, transcript, ai_analyzed, bpm, waveform_json
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, ?19, ?20, ?21, ?22,
                ?23, ?24, ?25, ?26, ?27, ?28,
                ?29, ?30, ?31, ?32, ?33, ?34, ?35
            )",
            params![
                clip.id,
                clip.original_filename,
                clip.current_path,
                clip.original_path,
                clip.media_type,
                clip.bucket,
                clip.project_or_topic,
                clip.social_format,
                tags_json,
                clip.rating,
                clip.status,
                clip.width,
                clip.height,
                clip.fps,
                clip.duration_sec,
                clip.orientation,
                clip.codec,
                clip.pix_fmt,
                clip.is_ten_bit as i32,
                clip.audio_channels,
                clip.sample_rate,
                clip.artist_or_album,
                clip.shoot_date,
                clip.file_size,
                clip.filmstrip_path,
                clip.organized as i32,
                clip.created_at,
                clip.organized_at,
                ai_tags_json,
                clip.ai_summary,
                clip.ai_role,
                clip.transcript,
                clip.ai_analyzed as i32,
                clip.bpm,
                waveform_json,
            ],
        )?;
        Ok(clip.clone())
    }

    const SELECT_COLS: &'static str =
        "id, original_filename, current_path, original_path, media_type, bucket, project_or_topic,
         social_format, tags_json, rating, status, width, height, fps, duration_sec,
         orientation, codec, pix_fmt, is_ten_bit, audio_channels, sample_rate, artist_or_album,
         shoot_date, file_size, filmstrip_path, organized, created_at, organized_at,
         ai_tags_json, ai_summary, ai_role, transcript, ai_analyzed, bpm, waveform_json";

    pub fn get_clip_by_id(&self, id: &str) -> Result<ClipRecord> {
        let sql = format!("SELECT {} FROM clips WHERE id = ?1", Self::SELECT_COLS);
        self.conn.query_row(&sql, params![id], Self::row_to_clip)
    }

    pub fn get_clip_by_path(&self, path: &str) -> Result<ClipRecord> {
        let sql = format!(
            "SELECT {} FROM clips WHERE current_path = ?1",
            Self::SELECT_COLS
        );
        self.conn.query_row(&sql, params![path], Self::row_to_clip)
    }

    pub fn update_clip_meta(&self, clip_id: &str, patch: &ClipMetaPatch) -> Result<ClipRecord> {
        let mut clip = self.get_clip_by_id(clip_id)?;
        if let Some(b) = &patch.bucket {
            clip.bucket = b.clone();
        }
        if let Some(p) = &patch.project_or_topic {
            clip.project_or_topic = p.clone();
        }
        if let Some(sf) = &patch.social_format {
            clip.social_format = sf.clone();
        }
        if let Some(t) = &patch.tags {
            clip.tags = t.clone();
        }
        if let Some(tag) = &patch.add_tag {
            let trimmed = tag.trim();
            if !trimmed.is_empty() && !clip.tags.iter().any(|t| t.eq_ignore_ascii_case(trimmed)) {
                clip.tags.push(trimmed.to_string());
            }
        }
        if let Some(tag) = &patch.remove_tag {
            clip.tags.retain(|t| !t.eq_ignore_ascii_case(tag.trim()));
        }
        if let Some(true) = patch.accept_ai_tags {
            for ai_t in &clip.ai_tags {
                if !clip.tags.iter().any(|t| t.eq_ignore_ascii_case(ai_t)) {
                    clip.tags.push(ai_t.clone());
                }
            }
        }
        if let Some(r) = patch.rating {
            clip.rating = r.clamp(0, 5);
        }
        if let Some(s) = &patch.status {
            clip.status = s.clone();
        }
        if let Some(role) = &patch.ai_role {
            clip.ai_role = role.clone();
            if role.eq_ignore_ascii_case("Dud") {
                clip.status = "reject".to_string();
            } else if !role.is_empty() && clip.status == "reject" {
                clip.status = "keep".to_string();
            }
        }
        if let Some(tr) = &patch.transcript {
            clip.transcript = tr.clone();
        }

        let tags_json = serde_json::to_string(&clip.tags).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE clips
             SET bucket = ?2, project_or_topic = ?3, social_format = ?4,
                 tags_json = ?5, rating = ?6, status = ?7, ai_role = ?8, transcript = ?9
             WHERE id = ?1",
            params![
                clip.id,
                clip.bucket,
                clip.project_or_topic,
                clip.social_format,
                tags_json,
                clip.rating,
                clip.status,
                clip.ai_role,
                clip.transcript
            ],
        )?;
        Ok(clip)
    }

    pub fn save_clip_transcript(
        &self,
        clip_id: &str,
        transcript: &str,
        promote_aroll_if_speech: bool,
    ) -> Result<ClipRecord> {
        let mut clip = self.get_clip_by_id(clip_id)?;
        clip.transcript = transcript.trim().to_string();
        if promote_aroll_if_speech
            && clip.media_type == "video"
            && clip.status != "reject"
            && !clip.ai_role.eq_ignore_ascii_case("Dud")
            && !clip.ai_role.eq_ignore_ascii_case("Export")
            && clip.transcript.split_whitespace().count() >= 5
        {
            clip.ai_role = "A-Roll".to_string();
        }
        self.conn.execute(
            "UPDATE clips SET transcript = ?2, ai_role = ?3 WHERE id = ?1",
            params![clip.id, clip.transcript, clip.ai_role],
        )?;
        Ok(clip)
    }

    pub fn save_clip_audio_features(
        &self,
        clip_id: &str,
        bpm: i32,
        waveform_peaks: &[u8],
    ) -> Result<ClipRecord> {
        let wf_json = serde_json::to_string(waveform_peaks).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE clips SET bpm = ?2, waveform_json = ?3 WHERE id = ?1",
            params![clip_id, bpm, wf_json],
        )?;
        self.get_clip_by_id(clip_id)
    }

    pub fn count_transcribed(&self) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clips WHERE media_type IN ('video', 'audio') AND TRIM(transcript) != ''",
            [],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn get_all_clips(&self) -> Result<Vec<ClipRecord>> {
        let sql = format!(
            "SELECT {} FROM clips ORDER BY shoot_date DESC, original_filename ASC",
            Self::SELECT_COLS
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::row_to_clip)?;
        Ok(rows.flatten().collect())
    }

    pub fn get_clips_by_project(&self, project_name: &str) -> Result<Vec<ClipRecord>> {
        let sql = format!(
            "SELECT {} FROM clips WHERE LOWER(TRIM(project_or_topic)) = LOWER(TRIM(?1)) ORDER BY shoot_date ASC, original_filename ASC",
            Self::SELECT_COLS
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![project_name], Self::row_to_clip)?;
        Ok(rows.flatten().collect())
    }

    // ── Local Editorial Learning Memory & Feedback Persistence ──

    pub fn list_editorial_memory(
        &self,
        project_scope: Option<&str>,
    ) -> Result<Vec<EditorialMemoryRule>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, scope, category, rule_text, source, weight, enabled, created_at
             FROM editorial_memory
             ORDER BY enabled DESC, CASE WHEN source = 'user' THEN 0 ELSE 1 END, weight DESC, created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(EditorialMemoryRule {
                id: row.get(0)?,
                scope: row.get(1)?,
                category: row.get(2)?,
                rule_text: row.get(3)?,
                source: row.get(4)?,
                weight: row.get::<_, f64>(5)? as f32,
                enabled: row.get::<_, i32>(6)? != 0,
                created_at: row.get(7)?,
            })
        })?;
        let target = project_scope.map(|s| s.trim().to_lowercase());
        Ok(rows
            .flatten()
            .filter(|r| match &target {
                Some(p) if !p.is_empty() => {
                    r.scope.eq_ignore_ascii_case("global") || r.scope.to_lowercase() == *p
                }
                _ => true,
            })
            .collect())
    }

    pub fn add_editorial_memory(
        &self,
        scope: &str,
        category: &str,
        rule_text: &str,
        source: &str,
        weight: f32,
    ) -> Result<EditorialMemoryRule> {
        let clean_scope = if scope.trim().is_empty() {
            "global".to_string()
        } else {
            scope.trim().to_string()
        };
        let clean_text = rule_text.trim().to_string();
        // Avoid duplicate identical rule in same scope (boost weight instead!)
        if let Ok(existing_id) = self.conn.query_row::<String, _, _>(
            "SELECT id FROM editorial_memory WHERE LOWER(scope) = LOWER(?1) AND LOWER(rule_text) = LOWER(?2) LIMIT 1",
            params![clean_scope, clean_text],
            |r| r.get(0),
        ) {
            self.conn.execute(
                "UPDATE editorial_memory SET weight = MIN(5.0, weight + 0.35), enabled = 1 WHERE id = ?1",
                params![existing_id],
            )?;
            let all = self.list_editorial_memory(None)?;
            if let Some(found) = all.into_iter().find(|r| r.id == existing_id) {
                return Ok(found);
            }
        }

        let rule = EditorialMemoryRule {
            id: Uuid::new_v4().to_string(),
            scope: clean_scope,
            category: category.trim().to_string(),
            rule_text: clean_text,
            source: source.trim().to_string(),
            weight,
            enabled: true,
            created_at: Utc::now().to_rfc3339(),
        };
        self.conn.execute(
            "INSERT INTO editorial_memory (id, scope, category, rule_text, source, weight, enabled, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
            params![
                rule.id,
                rule.scope,
                rule.category,
                rule.rule_text,
                rule.source,
                rule.weight as f64,
                rule.created_at
            ],
        )?;
        Ok(rule)
    }

    pub fn toggle_editorial_memory(&self, id: &str, enabled: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE editorial_memory SET enabled = ?2 WHERE id = ?1",
            params![id, enabled as i32],
        )?;
        Ok(())
    }

    pub fn delete_editorial_memory(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM editorial_memory WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn record_clip_feedback(
        &self,
        clip_id: &str,
        project_name: &str,
        edit_style: &str,
        signal: &str,
        note: &str,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO clip_feedback (clip_id, project_name, edit_style, signal, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![clip_id, project_name, edit_style, signal, note, now],
        )?;
        Ok(())
    }

    pub fn get_feedback_scores(&self) -> Result<HashMap<String, f32>> {
        let mut stmt = self.conn.prepare("SELECT clip_id, signal FROM clip_feedback")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut map: HashMap<String, f32> = HashMap::new();
        for (clip_id, signal) in rows.flatten() {
            let delta = match signal.as_str() {
                "approve" => 1.0_f32,
                "exported" => 0.7_f32,
                "reject" => -1.2_f32,
                _ => 0.0,
            };
            *map.entry(clip_id).or_default() += delta;
        }
        Ok(map)
    }

    pub fn relink_drive_prefix(&self, old_prefix: &str, new_prefix: &str) -> Result<usize> {
        let old_norm = old_prefix.trim().trim_end_matches(&['\\', '/'][..]);
        let new_norm = new_prefix.trim().trim_end_matches(&['\\', '/'][..]);
        if old_norm.is_empty()
            || new_norm.is_empty()
            || old_norm.eq_ignore_ascii_case(new_norm)
        {
            return Ok(0);
        }
        let old_lower = old_norm.to_lowercase();
        let all = self.get_all_clips()?;
        let mut updated = 0usize;
        for clip in all {
            let cur_lower = clip.current_path.to_lowercase();
            if cur_lower.starts_with(&old_lower) {
                let suffix = &clip.current_path[old_norm.len()..];
                if suffix.is_empty() || suffix.starts_with('\\') || suffix.starts_with('/') {
                    let next_cur = format!("{}{}", new_norm, suffix);
                    let next_orig = if clip.original_path.to_lowercase().starts_with(&old_lower) {
                        format!("{}{}", new_norm, &clip.original_path[old_norm.len()..])
                    } else {
                        clip.original_path.clone()
                    };
                    if self
                        .conn
                        .execute(
                            "UPDATE clips SET current_path = ?2, original_path = ?3 WHERE id = ?1",
                            params![clip.id, next_cur, next_orig],
                        )
                        .is_ok()
                    {
                        updated += 1;
                    }
                }
            }
        }
        Ok(updated)
    }

    pub fn clear_all_filmstrips(&self) -> Result<()> {
        self.conn
            .execute("UPDATE clips SET filmstrip_path = NULL WHERE media_type = 'video'", [])?;
        Ok(())
    }

    pub fn get_distinct_projects(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT project_or_topic FROM clips WHERE TRIM(project_or_topic) != '' ORDER BY project_or_topic ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.flatten().collect())
    }

    pub fn count_project_video_days(&self, bucket: &str, project_or_topic: &str) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT SUBSTR(shoot_date, 1, 10))
             FROM clips
             WHERE media_type = 'video'
               AND bucket = ?1
               AND LOWER(TRIM(project_or_topic)) = LOWER(TRIM(?2))
               AND LENGTH(shoot_date) >= 10
               AND status != 'reject'
               AND LOWER(ai_role) != 'dud'
               AND LOWER(ai_role) != 'export'",
            params![bucket, project_or_topic],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn update_filmstrip_path(&self, clip_id: &str, filmstrip_path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE clips SET filmstrip_path = ?2 WHERE id = ?1",
            params![clip_id, filmstrip_path],
        )?;
        Ok(())
    }

    pub fn mark_clip_moved(&self, clip_id: &str, new_path: &str, organized_at: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE clips SET current_path = ?2, organized = 1, organized_at = ?3 WHERE id = ?1",
            params![clip_id, new_path, organized_at],
        )?;
        Ok(())
    }

    pub fn revert_clip_moved(&self, clip_id: &str, old_path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE clips SET current_path = ?2, organized = 0, organized_at = NULL WHERE id = ?1",
            params![clip_id, old_path],
        )?;
        Ok(())
    }

    pub fn record_move_batch(
        &self,
        batch_id: &str,
        created_at: &str,
        entries: &[(String, String, String)],
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO move_batches (id, created_at, moved_count, undone) VALUES (?1, ?2, ?3, 0)",
            params![batch_id, created_at, entries.len() as i64],
        )?;
        for (clip_id, from_path, to_path) in entries {
            self.conn.execute(
                "INSERT INTO move_entries (batch_id, clip_id, from_path, to_path) VALUES (?1, ?2, ?3, ?4)",
                params![batch_id, clip_id, from_path, to_path],
            )?;
        }
        Ok(())
    }

    pub fn get_last_active_batch(&self) -> Result<Option<MoveBatchSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.created_at, b.moved_count, b.undone,
                    COALESCE((SELECT to_path FROM move_entries WHERE batch_id = b.id LIMIT 1), '')
             FROM move_batches b
             WHERE b.undone = 0
             ORDER BY b.created_at DESC
             LIMIT 1",
        )?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            Ok(Some(MoveBatchSummary {
                id: row.get(0)?,
                created_at: row.get(1)?,
                moved_count: row.get::<_, i64>(2)? as usize,
                undone: row.get::<_, i32>(3)? != 0,
                sample_target: row.get(4)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn list_move_batches(&self, limit: usize) -> Result<Vec<MoveBatchSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.created_at, b.moved_count, b.undone,
                    COALESCE((SELECT to_path FROM move_entries WHERE batch_id = b.id LIMIT 1), '')
             FROM move_batches b
             ORDER BY b.created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(MoveBatchSummary {
                id: row.get(0)?,
                created_at: row.get(1)?,
                moved_count: row.get::<_, i64>(2)? as usize,
                undone: row.get::<_, i32>(3)? != 0,
                sample_target: row.get(4)?,
            })
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn get_batch_by_id(&self, batch_id: &str) -> Result<Option<MoveBatchSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.created_at, b.moved_count, b.undone,
                    COALESCE((SELECT to_path FROM move_entries WHERE batch_id = b.id LIMIT 1), '')
             FROM move_batches b
             WHERE b.id = ?1",
        )?;
        let mut rows = stmt.query(params![batch_id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(MoveBatchSummary {
                id: row.get(0)?,
                created_at: row.get(1)?,
                moved_count: row.get::<_, i64>(2)? as usize,
                undone: row.get::<_, i32>(3)? != 0,
                sample_target: row.get(4)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn get_batch_entries(&self, batch_id: &str) -> Result<Vec<(String, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT clip_id, from_path, to_path FROM move_entries WHERE batch_id = ?1 ORDER BY id DESC",
        )?;
        let rows = stmt.query_map(params![batch_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn mark_batch_undone(&self, batch_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE move_batches SET undone = 1 WHERE id = ?1",
            params![batch_id],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_clip_ai_analysis(
        &self,
        clip_id: &str,
        ai_tags: &[String],
        ai_summary: &str,
        ai_role: &str,
        embedding: &[f32],
        modality: &str,
        updated_at: &str,
    ) -> Result<ClipRecord> {
        let ai_tags_json = serde_json::to_string(ai_tags).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE clips
             SET ai_tags_json = ?2, ai_summary = ?3, ai_role = ?4, ai_analyzed = 1
             WHERE id = ?1",
            params![clip_id, ai_tags_json, ai_summary, ai_role],
        )?;

        let mut bytes = Vec::with_capacity(embedding.len() * 4);
        for &v in embedding {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.conn.execute(
            "INSERT INTO clip_embeddings (clip_id, embedding, updated_at, modality) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(clip_id) DO UPDATE SET embedding = excluded.embedding, updated_at = excluded.updated_at, modality = excluded.modality",
            params![clip_id, bytes, updated_at, modality],
        )?;

        self.get_clip_by_id(clip_id)
    }

    pub fn get_embeddings_by_modality(&self, modality: &str) -> Result<Vec<(String, Vec<f32>)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT clip_id, embedding FROM clip_embeddings WHERE modality = ?1")?;
        let rows = stmt.query_map(params![modality], |row| {
            let clip_id: String = row.get(0)?;
            let blob: Vec<u8> = row.get(1)?;
            let mut vec = Vec::with_capacity(blob.len() / 4);
            for chunk in blob.as_chunks::<4>().0 {
                vec.push(f32::from_le_bytes(*chunk));
            }
            Ok((clip_id, vec))
        })?;
        Ok(rows.flatten().collect())
    }

    pub fn count_ai_stats(&self) -> Result<(usize, usize, usize, usize)> {
        let total_video: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clips WHERE media_type = 'video'",
            [],
            |r| r.get(0),
        )?;
        let analyzed_video: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clips WHERE media_type = 'video' AND ai_analyzed = 1",
            [],
            |r| r.get(0),
        )?;
        let total_audio: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clips WHERE media_type = 'audio'",
            [],
            |r| r.get(0),
        )?;
        let analyzed_audio: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clips WHERE media_type = 'audio' AND ai_analyzed = 1",
            [],
            |r| r.get(0),
        )?;
        Ok((
            analyzed_video as usize,
            total_video as usize,
            analyzed_audio as usize,
            total_audio as usize,
        ))
    }

    pub fn count_mismatched_embeddings(&self, expected_dim: usize) -> Result<usize> {
        if expected_dim == 0 {
            return Ok(0);
        }
        let expected_bytes = (expected_dim * 4) as i64;
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM clip_embeddings WHERE modality = 'vision' AND LENGTH(embedding) != ?1",
            params![expected_bytes],
            |r| r.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn reset_mismatched_ai(&self, expected_dim: usize) -> Result<usize> {
        let expected_bytes = (expected_dim * 4) as i64;
        let affected = self.conn.execute(
            "UPDATE clips SET ai_analyzed = 0 WHERE id IN (SELECT clip_id FROM clip_embeddings WHERE modality = 'vision' AND LENGTH(embedding) != ?1)",
            params![expected_bytes],
        )?;
        self.conn.execute(
            "DELETE FROM clip_embeddings WHERE modality = 'vision' AND LENGTH(embedding) != ?1",
            params![expected_bytes],
        )?;
        Ok(affected)
    }

    pub fn query_clips(&self, q: &LibraryQuery) -> Result<Vec<ClipRecord>> {
        let sql = format!(
            "SELECT {} FROM clips ORDER BY shoot_date DESC, original_filename ASC",
            Self::SELECT_COLS
        );
        let mut stmt = self.conn.prepare(&sql)?;

        let all: Vec<ClipRecord> = stmt
            .query_map([], Self::row_to_clip)?
            .flatten()
            .collect();

        let search_lower = q
            .search
            .as_ref()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty());

        let filtered = all
            .into_iter()
            .filter(|c| {
                if let Some(true) = q.only_organized {
                    if !c.organized {
                        return false;
                    }
                }
                if let Some(mt) = &q.media_type {
                    if !mt.is_empty() && mt != "all" {
                        let matches_mt = match mt.as_str() {
                            "other" => !matches!(c.media_type.as_str(), "video" | "audio"),
                            _ => &c.media_type == mt,
                        };
                        if !matches_mt {
                            return false;
                        }
                    }
                }
                if let Some(bucket) = &q.bucket {
                    if !bucket.is_empty() && bucket != "all" && &c.bucket != bucket {
                        return false;
                    }
                }
                if let Some(ori) = &q.orientation {
                    if !ori.is_empty() && ori != "all" && &c.orientation != ori {
                        return false;
                    }
                }
                if let Some(fps_b) = &q.fps_bucket {
                    if !fps_b.is_empty() && fps_b != "all" {
                        let matches_fps = match fps_b.as_str() {
                            "24" => c.fps > 0.0 && c.fps < 27.0,
                            "30" => c.fps >= 27.0 && c.fps < 45.0,
                            "60+" => c.fps >= 45.0,
                            _ => true,
                        };
                        if !matches_fps {
                            return false;
                        }
                    }
                }
                if let Some(bpm_b) = &q.bpm_bucket {
                    if !bpm_b.is_empty() && bpm_b != "all" {
                        let matches_bpm = match bpm_b.as_str() {
                            "slow" => c.bpm > 0 && c.bpm < 95,
                            "mid" => c.bpm >= 95 && c.bpm <= 120,
                            "upbeat" => c.bpm > 120,
                            _ => true,
                        };
                        if !matches_bpm {
                            return false;
                        }
                    }
                }
                if let Some(min_r) = q.min_rating {
                    if min_r > 0 && c.rating < min_r {
                        return false;
                    }
                }
                if let Some(role) = &q.role {
                    if !role.is_empty() && role != "all" {
                        let matches_role = match role.as_str() {
                            "A-Roll" => c.ai_role.eq_ignore_ascii_case("A-Roll"),
                            "B-Roll" => c.ai_role.eq_ignore_ascii_case("B-Roll"),
                            "SFX" => c.ai_role.eq_ignore_ascii_case("SFX"),
                            "Music" => c.ai_role.eq_ignore_ascii_case("Music"),
                            "Dialogue_VO" => c.ai_role.eq_ignore_ascii_case("Dialogue_VO"),
                            "Dud" => c.ai_role.eq_ignore_ascii_case("Dud") || c.status == "reject",
                            "Unclassified" => c.ai_role.is_empty() && c.status != "reject",
                            _ => true,
                        };
                        if !matches_role {
                            return false;
                        }
                    }
                }
                if !q.semantic.unwrap_or(false) {
                    if let Some(term) = &search_lower {
                        let haystack = format!(
                            "{} {} {} {} {} {} {} {} {} {} {} {}",
                            c.original_filename,
                            c.media_type,
                            c.project_or_topic,
                            c.social_format,
                            c.tags.join(" "),
                            c.ai_tags.join(" "),
                            c.ai_role,
                            c.ai_summary,
                            c.artist_or_album,
                            c.transcript,
                            c.shoot_date,
                            c.current_path
                        )
                        .to_lowercase();
                        if !haystack.contains(term) {
                            return false;
                        }
                    }
                }
                true
            })
            .collect::<Vec<_>>();

        // Fast offline drive check (caches mounted root availability so external drives show Offline cleanly)
        let mut root_cache: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        let mut enriched = filtered;
        for c in &mut enriched {
            let p = Path::new(&c.current_path);
            let root_key = if c.current_path.len() >= 3 && c.current_path.as_bytes()[1] == b':' {
                c.current_path[..3].to_uppercase()
            } else {
                String::new()
            };
            let root_mounted = if root_key.is_empty() {
                true
            } else {
                *root_cache
                    .entry(root_key.clone())
                    .or_insert_with(|| Path::new(&root_key).exists())
            };
            c.is_offline = !root_mounted || !p.exists();
        }

        Ok(enriched)
    }

    fn row_to_clip(row: &rusqlite::Row<'_>) -> Result<ClipRecord> {
        let tags_json: String = row.get(8)?;
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let ai_tags_json: String = row.get(28)?;
        let ai_tags: Vec<String> = serde_json::from_str(&ai_tags_json).unwrap_or_default();
        let bpm: i32 = row.get(33).unwrap_or(0);
        let waveform_json: String = row.get(34).unwrap_or_else(|_| "[]".to_string());
        let waveform_peaks: Vec<u8> = serde_json::from_str(&waveform_json).unwrap_or_default();
        Ok(ClipRecord {
            id: row.get(0)?,
            original_filename: row.get(1)?,
            current_path: row.get(2)?,
            original_path: row.get(3)?,
            media_type: row.get(4)?,
            bucket: row.get(5)?,
            project_or_topic: row.get(6)?,
            social_format: row.get(7)?,
            tags,
            rating: row.get(9)?,
            status: row.get(10)?,
            width: row.get(11)?,
            height: row.get(12)?,
            fps: row.get(13)?,
            duration_sec: row.get(14)?,
            orientation: row.get(15)?,
            codec: row.get(16)?,
            pix_fmt: row.get(17)?,
            is_ten_bit: row.get::<_, i32>(18)? != 0,
            audio_channels: row.get(19)?,
            sample_rate: row.get(20)?,
            artist_or_album: row.get(21)?,
            shoot_date: row.get(22)?,
            file_size: row.get(23)?,
            filmstrip_path: row.get(24)?,
            organized: row.get::<_, i32>(25)? != 0,
            created_at: row.get(26)?,
            organized_at: row.get(27)?,
            ai_tags,
            ai_summary: row.get(29)?,
            ai_role: row.get(30)?,
            transcript: row.get(31)?,
            ai_analyzed: row.get::<_, i32>(32)? != 0,
            similarity_score: None,
            bpm,
            waveform_peaks,
            is_offline: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_clip(name: &str) -> ClipRecord {
        ClipRecord {
            id: Uuid::new_v4().to_string(),
            original_filename: name.to_string(),
            current_path: format!("C:\\Media\\{}", name),
            original_path: format!("C:\\Media\\{}", name),
            media_type: "video".to_string(),
            bucket: "inbox".to_string(),
            project_or_topic: String::new(),
            social_format: "YouTube".to_string(),
            tags: Vec::new(),
            rating: 0,
            status: "unreviewed".to_string(),
            width: 3840,
            height: 2160,
            fps: 24.0,
            duration_sec: 10.0,
            orientation: "horizontal".to_string(),
            codec: "hevc".to_string(),
            pix_fmt: "yuv422p10le".to_string(),
            is_ten_bit: true,
            audio_channels: 2,
            sample_rate: 48000,
            artist_or_album: String::new(),
            shoot_date: "2026-12-29".to_string(),
            file_size: 1024,
            filmstrip_path: None,
            organized: false,
            created_at: Utc::now().to_rfc3339(),
            organized_at: None,
            ai_tags: Vec::new(),
            ai_summary: String::new(),
            ai_role: String::new(),
            transcript: String::new(),
            ai_analyzed: false,
            similarity_score: None,
            bpm: 0,
            waveform_peaks: Vec::new(),
            is_offline: false,
        }
    }

    #[test]
    fn batch_transactions_and_visual_notes_cache_persist_cleanly() {
        let base = std::env::temp_dir().join(format!("fo_db_tx_{}", Uuid::new_v4()));
        let db = Database::open(&base.join("test.db")).unwrap();

        let batch = vec![test_clip("A001.MP4"), test_clip("A002.MP4"), test_clip("A003.MP4")];
        let saved = db.upsert_scanned_clips_batch(&batch).unwrap();
        assert_eq!(saved.len(), 3);

        let ids: Vec<String> = saved.iter().map(|c| c.id.clone()).collect();
        let patch = ClipMetaPatch {
            bucket: Some("client".to_string()),
            project_or_topic: Some("Acme".to_string()),
            rating: Some(4),
            ..Default::default()
        };
        let updated = db.bulk_update_clips_batch(&ids, &patch).unwrap();
        assert_eq!(updated.len(), 3);
        assert!(updated.iter().all(|c| c.project_or_topic == "Acme" && c.rating == 4));

        db.save_visual_note(&ids[0], "gemma3:4b", "Warm golden hour tracking shot; best trim 1.5s-4.0s.")
            .unwrap();
        let notes = db.get_visual_notes().unwrap();
        assert!(notes.get(&ids[0]).unwrap().contains("golden hour"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
