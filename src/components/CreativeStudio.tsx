import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  Clapperboard,
  Copy,
  Film,
  FolderOpen,
  Lightbulb,
  Loader2,
  Music,
  Pause,
  Play,
  Sparkles,
  Volume2,
  Wand2,
} from "lucide-react";
import { api } from "../api";
import type {
  AudioMatchResponse,
  AudioRecommendation,
  BrainstormRequest,
  BrainstormResponse,
  ClipRecord,
  LocalLlmStatus,
  ResolveChapterMarker,
} from "../types";

interface CreativeStudioProps {
  existingProjects: string[];
  selectedClips: ClipRecord[];
  onOpenLightbox: (clip: ClipRecord) => void;
  onReveal: (path: string) => void;
  onExportBlueprintToResolve: (
    clipIds: string[],
    timelineName: string,
    markers: ResolveChapterMarker[]
  ) => void;
  onNotify: (msg: string) => void;
}

const EDIT_STYLES: { value: BrainstormRequest["editStyle"]; label: string; hint: string }[] = [
  { value: "reel", label: "High-Retention Reel", hint: "15–30s punchy hook + beat-synced montage" },
  { value: "corporate_recap", label: "Client / Event Recap", hint: "Establishing → voices → highlights → payoff" },
  { value: "documentary", label: "Documentary / Story", hint: "Quote cold open → A-Roll anchor → cutaways" },
  { value: "cinematic_montage", label: "Cinematic Montage", hint: "Atmospheric build → 60p slow-mo drop" },
  { value: "youtube_vlog", label: "YouTube Story / Vlog", hint: "Cold tease → setup → story + B-Roll → outro" },
];

const VIBE_PRESETS = [
  "Warm heartfelt year-end recap with inspiring build",
  "Moody neon urban night montage with bass drop",
  "Clean minimal talking-head documentary with soft piano",
  "Fast energetic hype reel with whip transitions & risers",
  "Calm golden-hour travel film with acoustic texture",
];

function WaveformMini({ peaks }: { peaks: number[] }) {
  if (!peaks || peaks.length === 0) return null;
  const step = Math.max(1, Math.floor(peaks.length / 24));
  const bars = peaks.filter((_, i) => i % step === 0).slice(0, 24);
  return (
    <div className="flex h-4 items-end gap-[2px] opacity-80">
      {bars.map((v, idx) => (
        <span
          key={idx}
          className="w-[2px] rounded-full bg-zinc-400"
          style={{ height: `${Math.max(18, v)}%` }}
        />
      ))}
    </div>
  );
}

function AudioMatchRow({
  rec,
  playingId,
  onTogglePlay,
  onReveal,
}: {
  rec: AudioRecommendation;
  playingId: string | null;
  onTogglePlay: (clip: ClipRecord) => void;
  onReveal: (path: string) => void;
}) {
  const isPlaying = playingId === rec.clip.id;
  return (
    <div className="flex items-center justify-between gap-3 rounded-lg border border-zinc-800/80 bg-zinc-900/40 px-3 py-2.5 text-xs hover:border-zinc-700">
      <div className="flex items-center gap-2.5 min-w-0">
        <button
          type="button"
          onClick={() => onTogglePlay(rec.clip)}
          className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full border transition-colors ${
            isPlaying
              ? "border-zinc-200 bg-zinc-100 text-zinc-950"
              : "border-zinc-700 bg-zinc-950 text-zinc-200 hover:border-zinc-500"
          }`}
          title={isPlaying ? "Pause" : "Audition"}
        >
          {isPlaying ? <Pause className="h-3.5 w-3.5 fill-current" /> : <Play className="h-3.5 w-3.5 fill-current" />}
        </button>

        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="truncate font-medium text-zinc-100" title={rec.clip.originalFilename}>
              {rec.clip.originalFilename}
            </span>
            {rec.clip.bpm > 0 && (
              <span className="shrink-0 rounded border border-zinc-700 bg-zinc-950 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
                {rec.clip.bpm} BPM
              </span>
            )}
            <span className="shrink-0 rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
              {Math.round(rec.score * 100)}%
            </span>
          </div>
          <p className="truncate text-[11px] text-zinc-400">{rec.reason}</p>
        </div>
      </div>

      <div className="flex items-center gap-3 shrink-0">
        <WaveformMini peaks={rec.clip.waveformPeaks} />
        <button
          type="button"
          onClick={() => onReveal(rec.clip.currentPath)}
          title="Reveal in Explorer"
          className="rounded p-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
        >
          <FolderOpen className="h-3.5 w-3.5" />
        </button>
      </div>
    </div>
  );
}

export function CreativeStudio({
  existingProjects,
  selectedClips,
  onOpenLightbox,
  onReveal,
  onExportBlueprintToResolve,
  onNotify,
}: CreativeStudioProps) {
  const [mode, setMode] = useState<"blueprint" | "audio">("blueprint");
  const [scope, setScope] = useState<"selected" | "project">(
    selectedClips.length > 0 ? "selected" : "project"
  );
  const [selectedProject, setSelectedProject] = useState<string>(existingProjects[0] ?? "");
  const [editStyle, setEditStyle] = useState<BrainstormRequest["editStyle"]>("corporate_recap");
  const [creativeGoal, setCreativeGoal] = useState("");
  const [userQuestion, setUserQuestion] = useState("");
  const [targetBpm, setTargetBpm] = useState<string>("");
  const [useLocalLlm, setUseLocalLlm] = useState(false);
  const [llmStatus, setLlmStatus] = useState<LocalLlmStatus | null>(null);

  const [loading, setLoading] = useState(false);
  const [blueprint, setBlueprint] = useState<BrainstormResponse | null>(null);
  const [audioMatch, setAudioMatch] = useState<AudioMatchResponse | null>(null);

  const audioElRef = useRef<HTMLAudioElement | null>(null);
  const [playingId, setPlayingId] = useState<string | null>(null);

  useEffect(() => {
    if (!selectedProject && existingProjects.length > 0) {
      setSelectedProject(existingProjects[0]);
    }
  }, [existingProjects, selectedProject]);

  useEffect(() => {
    api
      .probeLocalLlm()
      .then((s) => {
        setLlmStatus(s);
        if (s.available) setUseLocalLlm(true);
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    return () => {
      audioElRef.current?.pause();
    };
  }, []);

  const toggleAudition = (clip: ClipRecord) => {
    if (!audioElRef.current) {
      audioElRef.current = new Audio();
      audioElRef.current.onended = () => setPlayingId(null);
    }
    const el = audioElRef.current;
    if (playingId === clip.id) {
      el.pause();
      setPlayingId(null);
      return;
    }
    el.src = convertFileSrc(clip.currentPath);
    el.currentTime = 0;
    el.play()
      .then(() => setPlayingId(clip.id))
      .catch(() => {
        setPlayingId(null);
        onNotify(`Could not play ${clip.originalFilename}`);
      });
  };

  const handleRunBlueprint = async () => {
    setLoading(true);
    try {
      const res = await api.generateEditBlueprint({
        clipIds: scope === "selected" ? selectedClips.map((c) => c.id) : [],
        projectName: scope === "project" ? selectedProject || null : null,
        editStyle,
        creativeGoal: creativeGoal.trim() || EDIT_STYLES.find((e) => e.value === editStyle)?.hint || "",
        userQuestion: userQuestion.trim() ? userQuestion.trim() : null,
        useLocalLlm,
      });
      setBlueprint(res);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setLoading(false);
    }
  };

  const handleRunAudioMatch = async () => {
    setLoading(true);
    try {
      const parsedBpm = Number(targetBpm);
      const res = await api.matchAudioForVibe({
        clipIds: scope === "selected" ? selectedClips.map((c) => c.id) : [],
        projectName: scope === "project" ? selectedProject || null : null,
        vibePrompt: creativeGoal.trim(),
        targetBpm: parsedBpm > 40 ? parsedBpm : null,
        maxResults: 8,
      });
      setAudioMatch(res);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setLoading(false);
    }
  };

  const copyText = (text: string) => {
    navigator.clipboard?.writeText(text);
    onNotify("Copied prompt to clipboard");
  };

  return (
    <main className="flex flex-1 overflow-hidden">
      {/* Left Creative Brief Controls */}
      <aside className="flex w-88 shrink-0 flex-col border-r border-zinc-800/80 bg-zinc-950">
        <div className="flex-1 overflow-y-auto p-4 space-y-4 text-xs">
          <div className="space-y-1">
            <div className="flex items-center gap-1.5 text-sm font-medium text-zinc-100">
              <Wand2 className="h-4 w-4 text-zinc-400" />
              Local AI Creative Studio
            </div>
            <p className="text-[11px] text-zinc-500">
              Brainstorm edit structure, pacing, hooks, and matched local music/SFX using CLIP,
              CLAP, Whisper transcripts &amp; project briefs.
            </p>
          </div>

          {/* Mode Toggle */}
          <div className="grid grid-cols-2 gap-1 rounded-md border border-zinc-800 bg-zinc-900/60 p-0.5">
            <button
              type="button"
              onClick={() => setMode("blueprint")}
              className={`rounded py-1.5 text-xs transition-colors ${
                mode === "blueprint"
                  ? "bg-zinc-100 text-zinc-950 font-medium"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Edit Blueprint
            </button>
            <button
              type="button"
              onClick={() => setMode("audio")}
              className={`rounded py-1.5 text-xs transition-colors ${
                mode === "audio"
                  ? "bg-zinc-100 text-zinc-950 font-medium"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Audio &amp; Vibe Match
            </button>
          </div>

          {/* Footage Context Scope */}
          <div className="space-y-1.5">
            <label className="text-[11px] text-zinc-400">Footage Context</label>
            <div className="grid grid-cols-2 gap-1.5">
              <button
                type="button"
                onClick={() => setScope("project")}
                className={`rounded-md border py-1.5 text-xs transition-colors ${
                  scope === "project"
                    ? "border-zinc-300 bg-zinc-800 text-zinc-100 font-medium"
                    : "border-zinc-800 text-zinc-400 hover:text-zinc-200"
                }`}
              >
                Project
              </button>
              <button
                type="button"
                disabled={selectedClips.length === 0}
                onClick={() => setScope("selected")}
                className={`rounded-md border py-1.5 text-xs transition-colors disabled:opacity-40 ${
                  scope === "selected"
                    ? "border-zinc-300 bg-zinc-800 text-zinc-100 font-medium"
                    : "border-zinc-800 text-zinc-400 hover:text-zinc-200"
                }`}
              >
                Selected ({selectedClips.length})
              </button>
            </div>

            {scope === "project" && (
              <select
                value={selectedProject}
                onChange={(e) => setSelectedProject(e.target.value)}
                className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-200 focus:outline-none"
              >
                <option value="">All Recent Library Media</option>
                {existingProjects.map((p) => (
                  <option key={p} value={p}>
                    {p}
                  </option>
                ))}
              </select>
            )}
          </div>

          {/* Edit Style (Blueprint mode) */}
          {mode === "blueprint" && (
            <div className="space-y-1.5">
              <label className="text-[11px] text-zinc-400">Edit Style / Format</label>
              <div className="space-y-1">
                {EDIT_STYLES.map((st) => (
                  <button
                    key={st.value}
                    type="button"
                    onClick={() => setEditStyle(st.value)}
                    className={`w-full rounded-md border px-2.5 py-2 text-left transition-colors ${
                      editStyle === st.value
                        ? "border-zinc-300 bg-zinc-900 text-zinc-100"
                        : "border-zinc-800/80 bg-zinc-950 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
                    }`}
                  >
                    <div className="font-medium">{st.label}</div>
                    <div className="text-[10px] text-zinc-500">{st.hint}</div>
                  </button>
                ))}
              </div>
            </div>
          )}

          {/* Vibe / Creative Direction */}
          <div className="space-y-1.5">
            <label className="text-[11px] text-zinc-400">
              {mode === "audio" ? "Target Vibe / Sound Mood" : "Creative Goal / Vibe"}
            </label>
            <textarea
              rows={3}
              value={creativeGoal}
              onChange={(e) => setCreativeGoal(e.target.value)}
              placeholder='e.g. "Warm inspiring year-end highlight reel building to an energetic beat drop"'
              className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-2 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none resize-none"
            />
            <div className="flex flex-wrap gap-1">
              {VIBE_PRESETS.slice(0, 3).map((preset) => (
                <button
                  key={preset}
                  type="button"
                  onClick={() => setCreativeGoal(preset)}
                  className="truncate max-w-full rounded-full border border-zinc-800 bg-zinc-900/60 px-2 py-0.5 text-[10px] text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
                >
                  {preset}
                </button>
              ))}
            </div>
          </div>

          {/* Target BPM (Audio Mode) or Freeform Question (Blueprint Mode) */}
          {mode === "audio" ? (
            <div className="space-y-1.5">
              <label className="text-[11px] text-zinc-400">Target BPM (optional)</label>
              <input
                type="number"
                min={60}
                max={180}
                value={targetBpm}
                onChange={(e) => setTargetBpm(e.target.value)}
                placeholder="Auto from footage & vibe (e.g. 120)"
                className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
              />
            </div>
          ) : (
            <>
              <div className="space-y-1.5">
                <label className="text-[11px] text-zinc-400">
                  Brainstorm Question (optional)
                </label>
                <input
                  type="text"
                  value={userQuestion}
                  onChange={(e) => setUserQuestion(e.target.value)}
                  placeholder='e.g. "How should I transition from the interview to party B-Roll?"'
                  className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
              </div>

              <label className="flex items-center justify-between rounded-md border border-zinc-800/80 bg-zinc-900/40 px-2.5 py-2 cursor-pointer">
                <div className="min-w-0 pr-2">
                  <div className="text-[11px] text-zinc-200">Enrich with Local LLM</div>
                  <div className="truncate text-[10px] text-zinc-500">
                    {llmStatus?.available
                      ? `Connected: ${llmStatus.activeModel}`
                      : "Optional Ollama / LM Studio (configure in Settings)"}
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={useLocalLlm}
                  onChange={(e) => setUseLocalLlm(e.target.checked)}
                  className="accent-zinc-200"
                />
              </label>
            </>
          )}
        </div>

        <div className="border-t border-zinc-800/80 p-4">
          <button
            type="button"
            disabled={loading}
            onClick={mode === "blueprint" ? handleRunBlueprint : handleRunAudioMatch}
            className="flex w-full items-center justify-center gap-2 rounded-md bg-zinc-100 py-2 text-xs font-medium text-zinc-950 hover:bg-white disabled:opacity-50"
          >
            {loading ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Sparkles className="h-3.5 w-3.5" />
            )}
            {loading
              ? "Analyzing Footage & Audio..."
              : mode === "blueprint"
                ? "Generate Edit Blueprint"
                : "Find Matching Audio"}
          </button>
        </div>
      </aside>

      {/* Right Results Workspace */}
      <section className="flex-1 overflow-y-auto p-6">
        {mode === "blueprint" ? (
          !blueprint ? (
            <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
              <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/40 p-4 text-zinc-400">
                <Lightbulb className="h-6 w-6" />
              </div>
              <div className="space-y-1 max-w-md">
                <h2 className="text-sm font-medium text-zinc-100">
                  Brainstorm Your Edit Before Touching the Timeline
                </h2>
                <p className="text-xs text-zinc-500">
                  QuickShelf reads your CLIP visual tags, slow-mo FPS mix, Whisper speech
                  transcripts, client briefs, and CLAP audio library to build a grounded beat-by-beat
                  edit blueprint—then sends it straight into DaVinci Resolve with chapter markers.
                </p>
              </div>
            </div>
          ) : (
            <div className="mx-auto max-w-4xl space-y-6 text-xs">
              {/* Header Banner */}
              <div className="flex flex-wrap items-start justify-between gap-4 rounded-xl border border-zinc-800 bg-zinc-900/40 p-4">
                <div className="space-y-1.5 min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="rounded-full bg-zinc-100 px-2.5 py-0.5 text-[11px] font-medium text-zinc-950">
                      {blueprint.moodProfile}
                    </span>
                    <span className="rounded-full border border-zinc-700 bg-zinc-950 px-2.5 py-0.5 font-mono text-[11px] text-zinc-300">
                      {blueprint.targetBpm}
                    </span>
                    <span className="text-[11px] text-zinc-500">{blueprint.engineUsed}</span>
                  </div>
                  <p className="text-xs text-zinc-300 leading-relaxed">{blueprint.summary}</p>
                </div>

                {blueprint.orderedClipIds.length > 0 && (
                  <button
                    type="button"
                    onClick={() =>
                      onExportBlueprintToResolve(
                        blueprint.orderedClipIds,
                        `${selectedProject || "Brainstorm"}_Blueprint`,
                        blueprint.chapterMarkers
                      )
                    }
                    className="flex shrink-0 items-center gap-1.5 rounded-md bg-zinc-100 px-3 py-2 text-xs font-medium text-zinc-950 hover:bg-white"
                  >
                    <Clapperboard className="h-3.5 w-3.5" />
                    Send Blueprint to Resolve
                  </button>
                )}
              </div>

              {/* Client Brief Highlights */}
              {blueprint.briefHighlights.length > 0 && (
                <div className="rounded-xl border border-sky-500/25 bg-sky-950/15 p-4 space-y-1.5">
                  <div className="font-medium text-sky-200">Indexed Project Briefs</div>
                  {blueprint.briefHighlights.map((h, i) => (
                    <p key={i} className="text-[11px] text-zinc-300 leading-relaxed">
                      {h}
                    </p>
                  ))}
                </div>
              )}

              {/* Optional Local LLM Creative Notes */}
              {blueprint.llmNotes && (
                <div className="rounded-xl border border-emerald-500/25 bg-emerald-950/15 p-4 space-y-2">
                  <div className="flex items-center gap-1.5 font-medium text-emerald-200">
                    <Sparkles className="h-3.5 w-3.5" />
                    Local LLM Creative Director Notes
                  </div>
                  <div className="whitespace-pre-wrap text-xs text-zinc-200 leading-relaxed">
                    {blueprint.llmNotes}
                  </div>
                </div>
              )}

              {/* Beat-by-Beat Storyboard */}
              <div className="space-y-3">
                <h3 className="text-xs font-medium uppercase tracking-wider text-zinc-400">
                  Beat-by-Beat Sequence Plan
                </h3>
                <div className="grid gap-3">
                  {blueprint.beats.map((beat) => (
                    <div
                      key={beat.title}
                      className="rounded-xl border border-zinc-800/80 bg-zinc-900/35 p-4 space-y-2.5"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="font-medium text-zinc-100">{beat.title}</span>
                        <span className="rounded bg-zinc-950 px-2 py-0.5 font-mono text-[10px] text-zinc-400 border border-zinc-800">
                          {beat.timeRange}
                        </span>
                      </div>
                      <p className="text-zinc-300 leading-relaxed">{beat.pacingNote}</p>
                      <p className="flex items-center gap-1.5 text-[11px] text-zinc-400">
                        <Music className="h-3 w-3 shrink-0 text-zinc-500" />
                        {beat.audioCue}
                      </p>

                      {beat.recommendedClips.length > 0 && (
                        <div className="flex flex-wrap gap-2 pt-1">
                          {beat.recommendedClips.map((c) => (
                            <button
                              key={c.id}
                              type="button"
                              onClick={() => onOpenLightbox(c)}
                              className="group flex items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-left hover:border-zinc-600"
                            >
                              <Film className="h-3.5 w-3.5 text-zinc-500 group-hover:text-zinc-200 shrink-0" />
                              <div className="min-w-0">
                                <div className="font-mono text-[11px] text-zinc-200">
                                  {c.originalFilename}
                                </div>
                                <div className="text-[10px] text-zinc-500">
                                  {c.aiRole || "Clip"} · {Math.round(c.fps)}p ·{" "}
                                  {Math.round(c.durationSec)}s
                                  {c.aiTags.length > 0 ? ` · ${c.aiTags.slice(0, 2).join(", ")}` : ""}
                                </div>
                              </div>
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              </div>

              {/* Hooks, Pacing & Transitions */}
              <div className="grid gap-4 md:grid-cols-3">
                <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/30 p-4 space-y-2">
                  <h4 className="font-medium text-zinc-200">Hook Angles</h4>
                  <ul className="space-y-2 text-[11px] text-zinc-400 leading-relaxed">
                    {blueprint.hookIdeas.map((item, i) => (
                      <li key={i}>• {item}</li>
                    ))}
                  </ul>
                </div>

                <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/30 p-4 space-y-2">
                  <h4 className="font-medium text-zinc-200">Pacing &amp; Resolve Tips</h4>
                  <ul className="space-y-2 text-[11px] text-zinc-400 leading-relaxed">
                    {blueprint.pacingTips.map((item, i) => (
                      <li key={i}>• {item}</li>
                    ))}
                  </ul>
                </div>

                <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/30 p-4 space-y-2">
                  <h4 className="font-medium text-zinc-200">Transitions &amp; Sound Design</h4>
                  <ul className="space-y-2 text-[11px] text-zinc-400 leading-relaxed">
                    {blueprint.transitionIdeas.map((item, i) => (
                      <li key={i}>• {item}</li>
                    ))}
                  </ul>
                </div>
              </div>

              {/* Matched Local Audio & Stock Audio Ideas */}
              <div className="grid gap-4 md:grid-cols-2">
                <div className="space-y-2">
                  <h4 className="flex items-center gap-1.5 font-medium text-zinc-200">
                    <Music className="h-3.5 w-3.5 text-zinc-400" />
                    Matched Music Beds ({blueprint.recommendedMusic.length})
                  </h4>
                  {blueprint.recommendedMusic.length === 0 ? (
                    <p className="rounded-lg border border-zinc-800/60 bg-zinc-900/20 p-3 text-[11px] text-zinc-500">
                      No local music indexed yet. Stage your music folder or use the search keywords
                      below.
                    </p>
                  ) : (
                    <div className="space-y-2">
                      {blueprint.recommendedMusic.map((rec) => (
                        <AudioMatchRow
                          key={rec.clip.id}
                          rec={rec}
                          playingId={playingId}
                          onTogglePlay={toggleAudition}
                          onReveal={onReveal}
                        />
                      ))}
                    </div>
                  )}
                </div>

                <div className="space-y-2">
                  <h4 className="flex items-center gap-1.5 font-medium text-zinc-200">
                    <Volume2 className="h-3.5 w-3.5 text-zinc-400" />
                    Matched SFX &amp; Transitions ({blueprint.recommendedSfx.length})
                  </h4>
                  {blueprint.recommendedSfx.length === 0 ? (
                    <p className="rounded-lg border border-zinc-800/60 bg-zinc-900/20 p-3 text-[11px] text-zinc-500">
                      No local SFX indexed yet. Add your SFX pack to the Assets bank to audition
                      here.
                    </p>
                  ) : (
                    <div className="space-y-2">
                      {blueprint.recommendedSfx.map((rec) => (
                        <AudioMatchRow
                          key={rec.clip.id}
                          rec={rec}
                          playingId={playingId}
                          onTogglePlay={toggleAudition}
                          onReveal={onReveal}
                        />
                      ))}
                    </div>
                  )}
                </div>
              </div>

              {/* Stock Audio Inspiration Prompts */}
              <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/25 p-4 space-y-2">
                <h4 className="font-medium text-zinc-200">
                  Stock Audio Search Ideas (Artlist / Epidemic / Pixabay)
                </h4>
                <div className="flex flex-wrap gap-2">
                  {blueprint.stockAudioPrompts.map((kw) => (
                    <button
                      key={kw}
                      type="button"
                      onClick={() => copyText(kw)}
                      className="flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-[11px] text-zinc-300 hover:border-zinc-600 hover:text-white"
                    >
                      <Copy className="h-3 w-3 text-zinc-500" />
                      {kw}
                    </button>
                  ))}
                </div>
              </div>
            </div>
          )
        ) : !audioMatch ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
            <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/40 p-4 text-zinc-400">
              <Music className="h-6 w-6" />
            </div>
            <div className="space-y-1 max-w-md">
              <h2 className="text-sm font-medium text-zinc-100">
                Cross-Modal Audio &amp; Vibe Matcher
              </h2>
              <p className="text-xs text-zinc-500">
                Describe the mood—or let QuickShelf read your selected footage&apos;s visual vibe—to
                surface matching local Music tracks and SFX by CLAP sonic similarity &amp; BPM.
              </p>
            </div>
          </div>
        ) : (
          <div className="mx-auto max-w-4xl space-y-5 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-zinc-800 bg-zinc-900/40 p-4">
              <div className="space-y-1">
                <div className="flex items-center gap-2">
                  <span className="rounded-full bg-zinc-100 px-2.5 py-0.5 text-[11px] font-medium text-zinc-950">
                    {audioMatch.inferredMood}
                  </span>
                  <span className="rounded-full border border-zinc-700 bg-zinc-950 px-2.5 py-0.5 font-mono text-[11px] text-zinc-300">
                    {audioMatch.targetBpmRange}
                  </span>
                </div>
                <p className="text-[11px] text-zinc-400">
                  CLAP query: {audioMatch.searchQueriesUsed[0]}
                </p>
              </div>
            </div>

            <div className="grid gap-5 md:grid-cols-2">
              <div className="space-y-2.5">
                <h3 className="font-medium text-zinc-200">
                  Music Recommendations ({audioMatch.musicMatches.length})
                </h3>
                {audioMatch.musicMatches.length === 0 ? (
                  <p className="text-zinc-500">No local music tracks indexed yet.</p>
                ) : (
                  audioMatch.musicMatches.map((rec) => (
                    <AudioMatchRow
                      key={rec.clip.id}
                      rec={rec}
                      playingId={playingId}
                      onTogglePlay={toggleAudition}
                      onReveal={onReveal}
                    />
                  ))
                )}
              </div>

              <div className="space-y-2.5">
                <h3 className="font-medium text-zinc-200">
                  SFX &amp; Transition Hits ({audioMatch.sfxMatches.length})
                </h3>
                {audioMatch.sfxMatches.length === 0 ? (
                  <p className="text-zinc-500">No local SFX indexed yet.</p>
                ) : (
                  audioMatch.sfxMatches.map((rec) => (
                    <AudioMatchRow
                      key={rec.clip.id}
                      rec={rec}
                      playingId={playingId}
                      onTogglePlay={toggleAudition}
                      onReveal={onReveal}
                    />
                  ))
                )}
              </div>
            </div>

            <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/25 p-4 space-y-2">
              <h4 className="font-medium text-zinc-200">Stock Audio Search Keywords</h4>
              <div className="flex flex-wrap gap-2">
                {audioMatch.stockKeywords.map((kw) => (
                  <button
                    key={kw}
                    type="button"
                    onClick={() => copyText(kw)}
                    className="flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-[11px] text-zinc-300 hover:border-zinc-600"
                  >
                    <Copy className="h-3 w-3 text-zinc-500" />
                    {kw}
                  </button>
                ))}
              </div>
            </div>
          </div>
        )}
      </section>
    </main>
  );
}
