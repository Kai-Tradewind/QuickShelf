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
      className="fixed inset-0 z-50 flex flex-col bg-black/92 backdrop-blur-sm"
      onClick={onClose}
    >
      {/* Top Bar */}
      <div
        className="flex items-center justify-between border-b border-zinc-800/80 px-5 py-3"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-3 min-w-0">
          <span className="font-mono text-xs text-zinc-500">
            {index + 1} / {total}
          </span>
          <h2 className="truncate text-sm font-medium text-zinc-100">{clip.originalFilename}</h2>
          <span className="hidden sm:inline text-xs text-zinc-500">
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
            className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-900"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            Reveal
          </button>
          <button
            type="button"
            onClick={onClose}
            className="rounded-md p-1.5 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Main Viewport */}
      <div
        className="relative flex flex-1 items-center justify-center overflow-hidden p-6"
        onClick={(e) => e.stopPropagation()}
      >
        {total > 1 && (
          <button
            type="button"
            onClick={onPrev}
            className="absolute left-4 z-10 rounded-full border border-zinc-800 bg-zinc-950/80 p-2 text-zinc-300 hover:bg-zinc-900 hover:text-white"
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
                className="max-h-full max-w-full rounded-lg bg-black shadow-2xl outline-none"
              />
            ) : (
              <div className="relative flex aspect-video w-full max-w-3xl flex-col items-center justify-center overflow-hidden rounded-lg border border-zinc-800 bg-zinc-950">
                {stripUrl && (
                  <div
                    className="absolute inset-0 bg-no-repeat bg-cover opacity-50"
                    style={{
                      backgroundImage: `url("${stripUrl}")`,
                      backgroundSize: "400% 100%",
                      backgroundPosition: "33.3% 0%",
                    }}
                  />
                )}
                <div className="relative z-10 flex flex-col items-center gap-2 rounded-lg bg-zinc-950/85 px-4 py-3 text-xs text-zinc-200 backdrop-blur-sm">
                  {loadingProxy ? (
                    <>
                      <Loader2 className="h-4 w-4 animate-spin text-zinc-300" />
                      <span>Preparing Rec.709 playback proxy...</span>
                    </>
                  ) : (
                    <span className="text-amber-300">{proxyError || "Preview unavailable"}</span>
                  )}
                </div>
              </div>
            )
          ) : clip.mediaType === "audio" ? (
            <div className="flex w-full max-w-xl flex-col items-center gap-5 rounded-xl border border-zinc-800 bg-zinc-950 p-8 shadow-2xl">
              <div className="flex h-16 w-16 items-center justify-center rounded-full border border-zinc-800 bg-zinc-900 text-zinc-200">
                <Music className="h-7 w-7" />
              </div>
              <div className="text-center space-y-1">
                <p className="text-sm font-medium text-zinc-100">{clip.originalFilename}</p>
                <p className="text-xs text-zinc-500">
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
                  className="flex h-16 w-full items-end gap-[3px] rounded-lg border border-zinc-800/70 bg-zinc-900/40 px-3 py-2 cursor-pointer"
                  title="Click waveform to seek"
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
                      className="flex-1 rounded-full bg-zinc-400/80 hover:bg-zinc-200 transition-colors"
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
              className="max-h-full max-w-full rounded-lg object-contain shadow-2xl"
            />
          ) : (
            <div className="flex max-w-2xl flex-col items-center gap-3 rounded-xl border border-zinc-800 bg-zinc-950 p-8 text-zinc-400">
              <FileText className="h-10 w-10" />
              <p className="text-sm text-zinc-200">{clip.originalFilename}</p>
              <p className="text-xs text-zinc-500">
                {clip.mediaType.toUpperCase()} · {formatBytes(clip.fileSize)}
              </p>
              {clip.transcript && (
                <div className="mt-2 max-h-56 w-full overflow-y-auto rounded-lg border border-zinc-800/80 bg-zinc-900/40 p-3 text-left text-xs text-zinc-300 leading-relaxed">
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
            className="absolute right-4 z-10 rounded-full border border-zinc-800 bg-zinc-950/80 p-2 text-zinc-300 hover:bg-zinc-900 hover:text-white"
          >
            <ChevronRight className="h-5 w-5" />
          </button>
        )}
      </div>

      {/* Bottom Triage Dock */}
      <div
        className="border-t border-zinc-800/80 bg-zinc-950/95 px-6 py-3.5"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-4 text-xs">
          {/* Role selector */}
          {(clip.mediaType === "video" || clip.mediaType === "audio") && (
            <div className="flex items-center gap-2">
              <span className="text-[11px] text-zinc-500">Role</span>
              <div className="flex items-center gap-1 rounded-md border border-zinc-800 bg-zinc-900/60 p-0.5">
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
                      className={`rounded border px-2.5 py-1 text-xs font-medium transition-colors ${
                        active
                          ? "border-zinc-300 bg-zinc-800 text-zinc-100"
                          : "border-transparent text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      {role.replace("_", " ")}
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* Bucket quick toggle */}
          <div className="flex items-center gap-2">
            <span className="text-[11px] text-zinc-500">Bucket</span>
            <div className="flex items-center gap-1">
              {(["client", "social", "assets"] as const).map((b) => (
                <button
                  key={b}
                  type="button"
                  onClick={() => onPatch(clip.id, { bucket: b })}
                  className={`rounded border px-2.5 py-1 capitalize transition-colors ${
                    clip.bucket === b
                      ? "border-zinc-300 bg-zinc-100 text-zinc-950 font-medium"
                      : "border-zinc-800 text-zinc-400 hover:text-zinc-200"
                  }`}
                >
                  {b}
                </button>
              ))}
            </div>
          </div>

          {/* Stars */}
          <div className="flex items-center gap-1">
            {[1, 2, 3, 4, 5].map((n) => (
              <button
                key={n}
                type="button"
                onClick={() => onPatch(clip.id, { rating: n, status: "keep" })}
                className="rounded p-1 hover:bg-zinc-900"
              >
                <Star
                  className={`h-4 w-4 ${
                    clip.rating >= n ? "fill-zinc-200 text-zinc-200" : "text-zinc-700"
                  }`}
                />
              </button>
            ))}
          </div>

          {clip.aiTags.length > 0 && (
            <div className="flex items-center gap-1.5 text-[11px] text-zinc-400">
              <Sparkles className="h-3 w-3 text-zinc-500" />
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
              className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-900 disabled:opacity-40"
            >
              {transcribing ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <Mic className="h-3 w-3" />
              )}
              {transcribing
                ? "Transcribing..."
                : clip.transcript
                  ? "Re-Transcribe"
                  : "Transcribe Speech"}
            </button>
          )}
        </div>

        {clip.transcript && clip.mediaType !== "doc" && (
          <div className="mx-auto mt-2 max-w-5xl rounded-md border border-zinc-800/70 bg-zinc-900/40 px-3 py-1.5 text-[11px] text-zinc-300">
            <span className="mr-1.5 font-medium text-zinc-500">Speech:</span>
            {clip.transcript}
          </div>
        )}

        <div className="mx-auto mt-2.5 flex max-w-5xl items-center justify-between gap-4 border-t border-zinc-900 pt-2 text-[11px] text-zinc-500">
          <span className="truncate font-mono">
            {targetPreview
              ? `Target: ${targetPreview}`
              : "Target: Assign Client, Social, or Assets bucket to route"}
          </span>
          <span className="hidden md:inline shrink-0">
            Space Play/Pause · ←/→ Next/Prev · 1–5 Rate · Esc Close
          </span>
        </div>
      </div>
    </div>
  );
}
