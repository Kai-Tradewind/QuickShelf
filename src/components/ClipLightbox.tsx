import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  ChevronLeft,
  ChevronRight,
  FileText,
  FolderOpen,
  Loader2,
  Mic,
  Music,
  Sparkles,
  Star,
  X,
} from "lucide-react";
import { api } from "../api";
import type { ClipMetaPatch, ClipRecord } from "../types";

interface ClipLightboxProps {
  clip: ClipRecord;
  index: number;
  total: number;
  onClose: () => void;
  onPrev: () => void;
  onNext: () => void;
  onPatch: (clipId: string, patch: ClipMetaPatch) => Promise<void>;
  onTranscribe?: (clip: ClipRecord) => Promise<void>;
  onReveal: (path: string) => void;
}

function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "";
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

function formatDuration(sec: number): string {
  if (!sec || sec <= 0) return "0:00";
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}

export function ClipLightbox({
  clip,
  index,
  total,
  onClose,
  onPrev,
  onNext,
  onPatch,
  onTranscribe,
  onReveal,
}: ClipLightboxProps) {
  const [proxyUrl, setProxyUrl] = useState<string | null>(null);
  const [loadingProxy, setLoadingProxy] = useState(false);
  const [proxyError, setProxyError] = useState<string | null>(null);
  const [transcribing, setTranscribing] = useState(false);
  const [targetPreview, setTargetPreview] = useState<string | null>(null);
  const mediaRef = useRef<HTMLMediaElement | null>(null);

  useEffect(() => {
    let cancelled = false;
    setProxyUrl(null);
    setProxyError(null);

    if (clip.mediaType !== "video") {
      setLoadingProxy(false);
      return;
    }

    setLoadingProxy(true);
    api
      .generateVideoProxy(clip.id)
      .then((path) => {
        if (!cancelled) {
          setProxyUrl(convertFileSrc(path));
          setLoadingProxy(false);
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setProxyError(String(err));
          setLoadingProxy(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [clip.id, clip.mediaType]);

  useEffect(() => {
    let cancelled = false;
    api
      .previewClipTarget(clip.id)
      .then((rel) => {
        if (!cancelled) setTargetPreview(rel);
      })
      .catch(() => {
        if (!cancelled) setTargetPreview(null);
      });
    return () => {
      cancelled = true;
    };
  }, [
    clip.id,
    clip.bucket,
    clip.projectOrTopic,
    clip.socialFormat,
    clip.aiRole,
    clip.status,
    clip.tags,
  ]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        onPrev();
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        onNext();
      } else if (e.key === " ") {
        e.preventDefault();
        const el = mediaRef.current;
        if (el) {
          if (el.paused) el.play().catch(() => {});
          else el.pause();
        }
      } else if (e.key >= "1" && e.key <= "5") {
        onPatch(clip.id, { rating: Number(e.key), status: "keep" });
      } else if (e.key === "0") {
        onPatch(clip.id, { rating: 0 });
      } else if (clip.mediaType === "video") {
        if (e.key.toLowerCase() === "a") {
          onPatch(clip.id, { aiRole: "A-Roll", status: "keep" });
        } else if (e.key.toLowerCase() === "b") {
          onPatch(clip.id, { aiRole: "B-Roll", status: "keep" });
        } else if (e.key.toLowerCase() === "d" || e.key.toLowerCase() === "x") {
          onPatch(clip.id, { aiRole: "Dud", status: "reject" });
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [clip.id, clip.mediaType, onClose, onPrev, onNext, onPatch]);

  const stripUrl = clip.filmstripPath ? convertFileSrc(clip.filmstripPath) : null;
  const directUrl = convertFileSrc(clip.currentPath);
  const isDud = clip.status === "reject" || clip.aiRole === "Dud";

  const roleOptions: readonly string[] =
    clip.mediaType === "audio"
      ? ["SFX", "Music", "Dialogue_VO"]
      : ["A-Roll", "B-Roll", "Dud"];

  return (
    <div
      className="fixed inset-0 z-50 flex flex-col bg-obsidian/96 backdrop-blur-sm"
      onClick={onClose}
    >
      {/* Monitor Top Spec Bar */}
      <div
        className="flex h-13 items-center justify-between border-b border-[rgba(239,238,232,0.11)] px-5"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-3 min-w-0">
          <span className="font-mono text-xs text-ash tabular">
            {String(index + 1).padStart(2, "0")} / {String(total).padStart(2, "0")}
          </span>
          <h2 className="truncate text-sm font-medium text-bone">{clip.originalFilename}</h2>
          <span className="hidden md:inline font-mono text-[11px] text-stone tabular">
            {[
              clip.width > 0 ? `${clip.width}×${clip.height}` : "",
              clip.fps > 0 ? `${clip.fps.toFixed(2)}fps` : "",
              clip.codec ? clip.codec.toUpperCase() : "",
              clip.isTenBit ? "10-bit" : "",
              clip.durationSec > 0 ? formatDuration(clip.durationSec) : "",
              formatBytes(clip.fileSize),
              clip.shootDate,
            ]
              .filter(Boolean)
              .join(" · ")}
          </span>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <button
            type="button"
            onClick={() => onReveal(clip.currentPath)}
            className="flex items-center gap-1.5 rounded-[3px] border border-[rgba(239,238,232,0.14)] px-2.5 py-1 text-xs text-stone hover:border-[rgba(239,238,232,0.28)] hover:text-bone transition-colors"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            Reveal File
          </button>
          <button
            type="button"
            onClick={onClose}
            className="rounded-[3px] p-1.5 text-stone hover:bg-raised hover:text-bone transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Main Screening Viewport */}
      <div
        className="relative flex flex-1 items-center justify-center overflow-hidden p-6"
        onClick={(e) => e.stopPropagation()}
      >
        {total > 1 && (
          <button
            type="button"
            onClick={onPrev}
            title="Previous clip (Left Arrow)"
            className="absolute left-4 z-10 rounded-[3px] border border-[rgba(239,238,232,0.14)] bg-surface/90 p-2 text-stone hover:border-[rgba(239,238,232,0.3)] hover:text-bone transition-colors"
          >
            <ChevronLeft className="h-5 w-5" />
          </button>
        )}

        <div className="relative flex h-full w-full max-w-5xl items-center justify-center">
          {clip.mediaType === "video" ? (
            proxyUrl ? (
              <video
                ref={(el) => {
                  mediaRef.current = el;
                }}
                key={proxyUrl}
                src={proxyUrl}
                controls
                autoPlay
                loop
                playsInline
                className="max-h-full max-w-full rounded-[3px] bg-black outline-none border border-[rgba(239,238,232,0.10)]"
              />
            ) : (
              <div className="relative flex aspect-video w-full max-w-3xl flex-col items-center justify-center overflow-hidden rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-surface">
                {stripUrl && (
                  <div
                    className="absolute inset-0 bg-no-repeat bg-cover opacity-45"
                    style={{
                      backgroundImage: `url("${stripUrl}")`,
                      backgroundSize: "400% 100%",
                      backgroundPosition: "33.3% 0%",
                    }}
                  />
                )}
                <div className="relative z-10 flex flex-col items-center gap-2 rounded-[3px] border border-[rgba(239,238,232,0.14)] bg-obsidian/90 px-4 py-3 text-xs text-bone">
                  {loadingProxy ? (
                    <>
                      <Loader2 className="h-4 w-4 animate-spin text-stone" />
                      <span>Preparing Rec.709 playback proxy</span>
                    </>
                  ) : (
                    <span className="text-crimson">{proxyError || "Preview unavailable"}</span>
                  )}
                </div>
              </div>
            )
          ) : clip.mediaType === "audio" ? (
            <div className="flex w-full max-w-xl flex-col items-center gap-5 rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-8">
              <div className="flex h-14 w-14 items-center justify-center rounded-[3px] border border-[rgba(239,238,232,0.14)] bg-raised text-bone">
                <Music className="h-6 w-6" />
              </div>
              <div className="text-center space-y-1">
                <p className="text-sm font-medium text-bone">{clip.originalFilename}</p>
                <p className="font-mono text-xs text-stone tabular">
                  {[
                    clip.bpm > 0 ? `${clip.bpm} BPM` : "",
                    clip.artistOrAlbum,
                    clip.audioChannels === 1 ? "Mono" : clip.audioChannels >= 2 ? "Stereo" : "",
                    clip.sampleRate > 0 ? `${clip.sampleRate} Hz` : "",
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </p>
              </div>
              {clip.waveformPeaks && clip.waveformPeaks.length > 0 && (
                <div
                  className="flex h-16 w-full items-end gap-[3px] rounded-[3px] border border-[rgba(239,238,232,0.10)] bg-obsidian px-3 py-2 cursor-pointer"
                  title="Click anywhere on waveform to seek"
                  onClick={(e) => {
                    const el = mediaRef.current;
                    if (!el || !el.duration) return;
                    const rect = e.currentTarget.getBoundingClientRect();
                    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
                    el.currentTime = ratio * el.duration;
                  }}
                >
                  {clip.waveformPeaks.map((v, idx) => (
                    <span
                      key={idx}
                      className="flex-1 rounded-[1px] bg-stone/70 hover:bg-crimson transition-colors"
                      style={{ height: `${Math.max(10, v)}%` }}
                    />
                  ))}
                </div>
              )}
              <audio
                ref={(el) => {
                  mediaRef.current = el;
                }}
                key={directUrl}
                src={directUrl}
                controls
                autoPlay
                className="w-full"
              />
            </div>
          ) : clip.mediaType === "graphic" && /\.(png|jpe?g|webp|svg)$/i.test(clip.originalFilename) ? (
            <img
              src={directUrl}
              alt={clip.originalFilename}
              className="max-h-full max-w-full rounded-[3px] object-contain border border-[rgba(239,238,232,0.10)]"
            />
          ) : (
            <div className="flex max-w-2xl flex-col items-center gap-3 rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-8 text-stone">
              <FileText className="h-9 w-9 text-ash" />
              <p className="text-sm font-medium text-bone">{clip.originalFilename}</p>
              <p className="font-mono text-xs text-ash">
                {clip.mediaType.toUpperCase()} · {formatBytes(clip.fileSize)}
              </p>
              {clip.transcript && (
                <div className="mt-2 max-h-56 w-full overflow-y-auto rounded-[3px] border border-[rgba(239,238,232,0.10)] bg-obsidian p-3 text-left text-xs text-bone/90 leading-relaxed">
                  {clip.transcript}
                </div>
              )}
            </div>
          )}
        </div>

        {total > 1 && (
          <button
            type="button"
            onClick={onNext}
            title="Next clip (Right Arrow)"
            className="absolute right-4 z-10 rounded-[3px] border border-[rgba(239,238,232,0.14)] bg-surface/90 p-2 text-stone hover:border-[rgba(239,238,232,0.3)] hover:text-bone transition-colors"
          >
            <ChevronRight className="h-5 w-5" />
          </button>
        )}
      </div>

      {/* Bottom Culling & Routing Dock */}
      <div
        className="border-t border-[rgba(239,238,232,0.11)] bg-surface px-6 py-3.5"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-4 text-xs">
          {/* Editorial Role */}
          {(clip.mediaType === "video" || clip.mediaType === "audio") && (
            <div className="flex items-center gap-2">
              <span className="text-[11px] text-ash">Role</span>
              <div className="flex items-center gap-1 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian p-0.5">
                {roleOptions.map((role) => {
                  const active = role === "Dud" ? isDud : !isDud && clip.aiRole === role;
                  return (
                    <button
                      key={role}
                      type="button"
                      onClick={() =>
                        onPatch(clip.id, {
                          aiRole: role,
                          status: role === "Dud" ? "reject" : "keep",
                        })
                      }
                      className={`rounded-[2px] px-2.5 py-1 text-xs font-medium transition-colors ${
                        active
                          ? role === "Dud"
                            ? "bg-crimson/20 text-bone border border-crimson/50"
                            : "bg-raised text-bone border border-[rgba(239,238,232,0.25)]"
                          : "border border-transparent text-stone hover:text-bone"
                      }`}
                    >
                      {role.replace("_", " ")}
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* Destination Bucket */}
          <div className="flex items-center gap-2">
            <span className="text-[11px] text-ash">Bucket</span>
            <div className="flex items-center gap-1">
              {(["client", "social", "assets"] as const).map((b) => (
                <button
                  key={b}
                  type="button"
                  onClick={() => onPatch(clip.id, { bucket: b })}
                  className={`rounded-[3px] border px-2.5 py-1 capitalize transition-colors ${
                    clip.bucket === b
                      ? "border-bone bg-bone text-obsidian font-medium"
                      : "border-[rgba(239,238,232,0.12)] text-stone hover:text-bone"
                  }`}
                >
                  {b}
                </button>
              ))}
            </div>
          </div>

          {/* Selects Rating */}
          <div className="flex items-center gap-1">
            {[1, 2, 3, 4, 5].map((n) => (
              <button
                key={n}
                type="button"
                onClick={() => onPatch(clip.id, { rating: n, status: "keep" })}
                className="rounded-[2px] p-1 hover:bg-raised"
                title={`Rate ${n} star${n === 1 ? "" : "s"}`}
              >
                <Star
                  className={`h-4 w-4 ${
                    clip.rating >= n ? "fill-gold text-gold" : "text-ash/50"
                  }`}
                />
              </button>
            ))}
          </div>

          {clip.aiTags.length > 0 && (
            <div className="flex items-center gap-1.5 text-[11px] text-stone">
              <Sparkles className="h-3 w-3 text-ash" />
              <span>{clip.aiTags.join(" · ")}</span>
            </div>
          )}

          {onTranscribe && (clip.mediaType === "video" || clip.mediaType === "audio") && (
            <button
              type="button"
              disabled={transcribing}
              onClick={async () => {
                setTranscribing(true);
                try {
                  await onTranscribe(clip);
                } finally {
                  setTranscribing(false);
                }
              }}
              className="flex items-center gap-1.5 rounded-[3px] border border-[rgba(239,238,232,0.14)] px-2.5 py-1 text-xs text-stone hover:border-[rgba(239,238,232,0.28)] hover:text-bone disabled:opacity-40 transition-colors"
            >
              {transcribing ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Mic className="h-3 w-3" />
              )}
              {transcribing
                ? "Transcribing"
                : clip.transcript
                  ? "Re-transcribe"
                  : "Transcribe Speech"}
            </button>
          )}
        </div>

        {clip.transcript && clip.mediaType !== "doc" && (
          <div className="mx-auto mt-2.5 max-w-5xl rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-obsidian px-3 py-1.5 text-[11px] text-bone/90">
            <span className="mr-1.5 font-mono text-ash">Speech</span>
            {clip.transcript}
          </div>
        )}

        <div className="mx-auto mt-2.5 flex max-w-5xl items-center justify-between gap-4 border-t border-[rgba(239,238,232,0.08)] pt-2 text-[11px] text-ash">
          <span className="truncate font-mono">
            {targetPreview
              ? `Destination: ${targetPreview}`
              : "Destination: Assign Client, Social, or Assets bucket to route"}
          </span>
          <div className="hidden md:flex items-center gap-2 shrink-0">
            <span className="kbd">Space</span> Play
            <span className="kbd">A</span> A-Roll
            <span className="kbd">B</span> B-Roll
            <span className="kbd">D</span> Dud
            <span className="kbd">1–5</span> Rate
            <span className="kbd">Esc</span> Close
          </div>
        </div>
      </div>
    </div>
  );
}
