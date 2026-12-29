import { useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { Check, Clapperboard, FolderOpen, Loader2, X } from "lucide-react";
import { api } from "../api";
import type {
  ClipRecord,
  ResolveChapterMarker,
  ResolveExportResult,
  ResolveRoughCutItem,
} from "../types";

interface ResolveExportModalProps {
  clips: ClipRecord[];
  defaultName: string;
  chapterMarkers?: ResolveChapterMarker[];
  roughCutItems?: ResolveRoughCutItem[];
  onClose: () => void;
  onReveal: (path: string) => void;
}

export function ResolveExportModal({
  clips,
  defaultName,
  chapterMarkers = [],
  roughCutItems = [],
  onClose,
  onReveal,
}: ResolveExportModalProps) {
  const [timelineName, setTimelineName] = useState(defaultName || "Selects_Timeline");
  const [timelineFps, setTimelineFps] = useState<number>(23.976);
  const [groupByRole, setGroupByRole] = useState(
    chapterMarkers.length === 0 && roughCutItems.length === 0
  );
  const [includeDuds, setIncludeDuds] = useState(false);
  const [selectsMinRating, setSelectsMinRating] = useState<number>(0);
  const [exportMode, setExportMode] = useState<"timeline" | "selects_bin">("timeline");
  const [exporting, setExporting] = useState(false);
  const [result, setResult] = useState<ResolveExportResult | null>(null);
  const [error, setError] = useState<string | null>(null);

  const videoCount = clips.filter(
    (c) =>
      c.mediaType === "video" &&
      (includeDuds || (c.status !== "reject" && c.aiRole !== "Dud")) &&
      (selectsMinRating === 0 || c.rating >= selectsMinRating)
  ).length;
  const audioCount = clips.filter(
    (c) =>
      c.mediaType === "audio" && (includeDuds || (c.status !== "reject" && c.aiRole !== "Dud"))
  ).length;

  const handleExport = async () => {
    const outPath = await save({
      title: "Save DaVinci Resolve FCPXML Timeline",
      defaultPath: `${timelineName.trim().replace(/\s+/g, "_") || "Selects"}.fcpxml`,
      filters: [{ name: "FCPXML Timeline (DaVinci Resolve)", extensions: ["fcpxml"] }],
    });
    if (typeof outPath !== "string" || !outPath) return;

    setError(null);
    setExporting(true);
    try {
      const res = await api.exportResolveFcpxml({
        clipIds: clips.map((c) => c.id),
        timelineName: timelineName.trim() || "Selects_Timeline",
        outputPath: outPath,
        timelineFps,
        includeDuds,
        groupByRole,
        selectsMinRating,
        exportMode,
        chapterMarkers,
        roughCutItems,
      });
      setResult(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setExporting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="w-full max-w-md rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        <div className="flex items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div className="flex items-center gap-2.5">
            <Clapperboard className="h-4 w-4 text-crimson" />
            <div>
              <span className="block font-mono text-[10px] text-ash">FCPXML v1.10 · Original Media</span>
              <h2 className="font-display text-2xl leading-none text-bone">
                Export to DaVinci Resolve
              </h2>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-[3px] p-1 text-stone hover:bg-raised hover:text-bone transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 px-5 py-4 text-xs">
          {error && (
            <div className="rounded-md border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-rose-200">
              {error}
            </div>
          )}

          {result ? (
            <div className="space-y-3 rounded-lg border border-emerald-500/30 bg-emerald-950/20 p-4">
              <div className="flex items-center gap-2 text-emerald-300 font-medium">
                <Check className="h-4 w-4" />
                FCPXML Timeline Exported
              </div>
              <p className="text-[11px] text-zinc-300">
                {result.videoCount} video clip{result.videoCount === 1 ? "" : "s"} ·{" "}
                {result.audioCount} audio clip{result.audioCount === 1 ? "" : "s"} ·{" "}
                {Math.round(result.totalDurationSec)}s total
              </p>
              <p className="break-all font-mono text-[10px] text-zinc-400">{result.outputPath}</p>
              <p className="text-[11px] text-zinc-500">
                In DaVinci Resolve: <strong>File → Import → Timeline...</strong> and pick this{" "}
                <code>.fcpxml</code> file. Links straight to your original Canon files with markers
                and tags intact.
              </p>
              <button
                type="button"
                onClick={() => onReveal(result.outputPath)}
                className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                Reveal in Explorer
              </button>
            </div>
          ) : (
            <>
              <div className="rounded-md border border-zinc-800/80 bg-zinc-900/40 px-3 py-2 text-zinc-300">
                Exporting <strong>{videoCount} video</strong> and <strong>{audioCount} audio</strong>{" "}
                clip{videoCount + audioCount === 1 ? "" : "s"} directly to original-media FCPXML
                v1.10
                {roughCutItems.length > 0
                  ? ` (${roughCutItems.length} trimmed cuts with full handles & speed conforms)`
                  : ""}
                {chapterMarkers.length > 0
                  ? ` with ${chapterMarkers.length} beat chapter markers`
                  : ""}
                .
              </div>

              <div className="grid grid-cols-2 gap-2">
                <div className="space-y-1">
                  <label className="block text-[11px] text-zinc-400">Export Format</label>
                  <select
                    value={exportMode}
                    onChange={(e) => setExportMode(e.target.value as "timeline" | "selects_bin")}
                    className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 focus:outline-none"
                  >
                    <option value="timeline">Timeline Sequence</option>
                    <option value="selects_bin">Selects Bin + Timeline</option>
                  </select>
                </div>
                <div className="space-y-1">
                  <label className="block text-[11px] text-zinc-400">Minimum Rating</label>
                  <select
                    value={selectsMinRating}
                    onChange={(e) => setSelectsMinRating(Number(e.target.value))}
                    className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 focus:outline-none"
                  >
                    <option value={0}>All Selected Clips</option>
                    <option value={3}>3★+ Selects Only</option>
                    <option value={4}>4★+ Hero Selects</option>
                    <option value={5}>5★ Top Picks Only</option>
                  </select>
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="block text-[11px] text-zinc-400">Timeline Name</label>
                <input
                  type="text"
                  value={timelineName}
                  onChange={(e) => setTimelineName(e.target.value)}
                  className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-zinc-100 focus:border-zinc-600 focus:outline-none"
                />
              </div>

              <div className="space-y-1.5">
                <label className="block text-[11px] text-zinc-400">Timeline Frame Rate</label>
                <select
                  value={timelineFps}
                  onChange={(e) => setTimelineFps(Number(e.target.value))}
                  className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 focus:outline-none"
                >
                  <option value={23.976}>23.976 fps (Canon Cinema Standard)</option>
                  <option value={24}>24.000 fps</option>
                  <option value={29.97}>29.97 fps</option>
                  <option value={30}>30.000 fps</option>
                  <option value={59.94}>59.94 fps</option>
                  <option value={60}>60.000 fps</option>
                </select>
              </div>

              <label className="flex items-center justify-between cursor-pointer">
                <span className="text-zinc-300">Order by Role (A-Roll first, then B-Roll)</span>
                <input
                  type="checkbox"
                  checked={groupByRole}
                  onChange={(e) => setGroupByRole(e.target.checked)}
                  className="accent-zinc-200"
                />
              </label>

              <label className="flex items-center justify-between cursor-pointer">
                <span className="text-zinc-300">Include Duds / Rejected clips</span>
                <input
                  type="checkbox"
                  checked={includeDuds}
                  onChange={(e) => setIncludeDuds(e.target.checked)}
                  className="accent-zinc-200"
                />
              </label>
            </>
          )}
        </div>

        <div className="flex justify-end gap-2 border-t border-[rgba(239,238,232,0.10)] bg-obsidian px-5 py-3.5">
          <button
            type="button"
            onClick={onClose}
            className="rounded-[3px] border border-[rgba(239,238,232,0.14)] px-3 py-1.5 text-xs text-stone hover:text-bone transition-colors"
          >
            {result ? "Done" : "Cancel"}
          </button>
          {!result && (
            <button
              type="button"
              disabled={exporting || videoCount + audioCount === 0}
              onClick={handleExport}
              className="flex items-center gap-1.5 rounded-[3px] bg-crimson px-4 py-1.5 text-xs font-medium text-bone hover:bg-crimson-hover disabled:opacity-40 transition-colors"
            >
              {exporting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {exporting ? "Exporting" : "Save .fcpxml"}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
