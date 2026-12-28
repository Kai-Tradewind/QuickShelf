import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Ban,
  CopyCheck,
  FolderOpen,
  HardDrive,
  History,
  Loader2,
  RotateCcw,
  X,
} from "lucide-react";
import { api } from "../api";
import type { ClipRecord, DuplicateGroup, MoveBatchSummary } from "../types";

export function MoveHistoryModal({
  onClose,
  onUndone,
}: {
  onClose: () => void;
  onUndone: (reverted: number) => void;
}) {
  const [batches, setBatches] = useState<MoveBatchSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [undoingId, setUndoingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    setLoading(true);
    try {
      setBatches(await api.listMoveBatches());
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  const handleUndo = async (id: string) => {
    setUndoingId(id);
    setError(null);
    try {
      const reverted = await api.undoBatchById(id);
      await load();
      onUndone(reverted);
    } catch (e) {
      setError(String(e));
    } finally {
      setUndoingId(null);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="flex max-h-[82vh] w-full max-w-2xl flex-col rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        <div className="flex items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div className="flex items-center gap-2.5">
            <History className="h-4 w-4 text-crimson" />
            <div>
              <span className="block font-mono text-[10px] text-ash">Safety Journal</span>
              <h2 className="font-display text-2xl leading-none text-bone">
                Move History &amp; Multi-Step Undo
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

        <div className="flex-1 overflow-y-auto p-5 space-y-2.5 text-xs">
          {error && (
            <div className="rounded-md border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-rose-200">
              {error}
            </div>
          )}

          {loading ? (
            <div className="flex items-center justify-center py-10 text-zinc-500 gap-2">
              <Loader2 className="h-4 w-4 animate-spin" />
              Loading move journal...
            </div>
          ) : batches.length === 0 ? (
            <p className="py-10 text-center text-zinc-500">
              No organization batches recorded yet.
            </p>
          ) : (
            batches.map((b) => (
              <div
                key={b.id}
                className="flex items-center justify-between gap-4 rounded-lg border border-zinc-800/80 bg-zinc-900/35 px-3.5 py-3"
              >
                <div className="min-w-0 space-y-1">
                  <div className="flex items-center gap-2">
                    <span className="font-medium text-zinc-200">
                      {b.movedCount} file{b.movedCount === 1 ? "" : "s"} moved
                    </span>
                    <span
                      className={`rounded px-1.5 py-0.5 text-[10px] ${
                        b.undone
                          ? "bg-zinc-800 text-zinc-500"
                          : "bg-emerald-950/70 text-emerald-300 border border-emerald-500/30"
                      }`}
                    >
                      {b.undone ? "Undone" : "Active"}
                    </span>
                    <span className="font-mono text-[10px] text-zinc-500">
                      {new Date(b.createdAt).toLocaleString()}
                    </span>
                  </div>
                  {b.sampleTarget && (
                    <p className="truncate font-mono text-[10px] text-zinc-400" title={b.sampleTarget}>
                      → {b.sampleTarget}
                    </p>
                  )}
                </div>

                {!b.undone && (
                  <button
                    type="button"
                    disabled={undoingId !== null}
                    onClick={() => handleUndo(b.id)}
                    className="flex shrink-0 items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                  >
                    {undoingId === b.id ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <RotateCcw className="h-3 w-3" />
                    )}
                    Undo Batch
                  </button>
                )}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}

export function DuplicatesModal({
  clipIds,
  onClose,
  onMarkDud,
  onOpenLightbox,
  onReveal,
}: {
  clipIds?: string[];
  onClose: () => void;
  onMarkDud: (clip: ClipRecord) => Promise<void>;
  onOpenLightbox: (clip: ClipRecord) => void;
  onReveal: (path: string) => void;
}) {
  const [groups, setGroups] = useState<DuplicateGroup[]>([]);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    setLoading(true);
    api
      .findDuplicateClips(clipIds)
      .then(setGroups)
      .finally(() => setLoading(false));
  }, [clipIds]);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="flex max-h-[82vh] w-full max-w-2xl flex-col rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        <div className="flex items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div className="flex items-center gap-2.5">
            <CopyCheck className="h-4 w-4 text-crimson" />
            <div>
              <span className="block font-mono text-[10px] text-ash">Exact Size &amp; CLIP Similarity</span>
              <h2 className="font-display text-2xl leading-none text-bone">
                Duplicate &amp; Near-Duplicate Takes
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

        <div className="flex-1 overflow-y-auto p-5 space-y-3 text-xs">
          {loading ? (
            <div className="flex items-center justify-center py-10 text-zinc-500 gap-2">
              <Loader2 className="h-4 w-4 animate-spin" />
              Comparing file sizes &amp; local CLIP visual embeddings...
            </div>
          ) : groups.length === 0 ? (
            <p className="py-10 text-center text-zinc-500">
              No duplicate files or near-identical visual takes found.
            </p>
          ) : (
            groups.map((g) => (
              <div
                key={g.id}
                className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2"
              >
                <div className="flex items-center justify-between">
                  <span className="font-medium text-zinc-200">{g.reason}</span>
                  <span className="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
                    {Math.round(g.similarity * 100)}% match · {g.clips.length} clips
                  </span>
                </div>
                <div className="space-y-1.5">
                  {g.clips.map((c) => (
                    <div
                      key={c.id}
                      className="flex items-center justify-between gap-2 rounded border border-zinc-800/60 bg-zinc-950/70 px-2.5 py-2"
                    >
                      <button
                        type="button"
                        onClick={() => onOpenLightbox(c)}
                        className="min-w-0 text-left hover:text-white"
                      >
                        <div className="truncate font-mono text-zinc-200">{c.originalFilename}</div>
                        <div className="truncate text-[10px] text-zinc-500" title={c.currentPath}>
                          {c.currentPath}
                        </div>
                      </button>
                      <div className="flex items-center gap-1.5 shrink-0">
                        <button
                          type="button"
                          onClick={() => onReveal(c.currentPath)}
                          title="Reveal in Explorer"
                          className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
                        >
                          <FolderOpen className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          onClick={() => onMarkDud(c)}
                          title="Flag as Dud / Reject"
                          className="flex items-center gap-1 rounded border border-amber-500/30 bg-amber-950/30 px-2 py-1 text-[10px] text-amber-300 hover:bg-amber-900/40"
                        >
                          <Ban className="h-3 w-3" />
                          Mark Dud
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}

export function DriveRelinkModal({
  onClose,
  onRelinked,
}: {
  onClose: () => void;
  onRelinked: (updatedCount: number) => void;
}) {
  const [oldPrefix, setOldPrefix] = useState("F:\\");
  const [newPrefix, setNewPrefix] = useState("");
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const pickNewDrive = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select New Drive Root or Folder",
    });
    if (typeof selected === "string") {
      setNewPrefix(selected);
    }
  };

  const handleRelink = async () => {
    if (!oldPrefix.trim() || !newPrefix.trim()) {
      setError("Enter both the previous drive/folder prefix and the new mounted path.");
      return;
    }
    setRunning(true);
    setError(null);
    try {
      const res = await api.relinkDrivePrefix(oldPrefix.trim(), newPrefix.trim());
      onRelinked(res.updatedCount);
      onClose();
    } catch (e) {
      setError(String(e));
    } finally {
      setRunning(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="w-full max-w-md rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        <div className="flex items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div className="flex items-center gap-2.5">
            <HardDrive className="h-4 w-4 text-crimson" />
            <div>
              <span className="block font-mono text-[10px] text-ash">External Storage Utility</span>
              <h2 className="font-display text-2xl leading-none text-bone">
                Relink External Drive Letter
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

        <div className="space-y-3.5 px-5 py-4 text-xs">
          <p className="text-[11px] text-zinc-400">
            If Windows assigns a different letter to your external SSD/HDD (for example{" "}
            <code>F:\</code> → <code>G:\</code>), update all indexed library paths in one click.
          </p>
          {error && (
            <div className="rounded-md border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-rose-200">
              {error}
            </div>
          )}
          <div className="space-y-1">
            <label className="text-[11px] text-zinc-400">Old Drive / Folder Prefix</label>
            <input
              type="text"
              value={oldPrefix}
              onChange={(e) => setOldPrefix(e.target.value)}
              placeholder="F:\"
              className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1.5 font-mono text-zinc-100 focus:border-zinc-600 focus:outline-none"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] text-zinc-400">New Mounted Drive / Folder</label>
            <div className="flex gap-2">
              <input
                type="text"
                value={newPrefix}
                onChange={(e) => setNewPrefix(e.target.value)}
                placeholder="G:\"
                className="flex-1 rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1.5 font-mono text-zinc-100 focus:border-zinc-600 focus:outline-none"
              />
              <button
                type="button"
                onClick={pickNewDrive}
                className="rounded-md border border-zinc-800 px-2.5 py-1.5 text-zinc-300 hover:bg-zinc-900"
              >
                Browse
              </button>
            </div>
          </div>
        </div>

        <div className="flex justify-end gap-2 border-t border-zinc-800/80 px-5 py-3.5">
          <button
            type="button"
            onClick={onClose}
            className="rounded-md border border-zinc-800 px-3 py-1.5 text-xs text-zinc-300 hover:bg-zinc-900"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={running}
            onClick={handleRelink}
            className="rounded-md bg-zinc-100 px-3.5 py-1.5 text-xs font-medium text-zinc-950 hover:bg-white disabled:opacity-40"
          >
            {running ? "Relinking..." : "Relink Paths"}
          </button>
        </div>
      </div>
    </div>
  );
}
