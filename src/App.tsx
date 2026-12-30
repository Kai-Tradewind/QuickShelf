import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
} from "react";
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
  Moon,
  Play,
  Printer,
  Search,
  Settings,
  Sparkles,
  Square,
  Star,
  Sun,
  Undo2,
  Wand2,
  XCircle,
} from "lucide-react";
import { api } from "./api";
import { applyTheme, getStoredTheme, type ThemeMode } from "./theme";
import { ClipCard } from "./components/ClipCard";
import { ClipLightbox } from "./components/ClipLightbox";
import { DryRunModal } from "./components/DryRunModal";

const CreativeStudio = lazy(() =>
  import("./components/CreativeStudio").then((m) => ({ default: m.CreativeStudio }))
);
const PrintStudio = lazy(() =>
  import("./components/PrintStudio").then((m) => ({ default: m.PrintStudio }))
);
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
  ResolveRoughCutItem,
  ToolchainStatus,
} from "./types";

const QUICK_TAGS = ["A-Roll", "B-Roll", "Hero", "Slow-Mo", "Talking Head", "Establishing", "Detail"];
const SOCIAL_FORMATS = ["Reels", "YouTube", "B-Roll_Bank"];

type TriageTab = "all" | "unassigned" | "a-roll" | "b-roll" | "audio" | "other" | "duds" | "rated";
type SortKey = "filename" | "date" | "duration" | "rating" | "fps";

function isClipDud(c: ClipRecord): boolean {
  return c.status === "reject" || c.aiRole === "Dud";
}

function isPrintablePhotoClip(c: ClipRecord): boolean {
  if (c.mediaType !== "graphic") return false;
  return /\.(jpe?g|png|webp)$/i.test(c.originalFilename);
}

export function App() {
  const [theme, setTheme] = useState<ThemeMode>(() => getStoredTheme());
  const [view, setView] = useState<"stage" | "library" | "studio" | "print">("stage");
  const [printSheetCount, setPrintSheetCount] = useState(0);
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
    roughCutItems?: ResolveRoughCutItem[];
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

  const toggleTheme = useCallback(() => {
    setTheme((prev) => {
      const next: ThemeMode = prev === "dark" ? "light" : "dark";
      applyTheme(next);
      return next;
    });
  }, []);

  const notify = useCallback((msg: string) => {
    setToast(msg);
    setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 3800);
  }, []);

  const refreshSystem = useCallback(async () => {
    const [s, tc, lb, ai, projects, tray] = await Promise.all([
      api.getSettings(),
      api.getToolchainStatus(),
      api.getLastBatch(),
      api.getAiStatus(),
      api.getDistinctProjects(),
      api.listPrintTray().catch(() => []),
    ]);
    setSettings(s);
    setToolchain(tc);
    setLastBatch(lb);
    setAiStatus(ai);
    setExistingProjects(projects);
    setPrintSheetCount(tray.reduce((sum, it) => sum + Math.max(1, it.copies), 0));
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
    markers: ResolveChapterMarker[],
    roughCutItems?: ResolveRoughCutItem[]
  ) => {
    try {
      const all = await api.queryLibrary({ onlyOrganized: false });
      const byId = new Map(all.map((c) => [c.id, c]));
      const ordered = clipIds
        .map((id) => byId.get(id))
        .filter((c): c is ClipRecord => Boolean(c));
      if (ordered.length === 0) {
        notify("No clips available to export from this rough cut");
        return;
      }
      setBlueprintExport({ clips: ordered, name: timelineName, markers, roughCutItems });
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
        const rawErr = String(e);
        const msg = `AI error on ${clip.originalFilename}: ${rawErr}`;
        setAiError(msg);
        const isFatalEngineError =
          /not downloaded|ONNX Runtime|NPU worker|not found|not loaded/i.test(rawErr);
        if (isFatalEngineError) {
          notify(msg);
          break;
        }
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
    ? "grid-cols-3 gap-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6"
    : "grid-cols-2 gap-4 md:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5";

  const showInspector =
    (view === "stage" && stagedClips.length > 0) || (view === "library" && selectedClips.length > 0);

  const stageUnanalyzedCount = useMemo(
    () =>
      stagedClips.filter((c) => {
        if (c.mediaType === "video") return !c.aiAnalyzed;
        if (c.mediaType === "audio") return !c.aiAnalyzed && c.waveformPeaks.length === 0;
        if (c.mediaType === "doc") return !c.transcript;
        return false;
      }).length,
    [stagedClips]
  );

  const stageReadyCount = useMemo(
    () =>
      stagedClips.filter(
        (c) =>
          c.bucket !== "inbox" ||
          ((c.status === "reject" || c.aiRole === "Dud") && settings?.dudHandling !== "skip")
      ).length,
    [stagedClips, settings?.dudHandling]
  );

  const offlineLibraryCount = useMemo(
    () => libraryClips.filter((c) => c.isOffline).length,
    [libraryClips]
  );

  const hasActiveLibraryFilters =
    filterMediaType !== "all" ||
    filterBucket !== "all" ||
    filterRole !== "all" ||
    filterOrientation !== "all" ||
    filterFps !== "all" ||
    filterBpm !== "all" ||
    filterMinRating > 0 ||
    searchText.trim().length > 0;

  const resetLibraryFilters = () => {
    setSearchText("");
    setFilterMediaType("all");
    setFilterBucket("all");
    setFilterRole("all");
    setFilterOrientation("all");
    setFilterFps("all");
    setFilterBpm("all");
    setFilterMinRating(0);
  };

  return (
    <div className="qs-app-shell flex h-screen w-screen flex-col bg-obsidian text-bone">
      {/* Darkroom Monograph Top Navigation */}
      <header className="flex h-13 shrink-0 items-center justify-between border-b border-bone/11 bg-obsidian px-5">
        <div className="flex items-center gap-6">
          <div className="flex items-center gap-2">
            <span
              className={`h-2 w-2 rounded-full ${
                toolchain?.ffmpegFound ? "bg-crimson" : "bg-gold"
              }`}
              title={toolchain?.ffmpegFound ? "FFmpeg toolchain ready" : "FFmpeg not detected"}
            />
            <span className="text-sm font-medium tracking-tight text-bone">QuickShelf</span>
          </div>

          <nav className="flex items-center gap-5" aria-label="Workspace Views">
            {(
              [
                ["stage", "01", "Stage", "Ingest, preview, and sort folders"],
                ["library", "02", "Library", "Search indexed footage, audio, and briefs"],
                ["studio", "03", "Studio", "Local AI audio matcher and edit blueprints"],
                ["print", "04", "Print", "Stage and print 4×6 borderless photo batches"],
              ] as const
            ).map(([key, num, label, tip]) => {
              const active = view === key;
              return (
                <button
                  key={key}
                  type="button"
                  title={tip}
                  onClick={() => {
                    setView(key);
                    if (key !== "studio") setSelectedIds(new Set());
                  }}
                  className={`relative flex h-13 items-center gap-1.5 text-xs transition-colors ${
                    active ? "text-bone font-medium" : "text-stone hover:text-bone"
                  }`}
                >
                  <span className="font-mono text-[10px] text-ash">{num}</span>
                  <span>{label}</span>
                  {key === "print" && printSheetCount > 0 && (
                    <span className="rounded-[2px] bg-raised px-1 py-0.5 font-mono text-[9px] text-bone tabular">
                      {printSheetCount}
                    </span>
                  )}
                  {active && (
                    <span className="absolute inset-x-0 bottom-0 h-[1.5px] bg-crimson" />
                  )}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Clearly Grouped & Labeled Utility Actions */}
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowQuickstart(true)}
            className="flex items-center gap-1.5 rounded-[3px] border border-bone/14 bg-surface px-2.5 py-1.5 text-xs text-bone hover:border-bone/30 transition-colors"
            title="Create project folders and safely copy media from an SD card"
          >
            <HardDrive className="h-3.5 w-3.5 text-stone" />
            SD Quickstart
          </button>

          {activeList.length > 0 && view !== "studio" && (
            <button
              type="button"
              onClick={() => setShowResolveExport(true)}
              className="flex items-center gap-1.5 rounded-[3px] border border-bone/14 bg-surface px-2.5 py-1.5 text-xs text-bone hover:border-bone/30 transition-colors"
              title="Export selected or visible clips as a DaVinci Resolve .fcpxml timeline"
            >
              <Clapperboard className="h-3.5 w-3.5 text-stone" />
              Export Resolve
            </button>
          )}

          <span className="mx-1 h-4 w-px bg-bone/12" />

          <button
            type="button"
            onClick={() => setShowDuplicates(true)}
            className="flex items-center gap-1.5 rounded-[3px] px-2 py-1.5 text-xs text-stone hover:bg-surface hover:text-bone transition-colors"
            title="Find exact duplicates and near-identical visual takes"
          >
            <CopyCheck className="h-3.5 w-3.5" />
            <span className="hidden lg:inline">Duplicates</span>
          </button>

          <button
            type="button"
            onClick={() => setShowHistory(true)}
            className="flex items-center gap-1.5 rounded-[3px] px-2 py-1.5 text-xs text-stone hover:bg-surface hover:text-bone transition-colors"
            title="Inspect past organization batches and undo safely"
          >
            <History className="h-3.5 w-3.5" />
            <span className="hidden lg:inline">History</span>
          </button>

          {lastBatch && (
            <button
              type="button"
              onClick={handleUndo}
              className="flex items-center gap-1.5 rounded-[3px] border border-bone/14 px-2.5 py-1.5 font-mono text-[11px] text-bone hover:bg-surface transition-colors tabular"
              title="Revert the most recent file move batch"
            >
              <Undo2 className="h-3.5 w-3.5 text-stone" />
              Undo ({lastBatch.movedCount})
            </button>
          )}

          <button
            type="button"
            onClick={toggleTheme}
            className="flex items-center gap-1.5 rounded-[3px] border border-bone/14 px-2 py-1.5 text-xs text-stone hover:border-bone/28 hover:text-bone transition-colors"
            title={
              theme === "dark"
                ? "Switch to Light Mode (Archival Paper)"
                : "Switch to Dark Mode (Darkroom)"
            }
            aria-label={theme === "dark" ? "Switch to light mode" : "Switch to dark mode"}
          >
            {theme === "dark" ? (
              <Sun className="h-3.5 w-3.5" />
            ) : (
              <Moon className="h-3.5 w-3.5" />
            )}
          </button>

          <button
            type="button"
            onClick={() => setShowSettings(true)}
            className="flex items-center gap-1.5 rounded-[3px] border border-bone/14 px-2.5 py-1.5 text-xs text-stone hover:border-bone/28 hover:text-bone transition-colors"
            title="Folder templates, C-Log3 LUT, Local AI, and Ollama settings"
          >
            <Settings className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Settings</span>
          </button>
        </div>
      </header>

      {/* Persistent AI Notice Banner */}
      {aiError && (
        <div className="flex items-center justify-between gap-3 border-b border-crimson/35 bg-crimson/10 px-5 py-2 text-xs text-bone">
          <span className="truncate" title={aiError}>
            {aiError}
          </span>
          <button
            type="button"
            onClick={() => setAiError(null)}
            className="shrink-0 rounded-[2px] border border-crimson/40 px-2 py-0.5 text-[11px] text-bone hover:bg-crimson/20"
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
              <div className="flex flex-1 flex-col items-center justify-center gap-8 p-8 text-center">
                <div className="space-y-2 max-w-lg">
                  <span className="font-mono text-[10px] text-ash">
                    01 · Non-Destructive Ingest &amp; Organization
                  </span>
                  <h1 className="font-display text-3xl text-bone">
                    Stage footage or project assets
                  </h1>
                  <p className="text-xs text-stone leading-relaxed">
                    Scan Canon 10-bit H.265 C-Log3 clips, audio, LUTs, graphics, and client briefs.
                    Original camera filenames stay untouched for DaVinci Resolve relinking.
                  </p>
                </div>

                <div className="flex items-center gap-3">
                  <button
                    type="button"
                    disabled={scanning}
                    onClick={handlePickSourceFolder}
                    className="flex items-center gap-2 rounded-[3px] bg-bone px-4 py-2 text-xs font-medium text-obsidian hover:opacity-90 disabled:opacity-40 transition-colors"
                  >
                    <FolderPlus className="h-3.5 w-3.5" />
                    {scanning ? "Scanning Folder" : "Select Source Folder"}
                  </button>
                  <button
                    type="button"
                    onClick={() => setShowQuickstart(true)}
                    className="flex items-center gap-2 rounded-[3px] border border-bone/16 bg-surface px-4 py-2 text-xs text-bone hover:border-bone/32 transition-colors"
                  >
                    <HardDrive className="h-3.5 w-3.5 text-stone" />
                    Quickstart / SD Offload
                  </button>
                </div>

                <div className="grid max-w-2xl grid-cols-1 gap-3 pt-2 text-left sm:grid-cols-3">
                  {[
                    [
                      "01",
                      "Stage or Offload",
                      "Open any messy folder or copy + byte-verify straight off a camera card.",
                    ],
                    [
                      "02",
                      "AI Assist & Classify",
                      "Local CLIP, CLAP & Whisper tag A-Roll, B-Roll, Audio & Duds. Override anytime.",
                    ],
                    [
                      "03",
                      "Preview & Safe Move",
                      "Verify the exact project-first folder tree before moving with full Undo history.",
                    ],
                  ].map(([num, title, desc]) => (
                    <div
                      key={num}
                      className="rounded-[3px] border border-bone/9 bg-surface p-3.5 space-y-1"
                    >
                      <div className="flex items-center gap-2">
                        <span className="font-mono text-[10px] text-crimson">{num}</span>
                        <span className="text-xs font-medium text-bone">{title}</span>
                      </div>
                      <p className="text-[11px] text-stone leading-relaxed">{desc}</p>
                    </div>
                  ))}
                </div>
              </div>
            ) : (
              <>
                {/* Top Folder & AI Assist Toolbar */}
                <div className="flex flex-wrap items-center justify-between gap-3 border-b border-bone/10 bg-surface px-5 py-2.5 text-xs">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <button
                      type="button"
                      onClick={handlePickSourceFolder}
                      className="shrink-0 rounded-[3px] border border-bone/14 bg-obsidian px-2.5 py-1 text-bone hover:border-bone/30 transition-colors"
                    >
                      Change Folder
                    </button>
                    <button
                      type="button"
                      onClick={handleCleanupEmptyFolders}
                      title="Safely remove empty subdirectories left behind after moving files"
                      className="flex shrink-0 items-center gap-1 rounded-[3px] border border-bone/12 px-2 py-1 text-stone hover:border-bone/26 hover:text-bone transition-colors"
                    >
                      <FolderMinus className="h-3.5 w-3.5" />
                      Clean Empty
                    </button>
                    <span className="truncate font-mono text-[11px] text-ash max-w-md" title={sourceFolder}>
                      {sourceFolder}
                    </span>
                  </div>

                  <div className="flex items-center gap-2.5 shrink-0">
                    {analyzingProgress ? (
                      <div className="flex items-center gap-2 rounded-[3px] border border-crimson/50 bg-crimson/10 px-2.5 py-1 font-mono text-[11px] text-bone tabular">
                        <Sparkles className="h-3 w-3 text-crimson" />
                        <span>
                          {analyzingProgress.done}/{analyzingProgress.total}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            abortAnalysisRef.current = true;
                          }}
                          title="Stop local AI analysis"
                          className="rounded-[2px] p-0.5 text-stone hover:bg-raised hover:text-bone"
                        >
                          <Square className="h-2.5 w-2.5 fill-current" />
                        </button>
                      </div>
                    ) : (
                      <button
                        type="button"
                        onClick={() => handleAnalyzeClips(stagedClips)}
                        title="Run local CLIP (video), CLAP + BPM (audio), and brief extraction"
                        className="flex items-center gap-1.5 rounded-[3px] border border-bone/16 bg-raised px-2.5 py-1 text-bone hover:border-bone/40 transition-colors"
                      >
                        <Sparkles className="h-3 w-3 text-crimson" />
                        {stageUnanalyzedCount > 0
                          ? `AI Analyze (${stageUnanalyzedCount})`
                          : "Re-run AI Analysis"}
                      </button>
                    )}

                    <select
                      value={sortBy}
                      onChange={(e) => setSortBy(e.target.value as SortKey)}
                      className="rounded-[3px] border border-bone/12 bg-obsidian px-2 py-1 font-mono text-[11px] text-stone focus:outline-none"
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
                      title={compactGrid ? "Switch to standard grid" : "Switch to compact contact sheet"}
                      className="rounded-[3px] border border-bone/12 p-1 text-stone hover:border-bone/26 hover:text-bone transition-colors"
                    >
                      {compactGrid ? (
                        <Grid2x2 className="h-3.5 w-3.5" />
                      ) : (
                        <Grid3x3 className="h-3.5 w-3.5" />
                      )}
                    </button>
                  </div>
                </div>

                {/* Stage Triage Tabs */}
                <div className="flex flex-wrap items-center justify-between gap-2 border-b border-bone/8 bg-obsidian px-5 py-2 text-[11px]">
                  <div className="flex flex-wrap items-center gap-1">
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
                        className={`rounded-[2px] px-2.5 py-1 transition-colors ${
                          stageTab === key
                            ? "bg-bone text-obsidian font-medium"
                            : "text-stone hover:bg-surface hover:text-bone"
                        }`}
                      >
                        {label}{" "}
                        <span className="font-mono text-[10px] opacity-70 tabular">{count}</span>
                      </button>
                    ))}
                  </div>

                  <div className="flex items-center gap-3 font-mono text-[10px] text-ash tabular">
                    <button
                      type="button"
                      onClick={() => setSelectedIds(new Set(visibleStageClips.map((c) => c.id)))}
                      className="hover:text-bone transition-colors"
                    >
                      Select Visible ({visibleStageClips.length})
                    </button>
                    {selectedIds.size > 0 && (
                      <button
                        type="button"
                        onClick={() => setSelectedIds(new Set())}
                        className="hover:text-bone transition-colors"
                      >
                        Clear ({selectedIds.size})
                      </button>
                    )}
                  </div>
                </div>

                {/* Clip Grid */}
                <div className="flex-1 overflow-y-auto p-5">
                  {visibleStageClips.length === 0 ? (
                    <div className="flex h-full items-center justify-center text-xs text-ash">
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
          <Suspense
            fallback={
              <div className="flex flex-1 items-center justify-center bg-obsidian font-mono text-xs text-ash">
                Loading Creative Studio...
              </div>
            }
          >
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
          </Suspense>
        ) : view === "print" ? (
          <Suspense
            fallback={
              <div className="flex flex-1 items-center justify-center bg-obsidian font-mono text-xs text-ash">
                Loading 4×6 Print Studio...
              </div>
            }
          >
            <PrintStudio
              defaultExportDir={settings?.destinationRoot || ""}
              onTrayCountChange={setPrintSheetCount}
              onReveal={(p) => api.revealInExplorer(p)}
              onNotify={notify}
            />
          </Suspense>
        ) : (
          /* Library View — Clean 2-Tier Search & Contextual Filters */
          <main className="flex flex-1 flex-col overflow-hidden">
            {/* Row 1: Search & Mode */}
            <div className="flex flex-wrap items-center justify-between gap-3 border-b border-bone/9 bg-surface px-5 py-3 text-xs">
              <div className="flex flex-1 flex-wrap items-center gap-2 min-w-64">
                <div className="relative flex-1 min-w-56 max-w-md">
                  <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ash" />
                  <input
                    type="text"
                    value={searchText}
                    onChange={(e) => setSearchText(e.target.value)}
                    placeholder={
                      semanticMode
                        ? filterMediaType === "audio"
                          ? 'Describe sound: "cinematic bass drop", "whoosh", "upbeat lo-fi"'
                          : 'Describe visual or sound: "golden hour portrait", "rain ambience"'
                        : "Search filename, project, tags, spoken quote, brief, date"
                    }
                    className="w-full rounded-[3px] border border-bone/14 bg-obsidian pl-8 pr-3 py-1.5 text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
                  />
                </div>

                {/* Explicit Search Mode Toggle */}
                <div className="flex items-center rounded-[3px] border border-bone/12 bg-obsidian p-0.5">
                  <button
                    type="button"
                    onClick={() => setSemanticMode(false)}
                    className={`rounded-[2px] px-2.5 py-1 text-[11px] transition-colors ${
                      !semanticMode
                        ? "bg-raised text-bone font-medium"
                        : "text-stone hover:text-bone"
                    }`}
                  >
                    Keyword
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (!aiStatus?.modelsReady && !aiStatus?.clapModelsReady) {
                        setShowSettings(true);
                        notify("Download CLIP or CLAP models in Settings to enable AI Semantic Search");
                        return;
                      }
                      setSemanticMode(true);
                    }}
                    className={`flex items-center gap-1 rounded-[2px] px-2.5 py-1 text-[11px] transition-colors ${
                      semanticMode
                        ? "bg-bone text-obsidian font-medium"
                        : "text-stone hover:text-bone"
                    }`}
                    title="Search footage visually (CLIP) and audio sonically (CLAP) in plain English"
                  >
                    <Sparkles className="h-3 w-3" />
                    AI Semantic
                  </button>
                </div>
              </div>

              <div className="flex items-center gap-2.5 shrink-0">
                {libraryClips.some((c) => !c.aiAnalyzed) && (
                  <button
                    type="button"
                    disabled={analyzingProgress !== null}
                    onClick={() => handleAnalyzeClips(libraryClips)}
                    className="rounded-[3px] border border-bone/14 bg-raised px-2.5 py-1.5 text-bone hover:border-bone/35 disabled:opacity-50 transition-colors"
                  >
                    {analyzingProgress
                      ? `Indexing ${analyzingProgress.done}/${analyzingProgress.total}`
                      : "Index Unanalyzed"}
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => setShowDriveRelink(true)}
                  title="Update database paths when Windows assigns a new external drive letter"
                  className={`rounded-[3px] border px-2.5 py-1.5 transition-colors ${
                    offlineLibraryCount > 0
                      ? "border-crimson/50 bg-crimson/10 text-bone"
                      : "border-bone/12 text-stone hover:border-bone/26 hover:text-bone"
                  }`}
                >
                  {offlineLibraryCount > 0
                    ? `Relink Drive (${offlineLibraryCount} offline)`
                    : "Relink Drive"}
                </button>

                <span className="font-mono text-[11px] text-ash tabular">
                  {libraryClips.length} item{libraryClips.length === 1 ? "" : "s"}
                </span>
              </div>
            </div>

            {/* Row 2: Contextual Filters */}
            <div className="flex flex-wrap items-center gap-2 border-b border-bone/8 bg-obsidian px-5 py-2 text-[11px]">
              <select
                value={filterMediaType}
                onChange={(e) => setFilterMediaType(e.target.value)}
                className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
              >
                <option value="all">Media: All</option>
                <option value="video">Media: Video</option>
                <option value="audio">Media: Audio (Music / SFX)</option>
                <option value="other">Media: Graphics / LUTs / Docs</option>
              </select>

              <select
                value={filterRole}
                onChange={(e) => setFilterRole(e.target.value)}
                className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
              >
                <option value="all">Role: All</option>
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
                className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
              >
                <option value="all">Bucket: All</option>
                <option value="client">Client Projects</option>
                <option value="social">Social Media</option>
                <option value="assets">Assets Bank</option>
                <option value="inbox">Unassigned</option>
              </select>

              {(filterMediaType === "all" || filterMediaType === "video") && (
                <>
                  <select
                    value={filterOrientation}
                    onChange={(e) => setFilterOrientation(e.target.value)}
                    className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
                  >
                    <option value="all">Frame: All</option>
                    <option value="horizontal">16:9 Landscape</option>
                    <option value="vertical">9:16 Vertical</option>
                  </select>

                  <select
                    value={filterFps}
                    onChange={(e) => setFilterFps(e.target.value)}
                    className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
                  >
                    <option value="all">FPS: All</option>
                    <option value="24">24p Cinema</option>
                    <option value="30">30p Standard</option>
                    <option value="60+">60p+ Slow-Mo</option>
                  </select>
                </>
              )}

              {(filterMediaType === "all" || filterMediaType === "audio") && (
                <select
                  value={filterBpm}
                  onChange={(e) => setFilterBpm(e.target.value)}
                  className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
                >
                  <option value="all">Tempo: Any BPM</option>
                  <option value="slow">&lt;95 Slow</option>
                  <option value="mid">95–120 Mid</option>
                  <option value="upbeat">120+ Upbeat</option>
                </select>
              )}

              <select
                value={filterMinRating}
                onChange={(e) => setFilterMinRating(Number(e.target.value))}
                className="rounded-[3px] border border-bone/12 bg-surface px-2.5 py-1 text-bone focus:outline-none"
              >
                <option value={0}>Selects: Any ★</option>
                <option value={3}>3+ ★</option>
                <option value={4}>4+ ★ Hero Selects</option>
                <option value={5}>5 ★ Top Picks</option>
              </select>

              {hasActiveLibraryFilters && (
                <button
                  type="button"
                  onClick={resetLibraryFilters}
                  className="ml-auto font-mono text-[10px] text-stone hover:text-bone transition-colors"
                >
                  Reset filters
                </button>
              )}
            </div>

            {semanticMode && aiStatus && aiStatus.mismatchedEmbeddings > 0 && (
              <div className="flex items-center justify-between border-b border-crimson/30 bg-crimson/10 px-5 py-1.5 text-[11px] text-bone">
                <span>
                  {aiStatus.mismatchedEmbeddings} clip{aiStatus.mismatchedEmbeddings === 1 ? "" : "s"}{" "}
                  indexed with a different AI model dimension (expected {aiStatus.activeEmbeddingDim}d).
                </span>
                <button
                  type="button"
                  onClick={handleResetMismatchedAi}
                  className="rounded-[2px] border border-crimson/50 px-2 py-0.5 hover:bg-crimson/20"
                >
                  Reset for Re-index
                </button>
              </div>
            )}

            <div className="flex-1 overflow-y-auto p-5">
              {libraryClips.length === 0 ? (
                <div className="flex h-full items-center justify-center text-xs text-ash">
                  No indexed media matches your current filters.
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

        {/* Classified Right Inspector — Clear Separation: Routing vs Selects vs AI Assist */}
        {showInspector && (
          <aside className="flex w-80 shrink-0 flex-col border-l border-bone/11 bg-surface">
            <div className="flex-1 overflow-y-auto p-4 space-y-5 text-xs">
              {/* Selection Header */}
              <div className="flex items-center justify-between gap-2 border-b border-bone/8 pb-3">
                <div className="min-w-0">
                  <span className="block font-mono text-[10px] text-ash">
                    {selectedClips.length === 0
                      ? "Inspector"
                      : selectedClips.length === 1
                        ? "Selected Asset"
                        : "Batch Edit"}
                  </span>
                  <span className="block truncate font-medium text-bone">
                    {selectedClips.length === 0
                      ? "Click a clip to classify"
                      : selectedClips.length === 1
                        ? primaryClip?.originalFilename
                        : `${selectedClips.length} clips selected`}
                  </span>
                </div>
                {selectedClips.length > 0 && primaryClip && (
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      onClick={() => setLightboxClipId(primaryClip.id)}
                      title="Inspect & Play (Space)"
                      className="rounded-[3px] border border-bone/12 p-1.5 text-stone hover:border-bone/28 hover:text-bone transition-colors"
                    >
                      <Play className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        applyPatch({
                          status: isClipDud(primaryClip) ? "keep" : "reject",
                          aiRole: isClipDud(primaryClip) ? "B-Roll" : "Dud",
                        })
                      }
                      title="Quarantine as Dud / Reject (D)"
                      className={`rounded-[3px] border p-1.5 transition-colors ${
                        isClipDud(primaryClip)
                          ? "border-crimson/50 bg-crimson/15 text-crimson"
                          : "border-bone/12 text-stone hover:text-crimson"
                      }`}
                    >
                      <XCircle className="h-3.5 w-3.5" />
                    </button>
                  </div>
                )}
              </div>

              {selectedClips.length > 0 && primaryClip && (
                <>
                  {/* SECTION 1: FOLDER ROUTING (Moves files on disk) */}
                  <section className="space-y-3">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] font-medium text-bone">1 · Folder Routing</span>
                      <span className="font-mono text-[10px] text-ash">Disk destination</span>
                    </div>

                    {/* Bucket */}
                    <div className="space-y-1.5">
                      <label className="block text-[11px] text-stone">Destination Bucket</label>
                      <div className="grid grid-cols-3 gap-1">
                        {(
                          [
                            ["client", "Client", "Master client project folder"],
                            ["social", "Social", "Reels / YouTube topic folder"],
                            ["assets", "Assets", "Reusable SFX, LUT & B-Roll bank"],
                          ] as const
                        ).map(([b, label, tip]) => (
                          <button
                            key={b}
                            type="button"
                            title={tip}
                            onClick={() => applyPatch({ bucket: b })}
                            className={`rounded-[3px] border py-1.5 text-xs transition-colors ${
                              primaryClip.bucket === b
                                ? "border-bone bg-bone text-obsidian font-medium"
                                : "border-bone/12 bg-obsidian text-stone hover:border-bone/26 hover:text-bone"
                            }`}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                      <p className="text-[10px] text-ash">
                        {primaryClip.bucket === "client"
                          ? "Groups all assets under one Clients/<Project>/ master folder."
                          : primaryClip.bucket === "social"
                            ? "Routes by format & topic under Social/<Format>/<Topic>/."
                            : primaryClip.bucket === "assets"
                              ? "Stores in your shared Assets/ bank for reuse across projects."
                              : "Choose a bucket so QuickShelf knows where to file this clip."}
                      </p>
                    </div>

                    {/* Social Format */}
                    {primaryClip.bucket === "social" && (
                      <div className="space-y-1.5">
                        <label className="block text-[11px] text-stone">Social Format</label>
                        <div className="grid grid-cols-3 gap-1">
                          {SOCIAL_FORMATS.map((fmt) => (
                            <button
                              key={fmt}
                              type="button"
                              onClick={() => applyPatch({ socialFormat: fmt })}
                              className={`rounded-[3px] border py-1 text-[11px] transition-colors ${
                                primaryClip.socialFormat === fmt
                                  ? "border-bone/50 bg-raised text-bone font-medium"
                                  : "border-bone/10 bg-obsidian text-ash hover:text-bone"
                              }`}
                            >
                              {fmt.replace("_", " ")}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}

                    {/* Master Project / Topic Name */}
                    <div className="space-y-1.5">
                      <label className="block text-[11px] text-stone">
                        {primaryClip.bucket === "client"
                          ? "Master Project Folder"
                          : primaryClip.bucket === "assets"
                            ? "Asset Sub-Category (optional)"
                            : "Topic / Series Folder"}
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
                        placeholder={
                          primaryClip.bucket === "client"
                            ? "Phitopolis_Year_End"
                            : primaryClip.bucket === "assets"
                              ? "Cinematic_Whooshes"
                              : "Tokyo_Vlog"
                        }
                        className="w-full rounded-[3px] border border-bone/14 bg-obsidian px-2.5 py-1.5 text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
                      />
                      <datalist id="existing-projects-list">
                        {existingProjects.map((p) => (
                          <option key={p} value={p} />
                        ))}
                      </datalist>
                    </div>

                    {/* Editorial Role */}
                    {(primaryClip.mediaType === "video" || primaryClip.mediaType === "audio") && (
                      <div className="space-y-1.5">
                        <div className="flex items-center justify-between">
                          <label className="text-[11px] text-stone">
                            {primaryClip.mediaType === "audio" ? "Audio Category" : "Editorial Role"}
                          </label>
                          {primaryClip.mediaType === "video" && (
                            <span className="font-mono text-[10px] text-ash">Keys A / B / D</span>
                          )}
                        </div>
                        <div className="grid grid-cols-3 gap-1">
                          {(primaryClip.mediaType === "audio"
                            ? (["SFX", "Music", "Dialogue_VO"] as const)
                            : (["A-Roll", "B-Roll", "Dud"] as const)
                          ).map((role) => {
                            const dud = isClipDud(primaryClip);
                            const active =
                              role === "Dud" ? dud : !dud && primaryClip.aiRole === role;
                            const dot =
                              role === "A-Roll" || role === "Dialogue_VO"
                                ? "bg-sky-400"
                                : role === "B-Roll" || role === "Music"
                                  ? "bg-emerald-400"
                                  : role === "SFX"
                                    ? "bg-gold"
                                    : "bg-crimson";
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
                                className={`flex items-center justify-center gap-1.5 rounded-[3px] border py-1.5 text-[11px] transition-colors ${
                                  active
                                    ? "border-bone/60 bg-raised text-bone font-medium"
                                    : "border-bone/10 bg-obsidian text-stone hover:border-bone/24 hover:text-bone"
                                }`}
                              >
                                <span className={`h-1.5 w-1.5 rounded-full ${dot}`} />
                                {role.replace("_", " ")}
                              </button>
                            );
                          })}
                        </div>
                      </div>
                    )}

                    {/* Live Target Path Readout */}
                    <div className="rounded-[3px] border border-bone/10 bg-obsidian px-2.5 py-2 space-y-1">
                      <span className="block font-mono text-[10px] text-ash">
                        Destination Path Preview
                      </span>
                      <p
                        className="font-mono text-[10px] text-bone/90 break-all leading-relaxed"
                        title={liveTargetPreview || ""}
                      >
                        {liveTargetPreview || "Select a Destination Bucket above to route"}
                      </p>
                    </div>
                  </section>

                  {/* SECTION 2: SELECTS & TAGS */}
                  <section className="space-y-3 border-t border-bone/8 pt-4">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] font-medium text-bone">2 · Selects &amp; Tags</span>
                      <span className="font-mono text-[10px] text-ash">4–5★ = Hero</span>
                    </div>

                    <div className="flex items-center justify-between">
                      <div className="flex items-center gap-1">
                        {[1, 2, 3, 4, 5].map((n) => (
                          <button
                            key={n}
                            type="button"
                            onClick={() => applyPatch({ rating: n, status: "keep" })}
                            className="rounded-[2px] p-1 hover:bg-raised"
                            title={`Rate ${n} star${n === 1 ? "" : "s"}`}
                          >
                            <Star
                              className={`h-4 w-4 ${
                                primaryClip.rating >= n
                                  ? "fill-gold text-gold"
                                  : "text-ash/45"
                              }`}
                            />
                          </button>
                        ))}
                      </div>
                      <span className="font-mono text-[10px] text-ash">Keys 1–5</span>
                    </div>

                    <div className="space-y-2">
                      <div className="flex flex-wrap gap-1.5">
                        {[...QUICK_TAGS, ...allSelectedCustomTags].map((tag) => {
                          const state = getTagState(tag);
                          return (
                            <button
                              key={tag}
                              type="button"
                              onClick={() => toggleTagAtomic(tag)}
                              className={`rounded-[2px] border px-2 py-0.5 text-[11px] transition-colors ${
                                state === "all"
                                  ? "border-bone/60 bg-raised text-bone"
                                  : state === "some"
                                    ? "border-dashed border-stone bg-obsidian text-stone"
                                    : "border-bone/10 bg-obsidian text-ash hover:text-bone"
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
                        placeholder="Add custom tag and press Enter"
                        className="w-full rounded-[3px] border border-bone/12 bg-obsidian px-2.5 py-1 text-[11px] text-bone placeholder-ash focus:border-bone/45 focus:outline-none"
                      />
                    </div>
                  </section>

                  {/* SECTION 3: LOCAL AI ASSIST (Non-destructive) */}
                  <section className="space-y-2.5 border-t border-bone/8 pt-4">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] font-medium text-bone">3 · Local AI Assist</span>
                      <span className="font-mono text-[10px] text-ash">Non-destructive</span>
                    </div>

                    {primaryClip.aiAnalyzed && (
                      <div className="rounded-[3px] border border-bone/9 bg-obsidian p-2.5 space-y-2">
                        <div className="flex items-center justify-between text-[11px]">
                          <span className="flex items-center gap-1.5 text-stone">
                            <Sparkles className="h-3 w-3 text-crimson" />
                            AI Tags
                          </span>
                          {primaryClip.aiTags.length > 0 && (
                            <button
                              type="button"
                              onClick={() => applyPatch({ acceptAiTags: true })}
                              className="flex items-center gap-1 font-mono text-[10px] text-bone hover:text-white"
                            >
                              <Check className="h-3 w-3" />
                              Apply
                            </button>
                          )}
                        </div>
                        {primaryClip.aiTags.length > 0 && (
                          <div className="flex flex-wrap gap-1">
                            {primaryClip.aiTags.map((t) => (
                              <span
                                key={t}
                                className="rounded-[2px] bg-raised px-1.5 py-0.5 font-mono text-[10px] text-stone"
                              >
                                {t}
                              </span>
                            ))}
                          </div>
                        )}
                      </div>
                    )}

                    {(primaryClip.mediaType === "video" ||
                      primaryClip.mediaType === "audio" ||
                      primaryClip.mediaType === "doc") && (
                      <div className="rounded-[3px] border border-bone/9 bg-obsidian p-2.5 space-y-1.5">
                        <div className="flex items-center justify-between text-[11px]">
                          <span className="flex items-center gap-1.5 text-stone">
                            <Mic className="h-3 w-3 text-ash" />
                            {primaryClip.mediaType === "doc" ? "Indexed Brief" : "Speech Transcript"}
                          </span>
                          {primaryClip.mediaType !== "doc" && (
                            <button
                              type="button"
                              onClick={() => handleTranscribeClip(primaryClip)}
                              className="font-mono text-[10px] text-bone hover:text-white"
                            >
                              {primaryClip.transcript ? "Re-run" : "Transcribe"}
                            </button>
                          )}
                        </div>
                        {primaryClip.transcript ? (
                          <p className="max-h-24 overflow-y-auto text-[11px] text-stone leading-relaxed">
                            {primaryClip.transcript}
                          </p>
                        ) : (
                          <p className="text-[10px] text-ash">
                            Run local Whisper to search spoken dialogue and feed quotes into Studio.
                          </p>
                        )}
                      </div>
                    )}

                    {selectedClips.some(isPrintablePhotoClip) && (
                      <button
                        type="button"
                        onClick={async () => {
                          const paths = selectedClips
                            .filter(isPrintablePhotoClip)
                            .map((c) => c.currentPath);
                          try {
                            const updated = await api.addToPrintTray(paths);
                            setPrintSheetCount(
                              updated.reduce((s, it) => s + Math.max(1, it.copies), 0)
                            );
                            notify(
                              `Added ${paths.length} photo${paths.length === 1 ? "" : "s"} to 4×6 Print Tray`
                            );
                            setView("print");
                          } catch (e) {
                            notify(String(e));
                          }
                        }}
                        className="flex w-full items-center justify-center gap-1.5 rounded-[3px] border border-bone/16 bg-obsidian py-1.5 text-[11px] text-bone hover:border-bone/40 transition-colors"
                      >
                        <Printer className="h-3 w-3 text-crimson" />
                        Send to 4×6 Print Tray ({selectedClips.filter(isPrintablePhotoClip).length})
                      </button>
                    )}

                    <button
                      type="button"
                      onClick={() => setView("studio")}
                      className="flex w-full items-center justify-center gap-1.5 rounded-[3px] border border-bone/14 bg-raised py-1.5 text-[11px] text-bone hover:border-bone/40 transition-colors"
                    >
                      <Wand2 className="h-3 w-3 text-crimson" />
                      Open Selection in Creative Studio
                    </button>
                  </section>
                </>
              )}
            </div>

            {view === "stage" && (
              <div className="border-t border-bone/11 bg-obsidian p-4 space-y-2">
                <div className="flex items-center justify-between font-mono text-[10px] text-ash tabular">
                  <span>{stageReadyCount} ready to move</span>
                  <span>{stageCounts.unassigned} unassigned</span>
                </div>
                <button
                  type="button"
                  onClick={handlePreviewDryRun}
                  className="flex w-full items-center justify-center gap-2 rounded-[3px] bg-bone py-2 text-xs font-medium text-obsidian hover:opacity-90 transition-colors"
                >
                  <FolderTree className="h-3.5 w-3.5" />
                  Preview Folder Tree
                </button>
                <div className="flex items-center justify-center gap-1.5 pt-0.5 text-[10px] text-ash">
                  <span className="kbd">Space</span> Play
                  <span className="kbd">A</span>
                  <span className="kbd">B</span>
                  <span className="kbd">D</span> Role
                  <span className="kbd">1–5</span> Rate
                </div>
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
          roughCutItems={blueprintExport?.roughCutItems}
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
          onCacheCleared={async (removedFiles, freedMb) => {
            previewSeenRef.current.clear();
            previewQueueRef.current = [];
            setStagedClips((prev) => prev.map((c) => ({ ...c, filmstripPath: null })));
            setLibraryClips((prev) => prev.map((c) => ({ ...c, filmstripPath: null })));
            await refreshSystem();
            notify(`Cleared ${removedFiles} preview cache files (${freedMb.toFixed(1)} MB freed)`);
          }}
          onClose={() => setShowSettings(false)}
          onSave={handleSaveSettings}
        />
      )}

      {/* Subtle Studio Toast */}
      {toast && (
        <div className="fixed bottom-4 left-1/2 z-50 -translate-x-1/2 rounded-[3px] border border-bone/18 bg-surface px-4 py-2 text-xs text-bone shadow-lg">
          {toast}
        </div>
      )}
    </div>
  );
}

export default App;
