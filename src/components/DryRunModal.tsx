import { useMemo, useState } from "react";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderTree,
  X,
} from "lucide-react";
import type { DryRunItem, DryRunPlan } from "../types";

interface DryRunModalProps {
  plan: DryRunPlan;
  executing: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}

export function DryRunModal({ plan, executing, onCancel, onConfirm }: DryRunModalProps) {
  const [tab, setTab] = useState<"tree" | "duds" | "skipped">("tree");
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());

  const { folderGroups, dudItems, skippedOrCollision } = useMemo(() => {
    const groups = new Map<string, { roleGroup: string; items: DryRunItem[] }>();
    const duds: DryRunItem[] = [];
    const skipped: DryRunItem[] = [];

    for (const item of plan.items) {
      if (item.skippedReason || item.hasCollision) {
        skipped.push(item);
        continue;
      }
      if (item.roleGroup === "99_Duds_Review") {
        duds.push(item);
      }
      const key = item.targetFolderRel || "(root)";
      const existing = groups.get(key);
      if (existing) {
        existing.items.push(item);
      } else {
        groups.set(key, { roleGroup: item.roleGroup, items: [item] });
      }
    }

    const sortedGroups = Array.from(groups.entries()).sort((a, b) => a[0].localeCompare(b[0]));
    return { folderGroups: sortedGroups, dudItems: duds, skippedOrCollision: skipped };
  }, [plan]);

  const toggleFolder = (key: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const roleBadge = (role: string) => {
    if (role === "A-Roll") return "bg-sky-950/80 text-sky-300 border-sky-500/30";
    if (role === "B-Roll") return "bg-emerald-950/80 text-emerald-300 border-emerald-500/30";
    if (role === "99_Duds_Review") return "bg-amber-950/80 text-amber-300 border-amber-500/30";
    return "bg-zinc-900 text-zinc-400 border-zinc-800";
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="flex max-h-[85vh] w-full max-w-3xl flex-col rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div className="flex items-center gap-3 min-w-0">
            <FolderTree className="h-4 w-4 text-crimson shrink-0" />
            <div className="min-w-0">
              <h2 className="font-display text-2xl leading-none text-bone">Folder Tree Dry-Run</h2>
              <p className="mt-1 font-mono text-[11px] text-ash truncate">{plan.destinationRoot}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={onCancel}
            className="rounded-[3px] p-1 text-stone hover:bg-raised hover:text-bone transition-colors"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Summary & Tabs */}
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800/60 bg-zinc-900/30 px-5 py-2.5 text-xs">
          <div className="flex flex-wrap items-center gap-2">
            <span className="font-medium text-zinc-100">{plan.movableCount} ready</span>
            {plan.aRollCount > 0 && (
              <span className="rounded border border-sky-500/30 bg-sky-950/60 px-1.5 py-0.5 text-[11px] text-sky-300">
                A-Roll: {plan.aRollCount}
              </span>
            )}
            {plan.bRollCount > 0 && (
              <span className="rounded border border-emerald-500/30 bg-emerald-950/60 px-1.5 py-0.5 text-[11px] text-emerald-300">
                B-Roll: {plan.bRollCount}
              </span>
            )}
            {plan.dudCount > 0 && (
              <span className="rounded border border-amber-500/30 bg-amber-950/60 px-1.5 py-0.5 text-[11px] text-amber-300">
                Duds Review: {plan.dudCount}
              </span>
            )}
            {plan.audioCount > 0 && (
              <span className="rounded border border-violet-500/30 bg-violet-950/60 px-1.5 py-0.5 text-[11px] text-violet-300">
                Audio: {plan.audioCount}
              </span>
            )}
            {plan.otherAssetCount > 0 && (
              <span className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[11px] text-zinc-300">
                Assets: {plan.otherAssetCount}
              </span>
            )}
            {plan.collisionCount > 0 && (
              <span className="flex items-center gap-1 text-amber-400">
                <AlertTriangle className="h-3.5 w-3.5" />
                {plan.collisionCount} collision{plan.collisionCount > 1 ? "s" : ""}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1 rounded-md bg-zinc-900 p-0.5">
            <button
              type="button"
              onClick={() => setTab("tree")}
              className={`rounded px-2.5 py-1 text-[11px] ${
                tab === "tree" ? "bg-zinc-800 text-zinc-100" : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Folders ({folderGroups.length})
            </button>
            <button
              type="button"
              onClick={() => setTab("duds")}
              className={`rounded px-2.5 py-1 text-[11px] ${
                tab === "duds" ? "bg-zinc-800 text-amber-300" : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Duds ({dudItems.length})
            </button>
            <button
              type="button"
              onClick={() => setTab("skipped")}
              className={`rounded px-2.5 py-1 text-[11px] ${
                tab === "skipped"
                  ? "bg-zinc-800 text-zinc-100"
                  : "text-zinc-400 hover:text-zinc-200"
              }`}
            >
              Skipped ({skippedOrCollision.length})
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto px-5 py-3.5 space-y-2.5">
          {tab === "tree" &&
            (folderGroups.length === 0 ? (
              <p className="py-8 text-center text-xs text-zinc-500">
                No movable clips yet. Assign clips to Client or Social first.
              </p>
            ) : (
              folderGroups.map(([folderRel, group]) => {
                const isCollapsed = collapsed.has(folderRel);
                return (
                  <div
                    key={folderRel}
                    className="rounded-lg border border-zinc-800/70 bg-zinc-900/30 overflow-hidden"
                  >
                    <button
                      type="button"
                      onClick={() => toggleFolder(folderRel)}
                      className="flex w-full items-center justify-between gap-3 px-3.5 py-2.5 text-left text-xs hover:bg-zinc-900/70"
                    >
                      <div className="flex items-center gap-2 min-w-0">
                        {isCollapsed ? (
                          <ChevronRight className="h-3.5 w-3.5 text-zinc-500 shrink-0" />
                        ) : (
                          <ChevronDown className="h-3.5 w-3.5 text-zinc-500 shrink-0" />
                        )}
                        <Folder className="h-3.5 w-3.5 text-zinc-400 shrink-0" />
                        <span className="truncate font-mono text-zinc-200" title={folderRel}>
                          {folderRel}
                        </span>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <span
                          className={`rounded border px-1.5 py-0.5 text-[10px] ${roleBadge(group.roleGroup)}`}
                        >
                          {group.roleGroup}
                        </span>
                        <span className="text-[11px] text-zinc-500">
                          {group.items.length} clip{group.items.length === 1 ? "" : "s"}
                        </span>
                      </div>
                    </button>
                    {!isCollapsed && (
                      <div className="border-t border-zinc-800/60 bg-zinc-950/60 px-4 py-2 flex flex-wrap gap-1.5">
                        {group.items.map((item) => (
                          <span
                            key={item.clipId}
                            className="rounded border border-zinc-800/80 bg-zinc-900/60 px-2 py-0.5 font-mono text-[11px] text-zinc-300"
                          >
                            {item.originalFilename}
                          </span>
                        ))}
                      </div>
                    )}
                  </div>
                );
              })
            ))}

          {tab === "duds" &&
            (dudItems.length === 0 ? (
              <p className="py-8 text-center text-xs text-zinc-500">
                No clips routed to 99_Duds_Review in this batch.
              </p>
            ) : (
              dudItems.map((item) => (
                <div
                  key={item.clipId}
                  className="flex items-center justify-between gap-4 rounded-md border border-amber-500/20 bg-amber-950/15 px-3 py-2 text-xs"
                >
                  <span className="font-mono text-amber-200 shrink-0">{item.originalFilename}</span>
                  <span className="truncate font-mono text-zinc-400" title={item.targetPath}>
                    → {item.relativeTarget}
                  </span>
                </div>
              ))
            ))}

          {tab === "skipped" &&
            (skippedOrCollision.length === 0 ? (
              <p className="py-8 text-center text-xs text-zinc-500">
                No skipped clips or filename collisions.
              </p>
            ) : (
              skippedOrCollision.map((item) => (
                <div
                  key={item.clipId}
                  className="flex items-center justify-between gap-4 rounded-md border border-zinc-800/60 bg-zinc-900/30 px-3 py-2 text-xs"
                >
                  <span className="font-mono text-zinc-300 shrink-0">{item.originalFilename}</span>
                  <span
                    className={`truncate ${item.hasCollision ? "text-amber-400" : "text-zinc-500"}`}
                  >
                    {item.skippedReason}
                  </span>
                </div>
              ))
            ))}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-[rgba(239,238,232,0.10)] bg-obsidian px-5 py-3.5">
          <span className="text-[11px] text-ash">
            Original camera filenames preserved for Resolve relinking · Full Undo logged
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onCancel}
              className="rounded-[3px] border border-[rgba(239,238,232,0.14)] px-3 py-1.5 text-xs text-stone hover:text-bone transition-colors"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={executing || plan.movableCount === 0}
              onClick={onConfirm}
              className="flex items-center gap-1.5 rounded-[3px] bg-bone px-4 py-1.5 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-40 transition-colors"
            >
              <Check className="h-3.5 w-3.5" />
              {executing
                ? "Moving Files"
                : `Move ${plan.movableCount} File${plan.movableCount === 1 ? "" : "s"}`}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
