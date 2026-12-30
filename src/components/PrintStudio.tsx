import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { createPortal } from "react-dom";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  CheckCircle2,
  Crop,
  Download,
  FolderOpen,
  FolderPlus,
  Image as ImageIcon,
  Loader2,
  Maximize2,
  Minus,
  Move,
  Plus,
  Printer,
  RefreshCw,
  RotateCw,
  Scan,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api";
import type {
  PrintBatchExportResult,
  PrintJobOptions,
  PrintPhotoCandidate,
  PrintTrayItem,
  PrinterCapabilities,
  PrinterDeviceInfo,
  VerifiedPrintSettings,
} from "../types";

interface PrintStudioProps {
  defaultExportDir?: string;
  onTrayCountChange?: (totalSheets: number) => void;
  onReveal: (path: string) => void;
  onNotify: (msg: string) => void;
}

const CASSETTE_PRESETS = [
  { sheets: 18, label: "18 (Selphy)" },
  { sheets: 36, label: "36" },
  { sheets: 50, label: "50" },
];

const CASSETTE_STORAGE_KEY = "quickshelf-print-cassette";
const PRINTER_STORAGE_KEY = "quickshelf-selected-printer";
const PRINTER_OPTIONS_STORAGE_KEY = "quickshelf-printer-options-v1";

interface SavedPrinterSelection {
  mediaType?: string;
  paperSize?: string;
  borderless?: string;
  outputQuality?: string;
}

function loadSavedPrinterOptions(printerName: string): SavedPrinterSelection | null {
  try {
    const raw = window.localStorage.getItem(PRINTER_OPTIONS_STORAGE_KEY);
    if (!raw) return null;
    const map = JSON.parse(raw) as Record<string, SavedPrinterSelection>;
    return map[printerName] ?? null;
  } catch {
    return null;
  }
}

function savePrinterOptions(printerName: string, sel: SavedPrinterSelection) {
  try {
    const raw = window.localStorage.getItem(PRINTER_OPTIONS_STORAGE_KEY);
    const map: Record<string, SavedPrinterSelection> = raw ? JSON.parse(raw) : {};
    map[printerName] = sel;
    window.localStorage.setItem(PRINTER_OPTIONS_STORAGE_KEY, JSON.stringify(map));
  } catch {
    // ignore storage quota errors
  }
}

function isVirtualOrFaxPrinter(name: string): boolean {
  const l = name.toLowerCase();
  return (
    l.includes("fax") ||
    l.includes("onenote") ||
    l.includes("microsoft print to pdf") ||
    l.includes("xps document writer")
  );
}

function getOrientedDims(item: PrintTrayItem): { w: number; h: number } {
  let w = item.width || 1800;
  let h = item.height || 1200;
  if (item.exifOrientation >= 5 && item.exifOrientation <= 8) {
    [w, h] = [h, w];
  }
  if (Math.abs(item.rotationDeg) % 180 === 90) {
    [w, h] = [h, w];
  }
  return { w, h };
}

function dpiTone(dpi: number): { label: string; cls: string } {
  if (dpi >= 300) {
    return {
      label: `${dpi} DPI · Crisp`,
      cls: "border-emerald-900/60 bg-emerald-950/30 text-emerald-400",
    };
  }
  if (dpi >= 200) {
    return {
      label: `${dpi} DPI · Good`,
      cls: "border-amber-900/60 bg-amber-950/30 text-amber-400",
    };
  }
  return {
    label: `${dpi} DPI · Soft`,
    cls: "border-crimson/50 bg-crimson/15 text-crimson",
  };
}

export function PrintStudio({
  defaultExportDir = "",
  onTrayCountChange,
  onReveal,
  onNotify,
}: PrintStudioProps) {
  // Source folder browser
  const [sourceFolder, setSourceFolder] = useState("");
  const [folderPhotos, setFolderPhotos] = useState<PrintPhotoCandidate[]>([]);
  const [scanningFolder, setScanningFolder] = useState(false);

  // Persisted Print Tray
  const [tray, setTray] = useState<PrintTrayItem[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [showSafeZone, setShowSafeZone] = useState(true);
  const [autoRotateForTray, setAutoRotateForTray] = useState(true);

  // Cassette sheet counter
  const [cassetteSize, setCassetteSize] = useState<number>(() => {
    try {
      const saved = Number(window.localStorage.getItem(CASSETTE_STORAGE_KEY));
      return saved >= 1 && saved <= 500 ? saved : 18;
    } catch {
      return 18;
    }
  });

  // Live drag-to-recenter crop state + exact aspect-locked viewport sizing
  const stageBoxRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLDivElement | null>(null);
  const [stageSize, setStageSize] = useState<{ w: number; h: number }>({ w: 600, h: 460 });
  const dragStateRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    startFocalX: number;
    startFocalY: number;
  } | null>(null);
  const [localFocal, setLocalFocal] = useState<{ x: number; y: number } | null>(null);

  // Native Windows Printer, Live PrintCapabilities & Driver-Verified Paper Type (Glossy / 4x6 / Borderless)
  const [printers, setPrinters] = useState<PrinterDeviceInfo[]>([]);
  const [selectedPrinterName, setSelectedPrinterName] = useState<string>(() => {
    try {
      return window.localStorage.getItem(PRINTER_STORAGE_KEY) || "";
    } catch {
      return "";
    }
  });
  const [loadingPrinters, setLoadingPrinters] = useState(false);
  const [capabilities, setCapabilities] = useState<PrinterCapabilities | null>(null);
  const [loadingCapabilities, setLoadingCapabilities] = useState(false);
  const [capabilitiesError, setCapabilitiesError] = useState<string | null>(null);
  const [selectedMediaType, setSelectedMediaType] = useState("");
  const [selectedPaperSize, setSelectedPaperSize] = useState("");
  const [selectedBorderless, setSelectedBorderless] = useState("");
  const [selectedQuality, setSelectedQuality] = useState("");
  const [verifiedSettings, setVerifiedSettings] = useState<VerifiedPrintSettings | null>(null);
  const [verifyingOptions, setVerifyingOptions] = useState(false);
  const [configuringPreset, setConfiguringPreset] = useState(false);
  const [spoolingNative, setSpoolingNative] = useState(false);

  // Direct Print & Export state
  const [printing, setPrinting] = useState(false);
  const [printSheetUrls, setPrintSheetUrls] = useState<string[]>([]);
  const [showExportPanel, setShowExportPanel] = useState(false);
  const [exportDir, setExportDir] = useState(defaultExportDir);
  const [batchName, setBatchName] = useState(() => {
    const today = new Date().toISOString().slice(0, 10);
    return `4x6_Print_${today}`;
  });
  const [exportPdf, setExportPdf] = useState(true);
  const [exportJpegs, setExportJpegs] = useState(true);
  const [duplicateJpegCopies, setDuplicateJpegCopies] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [lastExport, setLastExport] = useState<PrintBatchExportResult | null>(null);

  const loadTray = useCallback(async () => {
    try {
      const items = await api.listPrintTray();
      setTray(items);
      setActiveId((prev) =>
        prev && items.some((i) => i.id === prev) ? prev : items[0]?.id ?? null
      );
    } catch (e) {
      onNotify(String(e));
    }
  }, [onNotify]);

  const loadPrinters = useCallback(async () => {
    setLoadingPrinters(true);
    try {
      const list = await api.listWindowsPrinters();
      setPrinters(list);
      setSelectedPrinterName((prev) => {
        if (prev && list.some((p) => p.name === prev)) return prev;
        const physicalDefault = list.find((p) => p.isDefault && !isVirtualOrFaxPrinter(p.name));
        const physicalPreset = list.find(
          (p) => p.hasSavedPreset && !isVirtualOrFaxPrinter(p.name)
        );
        const firstPhysical = list.find((p) => !isVirtualOrFaxPrinter(p.name));
        const def = list.find((p) => p.isDefault);
        return (
          physicalPreset?.name ??
          physicalDefault?.name ??
          firstPhysical?.name ??
          def?.name ??
          list[0]?.name ??
          ""
        );
      });
    } catch {
      // Non-Windows or spooler unavailable
    } finally {
      setLoadingPrinters(false);
    }
  }, []);

  const loadCapabilities = useCallback(async (printerName: string, forceRefresh = false) => {
    if (!printerName) {
      setCapabilities(null);
      setVerifiedSettings(null);
      return;
    }
    setLoadingCapabilities(true);
    setCapabilitiesError(null);
    try {
      const caps = await api.getPrinterCapabilities(printerName, forceRefresh);
      setCapabilities(caps);
      const saved = loadSavedPrinterOptions(printerName);
      const pickOption = (
        savedName: string | undefined,
        defaultName: string,
        list: PrinterCapabilities["mediaTypes"]
      ) => {
        if (savedName && list.some((item) => item.name === savedName)) return savedName;
        if (defaultName && list.some((item) => item.name === defaultName)) return defaultName;
        return list[0]?.name ?? "";
      };

      const nextMedia = pickOption(saved?.mediaType, caps.defaultGlossyMedia, caps.mediaTypes);
      const nextSize = pickOption(saved?.paperSize, caps.default4x6Size, caps.paperSizes);
      const nextBorderless = pickOption(
        saved?.borderless,
        caps.defaultBorderless,
        caps.borderlessOptions
      );
      const nextQuality = pickOption(
        saved?.outputQuality,
        caps.defaultHighQuality,
        caps.qualityOptions
      );

      setSelectedMediaType(nextMedia);
      setSelectedPaperSize(nextSize);
      setSelectedBorderless(nextBorderless);
      setSelectedQuality(nextQuality);
    } catch (e) {
      setCapabilities(null);
      setVerifiedSettings(null);
      setCapabilitiesError(String(e));
    } finally {
      setLoadingCapabilities(false);
    }
  }, []);

  useEffect(() => {
    loadTray();
    loadPrinters();
  }, [loadTray, loadPrinters]);

  useEffect(() => {
    if (!selectedPrinterName) return;
    loadCapabilities(selectedPrinterName, false);
  }, [selectedPrinterName, loadCapabilities]);

  const selectPrinter = (name: string) => {
    setSelectedPrinterName(name);
    setVerifiedSettings(null);
    try {
      window.localStorage.setItem(PRINTER_STORAGE_KEY, name);
    } catch {
      // ignore
    }
  };

  const activeJobOptions = useMemo<PrintJobOptions | null>(() => {
    if (!capabilities) return null;
    const findNs = (list: PrinterCapabilities["mediaTypes"], name: string) =>
      list.find((item) => item.name === name)?.namespaceUri ?? "";
    if (!selectedMediaType && !selectedPaperSize && !selectedBorderless && !selectedQuality) {
      return null;
    }
    return {
      mediaType: selectedMediaType,
      mediaTypeNs: findNs(capabilities.mediaTypes, selectedMediaType),
      paperSize: selectedPaperSize,
      paperSizeNs: findNs(capabilities.paperSizes, selectedPaperSize),
      borderless: selectedBorderless,
      borderlessNs: findNs(capabilities.borderlessOptions, selectedBorderless),
      outputQuality: selectedQuality,
      outputQualityNs: findNs(capabilities.qualityOptions, selectedQuality),
    };
  }, [
    capabilities,
    selectedMediaType,
    selectedPaperSize,
    selectedBorderless,
    selectedQuality,
  ]);

  const selectedMediaLabel = useMemo(() => {
    if (!capabilities || !selectedMediaType) return "";
    return (
      capabilities.mediaTypes.find((m) => m.name === selectedMediaType)?.displayName ||
      selectedMediaType
    );
  }, [capabilities, selectedMediaType]);

  // Persist user's per-printer paper selection & live-verify against the real Windows printer driver
  useEffect(() => {
    if (!selectedPrinterName || !activeJobOptions) return;
    savePrinterOptions(selectedPrinterName, {
      mediaType: activeJobOptions.mediaType,
      paperSize: activeJobOptions.paperSize,
      borderless: activeJobOptions.borderless,
      outputQuality: activeJobOptions.outputQuality,
    });

    let cancelled = false;
    const timer = window.setTimeout(async () => {
      setVerifyingOptions(true);
      try {
        const verified = await api.verifyPrinterOptions(selectedPrinterName, activeJobOptions);
        if (!cancelled) {
          setVerifiedSettings(verified);
        }
      } catch {
        if (!cancelled) {
          setVerifiedSettings(null);
        }
      } finally {
        if (!cancelled) {
          setVerifyingOptions(false);
        }
      }
    }, 180);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [selectedPrinterName, activeJobOptions]);

  const handleConfigurePreset = async () => {
    if (!selectedPrinterName || configuringPreset) return;
    setConfiguringPreset(true);
    try {
      const res = await api.configurePrinterPreset(selectedPrinterName, activeJobOptions);
      if (res.saved) {
        await loadPrinters();
        onNotify(`Saved driver preset for ${res.printerName} (${res.summary})`);
      }
    } catch (e) {
      onNotify(String(e));
    } finally {
      setConfiguringPreset(false);
    }
  };

  const handleNativeSpoolPrint = async () => {
    if (tray.length === 0 || !selectedPrinterName || spoolingNative) return;
    setSpoolingNative(true);
    try {
      const res = await api.printBatchNative(
        selectedPrinterName,
        autoRotateForTray,
        activeJobOptions
      );
      const mediaNote = res.confirmedMediaType || res.summary || "4×6 Glossy";
      onNotify(
        `Sent ${res.pagesSpooled} 4×6 page${res.pagesSpooled === 1 ? "" : "s"} to ${res.printerName} — ${mediaNote}`
      );
    } catch (e) {
      onNotify(String(e));
    } finally {
      setSpoolingNative(false);
    }
  };

  useEffect(() => {
    if (!exportDir && defaultExportDir) {
      setExportDir(defaultExportDir);
    }
  }, [defaultExportDir, exportDir]);

  const totalSheets = useMemo(
    () => tray.reduce((sum, item) => sum + Math.max(1, item.copies), 0),
    [tray]
  );

  useEffect(() => {
    onTrayCountChange?.(totalSheets);
  }, [totalSheets, onTrayCountChange]);

  // Quietly pre-warm content-hashed 300 DPI print sheets in the background after edits settle
  // so clicking Print Preview opens the Windows Print dialog near-instantly (~0ms cache hit).
  useEffect(() => {
    if (tray.length === 0 || localFocal !== null) return;
    const handle = window.setTimeout(() => {
      api.prepareDirectPrintSheets(autoRotateForTray).catch(() => {});
    }, 550);
    return () => window.clearTimeout(handle);
  }, [tray, autoRotateForTray, localFocal]);

  const updateCassette = (n: number) => {
    const clamped = Math.max(1, Math.min(500, Math.round(n || 18)));
    setCassetteSize(clamped);
    try {
      window.localStorage.setItem(CASSETTE_STORAGE_KEY, String(clamped));
    } catch {
      // ignore
    }
  };

  const trayPathSet = useMemo(() => new Set(tray.map((t) => t.filePath)), [tray]);
  const activeItem = useMemo(
    () => tray.find((t) => t.id === activeId) ?? tray[0] ?? null,
    [tray, activeId]
  );

  const handleOpenPhotoFolder = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select Folder of Edited Photos (JPEG / PNG)",
    });
    if (typeof selected !== "string") return;
    setSourceFolder(selected);
    setScanningFolder(true);
    try {
      const found = await api.scanPrintFolder(selected);
      setFolderPhotos(found);
      if (found.length === 0) {
        onNotify("No JPEG, PNG, or WebP photos found in that folder");
      }
    } catch (e) {
      onNotify(String(e));
    } finally {
      setScanningFolder(false);
    }
  };

  const handleToggleFolderPhoto = async (photo: PrintPhotoCandidate) => {
    const existing = tray.find((t) => t.filePath === photo.filePath);
    if (existing) {
      await handleRemove(existing.id);
      return;
    }
    try {
      const updated = await api.addToPrintTray([photo.filePath]);
      setTray(updated);
      const newlyAdded = updated.find((t) => t.filePath === photo.filePath);
      if (newlyAdded) setActiveId(newlyAdded.id);
    } catch (e) {
      onNotify(String(e));
    }
  };

  const handleAddAllFromFolder = async () => {
    const unadded = folderPhotos
      .filter((p) => !trayPathSet.has(p.filePath))
      .map((p) => p.filePath);
    if (unadded.length === 0) {
      onNotify("All photos from this folder are already in the Print Tray");
      return;
    }
    try {
      const updated = await api.addToPrintTray(unadded);
      setTray(updated);
      if (!activeId && updated[0]) setActiveId(updated[0].id);
      onNotify(`Added ${unadded.length} photo${unadded.length === 1 ? "" : "s"} to Print Tray`);
    } catch (e) {
      onNotify(String(e));
    }
  };

  const handlePatchItem = async (
    id: string,
    patch: Parameters<typeof api.updatePrintTrayItem>[1]
  ) => {
    try {
      const updated = await api.updatePrintTrayItem(id, patch);
      setTray((prev) => prev.map((it) => (it.id === id ? updated : it)));
    } catch (e) {
      onNotify(String(e));
    }
  };

  const handleRemove = async (id: string) => {
    try {
      await api.removeFromPrintTray(id);
      const remaining = await api.listPrintTray();
      setTray(remaining);
      if (activeId === id) {
        setActiveId(remaining[0]?.id ?? null);
      }
    } catch (e) {
      onNotify(String(e));
    }
  };

  const handleClearTray = async () => {
    if (tray.length === 0) return;
    try {
      await api.clearPrintTray();
      setTray([]);
      setActiveId(null);
      setLastExport(null);
      onNotify("Cleared 4×6 Print Tray");
    } catch (e) {
      onNotify(String(e));
    }
  };

  const handleMoveOrder = async (idx: number, delta: -1 | 1) => {
    const targetIdx = idx + delta;
    if (targetIdx < 0 || targetIdx >= tray.length) return;
    const reordered = [...tray];
    const [moved] = reordered.splice(idx, 1);
    reordered.splice(targetIdx, 0, moved);
    setTray(reordered);
    try {
      await Promise.all(
        reordered.map((it, i) => api.updatePrintTrayItem(it.id, { sortOrder: i }))
      );
    } catch (e) {
      onNotify(String(e));
    }
  };

  // Interactive drag-to-recenter crop handlers
  const handlePointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (!activeItem || activeItem.fitMode === "fit") return;
    e.currentTarget.setPointerCapture(e.pointerId);
    dragStateRef.current = {
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      startFocalX: activeItem.focalX,
      startFocalY: activeItem.focalY,
    };
    setLocalFocal({ x: activeItem.focalX, y: activeItem.focalY });
  };

  const handlePointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const st = dragStateRef.current;
    const el = canvasRef.current;
    if (!st || !el || st.pointerId !== e.pointerId) return;
    const rect = el.getBoundingClientRect();
    // Dragging image right reveals the left edge -> inverse focal delta feels like moving paper under frame
    const dx = (e.clientX - st.startX) / Math.max(1, rect.width);
    const dy = (e.clientY - st.startY) / Math.max(1, rect.height);
    const nextX = Math.max(0, Math.min(1, st.startFocalX - dx * 1.4));
    const nextY = Math.max(0, Math.min(1, st.startFocalY - dy * 1.4));
    setLocalFocal({ x: nextX, y: nextY });
  };

  const handlePointerUp = async (e: PointerEvent<HTMLDivElement>) => {
    const st = dragStateRef.current;
    if (!st || st.pointerId !== e.pointerId || !activeItem) return;
    dragStateRef.current = null;
    const finalFocal = localFocal;
    setLocalFocal(null);
    if (finalFocal) {
      await handlePatchItem(activeItem.id, {
        focalX: Number(finalFocal.x.toFixed(3)),
        focalY: Number(finalFocal.y.toFixed(3)),
      });
    }
  };

  // Direct Native Windows 4x6 Print
  const handleDirectPrint = async () => {
    if (tray.length === 0 || printing) return;
    setPrinting(true);
    try {
      const sheetPaths = await api.prepareDirectPrintSheets(autoRotateForTray);
      const urls = sheetPaths.map((p) => convertFileSrc(p));
      setPrintSheetUrls(urls);

      // Preload & decode every rendered 300 DPI sheet before invoking native Windows Print
      await Promise.all(
        urls.map(
          (src) =>
            new Promise<void>((resolve) => {
              const img = new Image();
              img.onload = () => resolve();
              img.onerror = () => resolve();
              img.src = src;
            })
        )
      );
      await new Promise((r) => setTimeout(r, 120));
      window.print();
    } catch (e) {
      onNotify(String(e));
    } finally {
      setPrinting(false);
    }
  };

  const handlePickExportDir = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Select Export Folder for 4×6 Print Batch",
    });
    if (typeof selected === "string") {
      setExportDir(selected);
    }
  };

  const handleExportBatch = async () => {
    if (tray.length === 0 || exporting) return;
    let targetDir = exportDir.trim();
    if (!targetDir) {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Choose Folder to Save 4×6 Print PDF & JPEGs",
      });
      if (typeof selected !== "string") return;
      targetDir = selected;
      setExportDir(selected);
    }

    setExporting(true);
    try {
      const res = await api.exportPrintBatch({
        outputDir: targetDir,
        batchName: batchName.trim() || "4x6_Print_Batch",
        exportPdf,
        exportJpegs,
        duplicateJpegCopies,
        autoRotateForTray,
      });
      setLastExport(res);
      onNotify(
        `Exported ${res.totalPages} borderless 4×6 page${res.totalPages === 1 ? "" : "s"} @ 300 DPI`
      );
    } catch (e) {
      onNotify(String(e));
    } finally {
      setExporting(false);
    }
  };

  useEffect(() => {
    const el = stageBoxRef.current;
    if (!el) return;
    const measure = () => {
      const rect = el.getBoundingClientRect();
      if (rect.width > 40 && rect.height > 40) {
        setStageSize({ w: rect.width, h: rect.height });
      }
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [activeId, tray.length]);

  const activeDims = activeItem ? getOrientedDims(activeItem) : null;
  const activeIsLandscape = activeDims ? activeDims.w >= activeDims.h : true;
  const activeAspect = activeDims && activeDims.h > 0 ? activeDims.w / activeDims.h : 1.5;
  const targetAspect = activeIsLandscape ? 1.5 : 2 / 3;
  const hasCropSlack = Math.abs(activeAspect - targetAspect) > 0.03;
  const focalX = localFocal ? localFocal.x : activeItem?.focalX ?? 0.5;
  const focalY = localFocal ? localFocal.y : activeItem?.focalY ?? 0.5;

  // Compute exact 6:4 or 4:6 frame dimensions that always fit inside the stage without CSS distortion
  const exactFrameDims = useMemo(() => {
    const availW = Math.max(160, stageSize.w - 48);
    const availH = Math.max(160, stageSize.h - 72);
    let w = availW;
    let h = w / targetAspect;
    if (h > availH) {
      h = availH;
      w = h * targetAspect;
    }
    return { w: Math.floor(w), h: Math.floor(h) };
  }, [stageSize.w, stageSize.h, targetAspect]);

  const remainingInCassette = cassetteSize - totalSheets;
  const cassettePct = Math.min(100, Math.round((totalSheets / Math.max(1, cassetteSize)) * 100));
  const duplicateCount = tray.filter((t) => t.nearDuplicateNames.length > 0).length;
  const lowDpiCount = tray.filter((t) => t.effectiveDpi > 0 && t.effectiveDpi < 200).length;

  return (
    <>
      <main className="flex flex-1 overflow-hidden bg-obsidian">
        {/* 1 · Left Rail: Source Photo Folder Browser */}
        <aside className="flex w-72 shrink-0 flex-col border-r border-bone/12 bg-surface">
          <div className="border-b border-bone/10 p-4 space-y-2.5">
            <div className="flex items-center justify-between">
              <div>
                <span className="block font-mono text-[10px] text-ash">04 · Photo Source</span>
                <h2 className="font-display text-xl leading-none text-bone">Edited Photos</h2>
              </div>
              {folderPhotos.length > 0 && (
                <button
                  type="button"
                  onClick={handleAddAllFromFolder}
                  className="rounded-[3px] border border-bone/16 bg-raised px-2 py-1 text-[11px] text-bone hover:border-bone/35 transition-colors"
                >
                  Add All
                </button>
              )}
            </div>

            <button
              type="button"
              disabled={scanningFolder}
              onClick={handleOpenPhotoFolder}
              className="flex w-full items-center justify-center gap-1.5 rounded-[3px] border border-bone/16 bg-obsidian px-3 py-1.5 text-xs text-bone hover:border-bone/35 disabled:opacity-50 transition-colors"
            >
              {scanningFolder ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin text-stone" />
              ) : (
                <FolderPlus className="h-3.5 w-3.5 text-stone" />
              )}
              {scanningFolder
                ? "Scanning Photos..."
                : sourceFolder
                  ? "Change Photo Folder"
                  : "Open Photo Folder"}
            </button>

            {sourceFolder && (
              <p className="truncate font-mono text-[10px] text-ash" title={sourceFolder}>
                {sourceFolder}
              </p>
            )}
          </div>

          <div className="flex-1 overflow-y-auto p-3">
            {folderPhotos.length === 0 ? (
              <div className="flex h-full flex-col items-center justify-center gap-2 px-4 text-center">
                <ImageIcon className="h-6 w-6 text-ash/60" />
                <p className="text-xs text-stone">Open a folder of exported JPEGs or PNGs</p>
                <p className="text-[11px] text-ash leading-relaxed">
                  Click any photo to add it to your 4×6 tray, or send photos directly from Stage
                  &amp; Library.
                </p>
              </div>
            ) : (
              <div className="grid grid-cols-2 gap-2">
                {folderPhotos.map((photo) => {
                  const inTray = trayPathSet.has(photo.filePath);
                  const src = convertFileSrc(photo.filePath);
                  return (
                    <button
                      key={photo.filePath}
                      type="button"
                      onClick={() => handleToggleFolderPhoto(photo)}
                      className={`group relative overflow-hidden rounded-[3px] border text-left transition-colors ${
                        inTray
                          ? "border-crimson bg-raised"
                          : "border-bone/12 bg-obsidian hover:border-bone/30"
                      }`}
                    >
                      <div className="relative aspect-[3/2] w-full overflow-hidden bg-[#0b0b0c]">
                        <img
                          src={src}
                          alt={photo.filename}
                          loading="lazy"
                          className="h-full w-full object-cover"
                        />
                        <span
                          className={`absolute right-1.5 top-1.5 flex h-5 w-5 items-center justify-center rounded-full border text-[10px] transition-colors ${
                            inTray
                              ? "border-crimson bg-crimson text-white"
                              : "border-white/30 bg-black/65 text-white opacity-80 group-hover:opacity-100"
                          }`}
                        >
                          {inTray ? <Check className="h-3 w-3" /> : <Plus className="h-3 w-3" />}
                        </span>
                      </div>
                      <div className="px-1.5 py-1 space-y-0.5">
                        <p className="truncate text-[10px] font-medium text-bone">
                          {photo.filename}
                        </p>
                        <div className="flex items-center justify-between font-mono text-[9px] text-ash tabular">
                          <span>
                            {photo.width}×{photo.height}
                          </span>
                          <span className={photo.effectiveDpi < 200 ? "text-crimson" : ""}>
                            {photo.effectiveDpi} DPI
                          </span>
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </aside>

        {/* 2 · Center Stage: Interactive 4×6 Borderless Framing Canvas */}
        <section className="flex flex-1 flex-col overflow-hidden">
          {!activeItem ? (
            <div className="flex flex-1 flex-col items-center justify-center gap-6 p-8 text-center">
              <div className="space-y-2 max-w-md">
                <span className="font-mono text-[10px] text-ash">
                  04 · Home 4×6 Borderless Print Desk
                </span>
                <h1 className="font-display text-3xl text-bone">Stage 4×6 prints with precision</h1>
                <p className="text-xs text-stone leading-relaxed">
                  Preview exact full-bleed 4×6 framing with a ~3% printer edge-crop safe zone,
                  recenter non-3:2 crops by dragging, set copy counts against your paper cassette,
                  and print directly or export a 300 DPI multi-page PDF.
                </p>
              </div>
              <button
                type="button"
                onClick={handleOpenPhotoFolder}
                className="flex items-center gap-2 rounded-[3px] bg-bone px-4 py-2 text-xs font-medium text-obsidian hover:opacity-90 transition-opacity"
              >
                <FolderPlus className="h-3.5 w-3.5" />
                Open Edited Photos Folder
              </button>
            </div>
          ) : (
            <>
              {/* Framing Toolbar */}
              <div className="flex flex-wrap items-center justify-between gap-2 border-b border-bone/10 bg-surface px-5 py-2.5 text-xs">
                <div className="flex items-center gap-2 min-w-0">
                  <span className="truncate font-medium text-bone">{activeItem.filename}</span>
                  <span className="rounded-[2px] border border-bone/12 bg-obsidian px-1.5 py-0.5 font-mono text-[10px] text-stone tabular">
                    {activeIsLandscape ? "6×4 in Landscape" : "4×6 in Portrait"}
                  </span>
                  <span
                    className={`rounded-[2px] border px-1.5 py-0.5 font-mono text-[10px] tabular ${
                      dpiTone(activeItem.effectiveDpi).cls
                    }`}
                  >
                    {dpiTone(activeItem.effectiveDpi).label}
                  </span>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setShowSafeZone((v) => !v)}
                    className={`flex items-center gap-1 rounded-[3px] border px-2 py-1 text-[11px] transition-colors ${
                      showSafeZone
                        ? "border-crimson/50 bg-crimson/10 text-bone"
                        : "border-bone/12 text-stone hover:text-bone"
                    }`}
                    title="Show ~3% printer edge-crop bleed margin (Canon Selphy / borderless inkjet)"
                  >
                    <Scan className="h-3 w-3" />
                    Safe Zone (~3%)
                  </button>

                  <div className="flex items-center rounded-[3px] border border-bone/12 bg-obsidian p-0.5">
                    {(
                      [
                        ["fill", "Full-Bleed"],
                        ["fit", "Fit White"],
                      ] as const
                    ).map(([m, label]) => (
                      <button
                        key={m}
                        type="button"
                        onClick={() => handlePatchItem(activeItem.id, { fitMode: m })}
                        className={`rounded-[2px] px-2 py-0.5 text-[10px] transition-colors ${
                          activeItem.fitMode === m
                            ? "bg-bone text-obsidian font-medium"
                            : "text-stone hover:text-bone"
                        }`}
                      >
                        {label}
                      </button>
                    ))}
                  </div>

                  <button
                    type="button"
                    onClick={() =>
                      handlePatchItem(activeItem.id, {
                        rotationDeg: (activeItem.rotationDeg + 90) % 360,
                      })
                    }
                    className="flex items-center gap-1 rounded-[3px] border border-bone/12 px-2 py-1 text-[11px] text-stone hover:border-bone/28 hover:text-bone transition-colors"
                    title="Rotate 90° clockwise"
                  >
                    <RotateCw className="h-3 w-3" />
                    Rotate
                  </button>

                  {(activeItem.focalX !== 0.5 || activeItem.focalY !== 0.5) && (
                    <button
                      type="button"
                      onClick={() =>
                        handlePatchItem(activeItem.id, { focalX: 0.5, focalY: 0.5 })
                      }
                      className="flex items-center gap-1 rounded-[3px] border border-bone/12 px-2 py-1 text-[11px] text-stone hover:text-bone transition-colors"
                    >
                      <Maximize2 className="h-3 w-3" />
                      Center
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={() => onReveal(activeItem.filePath)}
                    className="rounded-[3px] border border-bone/12 p-1 text-stone hover:border-bone/28 hover:text-bone transition-colors"
                    title="Reveal original photo in Explorer"
                  >
                    <FolderOpen className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>

              {/* Quiet Near-Duplicate Pre-Flight Banner */}
              {activeItem.nearDuplicateNames.length > 0 && (
                <div className="flex items-center gap-2 border-b border-amber-900/40 bg-amber-950/20 px-5 py-1.5 text-[11px] text-amber-300">
                  <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                  <span>
                    Burst near-duplicate in tray: looks very similar to{" "}
                    <strong className="font-mono">
                      {activeItem.nearDuplicateNames.join(", ")}
                    </strong>
                    . Verify you want both printed.
                  </span>
                </div>
              )}

              {/* 4×6 Interactive Framing Stage */}
              <div
                ref={stageBoxRef}
                className="relative flex flex-1 flex-col items-center justify-center overflow-hidden p-6 bg-obsidian"
              >
                <div
                  ref={canvasRef}
                  onPointerDown={handlePointerDown}
                  onPointerMove={handlePointerMove}
                  onPointerUp={handlePointerUp}
                  onPointerCancel={handlePointerUp}
                  className={`relative shrink-0 overflow-hidden rounded-[2px] shadow-2xl ring-1 ring-bone/20 select-none ${
                    activeItem.fitMode === "fit" ? "bg-white" : "bg-[#0b0b0c]"
                  } ${
                    activeItem.fitMode === "fill" && hasCropSlack
                      ? "cursor-grab active:cursor-grabbing"
                      : "cursor-default"
                  }`}
                  style={{
                    width: `${exactFrameDims.w}px`,
                    height: `${exactFrameDims.h}px`,
                  }}
                >
                  <img
                    src={convertFileSrc(activeItem.filePath)}
                    alt={activeItem.filename}
                    draggable={false}
                    className={`h-full w-full pointer-events-none ${
                      activeItem.fitMode === "fit" ? "object-contain" : "object-cover"
                    }`}
                    style={{
                      objectPosition: `${(focalX * 100).toFixed(1)}% ${(focalY * 100).toFixed(1)}%`,
                      transform:
                        activeItem.rotationDeg !== 0
                          ? `rotate(${activeItem.rotationDeg}deg)`
                          : undefined,
                    }}
                  />

                  {/* ~3% Borderless Printer Overscan Safe-Zone Guide */}
                  {showSafeZone && (
                    <div className="pointer-events-none absolute inset-[3%] border border-dashed border-white/75 shadow-[0_0_0_1px_rgba(0,0,0,0.45)]">
                      <span className="absolute left-1.5 top-1 rounded-[2px] bg-black/65 px-1.5 py-0.5 font-mono text-[9px] text-white/90">
                        ~3% print safe zone
                      </span>
                    </div>
                  )}
                </div>

                {/* Below-Canvas Framing Helper Readout */}
                <div className="mt-4 flex flex-wrap items-center justify-center gap-4 font-mono text-[11px] text-ash tabular">
                  {activeDims && (
                    <span>
                      Source: {activeDims.w}×{activeDims.h}px
                    </span>
                  )}
                  <span>Output: {activeIsLandscape ? "1800×1200" : "1200×1800"} @ 300 DPI</span>
                  {activeItem.fitMode === "fill" && hasCropSlack ? (
                    <span className="flex items-center gap-1 text-bone">
                      <Move className="h-3 w-3 text-crimson" />
                      Drag photo to shift 4×6 crop ({Math.round(focalX * 100)}%,{" "}
                      {Math.round(focalY * 100)}%)
                    </span>
                  ) : (
                    <span className="flex items-center gap-1 text-stone">
                      <Crop className="h-3 w-3" />
                      Exact 3:2 aspect match (zero crop loss)
                    </span>
                  )}
                </div>
              </div>
            </>
          )}
        </section>

        {/* 3 · Right Rail: Cassette Sheet Counter, Tray List & Print/Export Actions */}
        <aside className="flex w-84 shrink-0 flex-col border-l border-bone/12 bg-surface">
          {/* Cassette Sheet Counter */}
          <div className="border-b border-bone/10 p-4 space-y-3">
            <div className="flex items-center justify-between">
              <div>
                <span className="block font-mono text-[10px] text-ash">4×6 Print Queue</span>
                <h3 className="font-display text-xl leading-none text-bone">
                  {totalSheets} / {cassetteSize} sheets
                </h3>
              </div>
              {tray.length > 0 && (
                <button
                  type="button"
                  onClick={handleClearTray}
                  className="rounded-[3px] px-2 py-1 text-[11px] text-ash hover:bg-raised hover:text-crimson transition-colors"
                >
                  Clear All
                </button>
              )}
            </div>

            {/* Cassette Fill Bar */}
            <div className="space-y-1">
              <div className="h-1.5 w-full overflow-hidden rounded-full bg-obsidian border border-bone/10">
                <div
                  className={`h-full transition-all duration-200 ${
                    remainingInCassette < 0 ? "bg-crimson" : "bg-bone"
                  }`}
                  style={{ width: `${cassettePct}%` }}
                />
              </div>
              <div className="flex items-center justify-between font-mono text-[10px] tabular">
                <span className={remainingInCassette < 0 ? "text-crimson" : "text-stone"}>
                  {remainingInCassette > 0
                    ? `${remainingInCassette} slot${remainingInCassette === 1 ? "" : "s"} left in pack`
                    : remainingInCassette === 0
                      ? "Cassette full — ready to print"
                      : `${Math.abs(remainingInCassette)} sheet${Math.abs(remainingInCassette) === 1 ? "" : "s"} over 1 pack`}
                </span>
                <span className="text-ash">{tray.length} unique</span>
              </div>
            </div>

            {/* Cassette Pack Presets */}
            <div className="flex items-center gap-1">
              {CASSETTE_PRESETS.map((p) => (
                <button
                  key={p.sheets}
                  type="button"
                  onClick={() => updateCassette(p.sheets)}
                  className={`flex-1 rounded-[2px] border py-1 font-mono text-[10px] transition-colors ${
                    cassetteSize === p.sheets
                      ? "border-bone bg-bone text-obsidian font-medium"
                      : "border-bone/12 bg-obsidian text-stone hover:text-bone"
                  }`}
                >
                  {p.label}
                </button>
              ))}
              <input
                type="number"
                min={1}
                max={500}
                value={cassetteSize}
                onChange={(e) => updateCassette(Number(e.target.value))}
                title="Custom paper pack size"
                className="w-12 rounded-[2px] border border-bone/12 bg-obsidian px-1.5 py-1 text-center font-mono text-[10px] text-bone focus:border-bone/45 focus:outline-none tabular"
              />
            </div>

            {(duplicateCount > 0 || lowDpiCount > 0) && (
              <div className="flex flex-wrap gap-1.5 pt-0.5 font-mono text-[10px]">
                {duplicateCount > 0 && (
                  <span className="rounded-[2px] border border-amber-900/50 bg-amber-950/25 px-1.5 py-0.5 text-amber-400">
                    {duplicateCount} near-duplicate{duplicateCount === 1 ? "" : "s"}
                  </span>
                )}
                {lowDpiCount > 0 && (
                  <span className="rounded-[2px] border border-crimson/50 bg-crimson/15 px-1.5 py-0.5 text-crimson">
                    {lowDpiCount} under 200 DPI
                  </span>
                )}
              </div>
            )}
          </div>

          {/* Staged Tray Items */}
          <div className="flex-1 overflow-y-auto p-3 space-y-1.5">
            {tray.length === 0 ? (
              <div className="flex h-full items-center justify-center px-4 text-center text-xs text-ash">
                Add photos from the left browser or Stage/Library to stage your 4×6 batch.
              </div>
            ) : (
              tray.map((item, idx) => {
                const isActive = activeItem?.id === item.id;
                return (
                  <div
                    key={item.id}
                    onClick={() => setActiveId(item.id)}
                    className={`flex items-center gap-2.5 rounded-[3px] border p-2 cursor-pointer transition-colors ${
                      isActive
                        ? "border-bone/50 bg-raised"
                        : "border-bone/10 bg-obsidian/60 hover:border-bone/25"
                    }`}
                  >
                    <div className="h-11 w-14 shrink-0 overflow-hidden rounded-[2px] bg-[#0b0b0c] border border-bone/10">
                      <img
                        src={convertFileSrc(item.filePath)}
                        alt={item.filename}
                        className="h-full w-full object-cover"
                        style={{
                          objectPosition: `${item.focalX * 100}% ${item.focalY * 100}%`,
                        }}
                      />
                    </div>

                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex items-center gap-1">
                        <span className="truncate text-[11px] font-medium text-bone">
                          {item.filename}
                        </span>
                        {item.nearDuplicateNames.length > 0 && (
                          <AlertTriangle
                            className="h-3 w-3 shrink-0 text-amber-400"
                            aria-label="Near-duplicate photo in tray"
                          />
                        )}
                      </div>
                      <div className="flex items-center gap-1.5 whitespace-nowrap font-mono text-[10px] text-ash tabular">
                        <span className={item.effectiveDpi < 200 ? "text-crimson" : ""}>
                          {item.effectiveDpi} DPI
                        </span>
                        <span>· {item.fitMode === "fit" ? "Fit" : "Fill"}</span>
                      </div>
                    </div>

                    {/* Copy Counter Stepper */}
                    <div
                      className="flex items-center gap-0.5 shrink-0"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        type="button"
                        disabled={item.copies <= 1}
                        onClick={() => handlePatchItem(item.id, { copies: item.copies - 1 })}
                        className="rounded-[2px] border border-bone/12 p-1 text-stone hover:text-bone disabled:opacity-30"
                        title="Decrease copies"
                      >
                        <Minus className="h-2.5 w-2.5" />
                      </button>
                      <span className="w-6 text-center font-mono text-[11px] text-bone tabular">
                        {item.copies}×
                      </span>
                      <button
                        type="button"
                        disabled={item.copies >= 99}
                        onClick={() => handlePatchItem(item.id, { copies: item.copies + 1 })}
                        className="rounded-[2px] border border-bone/12 p-1 text-stone hover:text-bone disabled:opacity-30"
                        title="Increase copies"
                      >
                        <Plus className="h-2.5 w-2.5" />
                      </button>
                    </div>

                    {/* Reorder & Remove */}
                    <div
                      className="flex flex-col gap-0.5 shrink-0"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <div className="flex items-center gap-0.5">
                        <button
                          type="button"
                          disabled={idx === 0}
                          onClick={() => handleMoveOrder(idx, -1)}
                          className="rounded p-0.5 text-ash hover:text-bone disabled:opacity-25"
                          title="Move up"
                        >
                          <ArrowUp className="h-2.5 w-2.5" />
                        </button>
                        <button
                          type="button"
                          disabled={idx === tray.length - 1}
                          onClick={() => handleMoveOrder(idx, 1)}
                          className="rounded p-0.5 text-ash hover:text-bone disabled:opacity-25"
                          title="Move down"
                        >
                          <ArrowDown className="h-2.5 w-2.5" />
                        </button>
                        <button
                          type="button"
                          onClick={() => handleRemove(item.id)}
                          className="rounded p-0.5 text-ash hover:text-crimson"
                          title="Remove from print tray"
                        >
                          <Trash2 className="h-3 w-3" />
                        </button>
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>

          {/* Print & Paper Setup Footer */}
          <div className="border-t border-bone/12 bg-obsidian p-4 space-y-2.5 text-xs">
            {/* Instant Printer & Paper Type Control (Always Visible — Zero Dialog Hunting) */}
            {printers.length > 0 && (
              <div className="rounded-[3px] border border-bone/14 bg-surface p-2.5 space-y-2">
                <div className="flex items-center justify-between gap-1.5">
                  <span className="font-mono text-[10px] text-ash">Printer &amp; Paper Type</span>
                  <button
                    type="button"
                    onClick={() => {
                      loadPrinters();
                      if (selectedPrinterName) {
                        loadCapabilities(selectedPrinterName, true);
                      }
                    }}
                    disabled={loadingPrinters || loadingCapabilities}
                    className="flex items-center gap-1 rounded px-1 py-0.5 font-mono text-[10px] text-ash hover:text-bone disabled:opacity-40"
                    title="Re-query printer driver for paper types and sizes"
                  >
                    <RefreshCw
                      className={`h-2.5 w-2.5 ${
                        loadingPrinters || loadingCapabilities ? "animate-spin" : ""
                      }`}
                    />
                    Refresh
                  </button>
                </div>

                {/* Printer Dropdown */}
                <select
                  value={selectedPrinterName}
                  onChange={(e) => selectPrinter(e.target.value)}
                  aria-label="Target Windows Printer"
                  className="w-full rounded-[3px] border border-bone/14 bg-obsidian px-2 py-1.5 text-[11px] font-medium text-bone focus:border-bone/40 focus:outline-none"
                >
                  {printers.map((p) => (
                    <option key={p.name} value={p.name}>
                      {p.name}
                      {p.isDefault ? " (Default)" : ""}
                    </option>
                  ))}
                </select>

                {/* Paper Type Selector — Front & Center */}
                {loadingCapabilities && !capabilities ? (
                  <div className="flex items-center gap-1.5 rounded-[2px] border border-bone/10 bg-obsidian px-2 py-1.5 text-[10px] text-stone">
                    <Loader2 className="h-3 w-3 animate-spin text-ash shrink-0" />
                    <span>Reading paper types from printer driver…</span>
                  </div>
                ) : capabilities && capabilities.mediaTypes.length > 0 ? (
                  <>
                    <div className="space-y-1">
                      <div className="flex items-center justify-between">
                        <label
                          htmlFor="qs-paper-type"
                          className="font-mono text-[10px] text-stone"
                        >
                          Paper Type
                        </label>
                        {capabilities.defaultGlossyMedia &&
                          selectedMediaType !== capabilities.defaultGlossyMedia && (
                            <button
                              type="button"
                              onClick={() => setSelectedMediaType(capabilities.defaultGlossyMedia)}
                              className="font-mono text-[9px] text-crimson hover:underline"
                            >
                              Set Glossy
                            </button>
                          )}
                      </div>
                      <select
                        id="qs-paper-type"
                        value={selectedMediaType}
                        onChange={(e) => setSelectedMediaType(e.target.value)}
                        className="w-full rounded-[3px] border border-bone/22 bg-obsidian px-2 py-1.5 text-[11px] font-medium text-bone focus:border-crimson focus:outline-none"
                      >
                        {capabilities.mediaTypes.map((m) => (
                          <option key={m.name} value={m.name}>
                            {m.displayName}
                          </option>
                        ))}
                      </select>
                    </div>

                    {/* Paper Size & Quality compact row */}
                    <div className="grid grid-cols-2 gap-1.5">
                      {capabilities.paperSizes.length > 0 && (
                        <div className="space-y-0.5">
                          <label
                            htmlFor="qs-paper-size"
                            className="block font-mono text-[9px] text-ash"
                          >
                            Paper Size
                          </label>
                          <select
                            id="qs-paper-size"
                            value={selectedPaperSize}
                            onChange={(e) => setSelectedPaperSize(e.target.value)}
                            className="w-full rounded-[3px] border border-bone/14 bg-obsidian px-1.5 py-1 text-[10px] text-bone focus:border-bone/40 focus:outline-none"
                          >
                            {capabilities.paperSizes.map((s) => (
                              <option key={s.name} value={s.name}>
                                {s.displayName}
                              </option>
                            ))}
                          </select>
                        </div>
                      )}

                      {capabilities.qualityOptions.length > 0 && (
                        <div className="space-y-0.5">
                          <label
                            htmlFor="qs-print-quality"
                            className="block font-mono text-[9px] text-ash"
                          >
                            Quality
                          </label>
                          <select
                            id="qs-print-quality"
                            value={selectedQuality}
                            onChange={(e) => setSelectedQuality(e.target.value)}
                            className="w-full rounded-[3px] border border-bone/14 bg-obsidian px-1.5 py-1 text-[10px] text-bone focus:border-bone/40 focus:outline-none"
                          >
                            {capabilities.qualityOptions.map((q) => (
                              <option key={q.name} value={q.name}>
                                {q.displayName}
                              </option>
                            ))}
                          </select>
                        </div>
                      )}
                    </div>

                    {/* Borderless & Auto-Rotate compact toggles */}
                    <div className="flex items-center justify-between gap-2 pt-0.5 text-[10px] text-stone">
                      {capabilities.borderlessOptions.length > 0 ? (
                        <label className="flex items-center gap-1.5 cursor-pointer">
                          <input
                            type="checkbox"
                            checked={
                              selectedBorderless.toLowerCase().includes("borderless") &&
                              !selectedBorderless.toLowerCase().includes("none")
                            }
                            onChange={(e) => {
                              const onOpt = capabilities.borderlessOptions.find(
                                (b) =>
                                  b.name.toLowerCase().includes("borderless") ||
                                  b.displayName.toLowerCase() === "on"
                              );
                              const offOpt = capabilities.borderlessOptions.find(
                                (b) =>
                                  b.name.toLowerCase().includes("none") ||
                                  b.displayName.toLowerCase() === "off"
                              );
                              setSelectedBorderless(
                                e.target.checked
                                  ? onOpt?.name ?? selectedBorderless
                                  : offOpt?.name ?? ""
                              );
                            }}
                            className="accent-crimson"
                          />
                          <span>Borderless</span>
                        </label>
                      ) : (
                        <span />
                      )}

                      <label className="flex items-center gap-1.5 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={autoRotateForTray}
                          onChange={(e) => setAutoRotateForTray(e.target.checked)}
                          className="accent-crimson"
                        />
                        <span>Auto-rotate 4×6</span>
                      </label>
                    </div>

                    {/* Live Driver Verification Badge */}
                    {verifyingOptions ? (
                      <div className="flex items-center gap-1.5 rounded-[2px] border border-bone/10 bg-obsidian px-2 py-1 font-mono text-[10px] text-ash">
                        <Loader2 className="h-3 w-3 animate-spin shrink-0" />
                        <span>Verifying paper type with driver…</span>
                      </div>
                    ) : verifiedSettings ? (
                      verifiedSettings.glossyConfirmed ? (
                        <div
                          className="flex items-start gap-1.5 rounded-[2px] border border-emerald-900/55 bg-emerald-950/25 px-2 py-1 text-[10px] text-emerald-400"
                          title={verifiedSettings.summary}
                        >
                          <CheckCircle2 className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                          <div className="min-w-0 leading-snug">
                            <span className="font-medium">Driver Verified</span>
                            <span className="block truncate font-mono text-[9px] opacity-90">
                              {verifiedSettings.summary}
                            </span>
                          </div>
                        </div>
                      ) : (
                        <div className="flex items-start gap-1.5 rounded-[2px] border border-amber-900/55 bg-amber-950/25 px-2 py-1 text-[10px] text-amber-300">
                          <AlertTriangle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
                          <div className="min-w-0 leading-snug">
                            <span className="font-medium">
                              {verifiedSettings.confirmedMediaType || "Non-glossy paper"} active
                            </span>
                            <span className="block truncate font-mono text-[9px] opacity-90">
                              {verifiedSettings.summary}
                            </span>
                          </div>
                        </div>
                      )
                    ) : null}
                  </>
                ) : (
                  <div className="space-y-1.5">
                    {capabilitiesError && (
                      <p className="text-[10px] text-ash leading-snug">
                        This printer does not expose PrintTicket media options. Use Driver Dialog
                        or Print Preview below.
                      </p>
                    )}
                    <label className="flex items-center justify-between gap-2 cursor-pointer text-[10px] text-stone">
                      <span>Auto-rotate landscape for 4×6 tray</span>
                      <input
                        type="checkbox"
                        checked={autoRotateForTray}
                        onChange={(e) => setAutoRotateForTray(e.target.checked)}
                        className="accent-crimson"
                      />
                    </label>
                  </div>
                )}
              </div>
            )}

            {/* Primary CTA: Spools straight to the selected printer with driver-verified Glossy + 4x6 PrintTicket */}
            {printers.length > 0 && activeJobOptions ? (
              <button
                type="button"
                disabled={tray.length === 0 || !selectedPrinterName || spoolingNative}
                onClick={handleNativeSpoolPrint}
                className="flex w-full items-center justify-center gap-2 rounded-[3px] bg-bone py-2 px-3 text-xs font-medium text-obsidian hover:opacity-90 disabled:opacity-40 transition-opacity"
                title={`Print directly to ${selectedPrinterName} using ${selectedMediaLabel || "Glossy"} via Windows PrintTicket`}
              >
                {spoolingNative ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
                ) : (
                  <Printer className="h-3.5 w-3.5 shrink-0" />
                )}
                <span className="truncate">
                  {spoolingNative
                    ? "Spooling 300 DPI Pages..."
                    : `Print ${totalSheets} ${totalSheets === 1 ? "sheet" : "sheets"} · ${
                        selectedMediaLabel || "Glossy 4×6"
                      }`}
                </span>
              </button>
            ) : (
              <button
                type="button"
                disabled={tray.length === 0 || printing}
                onClick={handleDirectPrint}
                className="flex w-full items-center justify-center gap-2 rounded-[3px] bg-bone py-2 text-xs font-medium text-obsidian hover:opacity-90 disabled:opacity-40 transition-opacity"
              >
                {printing ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <Printer className="h-3.5 w-3.5" />
                )}
                {printing
                  ? "Preparing 300 DPI Sheets..."
                  : `Print Preview (${totalSheets} sheet${totalSheets === 1 ? "" : "s"})`}
              </button>
            )}

            {/* Clean Secondary Controls Row */}
            <div className="grid grid-cols-3 gap-1.5">
              <button
                type="button"
                disabled={tray.length === 0 || printing}
                onClick={handleDirectPrint}
                className="flex items-center justify-center gap-1 rounded-[3px] border border-bone/16 bg-surface py-1.5 px-1.5 text-[10px] text-bone hover:border-bone/35 disabled:opacity-40 transition-colors"
                title="Open visual Print Preview dialog"
              >
                {printing ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <Printer className="h-3 w-3 text-stone" />
                )}
                Preview
              </button>

              <button
                type="button"
                disabled={!selectedPrinterName || configuringPreset}
                onClick={handleConfigurePreset}
                className="flex items-center justify-center gap-1 rounded-[3px] border border-bone/16 bg-surface py-1.5 px-1.5 text-[10px] text-bone hover:border-bone/35 disabled:opacity-40 transition-colors"
                title="Open full Windows printer driver dialog pre-seeded with Glossy 4×6"
              >
                {configuringPreset ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <SlidersHorizontal className="h-3 w-3 text-stone" />
                )}
                Driver
              </button>

              <button
                type="button"
                disabled={tray.length === 0}
                onClick={() => setShowExportPanel((v) => !v)}
                className={`flex items-center justify-center gap-1 rounded-[3px] border py-1.5 px-1.5 text-[10px] transition-colors disabled:opacity-40 ${
                  showExportPanel
                    ? "border-bone/45 bg-raised text-bone"
                    : "border-bone/16 bg-surface text-bone hover:border-bone/35"
                }`}
                title="Export 4×6 300 DPI multi-page PDF & cropped JPEGs"
              >
                <Download className="h-3 w-3 text-stone" />
                PDF/JPG
              </button>
            </div>

            {showExportPanel && (
              <div className="rounded-[3px] border border-bone/14 bg-surface p-3 space-y-2.5 text-[11px]">
                <div className="flex items-center justify-between">
                  <span className="font-medium text-bone">Export Settings</span>
                  <button
                    type="button"
                    onClick={() => setShowExportPanel(false)}
                    className="text-ash hover:text-bone"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>

                <div className="space-y-1">
                  <label className="block text-[10px] text-ash">Batch Name</label>
                  <input
                    type="text"
                    value={batchName}
                    onChange={(e) => setBatchName(e.target.value)}
                    className="w-full rounded-[3px] border border-bone/14 bg-obsidian px-2 py-1 font-mono text-[11px] text-bone focus:border-bone/40 focus:outline-none"
                  />
                </div>

                <div className="space-y-1">
                  <label className="block text-[10px] text-ash">Output Folder</label>
                  <div className="flex gap-1">
                    <input
                      type="text"
                      value={exportDir}
                      onChange={(e) => setExportDir(e.target.value)}
                      placeholder="Choose destination folder..."
                      className="min-w-0 flex-1 rounded-[3px] border border-bone/14 bg-obsidian px-2 py-1 font-mono text-[10px] text-bone focus:border-bone/40 focus:outline-none"
                    />
                    <button
                      type="button"
                      onClick={handlePickExportDir}
                      className="shrink-0 rounded-[3px] border border-bone/14 bg-raised px-2 py-1 text-[10px] text-bone hover:border-bone/30"
                    >
                      Browse
                    </button>
                  </div>
                </div>

                <div className="space-y-1.5 text-stone">
                  <label className="flex items-center justify-between cursor-pointer">
                    <span>Multi-Page 4×6 300 DPI PDF</span>
                    <input
                      type="checkbox"
                      checked={exportPdf}
                      onChange={(e) => setExportPdf(e.target.checked)}
                      className="accent-crimson"
                    />
                  </label>
                  <label className="flex items-center justify-between cursor-pointer">
                    <span>Cropped 300 DPI JPEGs Folder</span>
                    <input
                      type="checkbox"
                      checked={exportJpegs}
                      onChange={(e) => setExportJpegs(e.target.checked)}
                      className="accent-crimson"
                    />
                  </label>
                  {exportJpegs && (
                    <label className="flex items-center justify-between cursor-pointer pl-2 text-[10px] text-ash">
                      <span>Duplicate JPEG files for copies &gt; 1 (SD/Wi-Fi)</span>
                      <input
                        type="checkbox"
                        checked={duplicateJpegCopies}
                        onChange={(e) => setDuplicateJpegCopies(e.target.checked)}
                        className="accent-crimson"
                      />
                    </label>
                  )}
                </div>

                <button
                  type="button"
                  disabled={exporting || (!exportPdf && !exportJpegs)}
                  onClick={handleExportBatch}
                  className="flex w-full items-center justify-center gap-1.5 rounded-[3px] bg-bone py-1.5 text-xs font-medium text-obsidian hover:opacity-90 disabled:opacity-40"
                >
                  {exporting ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Download className="h-3.5 w-3.5" />
                  )}
                  {exporting ? "Exporting..." : "Run Export"}
                </button>

                {lastExport && (
                  <div className="rounded-[2px] border border-emerald-900/50 bg-emerald-950/20 p-2 space-y-1.5 text-[10px] text-emerald-400">
                    <div>
                      Exported {lastExport.totalPages} pages ({lastExport.uniquePhotos} photos).
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {lastExport.pdfPath && (
                        <button
                          type="button"
                          onClick={() => onReveal(lastExport.pdfPath!)}
                          className="rounded-[2px] border border-emerald-900/60 bg-obsidian px-2 py-0.5 text-bone hover:border-bone/40"
                        >
                          Reveal PDF
                        </button>
                      )}
                      {lastExport.jpegsDir && (
                        <button
                          type="button"
                          onClick={() => onReveal(lastExport.jpegsDir!)}
                          className="rounded-[2px] border border-emerald-900/60 bg-obsidian px-2 py-0.5 text-bone hover:border-bone/40"
                        >
                          Reveal JPEGs ({lastExport.jpegFilesWritten})
                        </button>
                      )}
                    </div>
                  </div>
                )}
              </div>
            )}
          </div>
        </aside>
      </main>

      {/* Dedicated @media print portal (renders ONLY when printing 4x6 borderless sheets) */}
      {printSheetUrls.length > 0 &&
        createPortal(
          <div className="qs-print-sheet-host" aria-hidden="true">
            {printSheetUrls.map((url, idx) => (
              <div key={`${url}-${idx}`} className="qs-print-page">
                <img src={url} alt={`4x6 sheet ${idx + 1}`} />
              </div>
            ))}
          </div>,
          document.body
        )}
    </>
  );
}
