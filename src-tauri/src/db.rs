use crate::models::{AppSettings, ClipMetaPatch, ClipRecord, LibraryQuery, MoveBatchSummary};
use rusqlite::{params, Connection, Result};
use std::path::{Path, PathBuf};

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
        ];

        for (k, v) in pairs {
            self.conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![k, v],
            )?;
        }
        Ok(())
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
        self.conn.execute(
            "INSERT INTO clips (
                id, original_filename, current_path, original_path, media_type, bucket, project_or_topic,
                social_format, tags_json, rating, status, width, height, fps, duration_sec,
                orientation, codec, pix_fmt, is_ten_bit, audio_channels, sample_rate, artist_or_album,
                shoot_date, file_size, filmstrip_path, organized, created_at, organized_at,
                ai_tags_json, ai_summary, ai_role, transcript, ai_analyzed
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, ?19, ?20, ?21, ?22,
                ?23, ?24, ?25, ?26, ?27, ?28,
                ?29, ?30, ?31, ?32, ?33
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
            ],
        )?;
        Ok(clip.clone())
    }

    const SELECT_COLS: &'static str =
        "id, original_filename, current_path, original_path, media_type, bucket, project_or_topic,
         social_format, tags_json, rating, status, width, height, fps, duration_sec,
         orientation, codec, pix_fmt, is_ten_bit, audio_channels, sample_rate, artist_or_album,
         shoot_date, file_size, filmstrip_path, organized, created_at, organized_at,
         ai_tags_json, ai_summary, ai_role, transcript, ai_analyzed";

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

        let tags_json = serde_json::to_string(&clip.tags).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE clips
             SET bucket = ?2, project_or_topic = ?3, social_format = ?4,
                 tags_json = ?5, rating = ?6, status = ?7, ai_role = ?8
             WHERE id = ?1",
            params![
                clip.id,
                clip.bucket,
                clip.project_or_topic,
                clip.social_format,
                tags_json,
                clip.rating,
                clip.status,
                clip.ai_role
            ],
        )?;
        Ok(clip)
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
            "SELECT id, created_at, moved_count, undone
             FROM move_batches
             WHERE undone = 0
             ORDER BY created_at DESC
             LIMIT 1",
        )?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            Ok(Some(MoveBatchSummary {
                id: row.get(0)?,
                created_at: row.get(1)?,
                moved_count: row.get::<_, i64>(2)? as usize,
                undone: row.get::<_, i32>(3)? != 0,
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
            for chunk in blob.chunks_exact(4) {
                vec.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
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
                            "{} {} {} {} {} {} {} {} {} {} {}",
                            c.original_filename,
                            c.media_type,
                            c.project_or_topic,
                            c.social_format,
                            c.tags.join(" "),
                            c.ai_tags.join(" "),
                            c.ai_role,
                            c.ai_summary,
                            c.artist_or_album,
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
            .collect();

        Ok(filtered)
    }

    fn row_to_clip(row: &rusqlite::Row<'_>) -> Result<ClipRecord> {
        let tags_json: String = row.get(8)?;
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let ai_tags_json: String = row.get(28)?;
        let ai_tags: Vec<String> = serde_json::from_str(&ai_tags_json).unwrap_or_default();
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
        })
    }
}
