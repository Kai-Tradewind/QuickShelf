import { useCallback, useEffect, useMemo, useRef, useState, type MouseEvent } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Check,
  Clapperboard,
  CopyCheck,
  FolderMinus,
  FolderPlus,
  FolderTree,
  Grid2x2,
  Grid3x3,
  HardDrive,
  History,
  Mic,
  Play,
  Search,
  Settings,
  Sparkles,
  Square,
  Star,
  Undo2,
  Wand2,
  XCircle,
} from "lucide-react";
import { api } from "./api";
import { ClipCard } from "./components/ClipCard";
import { ClipLightbox } from "./components/ClipLightbox";
import { CreativeStudio } from "./components/CreativeStudio";
import { DryRunModal } from "./components/DryRunModal";
import { QuickstartModal } from "./components/QuickstartModal";
import { ResolveExportModal } from "./components/ResolveExportModal";
import { SettingsModal } from "./components/SettingsModal";
import { DriveRelinkModal, DuplicatesModal, MoveHistoryModal } from "./components/ToolsModals";
import type {
  AiStatus,
  AppSettings,
  ClipMetaPatch,
  ClipRecord,
  DryRunPlan,
  MoveBatchSummary,
  QuickstartResult,
  ResolveChapterMarker,
  ToolchainStatus,
} from "./types";

const QUICK_TAGS = ["A-Roll", "B-Roll", "Hero", "Slow-Mo", "Talking Head", "Establishing", "Detail"];
const SOCIAL_FORMATS = ["Reels", "YouTube", "B-Roll_Bank"];

type TriageTab = "all" | "unassigned" | "a-roll" | "b-roll" | "audio" | "other" | "duds" | "rated";
type SortKey = "filename" | "date" | "duration" | "rating" | "fps";

function isClipDud(c: ClipRecord): boolean {
  return c.status === "reject" || c.aiRole === "Dud";
}

export function App() {
  const [view, setView] = useState<"stage" | "library" | "studio">("stage");
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [toolchain, setToolchain] = useState<ToolchainStatus | null>(null);
  const [aiStatus, setAiStatus] = useState<AiStatus | null>(null);
  const [existingProjects, setExistingProjects] = useState<string[]>([]);
  const [downloadingAi, setDownloadingAi] = useState(false);
  const [downloadingClap, setDownloadingClap] = useState(false);
  const [downloadingWhisper, setDownloadingWhisper] = useState(false);
  const [analyzingProgress, setAnalyzingProgress] = useState<{ done: number; total: number } | null>(null);
  const abortAnalysisRef = useRef(false);
  const [showSettings, setShowSettings] = useState(false);
  const [showQuickstart, setShowQuickstart] = useState(false);
  const [showResolveExport, setShowResolveExport] = useState(false);
  const [showHistory, setShowHistory] = useState(false);
  const [showDuplicates, setShowDuplicates] = useState(false);
  const [showDriveRelink, setShowDriveRelink] = useState(false);
  const [blueprintExport, setBlueprintExport] = useState<{
    clips: ClipRecord[];
    name: string;
    markers: ResolveChapterMarker[];
  } | null>(null);
  const [overrideLightboxClip, setOverrideLightboxClip] = useState<ClipRecord | null>(null);

  // Stage state
  const [sourceFolder, setSourceFolder] = useState<string>("");
  const [stagedClips, setStagedClips] = useState<ClipRecord[]>([]);
  const [stageTab, setStageTab] = useState<TriageTab>("all");
  const [sortBy, setSortBy] = useState<SortKey>("filename");
  const [compactGrid, setCompactGrid] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const lastClickedIdRef = useRef<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const [dryRunPlan, setDryRunPlan] = useState<DryRunPlan | null>(null);
  const [executing, setExecuting] = useState(false);
  const [lastBatch, setLastBatch] = useState<MoveBatchSummary | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [aiError, setAiError] = useState<string | null>(null);

  // Lightbox state
  const [lightboxClipId, setLightboxClipId] = useState<string | null>(null);

  // Library state
  const [libraryClips, setLibraryClips] = useState<ClipRecord[]>([]);
  const [searchText, setSearchText] = useState("");
  const [debouncedSearch, setDebouncedSearch] = useState("");
  const [semanticMode, setSemanticMode] = useState(false);
  const [filterMediaType, setFilterMediaType] = useState("all");
  const [filterBucket, setFilterBucket] = useState("all");
  const [filterRole, setFilterRole] = useState("all");
  const [filterOrientation, setFilterOrientation] = useState("all");
  const [filterFps, setFilterFps] = useState("all");
  const [filterBpm, setFilterBpm] = useState("all");
  const [filterMinRating, setFilterMinRating] = useState(0);

  // Inspector state
  const [projectInput, setProjectInput] = useState("");
  const [customTag, setCustomTag] = useState("");
  const [liveTargetPreview, setLiveTargetPreview] = useState<string | null>(null);

  const notify = useCallback((msg: string) => {
    setToast(msg);
    setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 3800);
  }, []);

  const refreshSystem = useCallback(async () => {
    const [s, tc, lb, ai, projects] = await Promise.all([
      api.getSettings(),
      api.getToolchainStatus(),
      api.getLastBatch(),
      api.getAiStatus(),
      api.getDistinctProjects(),
    ]);
    setSettings(s);
    setToolchain(tc);
    setLastBatch(lb);
    setAiStatus(ai);
    setExistingProjects(projects);
  }, []);

  useEffect(() => {
    refreshSystem().catch((e) => notify(String(e)));
  }, [refreshSystem, notify]);

  // Debounce search text (300ms for Visual AI semantic mode, 100ms for keyword)
  useEffect(() => {
    const delay = semanticMode ? 320 : 100;
    const handle = setTimeout(() => setDebouncedSearch(searchText), delay);
    return () => clearTimeout(handle);
  }, [searchText, semanticMode]);

  // Viewport-only sequential preview queue (concurrency = 1 so 4K clips never spike RAM)
  const previewQueueRef = useRef<string[]>([]);
  const previewSeenRef = useRef<Set<string>>(new Set());
  const previewRunningRef = useRef(false);
  const previewErrorShownRef = useRef(false);

  const drainPreviewQueue = useCallback(async () => {
    if (previewRunningRef.current) return;
    previewRunningRef.current = true;
    try {
      while (previewQueueRef.current.length > 0) {
        const clipId = previewQueueRef.current.shift()!;
        try {
          const stripPath = await api.generatePreview(clipId);
          setStagedClips((prev) =>
            prev.map((c) => (c.id === clipId ? { ...c, filmstripPath: stripPath } : c))
          );
          setLibraryClips((prev) =>
            prev.map((c) => (c.id === clipId ? { ...c, filmstripPath: stripPath } : c))
          );
        } catch (e) {
          if (!previewErrorShownRef.current) {
            previewErrorShownRef.current = true;
            notify(`Preview error: ${String(e)}`);
          }
        }
      }
    } finally {
      previewRunningRef.current = false;
    }
  }, [notify]);

  const requestPreview = useCallback(
    (clipId: string) => {
      if (previewSeenRef.current.has(clipId)) return;
      previewSeenRef.current.add(clipId);
      previewQueueRef.current.push(clipId);
      drainPreviewQueue();
    },
    [drainPreviewQueue]
  );

  const loadLibrary = useCallback(async () => {
    try {
      const clips = await api.queryLibrary({
        search: debouncedSearch || undefined,
        mediaType: filterMediaType,
        bucket: filterBucket,
        role: filterRole,
        orientation: filterOrientation,
        fpsBucket: filterFps,
        bpmBucket: filterBpm,
        minRating: filterMinRating,
        onlyOrganized: false,
        semantic: semanticMode,
      });
      setLibraryClips(clips);
    } catch (e) {
      notify(String(e));
    }
  }, [
    debouncedSearch,
    semanticMode,
    filterMediaType,
    filterBucket,
    filterRole,
    filterOrientation,
    filterFps,
    filterBpm,
    filterMinRating,
    notify,
  ]);

  useEffect(() => {
    if (view === "library") {
      loadLibrary();
    }
  }, [view, loadLibrary]);

  // Filtered & sorted Stage clips
  const stageCounts = useMemo(() => {
    let unassigned = 0;
    let aRoll = 0;
    let bRoll = 0;
    let audio = 0;
    let other = 0;
    let duds = 0;
    let rated = 0;
    for (const c of stagedClips) {
      if (c.bucket === "inbox") unassigned++;
      if (c.mediaType === "audio") audio++;
      else if (c.mediaType !== "video") other++;
      else if (isClipDud(c)) duds++;
      else if (c.aiRole === "A-Roll") aRoll++;
      else if (c.aiRole === "B-Roll") bRoll++;
      if (c.rating > 0) rated++;
    }
    return { all: stagedClips.length, unassigned, aRoll, bRoll, audio, other, duds, rated };
  }, [stagedClips]);

  const visibleStageClips = useMemo(() => {
    const filtered = stagedClips.filter((c) => {
      switch (stageTab) {
        case "unassigned":
          return c.bucket === "inbox";
        case "a-roll":
          return c.mediaType === "video" && !isClipDud(c) && c.aiRole === "A-Roll";
        case "b-roll":
          return c.mediaType === "video" && !isClipDud(c) && c.aiRole === "B-Roll";
        case "audio":
          return c.mediaType === "audio";
        case "other":
          return c.mediaType !== "video" && c.mediaType !== "audio";
        case "duds":
          return isClipDud(c);
        case "rated":
          return c.rating > 0;
        default:
          return true;
      }
    });

    return [...filtered].sort((a, b) => {
      switch (sortBy) {
        case "date":
          return b.shootDate.localeCompare(a.shootDate) || a.originalFilename.localeCompare(b.originalFilename);
        case "duration":
          return b.durationSec - a.durationSec;
        case "rating":
          return b.rating - a.rating || a.originalFilename.localeCompare(b.originalFilename);
        case "fps":
          return b.fps - a.fps || a.originalFilename.localeCompare(b.originalFilename);
        default:
          return a.originalFilename.localeCompare(b.originalFilename);
      }
    });
  }, [stagedClips, stageTab, sortBy]);

  const activeList = view === "stage" ? visibleStageClips : libraryClips;

  const selectedClips = useMemo(
    () => activeList.filter((c) => selectedIds.has(c.id)),
    [activeList, selectedIds]
  );

  const primaryClip = selectedClips[0] ?? null;

  useEffect(() => {
    if (primaryClip) {
      setProjectInput(primaryClip.projectOrTopic);
    }
  }, [primaryClip?.id]);

  // Live destination path preview for primary clip
  useEffect(() => {
    if (!primaryClip) {
      setLiveTargetPreview(null);
      return;
    }
    let cancelled = false;
    api
      .previewClipTarget(primaryClip.id)
      .then((rel) => {
        if (!cancelled) setLiveTargetPreview(rel);
      })
      .catch(() => {
        if (!cancelled) setLiveTargetPreview(null);
      });
    return () => {
      cancelled = true;
    };
  }, [
    primaryClip?.id,
    primaryClip?.bucket,
    primaryClip?.projectOrTopic,
    primaryClip?.socialFormat,
    primaryClip?.aiRole,
    primaryClip?.status,
    primaryClip?.tags,
    settings?.organizeByRole,
    settings?.dudHandling,
    settings?.includeFpsSubfolders,
    settings?.splitMultidayFootage,
  ]);

  const handleDownloadAi = async () => {
    setDownloadingAi(true);
    try {
      const status = await api.downloadAiModels();
      setAiStatus(status);
      notify("Local CLIP AI models downloaded and ready");
    } catch (e) {
      notify(String(e));
    } finally {
      setDownloadingAi(false);
    }
  };

  const handleDownloadClap = async () => {
    setDownloadingClap(true);
    try {
      const status = await api.downloadClapModels();
      setAiStatus(status);
      notify("Local CLAP Audio AI models downloaded and ready");
    } catch (e) {
      notify(String(e));
    } finally {
      setDownloadingClap(false);
    }
  };

  const handleDownloadWhisper = async () => {
    setDownloadingWhisper(true);
    try {
      const status = await api.downloadWhisperModels();
      setAiStatus(status);
      notify("Local Whisper speech transcription model downloaded and ready");
    } catch (e) {
      notify(String(e));
    } finally {
      setDownloadingWhisper(false);
    }
  };

  const handleTranscribeClip = async (clip: ClipRecord) => {
    if (!aiStatus?.whisperModelsReady && clip.mediaType !== "doc") {
      setShowSettings(true);
      notify("Download Whisper Speech AI (~43 MB) in Settings first");
      return;
    }
    try {
      const updated = await api.transcribeClip(clip.id);
      syncUpdatedClips([updated]);
      setOverrideLightboxClip((prev) => (prev?.id === updated.id ? updated : prev));
      const status = await api.getAiStatus();
      setAiStatus(status);
      notify(
        updated.transcript
          ? `Transcribed ${updated.originalFilename}`
          : `No clear speech detected in ${updated.originalFilename}`
      );
    } catch (e) {
      notify(String(e));
    }
  };

  const handleCleanupEmptyFolders = async () => {
    const target = sourceFolder || settings?.destinationRoot;
    if (!target) return;
    try {
      const res = await api.cleanupEmptyFolders(target);
      notify(
        res.removedCount > 0
          ? `Cleaned ${res.removedCount} empty folder${res.removedCount === 1 ? "" : "s"}`
          : "No empty folders found"
      );
    } catch (e) {
      notify(String(e));
    }
  };

  const handleExportBlueprintToResolve = async (
    clipIds: string[],
    timelineName: string,
    markers: ResolveChapterMarker[]
  ) => {
    try {
      const all = await api.queryLibrary({ onlyOrganized: false });
      const byId = new Map(all.map((c) => [c.id, c]));
      const ordered = clipIds
        .map((id) => byId.get(id))
        .filter((c): c is ClipRecord => Boolean(c));
      if (ordered.length === 0) {
        notify("No clips available to export from this blueprint");
        return;
      }
      setBlueprintExport({ clips: ordered, name: timelineName, markers });
    } catch (e) {
      notify(String(e));
    }
  };

  const handleQuickstartCompleted = (res: QuickstartResult) => {
    setShowQuickstart(false);
    setView("stage");
    setSourceFolder(res.projectRoot);
    setStageTab("all");
    previewQueueRef.current = [];
    previewSeenRef.current.clear();
    setStagedClips(res.importedClips);
    setSelectedIds(res.importedClips.length > 0 ? new Set([res.importedClips[0].id]) : new Set());
    api.getDistinctProjects().then(setExistingProjects).catch(() => {});
    notify(
      res.copiedCount > 0
        ? `Project ready! Safely copied ${res.copiedCount} file${res.copiedCount === 1 ? "" : "s"} from SD card`
        : `Project folder skeleton created at ${res.projectRoot}`
    );
  };

  const handleResetMismatchedAi = async () => {
    try {
      const count = await api.resetMismatchedAi();
      const status = await api.getAiStatus();
      setAiStatus(status);
      notify(`Reset ${count} mismatched clip${count === 1 ? "" : "s"} for re-indexing`);
      if (sourceFolder) {
        const refreshed = await api.scanFolder(sourceFolder);
        setStagedClips(refreshed);
      }
      if (view === "library") loadLibrary();
    } catch (e) {
      notify(String(e));
    }
  };

  const handleAnalyzeClips = async (clipsToAnalyze: ClipRecord[]) => {
    const analyzable = clipsToAnalyze.filter((c) => {
      if (c.mediaType === "video") return Boolean(aiStatus?.modelsReady);
      if (c.mediaType === "audio") return true; // Always extracts waveform + BPM, and CLAP if downloaded
      if (c.mediaType === "doc") return !c.transcript;
      return false;
    });
    if (analyzable.length === 0) {
      setShowSettings(true);
      notify("Download CLIP (Video) or CLAP (Audio) models in Settings first");
      return;
    }
    const pending = analyzable.filter((c) => !c.aiAnalyzed);
    const targets = pending.length > 0 ? pending : analyzable;
    if (targets.length === 0) return;

    abortAnalysisRef.current = false;
    setAiError(null);
    setAnalyzingProgress({ done: 0, total: targets.length });
    let completed = 0;

    for (const clip of targets) {
      if (abortAnalysisRef.current) {
        notify(`Paused AI analysis at ${completed}/${targets.length}`);
        break;
      }
      try {
        const updated = await api.analyzeClip(clip.id);
        setStagedClips((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
        setLibraryClips((prev) => prev.map((c) => (c.id === updated.id ? updated : c)));
      } catch (e) {
        const msg = `AI error on ${clip.originalFilename}: ${String(e)}`;
        setAiError(msg);
        notify(msg);
        break;
      }
      completed += 1;
      setAnalyzingProgress({ done: completed, total: targets.length });
    }
    setAnalyzingProgress(null);
    const status = await api.getAiStatus();
    setAiStatus(status);
    if (!abortAnalysisRef.current && completed > 0) {
      notify(`Analyzed ${completed} clip${completed === 1 ? "" : "s"} locally`);
    }
  };

  const handlePickSourceFolder = async () => {
    const selected = await open({ directory: true, multiple: false, title: "Select Footage Folder" });
    if (typeof selected !== "string") return;

    setSourceFolder(selected);
    setScanning(true);
    setStageTab("all");
    previewQueueRef.current = [];
    previewSeenRef.current.clear();
    previewErrorShownRef.current = false;
    try {
      const clips = await api.scanFolder(selected);
      setStagedClips(clips);
      const firstId = clips.length > 0 ? clips[0].id : null;
      setSelectedIds(firstId ? new Set([firstId]) : new Set());
      lastClickedIdRef.current = firstId;
      if (clips.length > 0) {
        setProjectInput(clips[0].projectOrTopic);
      }
      notify(`Scanned ${clips.length} clip${clips.length === 1 ? "" : "s"}`);
    } catch (e) {
      notify(String(e));
    } finally {
      setScanning(false);
    }
  };

  const handleSelectClip = (e: MouseEvent, clip: ClipRecord) => {
    if (e.shiftKey && lastClickedIdRef.current) {
      const ids = activeList.map((c) => c.id);
      const a = ids.indexOf(lastClickedIdRef.current);
      const b = ids.indexOf(clip.id);
      if (a !== -1 && b !== -1) {
        const [start, end] = a < b ? [a, b] : [b, a];
        const rangeIds = ids.slice(start, end + 1);
        setSelectedIds((prev) => {
          const next = new Set(e.ctrlKey || e.metaKey ? prev : []);
          for (const id of rangeIds) next.add(id);
          return next;
        });
        return;
      }
    }

    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (e.ctrlKey || e.metaKey) {
        if (next.has(clip.id)) next.delete(clip.id);
        else next.add(clip.id);
      } else {
        next.clear();
        next.add(clip.id);
      }
      return next;
    });
    lastClickedIdRef.current = clip.id;
  };

  const syncUpdatedClips = useCallback((updated: ClipRecord[]) => {
    const byId = new Map(updated.map((u) => [u.id, u]));
    setStagedClips((prev) => prev.map((c) => byId.get(c.id) ?? c));
    setLibraryClips((prev) => prev.map((c) => byId.get(c.id) ?? c));
  }, []);

  const applyPatchToIds = useCallback(
    async (ids: string[], patch: ClipMetaPatch) => {
      if (ids.length === 0) return;
      try {
        const updated = await api.bulkUpdateClips(ids, patch);
        syncUpdatedClips(updated);
        if (patch.projectOrTopic !== undefined) {
          api.getDistinctProjects().then(setExistingProjects).catch(() => {});
        }
      } catch (e) {
        notify(String(e));
      }
    },
    [syncUpdatedClips, notify]
  );

  const applyPatch = useCallback(
    (patch: ClipMetaPatch) => applyPatchToIds(Array.from(selectedIds), patch),
    [selectedIds, applyPatchToIds]
  );

  const handleSinglePatch = useCallback(
    (clipId: string, patch: ClipMetaPatch) => applyPatchToIds([clipId], patch),
    [applyPatchToIds]
  );

  const handleQuickToggleDud = useCallback(
    (clip: ClipRecord) => {
      const dud = isClipDud(clip);
      applyPatchToIds([clip.id], {
        aiRole: dud ? "B-Roll" : "Dud",
        status: dud ? "keep" : "reject",
      });
    },
    [applyPatchToIds]
  );

  // Grid keyboard shortcuts (disabled when Lightbox, Settings, or DryRun modal is open)
  useEffect(() => {
    if (showSettings || dryRunPlan || lightboxClipId) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (
        e.target instanceof HTMLInputElement ||
        e.target instanceof HTMLTextAreaElement ||
        e.target instanceof HTMLSelectElement
      ) {
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
        e.preventDefault();
        setSelectedIds(new Set(activeList.map((c) => c.id)));
        return;
      }
      if (e.key === "Escape") {
        setSelectedIds(new Set());
        return;
      }

      if (activeList.length === 0) return;

      if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
        e.preventDefault();
        const curIdx = primaryClip ? activeList.findIndex((c) => c.id === primaryClip.id) : -1;
        const delta = e.key === "ArrowRight" ? 1 : -1;
        const nextIdx =
          curIdx === -1 ? 0 : Math.max(0, Math.min(activeList.length - 1, curIdx + delta));
        const nextClip = activeList[nextIdx];
        if (nextClip) {
          setSelectedIds(new Set([nextClip.id]));
          lastClickedIdRef.current = nextClip.id;
        }
        return;
      }

      if (selectedIds.size === 0) return;

      if (e.key === " ") {
        e.preventDefault();
        if (primaryClip) setLightboxClipId(primaryClip.id);
      } else if (e.key >= "1" && e.key <= "5") {
        applyPatch({ rating: Number(e.key), status: "keep" });
      } else if (e.key === "0") {
        applyPatch({ rating: 0 });
      } else if (e.key.toLowerCase() === "a") {
        applyPatch({ aiRole: "A-Roll", status: "keep" });
      } else if (e.key.toLowerCase() === "b") {
        applyPatch({ aiRole: "B-Roll", status: "keep" });
      } else if (e.key.toLowerCase() === "d" || e.key.toLowerCase() === "x") {
        applyPatch({ aiRole: "Dud", status: "reject" });
      } else if (e.key.toLowerCase() === "p") {
        applyPatch({
          status: "keep",
          aiRole: primaryClip?.aiRole === "Dud" ? "B-Roll" : undefined,
        });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showSettings, dryRunPlan, lightboxClipId, activeList, selectedIds, primaryClip, applyPatch]);

  // Tri-state tag helper across multi-selected clips (atomic addTag / removeTag — never wipes unique tags!)
  const getTagState = (tag: string): "all" | "some" | "none" => {
    if (selectedClips.length === 0) return "none";
    const count = selectedClips.filter((c) =>
      c.tags.some((t) => t.toLowerCase() === tag.toLowerCase())
    ).length;
    if (count === selectedClips.length) return "all";
    if (count > 0) return "some";
    return "none";
  };

  const toggleTagAtomic = (tag: string) => {
    const state = getTagState(tag);
    if (state === "all") {
      applyPatch({ removeTag: tag });
    } else {
      applyPatch({ addTag: tag });
    }
  };

  const allSelectedCustomTags = useMemo(() => {
    const set = new Set<string>();
    const quickLower = new Set(QUICK_TAGS.map((t) => t.toLowerCase()));
    for (const c of selectedClips) {
      for (const t of c.tags) {
        if (!quickLower.has(t.toLowerCase())) set.add(t);
      }
    }
    return Array.from(set);
  }, [selectedClips]);

  const handlePreviewDryRun = async () => {
    if (stagedClips.length === 0) return;
    try {
      const plan = await api.computeDryRun(stagedClips.map((c) => c.id));
      setDryRunPlan(plan);
    } catch (e) {
      notify(String(e));
      if (String(e).includes("Destination Root")) {
        setShowSettings(true);
      }
    }
  };

  const handleConfirmOrganize = async () => {
    if (!dryRunPlan) return;
    setExecuting(true);
    try {
      const batch = await api.executeOrganize(stagedClips.map((c) => c.id));
      setLastBatch(batch);
      setDryRunPlan(null);
      notify(`Moved ${batch.movedCount} clip${batch.movedCount === 1 ? "" : "s"} safely`);
      if (sourceFolder) {
        const remaining = await api.scanFolder(sourceFolder);
        setStagedClips(remaining);
        setSelectedIds(new Set());
      }
    } catch (e) {
      notify(String(e));
    } finally {
      setExecuting(false);
    }
  };

  const handleUndo = async () => {
    try {
      const reverted = await api.undoLastBatch();
      notify(`Undid last batch (${reverted} clip${reverted === 1 ? "" : "s"} restored)`);
      const lb = await api.getLastBatch();
      setLastBatch(lb);
      if (sourceFolder) {
        const rescanned = await api.scanFolder(sourceFolder);
        setStagedClips(rescanned);
      }
      if (view === "library") {
        loadLibrary();
      }
    } catch (e) {
      notify(String(e));
    }
  };

  const handleSaveSettings = async (next: AppSettings) => {
    const previewsInvalidated = await api.saveSettings(next);
    setSettings(next);
    const [tc, ai] = await Promise.all([api.getToolchainStatus(), api.getAiStatus()]);
    setToolchain(tc);
    setAiStatus(ai);
    if (previewsInvalidated) {
      previewQueueRef.current = [];
      previewSeenRef.current.clear();
      setStagedClips((prev) => prev.map((c) => ({ ...c, filmstripPath: null })));
      setLibraryClips((prev) => prev.map((c) => ({ ...c, filmstripPath: null })));
      notify("Settings saved — regenerating Rec.709 previews for visible clips");
    } else {
      notify("Settings saved");
    }
  };

  // Lightbox navigation helpers
  const lightboxIndex = useMemo(
    () => (lightboxClipId ? activeList.findIndex((c) => c.id === lightboxClipId) : -1),
    [lightboxClipId, activeList]
  );
  const lightboxClip =
    lightboxIndex >= 0 ? activeList[lightboxIndex] : overrideLightboxClip;

  const gridColsClass = compactGrid
    ? "grid-cols-3 gap-2.5 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
    : "grid-cols-2 gap-3.5 md:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5";

  const showInspector =
    (view === "stage" && stagedClips.length > 0) || (view === "library" && selectedClips.length > 0);

  return (
    <div className="flex h-screen w-screen flex-col bg-zinc-950 text-zinc-100">
      {/* Minimal Top Bar */}
      <header className="flex h-13 shrink-0 items-center justify-between border-b border-zinc-800/80 px-5">
        <div className="flex items-center gap-4">
          <span className="text-xs font-semibold tracking-tight text-zinc-100">QuickShelf</span>
          <div className="flex items-center gap-1 rounded-lg bg-zinc-900/80 p-0.5">
            <button
              type="button"
              onClick={() => {
                setView("stage");
                setSelectedIds(new Set());
              }}
              className={`rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                view === "stage" ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Stage
            </button>
            <button
              type="button"
              onClick={() => {
                setView("library");
                setSelectedIds(new Set());
              }}
              className={`rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                view === "library"
                  ? "bg-zinc-800 text-zinc-100"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Library
            </button>
            <button
              type="button"
              onClick={() => setView("studio")}
              className={`flex items-center gap-1.5 rounded-md px-3 py-1 text-xs font-medium transition-colors ${
                view === "studio"
                  ? "bg-zinc-800 text-zinc-100"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              <Wand2 className="h-3 w-3" />
              Studio
            </button>
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowQuickstart(true)}
            className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-900"
            title="Create Resolve project folders & safely copy from SD card"
          >
            <HardDrive className="h-3.5 w-3.5" />
            Quickstart / SD
          </button>

          {activeList.length > 0 && view !== "studio" && (
            <button
              type="button"
              onClick={() => setShowResolveExport(true)}
              className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-900"
              title="Export selected or visible clips as a DaVinci Resolve .fcpxml timeline"
            >
              <Clapperboard className="h-3.5 w-3.5" />
              Export Resolve
            </button>
          )}

          <button
            type="button"
            onClick={() => setShowDuplicates(true)}
            className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
            title="Find duplicate files & near-identical visual takes"
          >
            <CopyCheck className="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            onClick={() => setShowHistory(true)}
            className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2 py-1 text-xs text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
            title="Move History & Multi-Step Undo"
          >
            <History className="h-3.5 w-3.5" />
          </button>

          {lastBatch && (
            <button
              type="button"
              onClick={handleUndo}
              className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-900"
            >
              <Undo2 className="h-3.5 w-3.5" />
              Undo ({lastBatch.movedCount})
            </button>
          )}

          <button
            type="button"
            onClick={() => setShowSettings(true)}
            className="flex items-center gap-2 rounded-md border border-zinc-800/80 px-2.5 py-1 text-xs text-zinc-300 hover:bg-zinc-900"
            title="Settings"
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                toolchain?.ffmpegFound ? "bg-emerald-400" : "bg-amber-400"
              }`}
            />
            <Settings className="h-3.5 w-3.5" />
          </button>
        </div>
      </header>

      {/* Persistent AI error banner */}
      {aiError && (
        <div className="flex items-center justify-between gap-3 border-b border-amber-500/30 bg-amber-950/40 px-5 py-2 text-xs text-amber-200">
          <span className="truncate" title={aiError}>
            {aiError}
          </span>
          <button
            type="button"
            onClick={() => setAiError(null)}
            className="shrink-0 rounded px-2 py-0.5 text-[11px] text-amber-300 hover:bg-amber-900/50"
          >
            Dismiss
          </button>
        </div>
      )}

      {/* Main Split Workspace */}
      <div className="flex flex-1 overflow-hidden">
        {view === "stage" ? (
          <main className="flex flex-1 flex-col overflow-hidden">
            {stagedClips.length === 0 ? (
              <div className="flex flex-1 flex-col items-center justify-center gap-4 p-8 text-center">
                <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/40 p-4 text-zinc-400">
                  <FolderPlus className="h-6 w-6" />
                </div>
                <div className="space-y-1">
                  <h1 className="text-sm font-medium text-zinc-100">Stage Footage or Project Assets</h1>
                  <p className="max-w-sm text-xs text-zinc-500">
                    Scan Canon 10-bit H.265 clips, music, SFX, LUTs &amp; graphics—or quickstart a
                    new Resolve project straight off an SD card.
                  </p>
                </div>
                <div className="flex items-center gap-2.5">
                  <button
                    type="button"
                    disabled={scanning}
                    onClick={handlePickSourceFolder}
                    className="rounded-md bg-zinc-100 px-4 py-2 text-xs font-medium text-zinc-950 hover:bg-white disabled:opacity-40"
                  >
                    {scanning ? "Scanning..." : "Select Folder"}
                  </button>
                  <button
                    type="button"
                    onClick={() => setShowQuickstart(true)}
                    className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-3.5 py-2 text-xs text-zinc-300 hover:bg-zinc-900"
                  >
                    <HardDrive className="h-3.5 w-3.5" />
                    Quickstart / SD Import
                  </button>
                </div>
              </div>
            ) : (
              <>
                {/* Top Folder & AI Toolbar */}
                <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800/60 px-5 py-2.5 text-xs">
                  <div className="flex items-center gap-3 min-w-0">
                    <button
                      type="button"
                      onClick={handlePickSourceFolder}
                      className="shrink-0 rounded border border-zinc-800 px-2.5 py-1 text-zinc-300 hover:bg-zinc-900"
                    >
                      Change Folder
                    </button>
                    <span className="truncate font-mono text-[11px] text-zinc-500 max-w-md">
                      {sourceFolder}
                    </span>
                  </div>

                  <div className="flex items-center gap-2.5 shrink-0 text-zinc-400">
                    {analyzingProgress ? (
                      <div className="flex items-center gap-1.5 rounded border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-zinc-200">
                        <Sparkles className="h-3 w-3 animate-pulse" />
                        <span>
                          {analyzingProgress.done}/{analyzingProgress.total}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            abortAnalysisRef.current = true;
                          }}
                          title="Pause AI Analysis"
                          className="ml-1 rounded p-0.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                        >
                          <Square className="h-2.5 w-2.5 fill-current" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        onClick={() => handleAnalyzeClips(stagedClips)}
                        className="flex items-center gap-1.5 rounded border border-zinc-800 px-2.5 py-1 text-zinc-300 hover:bg-zinc-900"
                      >
                        <Sparkles className="h-3 w-3" />
                        Analyze with AI
                      </button>
                    )}

                    <button
                      type="button"
                      onClick={handleCleanupEmptyFolders}
                      title="Safely remove empty subdirectories in current folder"
                      className="flex items-center gap-1 rounded border border-zinc-800 px-2 py-1 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
                    >
                      <FolderMinus className="h-3.5 w-3.5" />
                      Clean Empty
                    </button>

                    <select
                      value={sortBy}
                      onChange={(e) => setSortBy(e.target.value as SortKey)}
                      className="rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 focus:outline-none"
                    >
                      <option value="filename">Sort: Filename</option>
                      <option value="date">Sort: Shoot Date</option>
                      <option value="duration">Sort: Duration</option>
                      <option value="rating">Sort: Rating</option>
                      <option value="fps">Sort: FPS</option>
                    </select>

                    <button
                      type="button"
                      onClick={() => setCompactGrid((v) => !v)}
                      title={compactGrid ? "Comfortable grid" : "Compact grid"}
                      className="rounded border border-zinc-800 p-1 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
                    >
                      {compactGrid ? (
                        <Grid2x2 className="h-3.5 w-3.5" />
                      ) : (
                        <Grid3x3 className="h-3.5 w-3.5" />
                      )}
                    </button>
                  </div>
                </div>

                {/* Triage Filter Pills */}
                <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-900 bg-zinc-950/60 px-5 py-2 text-[11px]">
                  <div className="flex flex-wrap items-center gap-1.5">
                    {(
                      [
                        ["all", "All", stageCounts.all],
                        ["unassigned", "Unassigned", stageCounts.unassigned],
                        ["a-roll", "A-Roll", stageCounts.aRoll],
                        ["b-roll", "B-Roll", stageCounts.bRoll],
                        ["audio", "Audio", stageCounts.audio],
                        ["other", "Assets", stageCounts.other],
                        ["duds", "Duds", stageCounts.duds],
                        ["rated", "Rated", stageCounts.rated],
                      ] as const
                    ).map(([key, label, count]) => (
                      <button
                        key={key}
                        type="button"
                        onClick={() => setStageTab(key)}
                        className={`rounded-full px-2.5 py-0.5 transition-colors ${
                          stageTab === key
                            ? "bg-zinc-100 text-zinc-950 font-medium"
                            : "bg-zinc-900/80 text-zinc-400 hover:text-zinc-200"
                        }`}
                      >
                        {label} <span className="opacity-65">({count})</span>
                      </button>
                    ))}
                  </div>

                  <div className="flex items-center gap-3 text-zinc-500">
                    <button
                      type="button"
                      onClick={() => setSelectedIds(new Set(visibleStageClips.map((c) => c.id)))}
                      className="hover:text-zinc-300"
                    >
                      Select Visible ({visibleStageClips.length})
                    </button>
                    {selectedIds.size > 0 && (
                      <button
                        type="button"
                        onClick={() => setSelectedIds(new Set())}
                        className="hover:text-zinc-300"
                      >
                        Clear ({selectedIds.size})
                      </button>
                    )}
                  </div>
                </div>

                {/* Clip Grid */}
                <div className="flex-1 overflow-y-auto p-5">
                  {visibleStageClips.length === 0 ? (
                    <div className="flex h-full items-center justify-center text-xs text-zinc-500">
                      No clips match this triage filter.
                    </div>
                  ) : (
                    <div className={`grid ${gridColsClass}`}>
                      {visibleStageClips.map((clip) => (
                        <ClipCard
                          key={clip.id}
                          clip={clip}
                          selected={selectedIds.has(clip.id)}
                          onSelect={handleSelectClip}
                          onOpenLightbox={(c) => setLightboxClipId(c.id)}
                          onQuickToggleDud={handleQuickToggleDud}
                          onReveal={(p) => api.revealInExplorer(p)}
                          onRequestPreview={requestPreview}
                        />
                      ))}
                    </div>
                  )}
                </div>
              </>
            )}
          </main>
        ) : view === "studio" ? (
          <CreativeStudio
            existingProjects={existingProjects}
            selectedClips={selectedClips}
            onOpenLightbox={(c) => {
              setOverrideLightboxClip(c);
              setLightboxClipId(c.id);
            }}
            onReveal={(p) => api.revealInExplorer(p)}
            onExportBlueprintToResolve={handleExportBlueprintToResolve}
            onNotify={notify}
          />
        ) : (
          /* Library View */
          <main className="flex flex-1 flex-col overflow-hidden">
            <div className="flex flex-wrap items-center gap-2.5 border-b border-zinc-800/60 px-5 py-3 text-xs">
              <div className="relative flex-1 min-w-56 max-w-md">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-zinc-500" />
                <input
                  type="text"
                  value={searchText}
                  onChange={(e) => setSearchText(e.target.value)}
                  placeholder={
                    semanticMode
                      ? filterMediaType === "audio"
                        ? 'Audio AI: "cinematic bass drop", "whoosh", "upbeat lo-fi"...'
                        : 'AI Search (CLIP + CLAP): "golden hour portrait", "rain ambience"...'
                      : "Search filename, project, tags, artist, date..."
                  }
                  className="w-full rounded-md border border-zinc-800 bg-zinc-900 pl-8 pr-3 py-1.5 text-zinc-100 placeholder-zinc-500 focus:border-zinc-600 focus:outline-none"
                />
              </div>

              <button
                type="button"
                onClick={() => {
                  if (!semanticMode && !aiStatus?.modelsReady && !aiStatus?.clapModelsReady) {
                    setShowSettings(true);
                    notify("Download CLIP or CLAP models in Settings to enable AI Search");
                    return;
                  }
                  setSemanticMode((m) => !m);
                }}
                className={`flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 transition-colors ${
                  semanticMode
                    ? "border-zinc-200 bg-zinc-100 text-zinc-950 font-medium"
                    : "border-zinc-800 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
                }`}
                title="Toggle local AI semantic search (CLIP for video, CLAP for audio)"
              >
                <Sparkles className="h-3.5 w-3.5" />
                AI Search
              </button>

              <select
                value={filterMediaType}
                onChange={(e) => setFilterMediaType(e.target.value)}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value="all">All Media</option>
                <option value="video">Video</option>
                <option value="audio">Audio (Music / SFX)</option>
                <option value="other">Graphics / LUTs / Docs</option>
              </select>

              {libraryClips.some((c) => !c.aiAnalyzed) && (
                <button
                  type="button"
                  disabled={analyzingProgress !== null}
                  onClick={() => handleAnalyzeClips(libraryClips)}
                  className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1.5 text-zinc-300 hover:bg-zinc-900 disabled:opacity-50"
                >
                  {analyzingProgress
                    ? `Indexing ${analyzingProgress.done}/${analyzingProgress.total}`
                    : "Index Unanalyzed"}
                </button>
              )}

              <select
                value={filterRole}
                onChange={(e) => setFilterRole(e.target.value)}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value="all">All Roles</option>
                <option value="A-Roll">A-Roll</option>
                <option value="B-Roll">B-Roll</option>
                <option value="SFX">SFX</option>
                <option value="Music">Music</option>
                <option value="Dialogue_VO">Dialogue / VO</option>
                <option value="Dud">Duds / Rejects</option>
                <option value="Unclassified">Unclassified</option>
              </select>

              <select
                value={filterBucket}
                onChange={(e) => setFilterBucket(e.target.value)}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value="all">All Buckets</option>
                <option value="client">Client</option>
                <option value="social">Social</option>
                <option value="assets">Assets Bank</option>
                <option value="inbox">Unorganized</option>
              </select>

              <select
                value={filterOrientation}
                onChange={(e) => setFilterOrientation(e.target.value)}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value="all">All Aspects</option>
                <option value="horizontal">16:9</option>
                <option value="vertical">9:16</option>
              </select>

              <select
                value={filterFps}
                onChange={(e) => setFilterFps(e.target.value)}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value="all">All FPS</option>
                <option value="24">24p</option>
                <option value="30">30p</option>
                <option value="60+">60p+ Slow-Mo</option>
              </select>

              <select
                value={filterBpm}
                onChange={(e) => setFilterBpm(e.target.value)}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value="all">Any BPM</option>
                <option value="slow">&lt;95 Slow</option>
                <option value="mid">95–120 Mid</option>
                <option value="upbeat">120+ Upbeat</option>
              </select>

              <select
                value={filterMinRating}
                onChange={(e) => setFilterMinRating(Number(e.target.value))}
                className="rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-300 focus:outline-none"
              >
                <option value={0}>Any ★</option>
                <option value={3}>3+ ★</option>
                <option value={4}>4+ ★</option>
                <option value={5}>5 ★</option>
              </select>

              <button
                type="button"
                onClick={() => setShowDriveRelink(true)}
                title="Relink moved external drive letters (e.g. F:\ → G:\)"
                className="rounded-md border border-zinc-800 px-2 py-1.5 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
              >
                Relink Drive
              </button>

              <span className="ml-auto text-zinc-500">
                {libraryClips.length} clip{libraryClips.length === 1 ? "" : "s"}
              </span>
            </div>

            {semanticMode && aiStatus && aiStatus.mismatchedEmbeddings > 0 && (
              <div className="flex items-center justify-between border-b border-amber-500/25 bg-amber-950/25 px-5 py-1.5 text-[11px] text-amber-200">
                <span>
                  {aiStatus.mismatchedEmbeddings} clip{aiStatus.mismatchedEmbeddings === 1 ? "" : "s"}{" "}
                  were indexed with another AI model dimension and won&apos;t match {aiStatus.activeEmbeddingDim}d search.
                </span>
                <button
                  type="button"
                  onClick={handleResetMismatchedAi}
                  className="rounded border border-amber-500/40 px-2 py-0.5 hover:bg-amber-900/40"
                >
                  Reset for Re-index
                </button>
              </div>
            )}

            <div className="flex-1 overflow-y-auto p-5">
              {libraryClips.length === 0 ? (
                <div className="flex h-full items-center justify-center text-xs text-zinc-500">
                  No indexed clips match your filters yet.
                </div>
              ) : (
                <div className={`grid ${gridColsClass}`}>
                  {libraryClips.map((clip) => (
                    <ClipCard
                      key={clip.id}
                      clip={clip}
                      selected={selectedIds.has(clip.id)}
                      onSelect={handleSelectClip}
                      onOpenLightbox={(c) => setLightboxClipId(c.id)}
                      onQuickToggleDud={handleQuickToggleDud}
                      onReveal={(p) => api.revealInExplorer(p)}
                      onRequestPreview={requestPreview}
                    />
                  ))}
                </div>
              )}
            </div>
          </main>
        )}

        {/* Unified Minimal Right Inspector (works in both Stage and Library!) */}
        {showInspector && (
          <aside className="flex w-76 shrink-0 flex-col border-l border-zinc-800/80 bg-zinc-950">
            <div className="flex-1 overflow-y-auto p-4 space-y-4 text-xs">
              <div className="flex items-center justify-between gap-2">
                <span className="truncate font-medium text-zinc-200">
                  {selectedClips.length === 0
                    ? "No selection"
                    : selectedClips.length === 1
                      ? primaryClip?.originalFilename
                      : `${selectedClips.length} clips selected`}
                </span>
                {selectedClips.length > 0 && (
                  <div className="flex items-center gap-1 shrink-0">
                    {primaryClip && (
                      <button
                        type="button"
                        onClick={() => setLightboxClipId(primaryClip.id)}
                        title="Play / Inspect (Space)"
                        className="rounded p-1 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-100"
                      >
                        <Play className="h-3.5 w-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() =>
                        applyPatch({
                          status: isClipDud(primaryClip!) ? "keep" : "reject",
                          aiRole: isClipDud(primaryClip!) ? "B-Roll" : "Dud",
                        })
                      }
                      title="Toggle Dud / Reject (D)"
                      className={`rounded p-1 ${
                        primaryClip && isClipDud(primaryClip)
                          ? "text-amber-300 bg-amber-950/40"
                          : "text-zinc-500 hover:text-zinc-200"
                      }`}
                    >
                      <XCircle className="h-4 w-4" />
                    </button>
                  </div>
                )}
              </div>

              {selectedClips.length > 0 && primaryClip && (
                <>
                  {/* Footage / Audio Role */}
                  {(primaryClip.mediaType === "video" || primaryClip.mediaType === "audio") && (
                    <div className="space-y-1.5">
                      <label className="text-[11px] text-zinc-500">
                        {primaryClip.mediaType === "audio"
                          ? "Audio Category"
                          : "Footage Role (Keys A / B / D)"}
                      </label>
                      <div className="grid grid-cols-3 gap-1">
                        {(primaryClip.mediaType === "audio"
                          ? (["SFX", "Music", "Dialogue_VO"] as const)
                          : (["A-Roll", "B-Roll", "Dud"] as const)
                        ).map((role) => {
                          const dud = isClipDud(primaryClip);
                          const active =
                            role === "Dud" ? dud : !dud && primaryClip.aiRole === role;
                          const activeClass =
                            role === "A-Roll" || role === "Dialogue_VO"
                              ? "border-sky-500/50 bg-sky-500/20 text-sky-200 font-medium"
                              : role === "B-Roll" || role === "Music"
                                ? "border-emerald-500/50 bg-emerald-500/20 text-emerald-200 font-medium"
                                : role === "SFX"
                                  ? "border-violet-500/50 bg-violet-500/20 text-violet-200 font-medium"
                                  : "border-amber-500/50 bg-amber-500/20 text-amber-200 font-medium";
                          return (
                            <button
                              key={role}
                              type="button"
                              onClick={() =>
                                applyPatch({
                                  aiRole: role,
                                  status: role === "Dud" ? "reject" : "keep",
                                })
                              }
                              className={`rounded-md border py-1.5 text-[11px] transition-colors ${
                                active
                                  ? activeClass
                                  : "border-zinc-800 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
                              }`}
                            >
                              {role.replace("_", " ")}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {/* Bucket */}
                  <div className="space-y-1.5">
                    <label className="text-[11px] text-zinc-500">Destination Bucket</label>
                    <div className="grid grid-cols-3 gap-1.5">
                      {(["client", "social", "assets"] as const).map((b) => (
                        <button
                          key={b}
                          type="button"
                          onClick={() => applyPatch({ bucket: b })}
                          className={`rounded-md border py-1.5 text-xs capitalize transition-colors ${
                            primaryClip.bucket === b
                              ? "border-zinc-200 bg-zinc-100 text-zinc-950 font-medium"
                              : "border-zinc-800 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
                          }`}
                        >
                          {b}
                        </button>
                      ))}
                    </div>
                  </div>

                  {/* Social Format */}
                  {primaryClip.bucket === "social" && (
                    <div className="space-y-1.5">
                      <label className="text-[11px] text-zinc-500">Social Format</label>
                      <div className="grid grid-cols-3 gap-1">
                        {SOCIAL_FORMATS.map((fmt) => (
                          <button
                            key={fmt}
                            type="button"
                            onClick={() => applyPatch({ socialFormat: fmt })}
                            className={`rounded border py-1 text-[11px] transition-colors ${
                              primaryClip.socialFormat === fmt
                                ? "border-zinc-400 bg-zinc-800 text-zinc-100"
                                : "border-zinc-800/80 text-zinc-500 hover:text-zinc-300"
                            }`}
                          >
                            {fmt.replace("_", " ")}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {/* Project or Topic with Autocomplete */}
                  <div className="space-y-1.5">
                    <label className="text-[11px] text-zinc-500">
                      {primaryClip.bucket === "client" ? "Client / Project Name" : "Topic / Folder"}
                    </label>
                    <input
                      type="text"
                      list="existing-projects-list"
                      value={projectInput}
                      onChange={(e) => setProjectInput(e.target.value)}
                      onBlur={() => applyPatch({ projectOrTopic: projectInput })}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") applyPatch({ projectOrTopic: projectInput });
                      }}
                      placeholder={primaryClip.bucket === "client" ? "Acme_Campaign" : "Tokyo_Vlog"}
                      className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                    />
                    <datalist id="existing-projects-list">
                      {existingProjects.map((p) => (
                        <option key={p} value={p} />
                      ))}
                    </datalist>
                  </div>

                  {/* Live Target Path Preview */}
                  <div className="rounded-md border border-zinc-800/70 bg-zinc-900/40 px-2.5 py-2 space-y-1">
                    <span className="block text-[10px] uppercase tracking-wider text-zinc-500">
                      Target Path Preview
                    </span>
                    <p
                      className="font-mono text-[10px] text-zinc-300 break-all leading-relaxed"
                      title={liveTargetPreview || ""}
                    >
                      {liveTargetPreview || "Assign Client or Social bucket to route"}
                    </p>
                  </div>

                  {/* Rating */}
                  <div className="space-y-1.5">
                    <label className="text-[11px] text-zinc-500">Rating (Keys 1–5)</label>
                    <div className="flex items-center gap-1">
                      {[1, 2, 3, 4, 5].map((n) => (
                        <button
                          key={n}
                          type="button"
                          onClick={() => applyPatch({ rating: n, status: "keep" })}
                          className="rounded p-1 hover:bg-zinc-900"
                        >
                          <Star
                            className={`h-4 w-4 ${
                              primaryClip.rating >= n
                                ? "fill-zinc-200 text-zinc-200"
                                : "text-zinc-700"
                            }`}
                          />
                        </button>
                      ))}
                    </div>
                  </div>

                  {/* AI Tags with 1-Click Accept */}
                  {primaryClip.aiAnalyzed && (
                    <div className="rounded-md border border-zinc-800/70 bg-zinc-900/40 p-2.5 space-y-2">
                      <div className="flex items-center justify-between text-[11px]">
                        <span className="flex items-center gap-1 text-zinc-400">
                          <Sparkles className="h-3 w-3" />
                          AI Detected
                        </span>
                        {primaryClip.aiTags.length > 0 && (
                          <button
                            type="button"
                            onClick={() => applyPatch({ acceptAiTags: true })}
                            className="flex items-center gap-1 text-[10px] text-zinc-300 hover:text-white"
                          >
                            <Check className="h-3 w-3" />
                            Apply Tags
                          </button>
                        )}
                      </div>
                      {primaryClip.aiTags.length > 0 && (
                        <div className="flex flex-wrap gap-1">
                          {primaryClip.aiTags.map((t) => (
                            <span
                              key={t}
                              className="rounded bg-zinc-800/80 px-1.5 py-0.5 text-[10px] text-zinc-300"
                            >
                              {t}
                            </span>
                          ))}
                        </div>
                      )}
                    </div>
                  )}

                  {/* Speech Transcript / Brief Text + Quick Actions */}
                  {(primaryClip.mediaType === "video" ||
                    primaryClip.mediaType === "audio" ||
                    primaryClip.mediaType === "doc") && (
                    <div className="rounded-md border border-zinc-800/70 bg-zinc-900/40 p-2.5 space-y-2">
                      <div className="flex items-center justify-between text-[11px]">
                        <span className="flex items-center gap-1 text-zinc-400">
                          <Mic className="h-3 w-3" />
                          {primaryClip.mediaType === "doc" ? "Indexed Brief" : "Speech Transcript"}
                        </span>
                        {primaryClip.mediaType !== "doc" && (
                          <button
                            type="button"
                            onClick={() => handleTranscribeClip(primaryClip)}
                            className="text-[10px] text-zinc-300 hover:text-white"
                          >
                            {primaryClip.transcript ? "Re-run" : "Transcribe"}
                          </button>
                        )}
                      </div>
                      {primaryClip.transcript ? (
                        <p className="max-h-24 overflow-y-auto text-[10px] text-zinc-300 leading-relaxed">
                          {primaryClip.transcript}
                        </p>
                      ) : (
                        <p className="text-[10px] text-zinc-500">
                          Not transcribed yet. Click Transcribe to search dialogue &amp; feed quotes
                          into Studio.
                        </p>
                      )}
                    </div>
                  )}

                  <button
                    type="button"
                    onClick={() => setView("studio")}
                    className="flex w-full items-center justify-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-900/60 py-1.5 text-[11px] text-zinc-300 hover:bg-zinc-900 hover:text-white"
                  >
                    <Wand2 className="h-3 w-3" />
                    Brainstorm Audio &amp; Edit in Studio
                  </button>

                  {/* Atomic Multi-Select Tags */}
                  <div className="space-y-2">
                    <label className="text-[11px] text-zinc-500">
                      Tags {selectedClips.length > 1 ? "(merges safely per clip)" : ""}
                    </label>
                    <div className="flex flex-wrap gap-1.5">
                      {[...QUICK_TAGS, ...allSelectedCustomTags].map((tag) => {
                        const state = getTagState(tag);
                        return (
                          <button
                            key={tag}
                            type="button"
                            onClick={() => toggleTagAtomic(tag)}
                            className={`rounded-full border px-2 py-0.5 text-[11px] transition-colors ${
                              state === "all"
                                ? "border-zinc-300 bg-zinc-800 text-zinc-100"
                                : state === "some"
                                  ? "border-dashed border-zinc-500 bg-zinc-900 text-zinc-300"
                                  : "border-zinc-800 text-zinc-500 hover:text-zinc-300"
                            }`}
                          >
                            {tag}
                          </button>
                        );
                      })}
                    </div>
                    <input
                      type="text"
                      value={customTag}
                      onChange={(e) => setCustomTag(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" && customTag.trim()) {
                          applyPatch({ addTag: customTag.trim() });
                          setCustomTag("");
                        }
                      }}
                      placeholder="Add custom tag + Enter"
                      className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                    />
                  </div>
                </>
              )}
            </div>

            {view === "stage" && (
              <div className="border-t border-zinc-800/80 p-4 space-y-2">
                <button
                  type="button"
                  onClick={handlePreviewDryRun}
                  className="flex w-full items-center justify-center gap-2 rounded-md bg-zinc-100 py-2 text-xs font-medium text-zinc-950 hover:bg-white"
                >
                  <FolderTree className="h-3.5 w-3.5" />
                  Preview Folder Tree
                </button>
                <p className="text-center text-[10px] text-zinc-500">
                  Space Play · Shift+Click Range · A/B/D Role · 1–5 Rate
                </p>
              </div>
            )}
          </aside>
        )}
      </div>

      {/* Playable Rec.709 Quick-Look Lightbox */}
      {lightboxClip && (
        <ClipLightbox
          clip={lightboxClip}
          index={lightboxIndex >= 0 ? lightboxIndex : 0}
          total={lightboxIndex >= 0 ? activeList.length : 1}
          onClose={() => {
            setLightboxClipId(null);
            setOverrideLightboxClip(null);
          }}
          onPrev={() => {
            if (lightboxIndex > 0) setLightboxClipId(activeList[lightboxIndex - 1].id);
          }}
          onNext={() => {
            if (lightboxIndex < activeList.length - 1)
              setLightboxClipId(activeList[lightboxIndex + 1].id);
          }}
          onPatch={handleSinglePatch}
          onTranscribe={handleTranscribeClip}
          onReveal={(p) => api.revealInExplorer(p)}
        />
      )}

      {/* Dry-Run Folder Tree Modal */}
      {dryRunPlan && (
        <DryRunModal
          plan={dryRunPlan}
          executing={executing}
          onCancel={() => setDryRunPlan(null)}
          onConfirm={handleConfirmOrganize}
        />
      )}

      {/* Project Quickstart & SD Card Import Modal */}
      {showQuickstart && (
        <QuickstartModal
          destinationRoot={settings?.destinationRoot || ""}
          onClose={() => setShowQuickstart(false)}
          onCompleted={handleQuickstartCompleted}
          onOpenSettings={() => setShowSettings(true)}
        />
      )}

      {/* Phase 3: DaVinci Resolve FCPXML Export Modal */}
      {(showResolveExport || blueprintExport) && (
        <ResolveExportModal
          clips={
            blueprintExport
              ? blueprintExport.clips
              : selectedClips.length > 0
                ? selectedClips
                : activeList
          }
          defaultName={
            blueprintExport ? blueprintExport.name : primaryClip?.projectOrTopic || "Selects_Timeline"
          }
          chapterMarkers={blueprintExport?.markers}
          onClose={() => {
            setShowResolveExport(false);
            setBlueprintExport(null);
          }}
          onReveal={(p) => api.revealInExplorer(p)}
        />
      )}

      {/* Move History & Multi-Step Undo Modal */}
      {showHistory && (
        <MoveHistoryModal
          onClose={() => setShowHistory(false)}
          onUndone={async (reverted) => {
            notify(`Restored ${reverted} clip${reverted === 1 ? "" : "s"}`);
            const lb = await api.getLastBatch();
            setLastBatch(lb);
            if (sourceFolder) {
              setStagedClips(await api.scanFolder(sourceFolder));
            }
            if (view === "library") loadLibrary();
          }}
        />
      )}

      {/* Duplicate & Near-Duplicate Finder Modal */}
      {showDuplicates && (
        <DuplicatesModal
          clipIds={view === "stage" && stagedClips.length > 0 ? stagedClips.map((c) => c.id) : undefined}
          onClose={() => setShowDuplicates(false)}
          onMarkDud={async (clip) => {
            await handleSinglePatch(clip.id, { aiRole: "Dud", status: "reject" });
            notify(`Marked ${clip.originalFilename} as Dud`);
          }}
          onOpenLightbox={(clip) => {
            setShowDuplicates(false);
            setOverrideLightboxClip(clip);
            setLightboxClipId(clip.id);
          }}
          onReveal={(p) => api.revealInExplorer(p)}
        />
      )}

      {/* External Drive Letter Relink Modal */}
      {showDriveRelink && (
        <DriveRelinkModal
          onClose={() => setShowDriveRelink(false)}
          onRelinked={(count) => {
            notify(`Relinked ${count} library clip path${count === 1 ? "" : "s"}`);
            if (view === "library") loadLibrary();
          }}
        />
      )}

      {/* Settings Modal */}
      {showSettings && settings && (
        <SettingsModal
          settings={settings}
          toolchain={toolchain}
          aiStatus={aiStatus}
          downloadingAi={downloadingAi}
          downloadingClap={downloadingClap}
          downloadingWhisper={downloadingWhisper}
          onDownloadAi={handleDownloadAi}
          onDownloadClap={handleDownloadClap}
          onDownloadWhisper={handleDownloadWhisper}
          onResetMismatchedAi={handleResetMismatchedAi}
          onClose={() => setShowSettings(false)}
          onSave={handleSaveSettings}
        />
      )}

      {/* Subtle Toast */}
      {toast && (
        <div className="fixed bottom-4 left-1/2 z-50 -translate-x-1/2 rounded-full border border-zinc-700 bg-zinc-900 px-4 py-1.5 text-xs text-zinc-200 shadow-lg">
          {toast}
        </div>
      )}
    </div>
  );
}

export default App;
