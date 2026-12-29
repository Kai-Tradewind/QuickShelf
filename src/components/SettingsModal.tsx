import { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  BrainCircuit,
  ChevronDown,
  ChevronRight,
  Download,
  FolderOpen,
  FolderTree,
  Mic,
  Music,
  RefreshCw,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api";
import type { AiStatus, AppSettings, LocalLlmStatus, ToolchainStatus } from "../types";

interface SettingsModalProps {
  settings: AppSettings;
  toolchain: ToolchainStatus | null;
  aiStatus: AiStatus | null;
  downloadingAi: boolean;
  downloadingClap: boolean;
  downloadingWhisper: boolean;
  onDownloadAi: () => Promise<void>;
  onDownloadClap: () => Promise<void>;
  onDownloadWhisper: () => Promise<void>;
  onResetMismatchedAi: () => Promise<void>;
  onCacheCleared?: (removedFiles: number, freedMb: number) => Promise<void>;
  onClose: () => void;
  onSave: (next: AppSettings) => Promise<void>;
}

export function SettingsModal({
  settings,
  toolchain,
  aiStatus,
  downloadingAi,
  downloadingClap,
  downloadingWhisper,
  onDownloadAi,
  onDownloadClap,
  onDownloadWhisper,
  onResetMismatchedAi,
  onCacheCleared,
  onClose,
  onSave,
}: SettingsModalProps) {
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [saving, setSaving] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);
  const [showAdvancedPaths, setShowAdvancedPaths] = useState(false);
  const [showCustomTemplates, setShowCustomTemplates] = useState(false);
  const [llmProbe, setLlmProbe] = useState<LocalLlmStatus | null>(null);
  const [probingLlm, setProbingLlm] = useState(false);
  const [pullingModel, setPullingModel] = useState<string | null>(null);
  const [pullStatus, setPullStatus] = useState<string | null>(null);

  useEffect(() => {
    api
      .probeLocalLlm()
      .then((res) => setLlmProbe(res))
      .catch(() => {});
  }, []);

  const handlePullModel = async (modelName: string) => {
    setPullingModel(modelName);
    setPullStatus(`Pulling ${modelName} via Ollama (first download takes 1–3 min)...`);
    try {
      await onSave(draft);
      await api.pullOllamaModel(modelName);
      const res = await api.probeLocalLlm();
      setLlmProbe(res);
      setDraft((d) => ({ ...d, llmModel: modelName }));
      setPullStatus(`Ready: ${modelName} installed on Ollama.`);
    } catch (e) {
      setPullStatus(String(e));
    } finally {
      setPullingModel(null);
    }
  };

  const pickDestination = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select Destination Root Folder",
    });
    if (typeof selected === "string") {
      setDraft((d) => ({ ...d, destinationRoot: selected }));
    }
  };

  const pickLut = async () => {
    const selected = await open({
      multiple: false,
      title: "Select Canon C-Log3 → Rec.709 .cube LUT",
      filters: [{ name: "3D LUT", extensions: ["cube"] }],
    });
    if (typeof selected === "string") {
      setDraft((d) => ({ ...d, lutPath: selected }));
    }
  };

  const pickResolveTemplate = async () => {
    const selected = await open({
      multiple: false,
      title: "Select Starter DaVinci Resolve Project Template (.drp)",
      filters: [{ name: "DaVinci Resolve Project", extensions: ["drp"] }],
    });
    if (typeof selected === "string") {
      setDraft((d) => ({ ...d, resolveTemplatePath: selected }));
    }
  };

  const handleTestLlm = async () => {
    setProbingLlm(true);
    try {
      await onSave(draft);
      const res = await api.probeLocalLlm();
      setLlmProbe(res);
      if (res.available && !draft.llmModel && res.activeModel) {
        setDraft((d) => ({ ...d, llmModel: res.activeModel }));
      }
    } finally {
      setProbingLlm(false);
    }
  };

  const handleClearCache = async () => {
    setClearingCache(true);
    try {
      const res = await api.clearPreviewCache();
      if (onCacheCleared) {
        await onCacheCleared(res.removedFiles, res.freedMb);
      }
    } finally {
      setClearingCache(false);
    }
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSave(draft);
      onClose();
    } finally {
      setSaving(false);
    }
  };

  const clientPreview = `Clients/ProjectName/${draft.clientRawFolder || "01_RAW"}/${
    draft.splitMultidayFootage ? "[YYYY-MM-DD/]" : ""
  }${draft.organizeByRole ? "B-Roll/" : ""}${
    draft.includeFpsSubfolders ? "60fps_SlowMo/" : ""
  }C0042.MP4`;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-obsidian/85 backdrop-blur-xs p-6">
      <div className="flex max-h-[88vh] w-full max-w-xl flex-col rounded-[4px] border border-[rgba(239,238,232,0.14)] bg-surface shadow-2xl">
        <div className="flex shrink-0 items-center justify-between border-b border-[rgba(239,238,232,0.10)] px-5 py-4">
          <div>
            <span className="block font-mono text-[10px] text-ash">Workspace Configuration</span>
            <h2 className="font-display text-2xl leading-none text-bone">Settings</h2>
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
          {/* Destination root & Folder Rules */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-3">
            <div className="flex items-center gap-1.5 text-zinc-200 font-medium">
              <FolderTree className="h-3.5 w-3.5 text-zinc-400" />
              Folder Management Rules
            </div>

            <div className="space-y-1.5">
              <label className="block text-[11px] text-zinc-400">Destination Root Folder</label>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={draft.destinationRoot}
                  onChange={(e) => setDraft({ ...draft, destinationRoot: e.target.value })}
                  placeholder="D:\Footage"
                  className="flex-1 rounded-md border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
                <button
                  type="button"
                  onClick={pickDestination}
                  className="flex items-center gap-1.5 rounded-md border border-zinc-800 px-2.5 py-1.5 text-zinc-300 hover:bg-zinc-900"
                >
                  <FolderOpen className="h-3.5 w-3.5" />
                  Browse
                </button>
              </div>
            </div>

            <label className="flex items-center justify-between cursor-pointer">
              <span className="text-zinc-300">
                Split video footage by shoot date (YYYY-MM-DD) if multi-day
              </span>
              <input
                type="checkbox"
                checked={draft.splitMultidayFootage}
                onChange={(e) => setDraft({ ...draft, splitMultidayFootage: e.target.checked })}
                className="accent-zinc-200"
              />
            </label>

            <label className="flex items-center justify-between cursor-pointer">
              <span className="text-zinc-300">
                Sort into AI Role subfolders (A-Roll / B-Roll / Unclassified)
              </span>
              <input
                type="checkbox"
                checked={draft.organizeByRole}
                onChange={(e) => setDraft({ ...draft, organizeByRole: e.target.checked })}
                className="accent-zinc-200"
              />
            </label>

            <label className="flex items-center justify-between cursor-pointer">
              <span className="text-zinc-300">
                Split Client footage by FPS (24fps / 30fps / 60fps_SlowMo)
              </span>
              <input
                type="checkbox"
                checked={draft.includeFpsSubfolders}
                onChange={(e) => setDraft({ ...draft, includeFpsSubfolders: e.target.checked })}
                className="accent-zinc-200"
              />
            </label>

            <div className="space-y-1">
              <label className="block text-[11px] text-zinc-400">
                Duds & Rejected Clips Handling
              </label>
              <select
                value={draft.dudHandling || "subfolder"}
                onChange={(e) => setDraft({ ...draft, dudHandling: e.target.value })}
                className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-200 focus:border-zinc-600 focus:outline-none"
              >
                <option value="subfolder">
                  Quarantine in 99_Duds_Review/ subfolder (review before deleting)
                </option>
                <option value="skip">Skip (leave Duds/Rejects untouched in source folder)</option>
              </select>
            </div>

            <p className="rounded bg-zinc-950/90 px-2.5 py-1.5 font-mono text-[10px] text-zinc-400 truncate">
              Example: {clientPreview}
            </p>

            <button
              type="button"
              onClick={() => setShowCustomTemplates((v) => !v)}
              className="flex items-center gap-1 text-[11px] text-zinc-400 hover:text-zinc-200"
            >
              {showCustomTemplates ? (
                <ChevronDown className="h-3 w-3" />
              ) : (
                <ChevronRight className="h-3 w-3" />
              )}
              Custom Folder Template Names &amp; Resolve .drp Starter
            </button>

            {showCustomTemplates && (
              <div className="space-y-2.5 pt-1 border-t border-zinc-800/60">
                <div className="grid grid-cols-2 gap-2">
                  {(
                    [
                      ["clientDocsFolder", "Docs Folder", "00_Docs"],
                      ["clientRawFolder", "RAW Footage", "01_RAW"],
                      ["clientAudioFolder", "Audio Folder", "02_Audio"],
                      ["clientGraphicsFolder", "Graphics & LUTs", "03_Graphics_LUTs"],
                      ["clientProjectFolder", "Resolve Project", "04_Project"],
                      ["clientExportsFolder", "Exports Folder", "05_Exports"],
                      ["dudsFolder", "Duds Quarantine", "99_Duds_Review"],
                    ] as const
                  ).map(([field, label, ph]) => (
                    <div key={field} className="space-y-0.5">
                      <label className="text-[10px] text-zinc-500">{label}</label>
                      <input
                        type="text"
                        value={draft[field]}
                        onChange={(e) => setDraft({ ...draft, [field]: e.target.value })}
                        placeholder={ph}
                        className="w-full rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono text-[11px] text-zinc-200 focus:border-zinc-600 focus:outline-none"
                      />
                    </div>
                  ))}
                  <div className="space-y-0.5">
                    <label className="text-[10px] text-zinc-500">Extra Quickstart Folders</label>
                    <input
                      type="text"
                      value={draft.extraProjectFolders}
                      onChange={(e) =>
                        setDraft({ ...draft, extraProjectFolders: e.target.value })
                      }
                      placeholder="06_Thumbnails, 07_Stills"
                      className="w-full rounded border border-zinc-800 bg-zinc-950 px-2 py-1 font-mono text-[11px] text-zinc-200 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                    />
                  </div>
                </div>

                <div className="space-y-1">
                  <label className="text-[10px] text-zinc-500">
                    Starter DaVinci Resolve Template (.drp, auto-copied on Quickstart)
                  </label>
                  <div className="flex gap-2">
                    <input
                      type="text"
                      value={draft.resolveTemplatePath}
                      onChange={(e) =>
                        setDraft({ ...draft, resolveTemplatePath: e.target.value })
                      }
                      placeholder="Optional starter .drp project file"
                      className="flex-1 rounded border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-200 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                    />
                    <button
                      type="button"
                      onClick={pickResolveTemplate}
                      className="rounded border border-zinc-800 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-900"
                    >
                      Browse
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>

          {/* C-Log3 LUT & Video Preview */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-3">
            <div className="space-y-1.5">
              <label className="block text-zinc-300 font-medium">
                Canon C-Log3 → Rec.709 LUT (.cube, optional)
              </label>
              <div className="flex gap-2">
                <input
                  type="text"
                  value={draft.lutPath}
                  onChange={(e) => setDraft({ ...draft, lutPath: e.target.value })}
                  placeholder="Leave blank for built-in Rec.709 preview curve"
                  className="flex-1 rounded-md border border-zinc-800 bg-zinc-950 px-3 py-1.5 text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
                <button
                  type="button"
                  onClick={pickLut}
                  className="rounded-md border border-zinc-800 px-2.5 py-1.5 text-zinc-300 hover:bg-zinc-900"
                >
                  Browse
                </button>
              </div>
            </div>

            <label className="flex items-center justify-between cursor-pointer">
              <span className="text-zinc-300">Apply Rec.709 preview LUT (originals untouched)</span>
              <input
                type="checkbox"
                checked={draft.applyClog3Preview}
                onChange={(e) => setDraft({ ...draft, applyClog3Preview: e.target.checked })}
                className="accent-zinc-200"
              />
            </label>
            <label className="flex items-center justify-between cursor-pointer">
              <span className="text-zinc-300">Use NVIDIA NVDEC hardware decode (RTX 5050)</span>
              <input
                type="checkbox"
                checked={draft.useNvdec}
                onChange={(e) => setDraft({ ...draft, useNvdec: e.target.checked })}
                className="accent-zinc-200"
              />
            </label>
          </div>

          {/* Local AI (CLIP + NPU / DirectML) */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2.5">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-zinc-200 font-medium">
                <Sparkles className="h-3.5 w-3.5 text-zinc-400" />
                Local AI Vision (CLIP)
              </span>
              <span className={aiStatus?.modelsReady ? "text-emerald-400" : "text-zinc-500"}>
                {aiStatus?.modelsReady ? "Ready" : "Not downloaded"}
              </span>
            </div>

            <div className="space-y-1">
              <label className="block text-[11px] text-zinc-400">Compute Device</label>
              <select
                value={draft.aiDevice || "gpu_high"}
                onChange={(e) => setDraft({ ...draft, aiDevice: e.target.value })}
                className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-200 focus:border-zinc-600 focus:outline-none"
              >
                <option value="npu_vitisai">AMD Ryzen AI NPU — VitisAI SDK (XDNA · RN50 INT8)</option>
                <option value="gpu_high">GPU — High Performance (RTX 5050 · DirectML)</option>
                <option value="gpu_low">GPU — Low Power (Radeon 780M · keeps RTX free)</option>
                <option value="npu_dml">NPU — DirectML Native</option>
                <option value="cpu">CPU</option>
              </select>
            </div>

            {draft.aiDevice === "npu_vitisai" && (
              <div className="space-y-1 pt-0.5">
                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-zinc-400">AMD Ryzen AI Python</span>
                  <span className={aiStatus?.ryzenAiDetected ? "text-emerald-400" : "text-amber-400"}>
                    {aiStatus?.ryzenAiDetected ? "SDK Detected" : "Not detected yet"}
                  </span>
                </div>
                <input
                  type="text"
                  value={draft.ryzenAiPython}
                  onChange={(e) => setDraft({ ...draft, ryzenAiPython: e.target.value })}
                  placeholder={
                    aiStatus?.ryzenAiPythonPath ||
                    "Auto-detects C:\\Program Files\\RyzenAI\\...\\python.exe"
                  }
                  className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-[11px] text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
              </div>
            )}

            {aiStatus && aiStatus.mismatchedEmbeddings > 0 && (
              <div className="flex items-center justify-between gap-2 rounded-md border border-amber-500/30 bg-amber-950/30 px-2.5 py-2 text-[11px] text-amber-200">
                <span className="flex items-center gap-1.5">
                  <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                  {aiStatus.mismatchedEmbeddings} clip{aiStatus.mismatchedEmbeddings === 1 ? "" : "s"}{" "}
                  indexed with another model dim (expected {aiStatus.activeEmbeddingDim}d)
                </span>
                <button
                  type="button"
                  onClick={onResetMismatchedAi}
                  className="flex items-center gap-1 shrink-0 rounded border border-amber-500/40 px-2 py-0.5 text-amber-200 hover:bg-amber-900/40"
                >
                  <RefreshCw className="h-3 w-3" />
                  Reset
                </button>
              </div>
            )}

            {aiStatus?.modelsReady ? (
              <div className="flex items-center justify-between text-[11px] text-zinc-400 pt-0.5">
                <span className="truncate">
                  Active: {aiStatus.executionProvider} ({aiStatus.activeEmbeddingDim}d)
                </span>
                <span className="shrink-0">
                  {aiStatus.analyzedCount} / {aiStatus.totalClips} indexed
                </span>
              </div>
            ) : (
              <button
                type="button"
                disabled={downloadingAi}
                onClick={onDownloadAi}
                className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
              >
                <Download className="h-3.5 w-3.5" />
                {downloadingAi
                  ? "Downloading CLIP models (~600 MB)..."
                  : "Download Local Models (~600 MB)"}
              </button>
            )}
          </div>

          {/* Local Audio AI (CLAP Quantized for SFX & Music Search) */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-zinc-200 font-medium">
                <Music className="h-3.5 w-3.5 text-zinc-400" />
                Local Audio AI (CLAP · SFX &amp; Music Search)
              </span>
              <span className={aiStatus?.clapModelsReady ? "text-emerald-400" : "text-zinc-500"}>
                {aiStatus?.clapModelsReady ? "Ready" : "Not downloaded"}
              </span>
            </div>
            <p className="text-[11px] text-zinc-500">
              Auto-tags WAV/MP3/FLAC assets (Whoosh, Bass Drop, Lo-Fi, Ambience) and enables
              natural-language sound search locally.
            </p>
            {aiStatus?.clapModelsReady ? (
              <div className="flex items-center justify-between text-[11px] text-zinc-400 pt-0.5">
                <span>Provider: {aiStatus.clapProvider}</span>
                <span>
                  {aiStatus.audioAnalyzedCount} / {aiStatus.totalAudioClips} audio indexed
                </span>
              </div>
            ) : (
              <button
                type="button"
                disabled={downloadingClap}
                onClick={onDownloadClap}
                className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
              >
                <Download className="h-3.5 w-3.5" />
                {downloadingClap
                  ? "Downloading CLAP Audio AI (~275 MB)..."
                  : "Download CLAP Audio AI (~275 MB)"}
              </button>
            )}
          </div>

          {/* Local Speech AI (Whisper Tiny.en) */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-zinc-200 font-medium">
                <Mic className="h-3.5 w-3.5 text-zinc-400" />
                Local Speech AI (Whisper Tiny.en)
              </span>
              <span className={aiStatus?.whisperModelsReady ? "text-emerald-400" : "text-zinc-500"}>
                {aiStatus?.whisperModelsReady ? "Ready" : "Not downloaded"}
              </span>
            </div>
            <p className="text-[11px] text-zinc-500">
              Transcribes spoken dialogue in A-Roll interviews &amp; voiceovers locally so you can
              search spoken phrases and feed real quotes into Creative Studio.
            </p>
            {aiStatus?.whisperModelsReady ? (
              <div className="flex items-center justify-between text-[11px] text-zinc-400 pt-0.5">
                <span>Provider: {aiStatus.whisperProvider}</span>
                <span>{aiStatus.transcribedCount} clips transcribed</span>
              </div>
            ) : (
              <button
                type="button"
                disabled={downloadingWhisper}
                onClick={onDownloadWhisper}
                className="flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
              >
                <Download className="h-3.5 w-3.5" />
                {downloadingWhisper
                  ? "Downloading Whisper Speech AI (~43 MB)..."
                  : "Download Whisper Speech AI (~43 MB)"}
              </button>
            )}
          </div>

          {/* Optional Local LLM for Creative Studio Brainstorming */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2.5">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-zinc-200 font-medium">
                <BrainCircuit className="h-3.5 w-3.5 text-zinc-400" />
                Local LLM Brainstormer (Optional · Ollama / LM Studio)
              </span>
              <span className={llmProbe?.available ? "text-emerald-400" : "text-zinc-500"}>
                {llmProbe
                  ? llmProbe.available
                    ? `Connected (${llmProbe.activeModel})`
                    : "Not detected"
                  : "Optional"}
              </span>
            </div>
            <p className="text-[11px] text-zinc-500">
              Creative Studio always works offline out of the box. Optionally connect a local
              Ollama or LM Studio server on your RTX 5050 for deeper editorial brainstorming.
            </p>
            {llmProbe?.available && (llmProbe.vramUsedMb ?? 0) > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-emerald-900/60 bg-emerald-950/25 px-2.5 py-1.5 font-mono text-[10px] text-emerald-300">
                <span>GPU Resident: {llmProbe.loadedModel || llmProbe.activeModel}</span>
                <span>
                  {llmProbe.vramUsedMb} MB VRAM
                  {llmProbe.contextLength ? ` · ${llmProbe.contextLength} ctx` : ""}
                </span>
              </div>
            )}
            <div className="grid grid-cols-2 gap-2">
              <div className="space-y-0.5">
                <label className="text-[10px] text-zinc-500">Server Endpoint</label>
                <input
                  type="text"
                  value={draft.llmEndpoint}
                  onChange={(e) => setDraft({ ...draft, llmEndpoint: e.target.value })}
                  placeholder="http://127.0.0.1:11434"
                  className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-[11px] text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
              </div>
              <div className="space-y-0.5">
                <label className="text-[10px] text-zinc-500">Active Model</label>
                {llmProbe && llmProbe.detectedModels.length > 0 ? (
                  <select
                    value={draft.llmModel || llmProbe.activeModel}
                    onChange={(e) => setDraft({ ...draft, llmModel: e.target.value })}
                    className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-[11px] text-zinc-100 focus:border-zinc-600 focus:outline-none"
                  >
                    {llmProbe.detectedModels.map((m) => (
                      <option key={m} value={m}>
                        {m}
                      </option>
                    ))}
                  </select>
                ) : (
                  <input
                    type="text"
                    value={draft.llmModel}
                    onChange={(e) => setDraft({ ...draft, llmModel: e.target.value })}
                    placeholder="Auto-detect (e.g. gemma3:4b)"
                    className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-[11px] text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                  />
                )}
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
              <span className="text-[11px] text-zinc-400">Creativity</span>
              <div className="flex items-center gap-1">
                {(
                  [
                    [0.35, "Focused"],
                    [0.6, "Balanced"],
                    [0.8, "Creative"],
                  ] as const
                ).map(([val, label]) => (
                  <button
                    key={label}
                    type="button"
                    onClick={() => setDraft({ ...draft, llmCreativity: val })}
                    className={`rounded border px-2 py-0.5 text-[10px] transition-colors ${
                      Math.abs((draft.llmCreativity ?? 0.6) - val) < 0.08
                        ? "border-zinc-300 bg-zinc-800 text-zinc-100"
                        : "border-zinc-800 text-zinc-400 hover:text-zinc-200"
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            <label className="flex items-center justify-between cursor-pointer">
              <span className="text-zinc-300">
                Attach Rec.709 Hero filmstrips for vision models (e.g. gemma3:4b)
              </span>
              <input
                type="checkbox"
                checked={draft.useVisionFilmstrips ?? true}
                onChange={(e) => setDraft({ ...draft, useVisionFilmstrips: e.target.checked })}
                className="accent-zinc-200"
              />
            </label>

            <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
              <button
                type="button"
                disabled={probingLlm}
                onClick={handleTestLlm}
                className="rounded-md border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-50"
              >
                {probingLlm ? "Testing..." : "Test Connection"}
              </button>
              <button
                type="button"
                disabled={pullingModel !== null}
                onClick={() => handlePullModel("gemma3:4b")}
                className="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-[11px] text-zinc-300 hover:bg-zinc-900 disabled:opacity-40"
                title="3.3 GB · Fast + Multimodal Vision (sees your filmstrips)"
              >
                {pullingModel === "gemma3:4b" ? "Pulling..." : "Pull gemma3:4b (Vision)"}
              </button>
              <button
                type="button"
                disabled={pullingModel !== null}
                onClick={() => handlePullModel("qwen2.5:7b")}
                className="rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-[11px] text-zinc-300 hover:bg-zinc-900 disabled:opacity-40"
                title="4.7 GB · Best structured JSON & copy on RTX 5050"
              >
                {pullingModel === "qwen2.5:7b" ? "Pulling..." : "Pull qwen2.5:7b"}
              </button>
            </div>
            {pullStatus && <p className="text-[10px] text-zinc-400">{pullStatus}</p>}
          </div>

          {/* Toolchain status + optional custom FFmpeg paths */}
          <div className="rounded-lg border border-zinc-800/80 bg-zinc-900/35 p-3.5 space-y-2">
            <div className="flex items-center justify-between">
              <span className="text-zinc-300 font-medium">FFmpeg / FFprobe</span>
              <span
                className={
                  toolchain?.ffmpegFound && toolchain?.ffprobeFound
                    ? "text-emerald-400"
                    : "text-amber-400"
                }
              >
                {toolchain?.ffmpegFound && toolchain?.ffprobeFound
                  ? "Detected"
                  : "Not found on PATH"}
              </span>
            </div>
            {toolchain?.ffmpegVersion && (
              <p className="truncate text-[11px] text-zinc-500">{toolchain.ffmpegVersion}</p>
            )}

            <div className="flex items-center justify-between gap-2 rounded border border-zinc-800/70 bg-zinc-950/70 px-2.5 py-1.5 text-[11px]">
              <div className="text-zinc-400">
                Preview &amp; Proxy Cache:{" "}
                <span className="font-mono text-zinc-200">
                  {(toolchain?.cacheSizeMb ?? 0).toFixed(1)} MB
                </span>{" "}
                <span className="text-zinc-500">({toolchain?.cacheFileCount ?? 0} files)</span>
              </div>
              <button
                type="button"
                disabled={clearingCache || (toolchain?.cacheFileCount ?? 0) === 0}
                onClick={handleClearCache}
                className="flex items-center gap-1 rounded border border-zinc-700 bg-zinc-900 px-2 py-0.5 text-[10px] text-zinc-200 hover:bg-zinc-800 disabled:opacity-40"
                title="Deletes temporary Rec.709 filmstrips & 720p playback proxies only (originals and AI embeddings stay intact)"
              >
                <Trash2 className="h-3 w-3" />
                {clearingCache ? "Clearing..." : "Clear Cache"}
              </button>
            </div>

            <button
              type="button"
              onClick={() => setShowAdvancedPaths((v) => !v)}
              className="flex items-center gap-1 text-[11px] text-zinc-400 hover:text-zinc-200"
            >
              {showAdvancedPaths ? (
                <ChevronDown className="h-3 w-3" />
              ) : (
                <ChevronRight className="h-3 w-3" />
              )}
              Custom FFmpeg / FFprobe paths (optional)
            </button>

            {showAdvancedPaths && (
              <div className="space-y-2 pt-1">
                <input
                  type="text"
                  value={draft.ffmpegPath}
                  onChange={(e) => setDraft({ ...draft, ffmpegPath: e.target.value })}
                  placeholder="Custom ffmpeg.exe path (leave blank to auto-detect)"
                  className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-[11px] text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
                <input
                  type="text"
                  value={draft.ffprobePath}
                  onChange={(e) => setDraft({ ...draft, ffprobePath: e.target.value })}
                  placeholder="Custom ffprobe.exe path (leave blank to auto-detect)"
                  className="w-full rounded-md border border-zinc-800 bg-zinc-950 px-2.5 py-1 text-[11px] text-zinc-100 placeholder-zinc-600 focus:border-zinc-600 focus:outline-none"
                />
              </div>
            )}
          </div>
        </div>

        <div className="flex shrink-0 justify-end gap-2 border-t border-[rgba(239,238,232,0.10)] bg-obsidian px-5 py-3.5">
          <button
            type="button"
            onClick={onClose}
            className="rounded-[3px] border border-[rgba(239,238,232,0.14)] px-3 py-1.5 text-xs text-stone hover:text-bone transition-colors"
          >
            Cancel
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={handleSave}
            className="rounded-[3px] bg-bone px-4 py-1.5 text-xs font-medium text-obsidian hover:bg-white disabled:opacity-40 transition-colors"
          >
            {saving ? "Saving" : "Save Settings"}
          </button>
        </div>
      </div>
    </div>
  );
}
