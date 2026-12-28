import { useEffect, useRef, useState, type MouseEvent } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  Ban,
  FileCode2,
  FileText,
  FolderOpen,
  Image as ImageIcon,
  Loader2,
  Mic,
  Music,
  Palette,
  Pause,
  Play,
  Star,
  Volume2,
} from "lucide-react";
import type { ClipRecord } from "../types";

interface ClipCardProps {
  clip: ClipRecord;
  selected: boolean;
  onSelect: (e: MouseEvent, clip: ClipRecord) => void;
  onOpenLightbox?: (clip: ClipRecord) => void;
  onQuickToggleDud?: (clip: ClipRecord) => void;
  onReveal?: (path: string) => void;
  onRequestPreview?: (clipId: string) => void;
}

function formatDuration(sec: number): string {
  if (!sec || sec <= 0) return "0:00";
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}

function formatRes(w: number, h: number): string {
  const longEdge = Math.max(w, h);
  if (longEdge >= 7600) return "8K";
  if (longEdge >= 3800) return "4K";
  if (longEdge >= 1900) return "1080p";
  if (longEdge > 0) return `${w}×${h}`;
  return "";
}

function isRasterImage(filename: string): boolean {
  return /\.(png|jpe?g|webp|svg)$/i.test(filename);
}

function roleDotColor(role: string): string {
  if (role === "A-Roll" || role === "Dialogue_VO") return "bg-sky-400";
  if (role === "B-Roll" || role === "Music") return "bg-emerald-400";
  if (role === "SFX") return "bg-gold";
  if (role === "Dud") return "bg-crimson";
  return "bg-stone";
}

export function ClipCard({
  clip,
  selected,
  onSelect,
  onOpenLightbox,
  onQuickToggleDud,
  onReveal,
  onRequestPreview,
}: ClipCardProps) {
  const [frameIndex, setFrameIndex] = useState(0);
  const [hovering, setHovering] = useState(false);
  const [queued, setQueued] = useState(false);
  const [audioPlaying, setAudioPlaying] = useState(false);
  const cardRef = useRef<HTMLDivElement | null>(null);
  const audioRef = useRef<HTMLAudioElement | null>(null);

  useEffect(() => {
    if (clip.mediaType !== "video" || clip.filmstripPath || !onRequestPreview || !cardRef.current)
      return;
    const el = cardRef.current;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          setQueued(true);
          onRequestPreview(clip.id);
          observer.disconnect();
        }
      },
      { rootMargin: "200px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [clip.id, clip.mediaType, clip.filmstripPath, onRequestPreview]);

  const stripUrl = clip.filmstripPath ? convertFileSrc(clip.filmstripPath) : null;
  const directAssetUrl = convertFileSrc(clip.currentPath);
  const isDud = clip.status === "reject" || clip.aiRole === "Dud";
  const displayRole = isDud ? "Dud" : clip.aiRole;

  const handleMouseMove = (e: MouseEvent<HTMLDivElement>) => {
    if (clip.mediaType !== "video") return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(0.999, (e.clientX - rect.left) / rect.width));
    setFrameIndex(Math.floor(ratio * 4));
  };

  const toggleInlineAudio = (e: MouseEvent) => {
    e.stopPropagation();
    const el = audioRef.current;
    if (!el) return;
    if (audioPlaying) {
      el.pause();
      setAudioPlaying(false);
    } else {
      el.currentTime = 0;
      el.play()
        .then(() => setAudioPlaying(true))
        .catch(() => setAudioPlaying(false));
    }
  };

  const specsLine =
    clip.mediaType === "video"
      ? [
          formatRes(clip.width, clip.height),
          clip.fps > 0 ? `${Math.round(clip.fps)}p` : "",
          clip.orientation === "vertical" ? "9:16" : "16:9",
          clip.isTenBit ? "10-bit" : "",
        ]
          .filter(Boolean)
          .join(" · ")
      : clip.mediaType === "audio"
        ? [
            clip.bpm > 0 ? `${clip.bpm} BPM` : "",
            clip.codec ? clip.codec.toUpperCase() : "Audio",
            clip.audioChannels === 1 ? "Mono" : clip.audioChannels >= 2 ? "Stereo" : "",
            clip.sampleRate > 0 ? `${Math.round(clip.sampleRate / 1000)}kHz` : "",
          ]
            .filter(Boolean)
            .join(" · ")
        : clip.mediaType === "doc"
          ? "Brief / Doc"
          : clip.mediaType === "lut"
            ? "3D LUT"
            : clip.mediaType === "project"
              ? "Resolve Project"
              : "Graphic";

  return (
    <div
      ref={cardRef}
      onClick={(e) => onSelect(e, clip)}
      onDoubleClick={(e) => {
        e.stopPropagation();
        onOpenLightbox?.(clip);
      }}
      className={`group relative flex flex-col rounded-[3px] border transition-colors duration-150 cursor-pointer select-none overflow-hidden ${
        selected
          ? "border-bone/75 bg-raised"
          : "border-[rgba(239,238,232,0.10)] bg-surface hover:border-[rgba(239,238,232,0.24)] hover:bg-[#161619]"
      } ${isDud ? "opacity-55 hover:opacity-85" : ""}`}
    >
      {/* Subtle cinema selection tally bar */}
      {selected && <div className="absolute inset-x-0 top-0 z-20 h-[2px] bg-crimson" />}

      {/* Media Viewport — The Frame Is The Hero */}
      <div
        className="relative aspect-video w-full bg-obsidian overflow-hidden"
        onMouseEnter={() => setHovering(true)}
        onMouseLeave={() => {
          setHovering(false);
          setFrameIndex(0);
        }}
        onMouseMove={handleMouseMove}
      >
        {clip.mediaType === "video" ? (
          stripUrl ? (
            <div
              className="h-full w-full bg-no-repeat bg-cover"
              style={{
                backgroundImage: `url("${stripUrl}")`,
                backgroundSize: "400% 100%",
                backgroundPosition: `${(frameIndex / 3) * 100}% 0%`,
              }}
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center gap-1.5 bg-obsidian text-ash">
              <Loader2 className={`h-4 w-4 ${queued ? "animate-spin text-stone" : ""}`} />
              <span className="font-mono text-[10px]">{queued ? "Decoding Rec.709" : "Queued"}</span>
            </div>
          )
        ) : clip.mediaType === "audio" ? (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2.5 px-4 bg-[#0f0f11]">
            <audio
              ref={audioRef}
              src={directAssetUrl}
              preload="none"
              onEnded={() => setAudioPlaying(false)}
            />
            <button
              type="button"
              onClick={toggleInlineAudio}
              title={audioPlaying ? "Pause audio" : "Audition audio"}
              className={`flex h-9 w-9 items-center justify-center rounded-[3px] border transition-colors ${
                audioPlaying
                  ? "border-bone bg-bone text-obsidian"
                  : "border-[rgba(239,238,232,0.18)] bg-surface text-bone hover:border-bone/50"
              }`}
            >
              {audioPlaying ? (
                <Pause className="h-3.5 w-3.5 fill-current" />
              ) : clip.aiRole === "SFX" ? (
                <Volume2 className="h-3.5 w-3.5" />
              ) : (
                <Music className="h-3.5 w-3.5" />
              )}
            </button>
            {clip.waveformPeaks && clip.waveformPeaks.length > 0 ? (
              <div className="flex h-6 w-full max-w-[180px] items-end justify-center gap-[2px]">
                {clip.waveformPeaks
                  .filter((_, idx) => idx % 2 === 0)
                  .slice(0, 24)
                  .map((v, idx) => (
                    <span
                      key={idx}
                      className={`w-[2px] rounded-[1px] transition-colors ${
                        audioPlaying ? "bg-crimson" : "bg-stone/50"
                      }`}
                      style={{ height: `${Math.max(14, v)}%` }}
                    />
                  ))}
              </div>
            ) : clip.artistOrAlbum ? (
              <span className="max-w-[85%] truncate text-[11px] text-stone">
                {clip.artistOrAlbum}
              </span>
            ) : null}
          </div>
        ) : clip.mediaType === "graphic" && isRasterImage(clip.originalFilename) ? (
          <img
            src={directAssetUrl}
            alt={clip.originalFilename}
            loading="lazy"
            className="h-full w-full object-cover"
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-1.5 bg-[#0f0f11] text-ash">
            {clip.mediaType === "lut" ? (
              <Palette className="h-4 w-4 text-stone" />
            ) : clip.mediaType === "project" ? (
              <FileCode2 className="h-4 w-4 text-stone" />
            ) : clip.mediaType === "graphic" ? (
              <ImageIcon className="h-4 w-4 text-stone" />
            ) : (
              <FileText className="h-4 w-4 text-stone" />
            )}
            <span className="font-mono text-[10px] text-ash">{specsLine}</span>
          </div>
        )}

        {/* Quiet Top-Left Classification Marker (Role dot or Offline) */}
        <div className="absolute top-2 left-2 flex items-center gap-1.5">
          {clip.isOffline ? (
            <span className="flex items-center gap-1.5 rounded-[2px] bg-obsidian/85 px-1.5 py-0.5 font-mono text-[10px] text-crimson border border-crimson/40">
              <span className="h-1.5 w-1.5 rounded-full bg-crimson" />
              Offline
            </span>
          ) : displayRole ? (
            <span className="flex items-center gap-1.5 rounded-[2px] bg-obsidian/82 px-1.5 py-0.5 font-mono text-[10px] text-bone border border-[rgba(239,238,232,0.12)]">
              <span className={`h-1.5 w-1.5 rounded-full ${roleDotColor(displayRole)}`} />
              {displayRole.replace("_", " ")}
            </span>
          ) : null}
        </div>

        {/* Quiet Top-Right Timecode / AI Score */}
        <div className="absolute top-2 right-2 flex items-center gap-1">
          {clip.similarityScore !== null && clip.similarityScore !== undefined && (
            <span className="rounded-[2px] bg-bone px-1.5 py-0.5 font-mono text-[10px] font-medium text-obsidian tabular">
              {Math.round(clip.similarityScore * 100)}%
            </span>
          )}
          {clip.durationSec > 0 && (
            <span className="rounded-[2px] bg-obsidian/82 px-1.5 py-0.5 font-mono text-[10px] text-bone/90 tabular">
              {formatDuration(clip.durationSec)}
            </span>
          )}
        </div>

        {/* Bottom-Right Quick Hover Controls */}
        <div className="absolute right-2 bottom-2 flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity duration-150">
          {onOpenLightbox && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onOpenLightbox(clip);
              }}
              title="Inspect & Play (Space)"
              className="rounded-[2px] bg-obsidian/90 border border-[rgba(239,238,232,0.18)] p-1.5 text-bone hover:bg-bone hover:text-obsidian transition-colors"
            >
              <Play className="h-3 w-3 fill-current" />
            </button>
          )}
          {onQuickToggleDud && clip.mediaType === "video" && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onQuickToggleDud(clip);
              }}
              title={isDud ? "Restore clip" : "Quarantine as Dud (D)"}
              className={`rounded-[2px] bg-obsidian/90 border border-[rgba(239,238,232,0.18)] p-1.5 transition-colors ${
                isDud ? "text-crimson border-crimson/50" : "text-stone hover:text-crimson"
              }`}
            >
              <Ban className="h-3 w-3" />
            </button>
          )}
        </div>

        {/* Hover scrub frame hairline (crimson playhead cue) */}
        {hovering && clip.mediaType === "video" && stripUrl && (
          <div className="absolute inset-x-0 bottom-0 h-[2px] bg-obsidian/80">
            <div
              className="h-full bg-crimson transition-[width] duration-75"
              style={{ width: `${((frameIndex + 1) / 4) * 100}%` }}
            />
          </div>
        )}
      </div>

      {/* Contact-Sheet Metadata Footer */}
      <div className="flex flex-col gap-1 px-2.5 py-2 border-t border-[rgba(239,238,232,0.07)]">
        <div className="flex items-center justify-between gap-2">
          <span
            className="truncate text-xs font-medium text-bone"
            title={clip.originalFilename}
          >
            {clip.originalFilename}
          </span>
          <div className="flex items-center gap-1 shrink-0">
            {clip.transcript && clip.mediaType !== "doc" && (
              <span title="Has Whisper speech transcript">
                <Mic className="h-3 w-3 text-ash" />
              </span>
            )}
            {onReveal && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onReveal(clip.currentPath);
                }}
                title="Reveal file in Explorer"
                className="opacity-0 group-hover:opacity-100 rounded-[2px] p-0.5 text-stone hover:text-bone transition-opacity"
              >
                <FolderOpen className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        </div>

        <div className="flex items-center justify-between gap-2 font-mono text-[10px] text-ash tabular">
          <span className="truncate">{specsLine}</span>
          {clip.rating > 0 && (
            <span className="flex items-center gap-0.5 text-gold shrink-0">
              <Star className="h-2.5 w-2.5 fill-gold text-gold" />
              {clip.rating}
            </span>
          )}
        </div>

        {(clip.bucket !== "inbox" || clip.projectOrTopic || clip.tags.length > 0 || clip.aiTags.length > 0) && (
          <div className="flex items-center gap-1.5 pt-0.5 overflow-hidden text-[10px]">
            {clip.bucket !== "inbox" && (
              <span className="shrink-0 font-mono text-stone capitalize">
                {clip.bucket}
              </span>
            )}
            {clip.projectOrTopic && (
              <span className="truncate rounded-[2px] bg-raised px-1.5 py-0.5 text-bone/85 border border-[rgba(239,238,232,0.08)]">
                {clip.projectOrTopic}
              </span>
            )}
            {(clip.tags.length > 0 ? clip.tags : clip.aiTags).slice(0, 2).map((tag) => (
              <span key={tag} className="truncate font-mono text-ash">
                #{tag}
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
