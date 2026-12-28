import { useEffect, useRef, useState, type MouseEvent } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  Ban,
  FileCode2,
  FileText,
  FolderOpen,
  Image as ImageIcon,
  Loader2,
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
  if (longEdge > 0) return `${w}x${h}`;
  return "";
}

function isRasterImage(filename: string): boolean {
  return /\.(png|jpe?g|webp|svg)$/i.test(filename);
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

  const roleBadgeClass =
    displayRole === "A-Roll" || displayRole === "Dialogue_VO"
      ? "bg-sky-950/85 text-sky-300 border-sky-500/30"
      : displayRole === "B-Roll" || displayRole === "Music"
        ? "bg-emerald-950/85 text-emerald-300 border-emerald-500/30"
        : displayRole === "SFX"
          ? "bg-violet-950/85 text-violet-300 border-violet-500/30"
          : displayRole === "Dud"
            ? "bg-amber-950/85 text-amber-300 border-amber-500/30"
            : "bg-zinc-900/90 text-zinc-300 border-zinc-700";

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
            clip.codec ? clip.codec.toUpperCase() : "AUDIO",
            clip.audioChannels === 1 ? "Mono" : clip.audioChannels >= 2 ? "Stereo" : "",
            clip.sampleRate > 0 ? `${Math.round(clip.sampleRate / 1000)}kHz` : "",
          ]
            .filter(Boolean)
            .join(" · ")
        : clip.mediaType.toUpperCase();

  return (
    <div
      ref={cardRef}
      onClick={(e) => onSelect(e, clip)}
      onDoubleClick={(e) => {
        e.stopPropagation();
        onOpenLightbox?.(clip);
      }}
      className={`group relative flex flex-col rounded-lg border transition-all cursor-pointer select-none overflow-hidden ${
        selected
          ? "border-zinc-200 bg-zinc-900 ring-1 ring-zinc-200/30"
          : "border-zinc-800/80 bg-zinc-900/40 hover:border-zinc-700 hover:bg-zinc-900/75"
      } ${isDud ? "opacity-55 hover:opacity-85" : ""}`}
    >
      {/* Visual / Audio Viewport */}
      <div
        className="relative aspect-video w-full bg-zinc-950 overflow-hidden"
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
            <div className="flex h-full w-full flex-col items-center justify-center gap-1.5 bg-zinc-950 text-zinc-600">
              <Loader2 className={`h-4 w-4 ${queued ? "animate-spin text-zinc-500" : ""}`} />
              <span className="text-[10px]">{queued ? "Loading preview..." : "Waiting..."}</span>
            </div>
          )
        ) : clip.mediaType === "audio" ? (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 px-4 bg-gradient-to-br from-zinc-900/90 to-zinc-950">
            <audio
              ref={audioRef}
              src={directAssetUrl}
              preload="none"
              onEnded={() => setAudioPlaying(false)}
            />
            <button
              type="button"
              onClick={toggleInlineAudio}
              title={audioPlaying ? "Pause audio" : "Quick audition audio"}
              className={`flex h-9 w-9 items-center justify-center rounded-full border transition-colors ${
                audioPlaying
                  ? "border-zinc-200 bg-zinc-100 text-zinc-950"
                  : "border-zinc-700 bg-zinc-900/80 text-zinc-200 hover:border-zinc-500 hover:bg-zinc-800"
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
                      className={`w-[2px] rounded-full transition-colors ${
                        audioPlaying ? "bg-zinc-200" : "bg-zinc-600"
                      }`}
                      style={{ height: `${Math.max(15, v)}%` }}
                    />
                  ))}
              </div>
            ) : clip.artistOrAlbum ? (
              <span className="max-w-[85%] truncate text-[10px] text-zinc-400">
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
          <div className="flex h-full w-full flex-col items-center justify-center gap-1.5 bg-zinc-950 text-zinc-500">
            {clip.mediaType === "lut" ? (
              <Palette className="h-5 w-5" />
            ) : clip.mediaType === "project" ? (
              <FileCode2 className="h-5 w-5" />
            ) : clip.mediaType === "graphic" ? (
              <ImageIcon className="h-5 w-5" />
            ) : (
              <FileText className="h-5 w-5" />
            )}
            <span className="text-[10px] uppercase tracking-wider text-zinc-600">
              {clip.mediaType}
            </span>
          </div>
        )}

        {/* Top-left bucket, offline, & color-coded role pill */}
        <div className="absolute top-2 left-2 flex items-center gap-1">
          {clip.isOffline && (
            <span className="rounded border border-rose-500/40 bg-rose-950/90 px-1.5 py-0.5 text-[10px] font-medium text-rose-200 backdrop-blur-sm">
              Offline
            </span>
          )}
          {clip.bucket !== "inbox" && (
            <span className="rounded bg-zinc-950/85 px-1.5 py-0.5 text-[10px] font-medium tracking-wide uppercase text-zinc-300 backdrop-blur-sm">
              {clip.bucket}
            </span>
          )}
          {displayRole && (
            <span
              className={`rounded border px-1.5 py-0.5 text-[10px] font-medium backdrop-blur-sm ${roleBadgeClass}`}
            >
              {displayRole.replace("_", " ")}
            </span>
          )}
        </div>

        {/* Top-right duration or semantic similarity */}
        <div className="absolute top-2 right-2 flex items-center gap-1">
          {clip.similarityScore !== null && clip.similarityScore !== undefined && (
            <span className="rounded bg-zinc-100/95 px-1.5 py-0.5 text-[10px] font-mono font-medium text-zinc-950">
              {Math.round(clip.similarityScore * 100)}%
            </span>
          )}
          {clip.durationSec > 0 && (
            <span className="rounded bg-zinc-950/85 px-1.5 py-0.5 text-[10px] font-mono text-zinc-300 backdrop-blur-sm">
              {formatDuration(clip.durationSec)}
            </span>
          )}
        </div>

        {/* Bottom-right quick hover actions */}
        <div className="absolute right-2 bottom-2 flex items-center gap-1 opacity-0 group-hover:opacity-100 transition-opacity">
          {onOpenLightbox && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onOpenLightbox(clip);
              }}
              title="Play / Inspect (Space or Double-click)"
              className="rounded bg-zinc-950/85 p-1.5 text-zinc-200 hover:bg-zinc-100 hover:text-zinc-950 backdrop-blur-sm"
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
              title={isDud ? "Restore as usable" : "Mark as Dud / Reject (D)"}
              className={`rounded bg-zinc-950/85 p-1.5 backdrop-blur-sm ${
                isDud
                  ? "text-amber-300 hover:bg-amber-500/30"
                  : "text-zinc-300 hover:bg-amber-500/20 hover:text-amber-300"
              }`}
            >
              <Ban className="h-3 w-3" />
            </button>
          )}
        </div>

        {/* Hover scrub hairline for videos */}
        {hovering && clip.mediaType === "video" && stripUrl && (
          <div className="absolute inset-x-0 bottom-0 h-0.5 bg-zinc-800">
            <div
              className="h-full bg-zinc-200 transition-all duration-75"
              style={{ width: `${((frameIndex + 1) / 4) * 100}%` }}
            />
          </div>
        )}
      </div>

      {/* Minimal metadata footer */}
      <div className="flex flex-col gap-1 px-2.5 py-2">
        <div className="flex items-center justify-between gap-2">
          <span className="truncate text-xs font-medium text-zinc-200" title={clip.originalFilename}>
            {clip.originalFilename}
          </span>
          {onReveal && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                onReveal(clip.currentPath);
              }}
              title="Reveal in Explorer"
              className="opacity-0 group-hover:opacity-100 rounded p-0.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 transition-opacity"
            >
              <FolderOpen className="h-3.5 w-3.5" />
            </button>
          )}
        </div>

        <div className="flex items-center justify-between text-[11px] text-zinc-500">
          <span className="truncate">{specsLine}</span>
          {clip.rating > 0 && (
            <span className="flex items-center gap-0.5 text-zinc-300">
              <Star className="h-2.5 w-2.5 fill-zinc-300" />
              {clip.rating}
            </span>
          )}
        </div>

        {(clip.projectOrTopic || clip.tags.length > 0 || clip.aiTags.length > 0) && (
          <div className="flex items-center gap-1.5 pt-0.5 overflow-hidden">
            {clip.projectOrTopic && (
              <span className="truncate rounded bg-zinc-800/80 px-1.5 py-0.5 text-[10px] text-zinc-300">
                {clip.projectOrTopic}
              </span>
            )}
            {(clip.tags.length > 0 ? clip.tags : clip.aiTags).slice(0, 2).map((tag) => (
              <span key={tag} className="truncate text-[10px] text-zinc-500">
                #{tag}
              </span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
