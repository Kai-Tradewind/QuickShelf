use crate::models::{ClipRecord, ResolveExportRequest, ResolveExportResult, ResolveRoughCutItem};
use crate::organizer::is_dud_or_reject;
use std::collections::HashMap;
use std::path::Path;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Converts a Windows (or Unix) file path into a DaVinci Resolve–compatible `file://localhost/...` URI.
pub fn path_to_resolve_uri(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let stripped = normalized.trim_start_matches('/');
    let mut encoded = String::with_capacity(stripped.len() + 24);
    encoded.push_str("file://localhost/");
    for byte in stripped.bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'~'
            | b'/'
            | b':' => encoded.push(byte as char),
            _ => {
                encoded.push_str(&format!("%{:02X}", byte));
            }
        }
    }
    encoded
}

/// Maps common cinema/broadcast FPS values to exact FCPXML rational frameDuration `(num, den)`.
pub fn fps_to_frame_duration(fps: f64) -> (i64, i64) {
    if (fps - 23.976).abs() < 0.05 {
        (1001, 24000)
    } else if (fps - 24.0).abs() < 0.1 {
        (100, 2400)
    } else if (fps - 25.0).abs() < 0.1 {
        (100, 2500)
    } else if (fps - 29.97).abs() < 0.05 {
        (1001, 30000)
    } else if (fps - 30.0).abs() < 0.1 {
        (100, 3000)
    } else if (fps - 50.0).abs() < 0.1 {
        (100, 5000)
    } else if (fps - 59.94).abs() < 0.1 {
        (1001, 60000)
    } else if (fps - 60.0).abs() < 0.1 {
        (100, 6000)
    } else {
        (1001, 24000)
    }
}

fn sec_to_frames(sec: f64, frame_num: i64, frame_den: i64) -> i64 {
    let exact_fps = (frame_den as f64) / (frame_num as f64);
    ((sec.max(0.5) * exact_fps).round() as i64).max(1)
}

fn format_rational(frames: i64, frame_num: i64, frame_den: i64) -> String {
    format!("{}/{}s", frames * frame_num, frame_den)
}

/// Generates a DaVinci Resolve–compatible FCPXML v1.10 timeline linking directly
/// to original media files on disk, grouped cleanly by A-Roll / B-Roll with markers & audio lanes.
pub fn export_fcpxml(
    clips: &[ClipRecord],
    req: &ResolveExportRequest,
) -> Result<ResolveExportResult, String> {
    if req.output_path.trim().is_empty() {
        return Err("Please choose an output .fcpxml file path.".to_string());
    }

    let (tl_num, tl_den) = fps_to_frame_duration(if req.timeline_fps > 0.0 {
        req.timeline_fps
    } else {
        23.976
    });

    let mut video_clips: Vec<&ClipRecord> = Vec::new();
    let mut audio_clips: Vec<&ClipRecord> = Vec::new();
    let mut skipped_count = 0usize;

    let mut rough_by_id: HashMap<&str, &ResolveRoughCutItem> = HashMap::new();
    for item in &req.rough_cut_items {
        rough_by_id.insert(item.clip_id.as_str(), item);
    }

    for clip in clips {
        if !req.include_duds && is_dud_or_reject(clip) {
            skipped_count += 1;
            continue;
        }
        if req.selects_min_rating > 0 && clip.media_type == "video" && clip.rating < req.selects_min_rating {
            skipped_count += 1;
            continue;
        }
        match clip.media_type.as_str() {
            "video" => video_clips.push(clip),
            "audio" => audio_clips.push(clip),
            _ => skipped_count += 1,
        }
    }

    if video_clips.is_empty() && audio_clips.is_empty() {
        return Err("No eligible video or audio clips to export to DaVinci Resolve.".to_string());
    }

    // Only sort by role if we are NOT exporting a curated Agent Rough Cut sequence
    if req.group_by_role && req.rough_cut_items.is_empty() {
        video_clips.sort_by(|a, b| {
            let rank = |c: &ClipRecord| match c.ai_role.as_str() {
                "A-Roll" => 0,
                "B-Roll" => 1,
                "" => 2,
                "Export" => 3,
                _ => 4,
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| b.rating.cmp(&a.rating))
                .then_with(|| a.original_filename.cmp(&b.original_filename))
        });
    }

    // Timeline resolution: inherit from first video clip (defaults to 3840x2160 4K)
    let (tl_w, tl_h) = video_clips
        .first()
        .filter(|c| c.width > 0 && c.height > 0)
        .map(|c| (c.width, c.height))
        .unwrap_or((3840, 2160));

    let mut resources_xml = String::new();
    resources_xml.push_str(&format!(
        "        <format id=\"r1\" name=\"FFVideoFormat{}x{}p{}\" frameDuration=\"{}/{}s\" width=\"{}\" height=\"{}\"/>\n",
        tl_w,
        tl_h,
        req.timeline_fps.round() as i32,
        tl_num,
        tl_den,
        tl_w,
        tl_h
    ));

    let mut spine_xml = String::new();
    let mut next_res_id = 2usize;
    let mut current_offset_frames: i64 = 0;
    let mut total_duration_sec = 0.0_f64;

    // 1. Place video clips on primary storyline (spine) — supporting real trimmed In/Out ranges with full media handles!
    for clip in &video_clips {
        let res_id = format!("r{}", next_res_id);
        next_res_id += 1;

        let full_dur_sec = if clip.duration_sec > 0.1 {
            clip.duration_sec
        } else {
            5.0
        };
        let full_frames = sec_to_frames(full_dur_sec, tl_num, tl_den);
        let full_dur_rat = format_rational(full_frames, tl_num, tl_den);
        let uri = xml_escape(&path_to_resolve_uri(&clip.current_path));
        let name = xml_escape(&clip.original_filename);

        // Always declare FULL source asset duration so DaVinci Resolve retains complete slip/trim handles
        resources_xml.push_str(&format!(
            "        <asset id=\"{res_id}\" name=\"{name}\" start=\"0/1s\" duration=\"{full_dur_rat}\" hasVideo=\"1\" format=\"r1\" hasAudio=\"1\" audioSources=\"1\" audioChannels=\"2\" audioRate=\"48000\">\n            <media-rep kind=\"original-media\" src=\"{uri}\"/>\n        </asset>\n"
        ));

        let rough_item = rough_by_id.get(clip.id.as_str()).copied();
        let (start_frames, cut_frames, cut_sec, speed_pct, extra_note) = if let Some(ri) = rough_item
        {
            let in_s = ri.in_sec.clamp(0.0, (full_dur_sec - 0.5).max(0.0));
            let out_s = ri.out_sec.clamp((in_s + 0.5).min(full_dur_sec), full_dur_sec);
            let src_len = (out_s - in_s).max(0.5);
            let speed = ri.speed_percent.clamp(25, 200);
            let tl_len = src_len / ((speed as f64) / 100.0);
            let s_fr = ((in_s * (tl_den as f64) / (tl_num as f64)).round() as i64).max(0);
            let c_fr = sec_to_frames(tl_len, tl_num, tl_den);
            let mut note_parts = Vec::new();
            if !ri.beat_title.trim().is_empty() {
                note_parts.push(ri.beat_title.trim().to_string());
            }
            if speed != 100 {
                note_parts.push(format!("{}% Speed Conform", speed));
            }
            if !ri.note.trim().is_empty() {
                note_parts.push(ri.note.trim().to_string());
            }
            (s_fr, c_fr, tl_len, speed, note_parts.join(" · "))
        } else {
            (0, full_frames, full_dur_sec, 100, String::new())
        };

        let start_rat = format_rational(start_frames, tl_num, tl_den);
        let dur_rat = format_rational(cut_frames, tl_num, tl_den);
        let offset_rat = format_rational(current_offset_frames, tl_num, tl_den);

        let mut tags: Vec<String> = Vec::new();
        if !clip.ai_role.is_empty() {
            tags.push(clip.ai_role.clone());
        }
        for t in &clip.tags {
            if !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                tags.push(t.clone());
            }
        }
        for t in &clip.ai_tags {
            if !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                tags.push(t.clone());
            }
        }
        if clip.rating > 0 {
            tags.push(format!("{}★", clip.rating));
        }

        spine_xml.push_str(&format!(
            "                        <asset-clip ref=\"{res_id}\" offset=\"{offset_rat}\" name=\"{name}\" start=\"{start_rat}\" duration=\"{dur_rat}\" format=\"r1\">\n"
        ));
        if speed_pct != 100 {
            let src_in_rat = start_rat.clone();
            let src_end_frames = start_frames
                + sec_to_frames(
                    cut_sec * ((speed_pct as f64) / 100.0),
                    tl_num,
                    tl_den,
                );
            let src_end_rat = format_rational(src_end_frames, tl_num, tl_den);
            spine_xml.push_str(&format!(
                "                            <timeMap>\n                                <timept time=\"0/1s\" value=\"{src_in_rat}\" interp=\"linear\"/>\n                                <timept time=\"{dur_rat}\" value=\"{src_end_rat}\" interp=\"linear\"/>\n                            </timeMap>\n"
            ));
        }
        if !tags.is_empty() || !extra_note.is_empty() {
            let kw_combined = if extra_note.is_empty() {
                tags.join(", ")
            } else if tags.is_empty() {
                extra_note.clone()
            } else {
                format!("{} | {}", extra_note, tags.join(", "))
            };
            let kw = xml_escape(&kw_combined);
            spine_xml.push_str(&format!(
                "                            <keyword start=\"{start_rat}\" duration=\"{dur_rat}\" value=\"{kw}\"/>\n"
            ));
            spine_xml.push_str(&format!(
                "                            <marker start=\"{start_rat}\" duration=\"{}/{}s\" value=\"{kw}\"/>\n",
                tl_num, tl_den
            ));
        }
        spine_xml.push_str("                        </asset-clip>\n");

        current_offset_frames += cut_frames;
        total_duration_sec += cut_sec;
    }

    // 2. Place audio clips (if video exists, attach cleanly in sequence after a gap or on lane -1; if audio-only, place directly on spine)
    let mut audio_offset_frames: i64 = 0;
    for clip in &audio_clips {
        let res_id = format!("r{}", next_res_id);
        next_res_id += 1;

        let dur_sec = if clip.duration_sec > 0.1 {
            clip.duration_sec
        } else {
            5.0
        };
        let frames = sec_to_frames(dur_sec, tl_num, tl_den);
        let dur_rat = format_rational(frames, tl_num, tl_den);
        let uri = xml_escape(&path_to_resolve_uri(&clip.current_path));
        let name = xml_escape(&clip.original_filename);
        let channels = if clip.audio_channels > 0 {
            clip.audio_channels
        } else {
            2
        };
        let rate = if clip.sample_rate > 0 {
            clip.sample_rate
        } else {
            48000
        };

        resources_xml.push_str(&format!(
            "        <asset id=\"{res_id}\" name=\"{name}\" start=\"0/1s\" duration=\"{dur_rat}\" hasAudio=\"1\" audioSources=\"1\" audioChannels=\"{channels}\" audioRate=\"{rate}\">\n            <media-rep kind=\"original-media\" src=\"{uri}\"/>\n        </asset>\n"
        ));

        let offset_rat = if video_clips.is_empty() {
            let r = format_rational(current_offset_frames, tl_num, tl_den);
            current_offset_frames += frames;
            total_duration_sec += dur_sec;
            r
        } else {
            let r = format_rational(audio_offset_frames, tl_num, tl_den);
            audio_offset_frames += frames;
            r
        };

        let lane_attr = if video_clips.is_empty() {
            String::new()
        } else {
            let lane = if clip.ai_role.eq_ignore_ascii_case("SFX") {
                "-2"
            } else {
                "-1"
            };
            format!(" lane=\"{}\"", lane)
        };

        let role_lower = if clip.ai_role.is_empty() {
            "music".to_string()
        } else {
            clip.ai_role.to_lowercase()
        };
        spine_xml.push_str(&format!(
            "                        <asset-clip ref=\"{res_id}\"{lane_attr} offset=\"{offset_rat}\" name=\"{name}\" start=\"0/1s\" duration=\"{dur_rat}\" audioRole=\"{}\"/>\n",
            xml_escape(&role_lower)
        ));
    }

    let seq_frames = current_offset_frames.max(audio_offset_frames).max(1);
    let seq_dur_rat = format_rational(seq_frames, tl_num, tl_den);
    let timeline_name = xml_escape(if req.timeline_name.trim().is_empty() {
        "Selects_Timeline"
    } else {
        req.timeline_name.trim()
    });

    // Optional Creative Studio beat chapter markers attached to the timeline spine
    let mut chapter_xml = String::new();
    for marker in &req.chapter_markers {
        let m_frames = sec_to_frames(marker.offset_sec.max(0.0), tl_num, tl_den);
        let m_start = format_rational(m_frames, tl_num, tl_den);
        let m_dur = format!("{}/{}s", tl_num, tl_den);
        let val = xml_escape(&marker.title);
        let note = xml_escape(&marker.note);
        chapter_xml.push_str(&format!(
            "                        <chapter-marker start=\"{m_start}\" duration=\"{m_dur}\" value=\"{val}\" note=\"{note}\"/>\n"
        ));
    }

    // Optional Selects Bin smart-collection event references so Resolve imports clips into an organized bin too
    let mut bin_clips_xml = String::new();
    if req.export_mode == "selects_bin" {
        let mut r_idx = 2usize;
        for clip in &video_clips {
            let res_id = format!("r{}", r_idx);
            r_idx += 1;
            let dur_sec = if clip.duration_sec > 0.1 { clip.duration_sec } else { 5.0 };
            let frames = sec_to_frames(dur_sec, tl_num, tl_den);
            let dur_rat = format_rational(frames, tl_num, tl_den);
            let name = xml_escape(&clip.original_filename);
            let kw_val = xml_escape(if clip.rating >= 4 {
                "Hero Selects"
            } else if !clip.ai_role.is_empty() {
                &clip.ai_role
            } else {
                "Selects"
            });
            bin_clips_xml.push_str(&format!(
                "            <asset-clip ref=\"{res_id}\" name=\"{name}\" start=\"0/1s\" duration=\"{dur_rat}\" format=\"r1\">\n                <keyword start=\"0/1s\" duration=\"{dur_rat}\" value=\"{kw_val}\"/>\n            </asset-clip>\n"
            ));
        }
    }

    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE fcpxml>
<fcpxml version="1.10">
    <resources>
{resources_xml}    </resources>
    <library>
        <event name="{timeline_name}">
{bin_clips_xml}            <project name="{timeline_name}">
                <sequence format="r1" duration="{seq_dur_rat}" tcStart="0/1s" tcFormat="NDF" audioLayout="stereo" audioRate="48k">
                    <spine>
{chapter_xml}{spine_xml}                    </spine>
                </sequence>
            </project>
        </event>
    </library>
</fcpxml>
"#
    );

    let out_path = Path::new(req.output_path.trim());
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_path, xml).map_err(|e| format!("Failed writing .fcpxml: {}", e))?;

    Ok(ResolveExportResult {
        output_path: out_path.to_string_lossy().to_string(),
        video_count: video_clips.len(),
        audio_count: audio_clips.len(),
        skipped_count,
        total_duration_sec: (total_duration_sec * 10.0).round() / 10.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn mock_clip(name: &str, media_type: &str, role: &str, dur: f64) -> ClipRecord {
        ClipRecord {
            id: Uuid::new_v4().to_string(),
            original_filename: name.to_string(),
            current_path: format!("D:\\Footage\\My Project\\{}", name),
            original_path: format!("D:\\Footage\\My Project\\{}", name),
            media_type: media_type.to_string(),
            bucket: "client".to_string(),
            project_or_topic: "Test".to_string(),
            social_format: "Reels".to_string(),
            tags: vec!["Hero".to_string()],
            rating: 5,
            status: if role == "Dud" { "reject" } else { "keep" }.to_string(),
            width: 3840,
            height: 2160,
            fps: 23.976,
            duration_sec: dur,
            orientation: "horizontal".to_string(),
            codec: "hevc".to_string(),
            pix_fmt: "yuv422p10le".to_string(),
            is_ten_bit: true,
            audio_channels: 2,
            sample_rate: 48000,
            artist_or_album: String::new(),
            shoot_date: "2026-12-28".to_string(),
            file_size: 1024,
            filmstrip_path: None,
            organized: true,
            created_at: "2026-12-28T00:00:00Z".to_string(),
            organized_at: None,
            ai_tags: vec!["Golden Hour".to_string()],
            ai_summary: String::new(),
            ai_role: role.to_string(),
            transcript: String::new(),
            ai_analyzed: true,
            similarity_score: None,
            bpm: 0,
            waveform_peaks: Vec::new(),
            is_offline: false,
        }
    }

    #[test]
    fn exports_valid_resolve_fcpxml_excluding_duds_with_encoded_uris() {
        let out_file = std::env::temp_dir().join(format!("resolve_test_{}.fcpxml", Uuid::new_v4()));
        let clips = vec![
            mock_clip("C0002.MP4", "video", "B-Roll", 6.0),
            mock_clip("C0001.MP4", "video", "A-Roll", 10.0),
            mock_clip("C0003.MP4", "video", "Dud", 3.0),
            mock_clip("whoosh.wav", "audio", "SFX", 1.5),
        ];

        let req = ResolveExportRequest {
            clip_ids: clips.iter().map(|c| c.id.clone()).collect(),
            timeline_name: "Client Selects".to_string(),
            output_path: out_file.to_string_lossy().to_string(),
            timeline_fps: 23.976,
            include_duds: false,
            group_by_role: true,
            selects_min_rating: 4,
            export_mode: "selects_bin".to_string(),
            chapter_markers: vec![crate::models::ResolveChapterMarker {
                title: "HOOK".to_string(),
                offset_sec: 0.0,
                note: "Fast opening visual".to_string(),
            }],
            rough_cut_items: Vec::new(),
        };

        let res = export_fcpxml(&clips, &req).unwrap();
        assert_eq!(res.video_count, 2);
        assert_eq!(res.audio_count, 1);
        assert_eq!(res.skipped_count, 1);

        let xml = std::fs::read_to_string(&out_file).unwrap();
        assert!(xml.contains("<fcpxml version=\"1.10\">"));
        assert!(xml.contains("file://localhost/D:/Footage/My%20Project/C0001.MP4"));
        assert!(!xml.contains("C0003.MP4"));
        // A-Roll (C0001.MP4) should be sorted before B-Roll (C0002.MP4)
        assert!(xml.find("C0001.MP4").unwrap() < xml.find("C0002.MP4").unwrap());
        assert!(xml.contains("Golden Hour"));
        assert!(xml.contains("lane=\"-2\""));
        assert!(xml.contains("<chapter-marker"));
        assert!(xml.contains("Hero Selects"));

        let _ = std::fs::remove_file(&out_file);
    }

    #[test]
    fn exports_trimmed_rough_cut_with_full_handles_and_timemap() {
        let out_file = std::env::temp_dir().join(format!("resolve_rough_{}.fcpxml", Uuid::new_v4()));
        let v1 = mock_clip("C0100.MP4", "video", "B-Roll", 12.0);
        let req = ResolveExportRequest {
            clip_ids: vec![v1.id.clone()],
            timeline_name: "Agent Rough Cut".to_string(),
            output_path: out_file.to_string_lossy().to_string(),
            timeline_fps: 23.976,
            include_duds: false,
            group_by_role: true,
            selects_min_rating: 0,
            export_mode: "timeline".to_string(),
            chapter_markers: Vec::new(),
            rough_cut_items: vec![ResolveRoughCutItem {
                clip_id: v1.id.clone(),
                in_sec: 2.0,
                out_sec: 4.0,
                speed_percent: 40,
                beat_title: "01 · Hook".to_string(),
                note: "Riser + cut".to_string(),
            }],
        };

        let res = export_fcpxml(&[v1], &req).unwrap();
        // 2s source at 40% speed = 5.0s timeline duration
        assert!((res.total_duration_sec - 5.0).abs() < 0.2);
        let xml = std::fs::read_to_string(&out_file).unwrap();
        assert!(xml.contains("<timeMap>"));
        assert!(xml.contains("40% Speed Conform"));
        assert!(!xml.contains("start=\"0/1s\" duration=\"120120/24000s\" format=\"r1\"")); // trimmed, not full 0-start

        let _ = std::fs::remove_file(&out_file);
    }
}
