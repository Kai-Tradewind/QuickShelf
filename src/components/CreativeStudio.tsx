import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  Clapperboard,
  Copy,
  Eye,
  Film,
  FolderOpen,
  Lightbulb,
  Loader2,
  MessageSquare,
  Music,
  Pause,
  Play,
  RefreshCw,
  Send,
  Sparkles,
  Volume2,
  Wand2,
} from "lucide-react";
import { api } from "../api";
import type {
  AudioMatchResponse,
  AudioRecommendation,
  BrainstormChatMessage,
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
];

const CHAT_QUICK_PROMPTS = [
  "Give me 3 punchier 3-second Reels hooks",
  "Lead Beat 1 with the best 60p slow-mo shots",
  "Suggest a calmer music direction under 100 BPM",
  "How should I transition from A-Roll interview into B-Roll?",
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
          className="w-[2px] rounded-[1px] bg-stone/70"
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
    <div className="flex items-center justify-between gap-3 rounded-[3px] border border-[rgba(239,238,232,0.10)] bg-surface px-3 py-2.5 text-xs hover:border-[rgba(239,238,232,0.24)] transition-colors">
      <div className="flex items-center gap-2.5 min-w-0">
        <button
          type="button"
          onClick={() => onTogglePlay(rec.clip)}
          className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-[3px] border transition-colors ${
            isPlaying
              ? "border-bone bg-bone text-obsidian"
              : "border-[rgba(239,238,232,0.16)] bg-obsidian text-bone hover:border-bone/50"
          }`}
          title={isPlaying ? "Pause" : "Audition"}
        >
          {isPlaying ? <Pause className="h-3.5 w-3.5 fill-current" /> : <Play className="h-3.5 w-3.5 fill-current" />}
        </button>

        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="truncate font-medium text-bone" title={rec.clip.originalFilename}>
              {rec.clip.originalFilename}
            </span>
            {rec.clip.bpm > 0 && (
              <span className="shrink-0 rounded-[2px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-1.5 py-0.5 font-mono text-[10px] text-stone tabular">
                {rec.clip.bpm} BPM
              </span>
            )}
            <span className="shrink-0 rounded-[2px] bg-raised px-1.5 py-0.5 font-mono text-[10px] text-bone tabular">
              {Math.round(rec.score * 100)}%
            </span>
          </div>
          <p className="truncate text-[11px] text-stone">{rec.reason}</p>
        </div>
      </div>

      <div className="flex items-center gap-3 shrink-0">
        <WaveformMini peaks={rec.clip.waveformPeaks} />
        <button
          type="button"
          onClick={() => onReveal(rec.clip.currentPath)}
          title="Reveal file in Explorer"
          className="rounded-[2px] p-1.5 text-stone hover:bg-raised hover:text-bone transition-colors"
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
  const [chatHistory, setChatHistory] = useState<BrainstormChatMessage[]>([]);
  const [chatInput, setChatInput] = useState("");
  const [chatBusy, setChatBusy] = useState(false);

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
      setChatHistory([]);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setLoading(false);
    }
  };

  const handleSendChat = async (applyToBlueprint: boolean, overridePrompt?: string) => {
    const msg = (overridePrompt ?? chatInput).trim();
    if (!msg || chatBusy) return;
    setChatBusy(true);
    if (!overridePrompt) setChatInput("");

    const nextHistory: BrainstormChatMessage[] = [...chatHistory, { role: "user", content: msg }];
    setChatHistory(nextHistory);

    try {
      const res = await api.chatBrainstorm({
        history: chatHistory,
        currentBlueprint: blueprint,
        clipIds: scope === "selected" ? selectedClips.map((c) => c.id) : [],
        projectName: scope === "project" ? selectedProject || null : null,
        editStyle,
        userMessage: msg,
        applyToBlueprint,
      });
      setChatHistory([...nextHistory, { role: "assistant", content: res.reply }]);
      if (res.updatedBlueprint) {
        setBlueprint(res.updatedBlueprint);
        onNotify("Blueprint and Resolve timeline order updated");
      }
    } catch (e) {
      onNotify(String(e));
    } finally {
      setChatBusy(false);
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
    <main className="flex flex-1 overflow-hidden bg-obsidian">
      {/* Left Creative Brief Panel */}
      <aside className="flex w-88 shrink-0 flex-col border-r border-[rgba(239,238,232,0.11)] bg-surface">
        <div className="flex-1 overflow-y-auto p-5 space-y-5 text-xs">
          <div className="space-y-1">
            <span className="font-mono text-[10px] text-ash">03 · Editorial Desk</span>
            <h1 className="font-display text-2xl leading-none text-bone">Creative Studio</h1>
            <p className="text-[11px] text-stone leading-relaxed">
              Plan cut rhythm, match local Music &amp; SFX, and brainstorm edits grounded strictly in
              your indexed clips.
            </p>
          </div>

          {/* Mode Switcher */}
          <div className="grid grid-cols-2 gap-1 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian p-0.5">
            <button
              type="button"
              onClick={() => setMode("blueprint")}
              className={`rounded-[2px] py-1.5 text-xs transition-colors ${
                mode === "blueprint"
                  ? "bg-bone text-obsidian font-medium"
                  : "text-stone hover:text-bone"
              }`}
            >
              Edit Blueprint
            </button>
            <button
              type="button"
              onClick={() => setMode("audio")}
              className={`rounded-[2px] py-1.5 text-xs transition-colors ${
                mode === "audio"
                  ? "bg-bone text-obsidian font-medium"
                  : "text-stone hover:text-bone"
              }`}
            >
              Audio Matcher
            </button>
          </div>

          {/* 01 · Source Material */}
          <div className="space-y-2 border-t border-[rgba(239,238,232,0.08)] pt-4">
            <div className="flex items-center justify-between">
              <label className="text-[11px] font-medium text-bone">1 · Footage Context</label>
              <span className="font-mono text-[10px] text-ash">Source clips</span>
            </div>
            <div className="grid grid-cols-2 gap-1.5">
              <button
                type="button"
                onClick={() => setScope("project")}
                className={`rounded-[3px] border py-1.5 text-xs transition-colors ${
                  scope === "project"
                    ? "border-bone/60 bg-raised text-bone font-medium"
                    : "border-[rgba(239,238,232,0.11)] text-stone hover:text-bone"
                }`}
              >
                Whole Project
              </button>
              <button
                type="button"
                disabled={selectedClips.length === 0}
                onClick={() => setScope("selected")}
                className={`rounded-[3px] border py-1.5 text-xs transition-colors disabled:opacity-40 ${
                  scope === "selected"
                    ? "border-bone/60 bg-raised text-bone font-medium"
                    : "border-[rgba(239,238,232,0.11)] text-stone hover:text-bone"
                }`}
              >
                Selected ({selectedClips.length})
              </button>
            </div>

            {scope === "project" && (
              <select
                value={selectedProject}
                onChange={(e) => setSelectedProject(e.target.value)}
                className="w-full rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2.5 py-1.5 text-bone focus:outline-none"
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

          {/* 02 · Edit Style */}
          {mode === "blueprint" && (
            <div className="space-y-2 border-t border-[rgba(239,238,232,0.08)] pt-4">
              <label className="block text-[11px] font-medium text-bone">2 · Edit Structure</label>
              <div className="space-y-1">
                {EDIT_STYLES.map((st) => (
                  <button
                    key={st.value}
                    type="button"
                    onClick={() => setEditStyle(st.value)}
                    className={`w-full rounded-[3px] border px-2.5 py-2 text-left transition-colors ${
                      editStyle === st.value
                        ? "border-bone/50 bg-raised text-bone"
                        : "border-[rgba(239,238,232,0.09)] bg-obsidian text-stone hover:border-[rgba(239,238,232,0.2)] hover:text-bone"
                    }`}
                  >
                    <div className="font-medium">{st.label}</div>
                    <div className="text-[10px] text-ash">{st.hint}</div>
                  </button>
                ))}
              </div>
            </div>
          )}

          {/* 03 · Creative Direction */}
          <div className="space-y-2 border-t border-[rgba(239,238,232,0.08)] pt-4">
            <label className="block text-[11px] font-medium text-bone">
              {mode === "audio" ? "2 · Sound & Mood Direction" : "3 · Creative Goal & Mood"}
            </label>
            <textarea
              rows={3}
              value={creativeGoal}
              onChange={(e) => setCreativeGoal(e.target.value)}
              placeholder='Describe pacing or mood, e.g. "Warm year-end recap building into an energetic beat drop"'
              className="w-full rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2.5 py-2 text-bone placeholder-ash focus:border-bone/45 focus:outline-none resize-none"
            />
            <div className="flex flex-wrap gap-1">
              {VIBE_PRESETS.map((preset) => (
                <button
                  key={preset}
                  type="button"
                  onClick={() => setCreativeGoal(preset)}
                  className="truncate max-w-full rounded-[2px] border border-[rgba(239,238,232,0.10)] bg-obsidian px-2 py-0.5 text-[10px] text-stone hover:border-[rgba(239,238,232,0.24)] hover:text-bone transition-colors"
                >
                  {preset}
                </button>
              ))}
            </div>
          </div>

          {mode === "audio" ? (
            <div className="space-y-1.5">
              <label className="block text-[11px] text-stone">Target Tempo (BPM, optional)</label>
              <input
                type="number"
                min={60}
                max={180}
                value={targetBpm}
                onChange={(e) => setTargetBpm(e.target.value)}
                placeholder="Auto from footage & vibe (e.g. 120)"
                className="w-full rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2.5 py-1.5 font-mono text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
              />
            </div>
          ) : (
            <>
              <div className="space-y-1.5">
                <label className="block text-[11px] text-stone">
                  Specific Question (optional)
                </label>
                <input
                  type="text"
                  value={userQuestion}
                  onChange={(e) => setUserQuestion(e.target.value)}
                  placeholder='e.g. "How should I bridge the interview into party B-Roll?"'
                  className="w-full rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2.5 py-1.5 text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
                />
              </div>

              <label className="flex items-center justify-between rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian px-3 py-2.5 cursor-pointer">
                <div className="min-w-0 pr-2">
                  <div className="flex items-center gap-1.5 text-[11px] font-medium text-bone">
                    <span
                      className={`h-1.5 w-1.5 rounded-full ${
                        llmStatus?.available ? "bg-emerald-400" : "bg-ash"
                      }`}
                    />
                    Generative Local LLM
                  </div>
                  <div className="truncate font-mono text-[10px] text-ash">
                    {llmStatus?.available
                      ? `Ollama · ${llmStatus.activeModel}`
                      : "Optional · Enable Ollama in Settings"}
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={useLocalLlm}
                  onChange={(e) => setUseLocalLlm(e.target.checked)}
                  className="accent-crimson"
                />
              </label>
            </>
          )}
        </div>

        <div className="border-t border-[rgba(239,238,232,0.11)] p-4">
          <button
            type="button"
            disabled={loading}
            onClick={mode === "blueprint" ? handleRunBlueprint : handleRunAudioMatch}
            className="flex w-full items-center justify-center gap-2 rounded-[3px] bg-bone py-2 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-50 transition-colors"
          >
            {loading ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Wand2 className="h-3.5 w-3.5" />
            )}
            {loading
              ? "Analyzing Footage & Audio"
              : mode === "blueprint"
                ? "Generate Edit Blueprint"
                : "Find Matching Audio"}
          </button>
        </div>
      </aside>

      {/* Right Storyboard & Audio Canvas */}
      <section className="flex-1 overflow-y-auto p-6">
        {mode === "blueprint" ? (
          !blueprint ? (
            <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
              <div className="rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4 text-stone">
                <Lightbulb className="h-5 w-5" />
              </div>
              <div className="space-y-1.5 max-w-md">
                <h2 className="font-display text-2xl text-bone">
                  Storyboard before touching the timeline
                </h2>
                <p className="text-xs text-stone leading-relaxed">
                  QuickShelf combines your CLIP visual embeddings, slow-mo FPS mix, Whisper speech
                  quotes, indexed client briefs, and local Ollama LLM to draft a grounded
                  beat-by-beat edit blueprint ready for DaVinci Resolve.
                </p>
              </div>
            </div>
          ) : (
            <div className="mx-auto max-w-4xl space-y-6 text-xs">
              {/* Blueprint Header Strip */}
              <div className="flex flex-wrap items-start justify-between gap-4 rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4">
                <div className="space-y-2 min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="rounded-[2px] bg-bone px-2 py-0.5 text-[11px] font-medium text-obsidian">
                      {blueprint.moodProfile}
                    </span>
                    <span className="rounded-[2px] border border-[rgba(239,238,232,0.16)] bg-obsidian px-2 py-0.5 font-mono text-[11px] text-bone tabular">
                      {blueprint.targetBpm}
                    </span>
                    {blueprint.visionClipsSeen && blueprint.visionClipsSeen.length > 0 && (
                      <span
                        className="flex items-center gap-1 rounded-[2px] border border-emerald-500/35 bg-emerald-950/35 px-2 py-0.5 font-mono text-[10px] text-emerald-300"
                        title={`Vision model inspected Rec.709 filmstrips: ${blueprint.visionClipsSeen.join(", ")}`}
                      >
                        <Eye className="h-3 w-3" />
                        Inspected {blueprint.visionClipsSeen.length} filmstrips
                      </span>
                    )}
                    <span className="font-mono text-[10px] text-ash">{blueprint.engineUsed}</span>
                  </div>
                  <p className="text-xs text-bone/90 leading-relaxed">{blueprint.summary}</p>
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
                    className="flex shrink-0 items-center gap-1.5 rounded-[3px] bg-crimson px-3.5 py-2 text-xs font-medium text-bone hover:bg-crimson-hover transition-colors"
                  >
                    <Clapperboard className="h-3.5 w-3.5" />
                    Send Blueprint to Resolve
                  </button>
                )}
              </div>

              {/* Project Brief Highlights */}
              {blueprint.briefHighlights.length > 0 && (
                <div className="rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4 space-y-1.5">
                  <div className="font-mono text-[10px] text-stone">Indexed Project Briefs</div>
                  {blueprint.briefHighlights.map((h, i) => (
                    <p key={i} className="text-[11px] text-bone/85 leading-relaxed">
                      {h}
                    </p>
                  ))}
                </div>
              )}

              {/* Creative Director Note */}
              {blueprint.llmNotes && (
                <div className="rounded-[4px] border-l-2 border-crimson border-y border-r border-y-[rgba(239,238,232,0.10)] border-r-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-1.5">
                  <div className="flex items-center gap-1.5 text-xs font-medium text-bone">
                    <Sparkles className="h-3.5 w-3.5 text-crimson" />
                    Director Note
                  </div>
                  <div className="whitespace-pre-wrap text-xs text-stone leading-relaxed">
                    {blueprint.llmNotes}
                  </div>
                </div>
              )}

              {/* Beat-by-Beat Storyboard */}
              <div className="space-y-3">
                <div className="flex items-center justify-between">
                  <h3 className="font-display text-xl text-bone">Beat-by-Beat Sequence</h3>
                  <span className="font-mono text-[10px] text-ash">
                    Click any clip to screen in Lightbox
                  </span>
                </div>
                <div className="grid gap-3">
                  {blueprint.beats.map((beat) => (
                    <div
                      key={beat.title}
                      className="rounded-[4px] border border-[rgba(239,238,232,0.11)] bg-surface p-4 space-y-3"
                    >
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <span className="font-medium text-bone">{beat.title}</span>
                        <span className="rounded-[2px] bg-obsidian px-2 py-0.5 font-mono text-[10px] text-stone border border-[rgba(239,238,232,0.10)] tabular">
                          {beat.timeRange}
                        </span>
                      </div>
                      <p className="text-stone leading-relaxed">{beat.pacingNote}</p>
                      <p className="flex items-center gap-1.5 font-mono text-[10px] text-ash">
                        <Music className="h-3 w-3 shrink-0" />
                        {beat.audioCue}
                      </p>

                      {beat.recommendedClips.length > 0 && (
                        <div className="flex flex-wrap gap-2 pt-1">
                          {beat.recommendedClips.map((c) => {
                            const thumb = c.filmstripPath ? convertFileSrc(c.filmstripPath) : null;
                            return (
                              <button
                                key={c.id}
                                type="button"
                                onClick={() => onOpenLightbox(c)}
                                className="group flex items-center gap-2.5 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian pr-2.5 overflow-hidden text-left hover:border-bone/45 transition-colors"
                              >
                                {thumb ? (
                                  <div
                                    className="h-10 w-16 shrink-0 bg-no-repeat bg-cover"
                                    style={{
                                      backgroundImage: `url("${thumb}")`,
                                      backgroundSize: "400% 100%",
                                      backgroundPosition: "33.3% 0%",
                                    }}
                                  />
                                ) : (
                                  <div className="flex h-10 w-12 shrink-0 items-center justify-center bg-raised text-ash">
                                    <Film className="h-3.5 w-3.5" />
                                  </div>
                                )}
                                <div className="py-1 min-w-0">
                                  <div className="font-mono text-[11px] text-bone">
                                    {c.originalFilename}
                                  </div>
                                  <div className="font-mono text-[10px] text-ash tabular">
                                    {c.aiRole || "Clip"} · {Math.round(c.fps)}p ·{" "}
                                    {Math.round(c.durationSec)}s
                                  </div>
                                </div>
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              </div>

              {/* Hooks, Pacing & Transitions */}
              <div className="grid gap-3 md:grid-cols-3">
                <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-2">
                  <h4 className="font-medium text-bone">Hook Angles</h4>
                  <ul className="space-y-2 text-[11px] text-stone leading-relaxed">
                    {blueprint.hookIdeas.map((item, i) => (
                      <li key={i}>• {item}</li>
                    ))}
                  </ul>
                </div>

                <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-2">
                  <h4 className="font-medium text-bone">Pacing &amp; Resolve Tips</h4>
                  <ul className="space-y-2 text-[11px] text-stone leading-relaxed">
                    {blueprint.pacingTips.map((item, i) => (
                      <li key={i}>• {item}</li>
                    ))}
                  </ul>
                </div>

                <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-2">
                  <h4 className="font-medium text-bone">Transitions &amp; Sound</h4>
                  <ul className="space-y-2 text-[11px] text-stone leading-relaxed">
                    {blueprint.transitionIdeas.map((item, i) => (
                      <li key={i}>• {item}</li>
                    ))}
                  </ul>
                </div>
              </div>

              {/* Matched Local Audio */}
              <div className="grid gap-4 md:grid-cols-2">
                <div className="space-y-2">
                  <h4 className="flex items-center gap-1.5 font-medium text-bone">
                    <Music className="h-3.5 w-3.5 text-stone" />
                    Matched Music Beds ({blueprint.recommendedMusic.length})
                  </h4>
                  {blueprint.recommendedMusic.length === 0 ? (
                    <p className="rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-surface p-3 text-[11px] text-ash">
                      No local music indexed yet. Stage your music folder or use the stock prompts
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
                  <h4 className="flex items-center gap-1.5 font-medium text-bone">
                    <Volume2 className="h-3.5 w-3.5 text-stone" />
                    Matched SFX &amp; Transitions ({blueprint.recommendedSfx.length})
                  </h4>
                  {blueprint.recommendedSfx.length === 0 ? (
                    <p className="rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-surface p-3 text-[11px] text-ash">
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

              {/* Stock Audio Search Ideas */}
              <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-2">
                <h4 className="font-medium text-bone">
                  Stock Audio Prompts (Artlist / Epidemic / Pixabay)
                </h4>
                <div className="flex flex-wrap gap-2">
                  {blueprint.stockAudioPrompts.map((kw) => (
                    <button
                      key={kw}
                      type="button"
                      onClick={() => copyText(kw)}
                      className="flex items-center gap-1.5 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian px-2.5 py-1.5 text-[11px] text-stone hover:border-bone/40 hover:text-bone transition-colors"
                    >
                      <Copy className="h-3 w-3 text-ash" />
                      {kw}
                    </button>
                  ))}
                </div>
              </div>

              {/* Interactive Multi-Turn Creative Chat */}
              <div className="rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2 font-medium text-bone">
                    <MessageSquare className="h-3.5 w-3.5 text-stone" />
                    Interactive Creative Chat
                  </div>
                  <span className="font-mono text-[10px] text-ash">
                    {llmStatus?.available
                      ? `Connected · ${llmStatus.activeModel}`
                      : "Start Ollama in Settings for live generative revisions"}
                  </span>
                </div>

                {chatHistory.length === 0 ? (
                  <div className="flex flex-wrap gap-1.5">
                    {CHAT_QUICK_PROMPTS.map((q) => (
                      <button
                        key={q}
                        type="button"
                        disabled={chatBusy}
                        onClick={() => handleSendChat(false, q)}
                        className="rounded-[2px] border border-[rgba(239,238,232,0.11)] bg-obsidian px-2.5 py-1 text-[11px] text-stone hover:border-bone/40 hover:text-bone disabled:opacity-40 transition-colors"
                      >
                        {q}
                      </button>
                    ))}
                  </div>
                ) : (
                  <div className="max-h-72 overflow-y-auto space-y-2.5 pr-1">
                    {chatHistory.map((m, idx) => (
                      <div
                        key={idx}
                        className={`rounded-[3px] px-3 py-2 text-xs leading-relaxed whitespace-pre-wrap ${
                          m.role === "user"
                            ? "ml-10 border border-[rgba(239,238,232,0.18)] bg-raised text-bone"
                            : "mr-6 border border-[rgba(239,238,232,0.09)] bg-obsidian text-stone"
                        }`}
                      >
                        {m.content}
                      </div>
                    ))}
                  </div>
                )}

                <div className="flex items-center gap-2 pt-1">
                  <input
                    type="text"
                    value={chatInput}
                    onChange={(e) => setChatInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey) {
                        e.preventDefault();
                        handleSendChat(false);
                      }
                    }}
                    placeholder='Ask for ideas or request a change (e.g. "Lead Beat 1 with C0042 and tighten cuts")'
                    className="flex-1 rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-3 py-1.5 text-xs text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
                  />
                  <button
                    type="button"
                    disabled={chatBusy || !chatInput.trim()}
                    onClick={() => handleSendChat(false)}
                    className="flex items-center gap-1.5 rounded-[3px] border border-[rgba(239,238,232,0.16)] bg-raised px-3 py-1.5 text-xs text-bone hover:border-bone/45 disabled:opacity-40 transition-colors"
                    title="Discussion only — keeps your current Blueprint cards unchanged"
                  >
                    {chatBusy ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Send className="h-3.5 w-3.5" />
                    )}
                    Ask
                  </button>
                  <button
                    type="button"
                    disabled={chatBusy || !chatInput.trim()}
                    onClick={() => handleSendChat(true)}
                    className="flex items-center gap-1.5 rounded-[3px] bg-bone px-3 py-1.5 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-40 transition-colors"
                    title="Rewrites the Beat-by-Beat Blueprint and updates DaVinci Resolve export order"
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${chatBusy ? "animate-spin" : ""}`} />
                    Revise Blueprint
                  </button>
                </div>
                <p className="text-[10px] text-ash">
                  <strong className="font-medium text-stone">Ask</strong> discusses ideas without
                  changing your storyboard ·{" "}
                  <strong className="font-medium text-stone">Revise Blueprint</strong> rewrites the
                  beats and updates Resolve export order.
                </p>
              </div>
            </div>
          )
        ) : !audioMatch ? (
          <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
            <div className="rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4 text-stone">
              <Music className="h-5 w-5" />
            </div>
            <div className="space-y-1.5 max-w-md">
              <h2 className="font-display text-2xl text-bone">Cross-Modal Audio Matcher</h2>
              <p className="text-xs text-stone leading-relaxed">
                Describe the sonic mood—or let QuickShelf read your footage&apos;s visual vibe—to
                rank local Music tracks and transition SFX by CLAP similarity and BPM.
              </p>
            </div>
          </div>
        ) : (
          <div className="mx-auto max-w-4xl space-y-5 text-xs">
            <div className="rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4 space-y-1.5">
              <div className="flex items-center gap-2">
                <span className="rounded-[2px] bg-bone px-2 py-0.5 text-[11px] font-medium text-obsidian">
                  {audioMatch.inferredMood}
                </span>
                <span className="rounded-[2px] border border-[rgba(239,238,232,0.16)] bg-obsidian px-2 py-0.5 font-mono text-[11px] text-bone tabular">
                  {audioMatch.targetBpmRange}
                </span>
              </div>
              <p className="font-mono text-[10px] text-ash">
                CLAP query: {audioMatch.searchQueriesUsed[0]}
              </p>
            </div>

            <div className="grid gap-5 md:grid-cols-2">
              <div className="space-y-2.5">
                <h3 className="font-medium text-bone">
                  Music Recommendations ({audioMatch.musicMatches.length})
                </h3>
                {audioMatch.musicMatches.length === 0 ? (
                  <p className="text-ash">No local music tracks indexed yet.</p>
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
                <h3 className="font-medium text-bone">
                  SFX &amp; Transition Hits ({audioMatch.sfxMatches.length})
                </h3>
                {audioMatch.sfxMatches.length === 0 ? (
                  <p className="text-ash">No local SFX indexed yet.</p>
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

            <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-2">
              <h4 className="font-medium text-bone">Stock Audio Search Keywords</h4>
              <div className="flex flex-wrap gap-2">
                {audioMatch.stockKeywords.map((kw) => (
                  <button
                    key={kw}
                    type="button"
                    onClick={() => copyText(kw)}
                    className="flex items-center gap-1.5 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian px-2.5 py-1.5 text-[11px] text-stone hover:border-bone/40 hover:text-bone transition-colors"
                  >
                    <Copy className="h-3 w-3 text-ash" />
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
