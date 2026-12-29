import { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  ArrowDown,
  ArrowUp,
  BookMarked,
  Bot,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clapperboard,
  Copy,
  Cpu,
  Eye,
  Film,
  FolderOpen,
  Lightbulb,
  Loader2,
  MessageSquare,
  Music,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Scissors,
  Send,
  Sparkles,
  ThumbsDown,
  ThumbsUp,
  Trash2,
  Volume2,
  Wand2,
} from "lucide-react";
import { api } from "../api";
import type {
  AgentRoughCutResponse,
  AudioMatchResponse,
  AudioRecommendation,
  BrainstormChatMessage,
  BrainstormRequest,
  BrainstormResponse,
  ClipRecord,
  EditorialMemoryRule,
  LocalLlmStatus,
  ResolveChapterMarker,
  ResolveRoughCutItem,
  RoughCutClip,
} from "../types";

interface CreativeStudioProps {
  existingProjects: string[];
  selectedClips: ClipRecord[];
  onOpenLightbox: (clip: ClipRecord) => void;
  onReveal: (path: string) => void;
  onExportBlueprintToResolve: (
    clipIds: string[],
    timelineName: string,
    markers: ResolveChapterMarker[],
    roughCutItems?: ResolveRoughCutItem[]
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

const RUNTIME_PRESETS = [
  { sec: 20, label: "20s Reel" },
  { sec: 45, label: "45s Highlight" },
  { sec: 90, label: "90s Recap" },
  { sec: 150, label: "2.5m Story" },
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
  onApproveAudio,
}: {
  rec: AudioRecommendation;
  playingId: string | null;
  onTogglePlay: (clip: ClipRecord) => void;
  onReveal: (path: string) => void;
  onApproveAudio?: (clip: ClipRecord) => void;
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

      <div className="flex items-center gap-2 shrink-0">
        <WaveformMini peaks={rec.clip.waveformPeaks} />
        {onApproveAudio && (
          <button
            type="button"
            onClick={() => onApproveAudio(rec.clip)}
            title="Like track — teaches Studio your audio taste"
            className="rounded-[2px] p-1.5 text-stone hover:bg-raised hover:text-emerald-400 transition-colors"
          >
            <ThumbsUp className="h-3.5 w-3.5" />
          </button>
        )}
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
  const [mode, setMode] = useState<"agent" | "blueprint" | "audio" | "memory">("agent");
  const [scope, setScope] = useState<"selected" | "project">(
    selectedClips.length > 0 ? "selected" : "project"
  );
  const [selectedProject, setSelectedProject] = useState<string>(existingProjects[0] ?? "");
  const [editStyle, setEditStyle] = useState<BrainstormRequest["editStyle"]>("corporate_recap");
  const [targetDurationSec, setTargetDurationSec] = useState<number>(45);
  const [creativeGoal, setCreativeGoal] = useState("");
  const [userQuestion, setUserQuestion] = useState("");
  const [targetBpm, setTargetBpm] = useState<string>("");
  const [useLocalLlm, setUseLocalLlm] = useState(true);
  const [llmStatus, setLlmStatus] = useState<LocalLlmStatus | null>(null);

  const [loading, setLoading] = useState(false);
  const [agentResult, setAgentResult] = useState<AgentRoughCutResponse | null>(null);
  const [roughCutCuts, setRoughCutCuts] = useState<RoughCutClip[]>([]);
  const [showTrace, setShowTrace] = useState(true);
  const [approvedIds, setApprovedIds] = useState<Set<string>>(new Set());

  const [blueprint, setBlueprint] = useState<BrainstormResponse | null>(null);
  const [audioMatch, setAudioMatch] = useState<AudioMatchResponse | null>(null);
  const [chatHistory, setChatHistory] = useState<BrainstormChatMessage[]>([]);
  const [chatInput, setChatInput] = useState("");
  const [chatBusy, setChatBusy] = useState(false);

  // Persistent Editorial Memory state
  const [memoryRules, setMemoryRules] = useState<EditorialMemoryRule[]>([]);
  const [newRuleScope, setNewRuleScope] = useState<string>("global");
  const [newRuleCategory, setNewRuleCategory] = useState<string>("pacing");
  const [newRuleText, setNewRuleText] = useState<string>("");

  const audioElRef = useRef<HTMLAudioElement | null>(null);
  const [playingId, setPlayingId] = useState<string | null>(null);

  useEffect(() => {
    if (!selectedProject && existingProjects.length > 0) {
      setSelectedProject(existingProjects[0]);
    }
  }, [existingProjects, selectedProject]);

  const refreshMemory = useCallback(async () => {
    try {
      const rules = await api.listEditorialMemory(null);
      setMemoryRules(rules);
    } catch {
      // ignore
    }
  }, []);

  useEffect(() => {
    refreshMemory();
    api
      .probeLocalLlm()
      .then((s) => {
        setLlmStatus(s);
        setUseLocalLlm(s.available);
      })
      .catch(() => {});
  }, [refreshMemory]);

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

  // ── 1. Run Bounded Local Editorial Agent (NPU CLIP + RTX 5050 LLM/VLM + CPU CLAP + Memory) ──
  const handleRunAgent = async () => {
    setLoading(true);
    try {
      const res = await api.runEditorialAgent({
        clipIds: scope === "selected" ? selectedClips.map((c) => c.id) : [],
        projectName: scope === "project" ? selectedProject || null : null,
        editStyle,
        targetDurationSec,
        creativeGoal:
          creativeGoal.trim() || EDIT_STYLES.find((e) => e.value === editStyle)?.hint || "",
        useLocalLlm,
        maxSteps: 6,
      });
      setAgentResult(res);
      setRoughCutCuts(res.roughCut);
      setApprovedIds(new Set());
      setShowTrace(true);
    } catch (e) {
      onNotify(String(e));
    } finally {
      setLoading(false);
    }
  };

  // Interactive Rough Cut Editing & Taste Learning
  const moveRoughCut = (idx: number, delta: -1 | 1) => {
    const nextIdx = idx + delta;
    if (nextIdx < 0 || nextIdx >= roughCutCuts.length) return;
    const copy = [...roughCutCuts];
    const [item] = copy.splice(idx, 1);
    copy.splice(nextIdx, 0, item);
    setRoughCutCuts(copy);
  };

  const updateRoughCutItem = (idx: number, patch: Partial<RoughCutClip>) => {
    setRoughCutCuts((prev) => prev.map((item, i) => (i === idx ? { ...item, ...patch } : item)));
  };

  const handleFeedback = async (
    clip: ClipRecord,
    signal: "approve" | "reject",
    removeIdx?: number
  ) => {
    try {
      const learned = await api.recordRoughCutFeedback({
        clipId: clip.id,
        projectName: scope === "project" ? selectedProject || null : clip.projectOrTopic || null,
        editStyle,
        signal,
      });
      if (signal === "approve") {
        setApprovedIds((prev) => new Set(prev).add(clip.id));
        onNotify(
          learned
            ? `Learned preference: "${learned.ruleText}"`
            : `Approved ${clip.originalFilename} — updated local taste profile`
        );
      } else {
        if (removeIdx !== undefined) {
          setRoughCutCuts((prev) => prev.filter((_, i) => i !== removeIdx));
        }
        onNotify(
          learned
            ? `Removed & learned: "${learned.ruleText}"`
            : `Removed ${clip.originalFilename} from rough cut`
        );
      }
      refreshMemory();
    } catch (e) {
      onNotify(String(e));
    }
  };

  const handleExportAgentRoughCut = () => {
    if (!agentResult || roughCutCuts.length === 0) return;

    // Recompute exact beat chapter markers from any user-edited trims/order
    const markers: ResolveChapterMarker[] = [];
    const roughItems: ResolveRoughCutItem[] = [];
    const orderedIds: string[] = [];
    let offset = 0;
    let lastBeat = "";

    for (const item of roughCutCuts) {
      if (item.beatTitle !== lastBeat) {
        markers.push({
          title: item.beatTitle,
          offsetSec: Math.round(offset * 10) / 10,
          note: item.transitionNote,
        });
        lastBeat = item.beatTitle;
      }
      const srcDur = Math.max(0.5, item.outSec - item.inSec);
      const tlDur = srcDur / (Math.max(25, Math.min(200, item.speedPercent)) / 100);
      offset += tlDur;

      orderedIds.push(item.clip.id);
      roughItems.push({
        clipId: item.clip.id,
        inSec: item.inSec,
        outSec: item.outSec,
        speedPercent: item.speedPercent,
        beatTitle: item.beatTitle,
        note: `${item.whySelected} · ${item.transitionNote}`,
      });
    }

    if (agentResult.recommendedMusic[0]) {
      orderedIds.push(agentResult.recommendedMusic[0].clip.id);
    }
    if (agentResult.recommendedSfx[0]) {
      orderedIds.push(agentResult.recommendedSfx[0].clip.id);
    }

    onExportBlueprintToResolve(
      orderedIds,
      `${selectedProject || "Agent"}_RoughCut`,
      markers,
      roughItems
    );
  };

  // Computed live rough-cut duration
  const liveRoughCutSec = roughCutCuts.reduce((acc, item) => {
    const srcDur = Math.max(0.5, item.outSec - item.inSec);
    return acc + srcDur / (Math.max(25, Math.min(200, item.speedPercent)) / 100);
  }, 0);

  // ── 2. Blueprint & Multi-Turn Chat ──
  const handleRunBlueprint = async () => {
    setLoading(true);
    try {
      const res = await api.generateEditBlueprint({
        clipIds: scope === "selected" ? selectedClips.map((c) => c.id) : [],
        projectName: scope === "project" ? selectedProject || null : null,
        editStyle,
        creativeGoal:
          creativeGoal.trim() || EDIT_STYLES.find((e) => e.value === editStyle)?.hint || "",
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

  // ── 3. Audio Matcher ──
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

  // ── 4. Editorial Memory CRUD ──
  const handleAddMemoryRule = async () => {
    if (!newRuleText.trim()) return;
    try {
      await api.addEditorialMemory(newRuleScope, newRuleCategory, newRuleText.trim());
      setNewRuleText("");
      await refreshMemory();
      onNotify("Saved style rule to local Editorial Memory");
    } catch (e) {
      onNotify(String(e));
    }
  };

  const copyText = (text: string) => {
    navigator.clipboard?.writeText(text);
    onNotify("Copied prompt to clipboard");
  };

  const enabledRulesCount = memoryRules.filter((r) => r.enabled).length;

  return (
    <main className="flex flex-1 overflow-hidden bg-obsidian">
      {/* Left Creative Brief & Agent Control Rail */}
      <aside className="flex w-88 shrink-0 flex-col border-r border-[rgba(239,238,232,0.11)] bg-surface">
        <div className="flex-1 overflow-y-auto p-5 space-y-5 text-xs">
          <div className="space-y-1">
            <span className="font-mono text-[10px] text-ash">03 · Agentic Editorial Desk</span>
            <h1 className="font-display text-2xl leading-none text-bone">Creative Studio</h1>
            <p className="text-[11px] text-stone leading-relaxed">
              Local editorial agent scoped strictly to QuickShelf—orchestrating NPU CLIP, RTX 5050
              Vision LLM, CLAP audio &amp; learned taste to assemble Resolve rough cuts.
            </p>
          </div>

          {/* 4-Mode Switcher */}
          <div className="grid grid-cols-2 gap-1 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian p-0.5">
            {(
              [
                ["agent", "Rough Cut Agent"],
                ["blueprint", "Blueprint & Chat"],
                ["audio", "Audio Matcher"],
                ["memory", `Memory (${enabledRulesCount})`],
              ] as const
            ).map(([k, label]) => (
              <button
                key={k}
                type="button"
                onClick={() => setMode(k)}
                className={`rounded-[2px] py-1.5 text-[11px] transition-colors ${
                  mode === k
                    ? "bg-bone text-obsidian font-medium"
                    : "text-stone hover:text-bone"
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          {mode !== "memory" && (
            <>
              {/* 1 · Source Material */}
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

              {/* 2 · Format & Target Runtime */}
              {(mode === "agent" || mode === "blueprint") && (
                <div className="space-y-2.5 border-t border-[rgba(239,238,232,0.08)] pt-4">
                  <label className="block text-[11px] font-medium text-bone">
                    2 · Edit Structure
                  </label>
                  <div className="space-y-1">
                    {EDIT_STYLES.map((st) => (
                      <button
                        key={st.value}
                        type="button"
                        onClick={() => setEditStyle(st.value)}
                        className={`w-full rounded-[3px] border px-2.5 py-1.5 text-left transition-colors ${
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

                  {mode === "agent" && (
                    <div className="space-y-1.5 pt-1">
                      <div className="flex items-center justify-between">
                        <span className="text-[11px] text-stone">Target Rough Cut Runtime</span>
                        <span className="font-mono text-[11px] text-bone tabular">
                          {targetDurationSec}s
                        </span>
                      </div>
                      <div className="grid grid-cols-4 gap-1">
                        {RUNTIME_PRESETS.map((p) => (
                          <button
                            key={p.sec}
                            type="button"
                            onClick={() => setTargetDurationSec(p.sec)}
                            className={`rounded-[2px] border py-1 font-mono text-[10px] transition-colors ${
                              targetDurationSec === p.sec
                                ? "border-bone/60 bg-raised text-bone"
                                : "border-[rgba(239,238,232,0.10)] bg-obsidian text-ash hover:text-bone"
                            }`}
                          >
                            {p.label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* 3 · Creative Direction */}
              <div className="space-y-2 border-t border-[rgba(239,238,232,0.08)] pt-4">
                <label className="block text-[11px] font-medium text-bone">
                  {mode === "audio" ? "2 · Sound & Mood Direction" : "3 · Creative Brief"}
                </label>
                <textarea
                  rows={3}
                  value={creativeGoal}
                  onChange={(e) => setCreativeGoal(e.target.value)}
                  placeholder='e.g. "Warm year-end recap: open on team energy, anchor with keynote quotes, build into 60p celebration montage"'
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
                  {mode === "blueprint" && (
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
                  )}

                  <label className="flex items-center justify-between rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-obsidian px-3 py-2.5 cursor-pointer">
                    <div className="min-w-0 pr-2">
                      <div className="flex items-center gap-1.5 text-[11px] font-medium text-bone">
                        <span
                          className={`h-1.5 w-1.5 rounded-full ${
                            llmStatus?.available ? "bg-emerald-400" : "bg-ash"
                          }`}
                        />
                        RTX 5050 Local Agent LLM
                      </div>
                      <div className="truncate font-mono text-[10px] text-ash">
                        {llmStatus?.available
                          ? (llmStatus.vramUsedMb ?? 0) > 0
                            ? `${llmStatus.activeModel} · ${(llmStatus.vramUsedMb! / 1024).toFixed(1)} GB VRAM · ${llmStatus.contextLength ? `${Math.round(llmStatus.contextLength / 1024)}K ctx` : "Warm"}`
                            : `Ollama · ${llmStatus.activeModel} (Tool Use + Vision)`
                          : "Offline fallback active · Start Ollama in Settings"}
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
            </>
          )}

          {mode === "memory" && (
            <div className="space-y-3 border-t border-[rgba(239,238,232,0.08)] pt-4">
              <div className="space-y-1">
                <span className="text-[11px] font-medium text-bone">Add Editorial Style Rule</span>
                <p className="text-[10px] text-ash leading-relaxed">
                  Save persistent rules (or let Studio auto-learn from 👍/👎 clicks). Every enabled
                  rule guides future Rough Cut Agent runs.
                </p>
              </div>

              <div className="grid grid-cols-2 gap-1.5">
                <select
                  value={newRuleScope}
                  onChange={(e) => setNewRuleScope(e.target.value)}
                  className="rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2 py-1.5 text-[11px] text-bone focus:outline-none"
                >
                  <option value="global">Scope: Global</option>
                  {existingProjects.map((p) => (
                    <option key={p} value={p}>
                      Project: {p}
                    </option>
                  ))}
                </select>
                <select
                  value={newRuleCategory}
                  onChange={(e) => setNewRuleCategory(e.target.value)}
                  className="rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2 py-1.5 text-[11px] text-bone focus:outline-none"
                >
                  <option value="pacing">Pacing</option>
                  <option value="story">Story</option>
                  <option value="visual">Visual</option>
                  <option value="audio">Audio</option>
                </select>
              </div>

              <textarea
                rows={3}
                value={newRuleText}
                onChange={(e) => setNewRuleText(e.target.value)}
                placeholder='e.g. "Keep Reels hooks under 2.5s and always conform 60p B-Roll to 40%"'
                className="w-full rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2.5 py-2 text-bone placeholder-ash focus:border-bone/45 focus:outline-none resize-none"
              />

              <button
                type="button"
                disabled={!newRuleText.trim()}
                onClick={handleAddMemoryRule}
                className="flex w-full items-center justify-center gap-1.5 rounded-[3px] bg-bone py-2 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-40 transition-colors"
              >
                <Plus className="h-3.5 w-3.5" />
                Save Style Rule
              </button>
            </div>
          )}
        </div>

        {mode !== "memory" && (
          <div className="border-t border-[rgba(239,238,232,0.11)] p-4">
            <button
              type="button"
              disabled={loading}
              onClick={
                mode === "agent"
                  ? handleRunAgent
                  : mode === "blueprint"
                    ? handleRunBlueprint
                    : handleRunAudioMatch
              }
              className="flex w-full items-center justify-center gap-2 rounded-[3px] bg-bone py-2 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-50 transition-colors"
            >
              {loading ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : mode === "agent" ? (
                <Bot className="h-3.5 w-3.5" />
              ) : (
                <Wand2 className="h-3.5 w-3.5" />
              )}
              {loading
                ? mode === "agent"
                  ? "Agent Searching & Assembling Cut"
                  : "Analyzing Footage & Audio"
                : mode === "agent"
                  ? "Run Editorial Agent"
                  : mode === "blueprint"
                    ? "Generate Edit Blueprint"
                    : "Find Matching Audio"}
            </button>
          </div>
        )}
      </aside>

      {/* Right Main Workspace */}
      <section className="flex-1 overflow-y-auto p-6">
        {mode === "agent" ? (
          !agentResult ? (
            <div className="flex h-full flex-col items-center justify-center gap-6 text-center">
              <div className="space-y-2 max-w-lg">
                <span className="font-mono text-[10px] text-ash">
                  Bounded Local Editorial Agent · NPU + RTX 5050 + CPU
                </span>
                <h2 className="font-display text-3xl text-bone">
                  Assemble a trimmed rough cut for Resolve
                </h2>
                <p className="text-xs text-stone leading-relaxed">
                  Instead of a single-shot prompt, QuickShelf&apos;s Editorial Agent actively
                  searches your footage with CLIP on your NPU, reads Whisper dialogue &amp; briefs,
                  inspects Hero Rec.709 filmstrips on your RTX 5050, matches CLAP music/SFX, and
                  outputs a real trimmed FCPXML rough cut with full media handles.
                </p>
              </div>
              <div className="grid max-w-2xl grid-cols-1 gap-3 text-left sm:grid-cols-3 text-xs">
                {[
                  [
                    "NPU · CLIP",
                    "Visual Search & Taste",
                    "Searches across your shoot while boosting clips aligned with your 4–5★ visual taste centroid.",
                  ],
                  [
                    "RTX 5050 · VLM",
                    "Tool Reasoning & Sight",
                    "Plans beats, inspects candidate Rec.709 filmstrips, and critiques pacing & visual flow.",
                  ],
                  [
                    "Resolve · FCPXML",
                    "Real Trimmed Rough Cut",
                    "Sets smart In/Out points, 60p→24p 40% slow-mo timeMaps, beat markers & audio lanes.",
                  ],
                ].map(([tag, title, desc]) => (
                  <div
                    key={tag}
                    className="rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-surface p-3.5 space-y-1"
                  >
                    <span className="font-mono text-[10px] text-crimson">{tag}</span>
                    <div className="font-medium text-bone">{title}</div>
                    <p className="text-[11px] text-stone leading-relaxed">{desc}</p>
                  </div>
                ))}
              </div>
            </div>
          ) : (
            <div className="mx-auto max-w-4xl space-y-5 text-xs">
              {/* Summary & Primary Resolve Export Strip */}
              <div className="flex flex-wrap items-start justify-between gap-4 rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4">
                <div className="space-y-2 min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="rounded-[2px] bg-bone px-2 py-0.5 text-[11px] font-medium text-obsidian">
                      {agentResult.moodProfile}
                    </span>
                    <span className="rounded-[2px] border border-[rgba(239,238,232,0.16)] bg-obsidian px-2 py-0.5 font-mono text-[11px] text-bone tabular">
                      {liveRoughCutSec.toFixed(1)}s / {targetDurationSec}s target
                    </span>
                    <span className="rounded-[2px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-2 py-0.5 font-mono text-[11px] text-stone tabular">
                      {agentResult.targetBpm}
                    </span>
                  </div>
                  <p className="text-xs text-bone/90 leading-relaxed">{agentResult.summary}</p>
                  <p className="font-mono text-[10px] text-ash">{agentResult.engineUsed}</p>
                </div>

                <button
                  type="button"
                  disabled={roughCutCuts.length === 0}
                  onClick={handleExportAgentRoughCut}
                  className="flex shrink-0 items-center gap-1.5 rounded-[3px] bg-crimson px-3.5 py-2 text-xs font-medium text-bone hover:bg-crimson-hover disabled:opacity-40 transition-colors"
                >
                  <Clapperboard className="h-3.5 w-3.5" />
                  Export Rough Cut to Resolve
                </button>
              </div>

              {/* Hardware Orchestration Plan */}
              <div className="flex flex-wrap items-center gap-1.5">
                {agentResult.hardwarePlan.map((line, i) => (
                  <span
                    key={i}
                    className="flex items-center gap-1.5 rounded-[2px] border border-[rgba(239,238,232,0.10)] bg-surface px-2 py-1 font-mono text-[10px] text-stone"
                  >
                    <Cpu className="h-3 w-3 text-ash shrink-0" />
                    {line}
                  </span>
                ))}
              </div>

              {/* Collapsible Transparent Agent Reasoning Trace */}
              <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface overflow-hidden">
                <button
                  type="button"
                  onClick={() => setShowTrace((v) => !v)}
                  className="flex w-full items-center justify-between px-4 py-2.5 text-left hover:bg-raised/40 transition-colors"
                >
                  <div className="flex items-center gap-2 font-medium text-bone">
                    {showTrace ? (
                      <ChevronDown className="h-3.5 w-3.5 text-stone" />
                    ) : (
                      <ChevronRight className="h-3.5 w-3.5 text-stone" />
                    )}
                    <span>Agent Reasoning Trace ({agentResult.trace.length} scoped tool steps)</span>
                  </div>
                  <span className="font-mono text-[10px] text-ash">
                    {agentResult.learnedRulesApplied.length} memory rule
                    {agentResult.learnedRulesApplied.length === 1 ? "" : "s"} applied
                  </span>
                </button>
                {showTrace && (
                  <div className="border-t border-[rgba(239,238,232,0.08)] divide-y divide-[rgba(239,238,232,0.06)] bg-obsidian">
                    {agentResult.trace.map((st) => (
                      <div
                        key={st.step}
                        className="flex flex-wrap items-baseline justify-between gap-2 px-4 py-2 text-[11px]"
                      >
                        <div className="flex items-baseline gap-2.5 min-w-0 flex-1">
                          <span className="font-mono text-[10px] text-crimson tabular">
                            {String(st.step).padStart(2, "0")}
                          </span>
                          <span className="font-mono text-bone">{st.tool}</span>
                          <span className="rounded-[2px] bg-surface px-1.5 py-0.5 font-mono text-[10px] text-stone border border-[rgba(239,238,232,0.08)]">
                            {st.accelerator}
                          </span>
                          <span className="truncate text-ash">{st.inputSummary}</span>
                        </div>
                        <div className="flex items-center gap-2 shrink-0">
                          <span className="text-stone">{st.outputSummary}</span>
                          <span className="font-mono text-[10px] text-ash tabular">
                            {st.durationMs}ms
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {/* Editorial Critic Audit */}
              {agentResult.criticNotes.length > 0 && (
                <div className="rounded-[4px] border-l-2 border-crimson border-y border-r border-y-[rgba(239,238,232,0.10)] border-r-[rgba(239,238,232,0.10)] bg-surface p-3.5 space-y-1">
                  <div className="flex items-center gap-1.5 text-[11px] font-medium text-bone">
                    <CheckCircle2 className="h-3.5 w-3.5 text-crimson" />
                    Editorial Critic Audit
                  </div>
                  {agentResult.criticNotes.map((note, i) => (
                    <p key={i} className="text-[11px] text-stone">
                      • {note}
                    </p>
                  ))}
                </div>
              )}

              {/* Interactive Trimmed Rough Cut Sequence */}
              <div className="space-y-2.5">
                <div className="flex items-center justify-between">
                  <h3 className="flex items-center gap-2 font-display text-xl text-bone">
                    <Scissors className="h-4 w-4 text-crimson" />
                    Rough Cut Assembly ({roughCutCuts.length} trimmed clips)
                  </h3>
                  <span className="font-mono text-[10px] text-ash">
                    Edit In/Out · Reorder · 👍/👎 trains local taste memory
                  </span>
                </div>

                {roughCutCuts.length === 0 ? (
                  <p className="rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-surface p-4 text-ash">
                    No clips remaining in rough cut. Re-run the Editorial Agent to rebuild.
                  </p>
                ) : (
                  <div className="space-y-2">
                    {roughCutCuts.map((item, idx) => {
                      const thumb = item.clip.filmstripPath
                        ? convertFileSrc(item.clip.filmstripPath)
                        : null;
                      const srcDur = Math.max(0.5, item.outSec - item.inSec);
                      const tlDur = srcDur / (Math.max(25, Math.min(200, item.speedPercent)) / 100);
                      const isApproved = approvedIds.has(item.clip.id);

                      return (
                        <div
                          key={`${item.clip.id}-${idx}`}
                          className="flex flex-wrap items-center justify-between gap-3 rounded-[3px] border border-[rgba(239,238,232,0.11)] bg-surface p-3 hover:border-[rgba(239,238,232,0.24)] transition-colors"
                        >
                          <div className="flex items-center gap-3 min-w-0 flex-1">
                            <span className="font-mono text-[11px] text-ash w-5 text-right tabular">
                              {String(idx + 1).padStart(2, "0")}
                            </span>

                            <button
                              type="button"
                              onClick={() => onOpenLightbox(item.clip)}
                              title="Play & inspect in Lightbox"
                              className="relative h-12 w-20 shrink-0 overflow-hidden rounded-[2px] border border-[rgba(239,238,232,0.12)] bg-obsidian"
                            >
                              {thumb ? (
                                <div
                                  className="h-full w-full bg-no-repeat bg-cover"
                                  style={{
                                    backgroundImage: `url("${thumb}")`,
                                    backgroundSize: "400% 100%",
                                    backgroundPosition: "33.3% 0%",
                                  }}
                                />
                              ) : (
                                <div className="flex h-full w-full items-center justify-center text-ash">
                                  <Film className="h-4 w-4" />
                                </div>
                              )}
                            </button>

                            <div className="min-w-0 flex-1 space-y-0.5">
                              <div className="flex flex-wrap items-center gap-2">
                                <span className="font-mono text-xs font-medium text-bone">
                                  {item.clip.originalFilename}
                                </span>
                                <span className="rounded-[2px] bg-raised px-1.5 py-0.5 font-mono text-[10px] text-stone">
                                  {item.beatTitle}
                                </span>
                                <span className="font-mono text-[10px] text-ash tabular">
                                  {Math.round(item.clip.fps)}p · {tlDur.toFixed(1)}s on timeline
                                </span>
                              </div>
                              <p className="text-[11px] text-stone truncate" title={item.whySelected}>
                                {item.whySelected}
                              </p>
                              <p className="font-mono text-[10px] text-ash">
                                Transition: {item.transitionNote}
                              </p>
                            </div>
                          </div>

                          {/* Inline Trim Controls, Speed Conform & Taste Feedback */}
                          <div className="flex flex-wrap items-center gap-2 shrink-0">
                            <div className="flex items-center gap-1 rounded-[2px] border border-[rgba(239,238,232,0.10)] bg-obsidian px-2 py-1 font-mono text-[10px] text-stone">
                              <span>In</span>
                              <input
                                type="number"
                                step={0.5}
                                min={0}
                                max={Math.max(0, item.clip.durationSec - 0.5)}
                                value={item.inSec}
                                onChange={(e) =>
                                  updateRoughCutItem(idx, {
                                    inSec: Math.max(0, Number(e.target.value)),
                                  })
                                }
                                className="w-11 bg-transparent text-bone text-right focus:outline-none tabular"
                              />
                              <span>→</span>
                              <input
                                type="number"
                                step={0.5}
                                min={item.inSec + 0.5}
                                max={Math.max(item.inSec + 0.5, item.clip.durationSec)}
                                value={item.outSec}
                                onChange={(e) =>
                                  updateRoughCutItem(idx, {
                                    outSec: Math.max(item.inSec + 0.5, Number(e.target.value)),
                                  })
                                }
                                className="w-11 bg-transparent text-bone text-right focus:outline-none tabular"
                              />
                              <span>s</span>
                            </div>

                            <button
                              type="button"
                              onClick={() =>
                                updateRoughCutItem(idx, {
                                  speedPercent: item.speedPercent === 100 ? 40 : 100,
                                })
                              }
                              title="Toggle 40% slow-mo conform (60p → 24p) vs 100% real-time"
                              className={`rounded-[2px] border px-2 py-1 font-mono text-[10px] tabular transition-colors ${
                                item.speedPercent < 100
                                  ? "border-gold/50 bg-gold/10 text-gold"
                                  : "border-[rgba(239,238,232,0.12)] bg-obsidian text-stone hover:text-bone"
                              }`}
                            >
                              {item.speedPercent}%
                            </button>

                            <div className="flex items-center gap-0.5">
                              <button
                                type="button"
                                disabled={idx === 0}
                                onClick={() => moveRoughCut(idx, -1)}
                                title="Move earlier"
                                className="rounded-[2px] p-1 text-stone hover:bg-raised hover:text-bone disabled:opacity-30"
                              >
                                <ArrowUp className="h-3.5 w-3.5" />
                              </button>
                              <button
                                type="button"
                                disabled={idx === roughCutCuts.length - 1}
                                onClick={() => moveRoughCut(idx, 1)}
                                title="Move later"
                                className="rounded-[2px] p-1 text-stone hover:bg-raised hover:text-bone disabled:opacity-30"
                              >
                                <ArrowDown className="h-3.5 w-3.5" />
                              </button>
                            </div>

                            <button
                              type="button"
                              onClick={() => handleFeedback(item.clip, "approve")}
                              title="Good pick — reinforces your local visual taste & style memory"
                              className={`rounded-[2px] border p-1.5 transition-colors ${
                                isApproved
                                  ? "border-emerald-500/50 bg-emerald-950/40 text-emerald-300"
                                  : "border-[rgba(239,238,232,0.10)] text-stone hover:text-emerald-400"
                              }`}
                            >
                              <ThumbsUp className="h-3 w-3" />
                            </button>
                            <button
                              type="button"
                              onClick={() => handleFeedback(item.clip, "reject", idx)}
                              title="Remove from cut & teach agent to de-prioritize similar shots"
                              className="rounded-[2px] border border-[rgba(239,238,232,0.10)] p-1.5 text-stone hover:border-crimson/50 hover:text-crimson transition-colors"
                            >
                              <ThumbsDown className="h-3 w-3" />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Matched Music & SFX Tracks */}
              <div className="grid gap-4 md:grid-cols-2">
                <div className="space-y-2">
                  <h4 className="flex items-center gap-1.5 font-medium text-bone">
                    <Music className="h-3.5 w-3.5 text-stone" />
                    Matched Music Beds ({agentResult.recommendedMusic.length})
                  </h4>
                  {agentResult.recommendedMusic.length === 0 ? (
                    <p className="rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-surface p-3 text-[11px] text-ash">
                      No local music indexed yet. Use stock prompts below or stage your music folder.
                    </p>
                  ) : (
                    <div className="space-y-2">
                      {agentResult.recommendedMusic.slice(0, 4).map((rec) => (
                        <AudioMatchRow
                          key={rec.clip.id}
                          rec={rec}
                          playingId={playingId}
                          onTogglePlay={toggleAudition}
                          onReveal={onReveal}
                          onApproveAudio={(c) => handleFeedback(c, "approve")}
                        />
                      ))}
                    </div>
                  )}
                </div>

                <div className="space-y-2">
                  <h4 className="flex items-center gap-1.5 font-medium text-bone">
                    <Volume2 className="h-3.5 w-3.5 text-stone" />
                    Matched Transition SFX ({agentResult.recommendedSfx.length})
                  </h4>
                  {agentResult.recommendedSfx.length === 0 ? (
                    <p className="rounded-[3px] border border-[rgba(239,238,232,0.09)] bg-surface p-3 text-[11px] text-ash">
                      No local SFX indexed yet. Add your SFX pack to the Assets bank.
                    </p>
                  ) : (
                    <div className="space-y-2">
                      {agentResult.recommendedSfx.slice(0, 4).map((rec) => (
                        <AudioMatchRow
                          key={rec.clip.id}
                          rec={rec}
                          playingId={playingId}
                          onTogglePlay={toggleAudition}
                          onReveal={onReveal}
                          onApproveAudio={(c) => handleFeedback(c, "approve")}
                        />
                      ))}
                    </div>
                  )}
                </div>
              </div>

              {/* Stock Audio Prompts */}
              {agentResult.stockAudioPrompts.length > 0 && (
                <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-4 space-y-2">
                  <h4 className="font-medium text-bone">Stock Audio Search Prompts</h4>
                  <div className="flex flex-wrap gap-2">
                    {agentResult.stockAudioPrompts.map((kw) => (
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
              )}
            </div>
          )
        ) : mode === "memory" ? (
          <div className="mx-auto max-w-3xl space-y-5 text-xs">
            <div className="space-y-1">
              <span className="font-mono text-[10px] text-ash">Persistent Local Learning</span>
              <h2 className="font-display text-2xl text-bone">Editorial Memory &amp; Style Rules</h2>
              <p className="text-stone leading-relaxed">
                Stored 100% locally in your SQLite library. QuickShelf combines these explicit &amp;
                auto-learned rules with your 4–5★ CLIP visual taste centroid whenever the Editorial
                Agent plans a rough cut.
              </p>
            </div>

            {memoryRules.length === 0 ? (
              <div className="rounded-[4px] border border-[rgba(239,238,232,0.10)] bg-surface p-8 text-center text-stone space-y-1.5">
                <BookMarked className="mx-auto h-5 w-5 text-ash" />
                <p>No style rules saved yet.</p>
                <p className="text-[11px] text-ash">
                  Add your editing preferences on the left—or click 👍/👎 on Rough Cut Agent clips to
                  let QuickShelf learn automatically.
                </p>
              </div>
            ) : (
              <div className="space-y-2">
                {memoryRules.map((rule) => (
                  <div
                    key={rule.id}
                    className={`flex items-center justify-between gap-3 rounded-[3px] border px-3.5 py-3 transition-colors ${
                      rule.enabled
                        ? "border-[rgba(239,238,232,0.12)] bg-surface"
                        : "border-[rgba(239,238,232,0.06)] bg-obsidian opacity-55"
                    }`}
                  >
                    <div className="min-w-0 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="rounded-[2px] bg-raised px-1.5 py-0.5 font-mono text-[10px] text-bone">
                          {rule.scope}
                        </span>
                        <span className="rounded-[2px] border border-[rgba(239,238,232,0.12)] px-1.5 py-0.5 font-mono text-[10px] text-stone capitalize">
                          {rule.category}
                        </span>
                        <span
                          className={`font-mono text-[10px] ${
                            rule.source === "learned" ? "text-gold" : "text-ash"
                          }`}
                        >
                          {rule.source === "learned" ? "Auto-Learned" : "Manual Rule"}
                        </span>
                      </div>
                      <p className="text-xs text-bone/90">{rule.ruleText}</p>
                    </div>

                    <div className="flex items-center gap-2 shrink-0">
                      <input
                        type="checkbox"
                        checked={rule.enabled}
                        onChange={async (e) => {
                          await api.toggleEditorialMemory(rule.id, e.target.checked);
                          refreshMemory();
                        }}
                        title={rule.enabled ? "Disable rule" : "Enable rule"}
                        className="accent-crimson"
                      />
                      <button
                        type="button"
                        onClick={async () => {
                          await api.deleteEditorialMemory(rule.id);
                          refreshMemory();
                        }}
                        title="Delete rule"
                        className="rounded-[2px] p-1 text-stone hover:bg-raised hover:text-crimson transition-colors"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : mode === "blueprint" ? (
          !blueprint ? (
            <div className="flex h-full flex-col items-center justify-center gap-4 text-center">
              <div className="rounded-[4px] border border-[rgba(239,238,232,0.12)] bg-surface p-4 text-stone">
                <Lightbulb className="h-5 w-5" />
              </div>
              <div className="space-y-1.5 max-w-md">
                <h2 className="font-display text-2xl text-bone">
                  Storyboard &amp; Creative Chat
                </h2>
                <p className="text-xs text-stone leading-relaxed">
                  Draft a beat-by-beat narrative blueprint, explore alternate hook angles, and
                  iterate interactively via multi-turn local LLM chat.
                </p>
              </div>
            </div>
          ) : (
            <div className="mx-auto max-w-4xl space-y-6 text-xs">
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
                      <span className="flex items-center gap-1 rounded-[2px] border border-emerald-500/35 bg-emerald-950/35 px-2 py-0.5 font-mono text-[10px] text-emerald-300">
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

              <div className="space-y-3">
                <h3 className="font-display text-xl text-bone">Beat-by-Beat Sequence</h3>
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
                    placeholder='Ask for ideas or request a revision (e.g. "Lead Beat 1 with C0042")'
                    className="flex-1 rounded-[3px] border border-[rgba(239,238,232,0.12)] bg-obsidian px-3 py-1.5 text-xs text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
                  />
                  <button
                    type="button"
                    disabled={chatBusy || !chatInput.trim()}
                    onClick={() => handleSendChat(false)}
                    className="flex items-center gap-1.5 rounded-[3px] border border-[rgba(239,238,232,0.16)] bg-raised px-3 py-1.5 text-xs text-bone hover:border-bone/45 disabled:opacity-40 transition-colors"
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
                  >
                    <RefreshCw className={`h-3.5 w-3.5 ${chatBusy ? "animate-spin" : ""}`} />
                    Revise Blueprint
                  </button>
                </div>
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
                      onApproveAudio={(c) => handleFeedback(c, "approve")}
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
                      onApproveAudio={(c) => handleFeedback(c, "approve")}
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
