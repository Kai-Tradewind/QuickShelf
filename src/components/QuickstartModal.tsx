import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  FolderOpen,
  FolderPlus,
  HardDrive,
  Loader2,
  RefreshCw,
  ShieldCheck,
  X,
} from "lucide-react";
import { api } from "../api";
import type { QuickstartResult, RemovableDriveInfo } from "../types";

interface QuickstartModalProps {
  destinationRoot: string;
  onClose: () => void;
  onCompleted: (result: QuickstartResult) => void;
  onOpenSettings: () => void;
}

const CLIENT_SKELETON = [
  "00_Docs/",
  "01_RAW/ (+YYYY-MM-DD if multi-day)",
  "02_Audio/Dialogue_VO/",
  "02_Audio/Music/",
  "02_Audio/SFX/",
  "03_Graphics_LUTs/",
  "04_Project/",
  "05_Exports/",
  "99_Duds_Review/",
];

const SOCIAL_SKELETON = [
  "01_Footage/ (+YYYY-MM-DD if multi-day)",
  "02_Audio/Dialogue_VO/",
  "02_Audio/Music/",
  "02_Audio/SFX/",
  "03_Graphics_LUTs/",
  "04_Project_Docs/",
  "05_Exports/",
  "99_Duds_Review/",
];

export function QuickstartModal({
  destinationRoot,
  onClose,
  onCompleted,
  onOpenSettings,
}: QuickstartModalProps) {
  const [bucket, setBucket] = useState<"client" | "social">("client");
  const [projectName, setProjectName] = useState("");
  const [socialFormat, setSocialFormat] = useState("Reels");
  const [drives, setDrives] = useState<RemovableDriveInfo[]>([]);
  const [loadingDrives, setLoadingDrives] = useState(false);
  const [sdSourcePath, setSdSourcePath] = useState("");
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const scanDrives = async () => {
    setLoadingDrives(true);
    try {
      const found = await api.listRemovableDrives();
      setDrives(found);
      const cameraCard = found.find((d) => d.looksLikeCameraCard);
      if (cameraCard && !sdSourcePath) {
        setSdSourcePath(cameraCard.suggestedScanPath);
      }
    } catch {
      // Ignore drive scan failure
    } finally {
      setLoadingDrives(false);
    }
  };

  useEffect(() => {
    scanDrives();
  }, []);

  const pickManualSource = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select SD Card or Media Folder to Copy From",
    });
    if (typeof selected === "string") {
      setSdSourcePath(selected);
    }
  };

  const handleRun = async () => {
    if (!destinationRoot.trim()) {
      onClose();
      onOpenSettings();
      return;
    }
    if (!projectName.trim()) {
      setError("Enter a Client / Project or Topic name.");
      return;
    }
    setError(null);
    setRunning(true);
    try {
      const res = await api.runProjectQuickstart({
        bucket,
        projectOrTopic: projectName.trim(),
        socialFormat,
        sdSourcePath: sdSourcePath.trim() ? sdSourcePath.trim() : null,
      });
      onCompleted(res);
    } catch (e) {
      setError(String(e));
    } finally {
      setRunning(false);
    }
  };

  const skeleton = bucket === "client" ? CLIENT_SKELETON : SOCIAL_SKELETON;
  const cleanName = projectName.trim().replace(/\s+/g, "_") || "New_Project";
  const rootPreview =
    bucket === "client"
      ? `Clients/${cleanName}/`
      : `Social/${socialFormat}/${cleanName}/`;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="flex max-h-[88vh] w-full max-w-xl flex-col rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        <div className="flex shrink-0 items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div className="flex items-center gap-2.5">
            <FolderPlus className="h-4 w-4 text-crimson" />
            <div>
              <span className="block font-mono text-[10px] text-ash">
                Project Skeleton &amp; Safe Copy Offload
              </span>
              <h2 className="font-display text-2xl leading-none text-bone">
                SD Quickstart &amp; Project Setup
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

        <div className="flex-1 overflow-y-auto space-y-4 px-5 py-4 text-xs">
          {!destinationRoot.trim() && (
            <div className="rounded-md border border-amber-500/30 bg-amber-950/30 px-3 py-2 text-amber-200">
              Set a Destination Root Folder in Settings first so we know where to build your project.
            </div>
          )}

          {error && (
            <div className="rounded-md border border-rose-500/30 bg-rose-950/30 px-3 py-2 text-rose-200">
              {error}
            </div>
          )}

          {/* Project Type */}
          <div className="grid grid-cols-2 gap-2">
            {(["client", "social"] as const).map((b) => (
              <button
                key={b}
                type="button"
                onClick={() => setBucket(b)}
                className={`rounded-md border py-2 text-xs font-medium capitalize transition-colors ${
                  bucket === b
                    ? "border-zinc-200 bg-zinc-100 text-zinc-950"
                    : "border-zinc-800 text-zinc-400 hover:bg-zinc-900 hover:text-zinc-200"
                }`}
              >
                {b} Project
              </button>
            ))}
          </div>

          {/* Master Project / Topic Name & Social Format */}
          {bucket === "client" ? (
            <div className="space-y-1">
              <label className="block text-[11px] text-zinc-400">
                Client / Project Master Folder Name
              </label>
              <input
                type="text"
                value={projectName}
                onChange={(e) => setProjectName(e.target.value)}
                placeholder="Phitopolis_Year_End_Video"
                className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
              />
            </div>
          ) : (
            <div className="grid grid-cols-3 gap-2.5">
              <div className="col-span-2 space-y-1">
                <label className="block text-[11px] text-zinc-400">Topic / Series Name</label>
                <input
                  type="text"
                  value={projectName}
                  onChange={(e) => setProjectName(e.target.value)}
                  placeholder="Tokyo_Vlog"
                  className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
              </div>

              <div className="space-y-1">
                <label className="block text-[11px] text-zinc-400">Format</label>
                <select
                  value={socialFormat}
                  onChange={(e) => setSocialFormat(e.target.value)}
                  className="w-full rounded-md border border-zinc-800 bg-zinc-900 px-2.5 py-1.5 text-zinc-100 focus:outline-none"
                >
                  <option value="Reels">Reels</option>
                  <option value="YouTube">YouTube</option>
                  <option value="B-Roll_Bank">B-Roll Bank</option>
                </select>
              </div>
            </div>
          )}

          {/* SD Card / Removable Media Source */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2.5">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 font-medium text-zinc-200">
                <HardDrive className="h-3.5 w-3.5 text-zinc-400" />
                SD Card / Media Offload (Optional)
              </span>
              <button
                type="button"
                onClick={scanDrives}
                disabled={loadingDrives}
                className="flex items-center gap-1 text-[11px] text-zinc-400 hover:text-zinc-200"
              >
                <RefreshCw className={`h-3 w-3 ${loadingDrives ? "animate-spin" : ""}`} />
                Detect Cards
              </button>
            </div>

            {drives.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {drives.map((d) => {
                  const active = sdSourcePath === d.suggestedScanPath;
                  return (
                    <button
                      key={d.rootPath}
                      type="button"
                      onClick={() =>
                        setSdSourcePath(active ? "" : d.suggestedScanPath)
                      }
                      className={`rounded-md border px-2.5 py-1.5 text-left text-[11px] transition-colors ${
                        active
                          ? "border-zinc-300 bg-zinc-800 text-zinc-100"
                          : "border-zinc-800 bg-zinc-950 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200"
                      }`}
                    >
                      <div className="font-medium">
                        {d.label} ({d.rootPath})
                      </div>
                      <div className="text-[10px] text-zinc-500">
                        {d.looksLikeCameraCard ? "Camera Card · " : ""}
                        {d.mediaFileCount} media file{d.mediaFileCount === 1 ? "" : "s"}
                      </div>
                    </button>
                  );
                })}
              </div>
            )}

            <div className="flex gap-2">
              <input
                type="text"
                value={sdSourcePath}
                onChange={(e) => setSdSourcePath(e.target.value)}
                placeholder="Leave blank to only create the folder skeleton"
                className="flex-1 rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
              />
              <button
                type="button"
                onClick={pickManualSource}
                className="flex items-center gap-1 rounded-md border border-zinc-800 px-2.5 py-1.5 text-zinc-300 hover:bg-zinc-900"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                Browse
              </button>
            </div>

            <p className="flex items-center gap-1.5 text-[11px] text-emerald-400/90">
              <ShieldCheck className="h-3.5 w-3.5 shrink-0" />
              Safe Copy + Byte-Verify only — files on your SD card are never deleted.
            </p>
          </div>

          {/* Folder Skeleton Preview */}
          <div className="rounded-lg border border-zinc-800/70 bg-zinc-900/25 p-3 space-y-1.5">
            <span className="block font-mono text-[11px] text-zinc-300">{rootPreview}</span>
            <div className="flex flex-wrap gap-1.5">
              {skeleton.map((sub) => (
                <span
                  key={sub}
                  className="rounded border border-zinc-800/80 bg-zinc-950 px-2 py-0.5 font-mono text-[10px] text-zinc-400"
                >
                  {sub}
                </span>
              ))}
            </div>
          </div>
        </div>

        <div className="flex shrink-0 items-center justify-between border-t border-[rgba(239,238,232,0.10)] bg-obsidian px-5 py-3.5">
          <span className="font-mono text-[10px] text-ash truncate max-w-xs">
            Root: {destinationRoot || "Not set"}
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-[3px] border border-[rgba(239,238,232,0.14)] px-3 py-1.5 text-xs text-stone hover:text-bone transition-colors"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={running}
              onClick={handleRun}
              className="flex items-center gap-1.5 rounded-[3px] bg-bone px-4 py-1.5 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-40 transition-colors"
            >
              {running && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              {running
                ? sdSourcePath.trim()
                  ? "Creating & Offloading"
                  : "Creating Folders"
                : sdSourcePath.trim()
                  ? "Create Project & Copy SD"
                  : "Create Project Folders"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
