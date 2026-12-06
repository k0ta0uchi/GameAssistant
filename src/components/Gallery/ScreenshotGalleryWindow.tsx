import React, { useCallback, useEffect, useMemo, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Camera,
  ChevronLeft,
  ChevronRight,
  Copy,
  Check,
  FolderOpen,
  RefreshCw,
  Star,
  Trash2,
  X,
} from "lucide-react";
import { dismissStartupLoader } from "../../startupLoader";

export interface ScreenshotSessionInfo {
  folder_name: string;
  session_id: string;
  started_at: string;
  window_title: string;
  count: number;
  favorite_count: number;
  total_bytes: number;
  cover_path: string | null;
}

export interface ScreenshotItem {
  filename: string;
  full_path: string;
  captured_at: string;
  trigger: string;
  is_favorite: boolean;
  bytes: number;
}

interface ScreenshotGalleryWindowProps {
  initialSession?: string | null;
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatTimestamp(isoOrStr: string): string {
  if (!isoOrStr) return "";
  const d = new Date(isoOrStr);
  if (Number.isNaN(d.getTime())) return isoOrStr;
  return d.toLocaleString("ja-JP", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

function triggerLabel(trigger: string): string {
  switch (trigger) {
    case "ai_response":
      return "AI応答";
    case "commentary":
      return "実況";
    case "random":
      return "定期";
    default:
      return trigger || "cap";
  }
}

export const ScreenshotGalleryWindow: React.FC<ScreenshotGalleryWindowProps> = ({
  initialSession,
}) => {
  const [sessions, setSessions] = useState<ScreenshotSessionInfo[]>([]);
  const [selectedFolder, setSelectedFolder] = useState<string | null>(
    initialSession || null,
  );
  const [items, setItems] = useState<ScreenshotItem[]>([]);
  const [loadingSessions, setLoadingSessions] = useState(true);
  const [loadingItems, setLoadingItems] = useState(false);
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const [copiedFilename, setCopiedFilename] = useState<string | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  useEffect(() => {
    dismissStartupLoader();
  }, []);

  const fetchSessions = useCallback(async (preferredFolder?: string | null) => {
    setLoadingSessions(true);
    setErrorMsg(null);
    try {
      const list = await invoke<ScreenshotSessionInfo[]>(
        "list_screenshot_sessions",
      );
      setSessions(list);
      setSelectedFolder((prev) => {
        const target = preferredFolder ?? prev;
        if (target && list.some((s) => s.folder_name === target)) {
          return target;
        }
        return list.length > 0 ? list[0].folder_name : null;
      });
    } catch (e) {
      setErrorMsg(`セッション一覧の読み込みに失敗しました: ${String(e)}`);
    } finally {
      setLoadingSessions(false);
    }
  }, []);

  const fetchItems = useCallback(async (folderName: string) => {
    setLoadingItems(true);
    setErrorMsg(null);
    try {
      const list = await invoke<ScreenshotItem[]>("list_session_screenshots", {
        folderName,
      });
      setItems(list);
    } catch (e) {
      setErrorMsg(`スクリーンショットの読み込みに失敗しました: ${String(e)}`);
      setItems([]);
    } finally {
      setLoadingItems(false);
    }
  }, []);

  useEffect(() => {
    void fetchSessions(initialSession);
  }, [fetchSessions, initialSession]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void listen<string>("screenshot-gallery-select", (event) => {
      if (event.payload) {
        setLightboxIndex(null);
        void fetchSessions(event.payload);
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, [fetchSessions]);

  useEffect(() => {
    if (selectedFolder) {
      setLightboxIndex(null);
      void fetchItems(selectedFolder);
    } else {
      setItems([]);
      setLightboxIndex(null);
    }
  }, [selectedFolder, fetchItems]);

  const visibleItems = useMemo(() => {
    if (!favoritesOnly) return items;
    return items.filter((item) => item.is_favorite);
  }, [items, favoritesOnly]);

  const selectedSessionInfo = useMemo(
    () => sessions.find((s) => s.folder_name === selectedFolder) || null,
    [sessions, selectedFolder],
  );

  const handleToggleFavorite = useCallback(
    async (item: ScreenshotItem) => {
      if (!selectedFolder) return;
      try {
        const nextFav = await invoke<boolean>("toggle_screenshot_favorite", {
          folderName: selectedFolder,
          filename: item.filename,
        });
        setItems((prev) =>
          prev.map((it) =>
            it.filename === item.filename ? { ...it, is_favorite: nextFav } : it,
          ),
        );
        setSessions((prev) =>
          prev.map((s) =>
            s.folder_name === selectedFolder
              ? {
                  ...s,
                  favorite_count: Math.max(
                    0,
                    s.favorite_count + (nextFav ? 1 : -1),
                  ),
                }
              : s,
          ),
        );
      } catch (e) {
        setErrorMsg(`お気に入り更新に失敗しました: ${String(e)}`);
      }
    },
    [selectedFolder],
  );

  const handleDeleteScreenshot = useCallback(
    async (item: ScreenshotItem) => {
      if (!selectedFolder) return;
      const ok = window.confirm(
        `スクリーンショット「${item.filename}」を削除しますか？`,
      );
      if (!ok) return;
      try {
        await invoke("delete_screenshot", {
          folderName: selectedFolder,
          filename: item.filename,
        });
        setItems((prev) => {
          const next = prev.filter((it) => it.filename !== item.filename);
          return next;
        });
        setLightboxIndex((idx) => {
          if (idx === null) return null;
          const remainingLen = visibleItems.length - 1;
          if (remainingLen <= 0) return null;
          return Math.min(idx, remainingLen - 1);
        });
        void fetchSessions(selectedFolder);
      } catch (e) {
        setErrorMsg(`削除に失敗しました: ${String(e)}`);
      }
    },
    [selectedFolder, visibleItems.length, fetchSessions],
  );

  const handleDeleteSession = useCallback(
    async (session: ScreenshotSessionInfo, e: React.MouseEvent) => {
      e.stopPropagation();
      const ok = window.confirm(
        `セッション「${session.window_title || session.folder_name}」(${session.count}枚) をすべて削除しますか？`,
      );
      if (!ok) return;
      try {
        await invoke("delete_screenshot_session", {
          folderName: session.folder_name,
        });
        setLightboxIndex(null);
        await fetchSessions(
          selectedFolder === session.folder_name ? null : selectedFolder,
        );
      } catch (err) {
        setErrorMsg(`セッション削除に失敗しました: ${String(err)}`);
      }
    },
    [fetchSessions, selectedFolder],
  );

  const handleCopyImage = useCallback(
    async (item: ScreenshotItem) => {
      if (!selectedFolder) return;
      try {
        const b64 = await invoke<string>("read_screenshot_png_base64", {
          folderName: selectedFolder,
          filename: item.filename,
        });
        const res = await fetch(`data:image/png;base64,${b64}`);
        const blob = await res.blob();
        await navigator.clipboard.write([
          new ClipboardItem({ "image/png": blob }),
        ]);
        setCopiedFilename(item.filename);
        setTimeout(() => {
          setCopiedFilename((curr) => (curr === item.filename ? null : curr));
        }, 1800);
      } catch (e) {
        setErrorMsg(`クリップボードへのコピーに失敗しました: ${String(e)}`);
      }
    },
    [selectedFolder],
  );

  const handleOpenFolder = useCallback(async () => {
    try {
      await invoke("open_screenshots_folder", {
        folderName: selectedFolder,
      });
    } catch (e) {
      setErrorMsg(`フォルダを開けませんでした: ${String(e)}`);
    }
  }, [selectedFolder]);

  // Lightbox keyboard navigation
  useEffect(() => {
    if (lightboxIndex === null) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (visibleItems.length === 0) return;
      const currentItem = visibleItems[lightboxIndex];
      if (e.key === "Escape") {
        e.preventDefault();
        setLightboxIndex(null);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        setLightboxIndex((idx) =>
          idx === null
            ? null
            : (idx - 1 + visibleItems.length) % visibleItems.length,
        );
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        setLightboxIndex((idx) =>
          idx === null ? null : (idx + 1) % visibleItems.length,
        );
      } else if ((e.key === "f" || e.key === "F") && currentItem) {
        e.preventDefault();
        void handleToggleFavorite(currentItem);
      } else if (e.key === "Delete" && currentItem) {
        e.preventDefault();
        void handleDeleteScreenshot(currentItem);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    lightboxIndex,
    visibleItems,
    handleToggleFavorite,
    handleDeleteScreenshot,
  ]);

  const activeLightboxItem =
    lightboxIndex !== null && visibleItems[lightboxIndex]
      ? visibleItems[lightboxIndex]
      : null;

  return (
    <div className="flex h-screen w-screen bg-[#08090a] text-[#f7f8f8] overflow-hidden select-none">
      {/* Left Sidebar: Sessions List */}
      <aside className="w-72 shrink-0 border-r border-[#23252a] bg-[#0e1013] flex flex-col">
        <div className="px-4 py-3 border-b border-[#23252a] flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Camera className="w-4 h-4 text-[#5e6ad2]" />
            <h1 className="text-sm font-semibold tracking-tight">
              Screenshot Gallery
            </h1>
          </div>
          <button
            onClick={() => void fetchSessions(selectedFolder)}
            className="p-1.5 rounded hover:bg-[#1c1f24] text-[#9ca3af] hover:text-white transition-colors"
            title="更新"
          >
            <RefreshCw
              className={`w-3.5 h-3.5 ${loadingSessions ? "animate-spin" : ""}`}
            />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-2 space-y-1">
          {loadingSessions && sessions.length === 0 ? (
            <div className="text-xs text-[#8a8f98] p-4 text-center">
              読み込み中...
            </div>
          ) : sessions.length === 0 ? (
            <div className="text-xs text-[#8a8f98] p-4 text-center">
              保存されたスクリーンショットはまだありません
            </div>
          ) : (
            sessions.map((s) => {
              const isSelected = s.folder_name === selectedFolder;
              return (
                <div
                  key={s.folder_name}
                  onClick={() => setSelectedFolder(s.folder_name)}
                  className={`group relative rounded-md p-2.5 cursor-pointer border transition-colors ${
                    isSelected
                      ? "bg-[#191c24] border-[#5e6ad2]/60"
                      : "bg-transparent border-transparent hover:bg-[#14161b] hover:border-[#23252a]"
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0 flex-1">
                      <div className="text-xs font-medium text-[#f7f8f8] truncate">
                        {s.window_title || s.folder_name}
                      </div>
                      <div className="text-[11px] text-[#8a8f98] mt-0.5 truncate">
                        {formatTimestamp(s.started_at)}
                      </div>
                    </div>
                    <button
                      onClick={(e) => void handleDeleteSession(s, e)}
                      className="opacity-0 group-hover:opacity-100 p-1 rounded hover:bg-red-500/20 text-[#8a8f98] hover:text-red-400 transition-opacity"
                      title="セッションを削除"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                  <div className="mt-1.5 flex items-center gap-2 text-[11px] text-[#8a8f98]">
                    <span>{s.count} 枚</span>
                    <span>•</span>
                    <span>{formatBytes(s.total_bytes)}</span>
                    {s.favorite_count > 0 && (
                      <>
                        <span>•</span>
                        <span className="text-amber-400 flex items-center gap-0.5">
                          <Star className="w-3 h-3 fill-amber-400" />
                          {s.favorite_count}
                        </span>
                      </>
                    )}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </aside>

      {/* Main Content: Thumbnails Grid */}
      <main className="flex-1 flex flex-col min-w-0">
        <header className="px-5 py-3 border-b border-[#23252a] bg-[#0e1013]/60 flex items-center justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-sm font-semibold truncate">
              {selectedSessionInfo
                ? selectedSessionInfo.window_title ||
                  selectedSessionInfo.folder_name
                : "セッション未選択"}
            </h2>
            {selectedSessionInfo && (
              <p className="text-xs text-[#8a8f98] mt-0.5">
                {formatTimestamp(selectedSessionInfo.started_at)} —{" "}
                {visibleItems.length} / {items.length} 枚表示 (ダブルクリックで拡大)
              </p>
            )}
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={() => setFavoritesOnly((v) => !v)}
              className={`flex items-center gap-1.5 px-3 py-1.5 rounded text-xs font-medium border transition-colors ${
                favoritesOnly
                  ? "bg-amber-500/15 border-amber-500/50 text-amber-300"
                  : "bg-[#14161b] border-[#23252a] text-[#d0d6e0] hover:bg-[#1c1f26]"
              }`}
            >
              <Star
                className={`w-3.5 h-3.5 ${favoritesOnly ? "fill-amber-400 text-amber-400" : ""}`}
              />
              <span>お気に入りのみ</span>
            </button>
            <button
              onClick={() => void handleOpenFolder()}
              className="flex items-center gap-1.5 px-3 py-1.5 rounded text-xs font-medium bg-[#14161b] border border-[#23252a] text-[#d0d6e0] hover:bg-[#1c1f26] transition-colors"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              <span>フォルダを開く</span>
            </button>
          </div>
        </header>

        {errorMsg && (
          <div className="mx-5 mt-3 px-3 py-2 rounded bg-red-500/10 border border-red-500/30 text-xs text-red-300 flex items-center justify-between">
            <span>{errorMsg}</span>
            <button
              onClick={() => setErrorMsg(null)}
              className="text-red-300 hover:text-white"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        )}

        <div className="flex-1 overflow-y-auto p-5">
          {loadingItems ? (
            <div className="h-full flex items-center justify-center text-sm text-[#8a8f98]">
              画像を読み込み中...
            </div>
          ) : visibleItems.length === 0 ? (
            <div className="h-full flex flex-col items-center justify-center text-sm text-[#8a8f98] gap-2">
              <Camera className="w-8 h-8 opacity-40" />
              <span>
                {favoritesOnly
                  ? "お気に入りのスクリーンショットはありません"
                  : "このセッションにスクリーンショットはありません"}
              </span>
            </div>
          ) : (
            <div className="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 gap-3.5">
              {visibleItems.map((item, idx) => (
                <div
                  key={item.filename}
                  onDoubleClick={() => setLightboxIndex(idx)}
                  className="group relative rounded-lg overflow-hidden bg-[#121418] border border-[#23252a] hover:border-[#5e6ad2]/70 transition-all cursor-pointer"
                >
                  <div className="aspect-video bg-[#08090a] overflow-hidden">
                    <img
                      src={convertFileSrc(item.full_path)}
                      alt={item.filename}
                      loading="lazy"
                      className="w-full h-full object-cover group-hover:scale-[1.02] transition-transform duration-200"
                    />
                  </div>

                  {/* Top overlay controls */}
                  <div className="absolute top-2 right-2 flex items-center gap-1">
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleToggleFavorite(item);
                      }}
                      className={`p-1.5 rounded-md backdrop-blur-sm transition-opacity ${
                        item.is_favorite
                          ? "bg-black/60 text-amber-400 opacity-100"
                          : "bg-black/50 text-white/75 opacity-0 group-hover:opacity-100 hover:text-amber-300"
                      }`}
                      title="お気に入り切替 (F)"
                    >
                      <Star
                        className={`w-3.5 h-3.5 ${item.is_favorite ? "fill-amber-400" : ""}`}
                      />
                    </button>
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleDeleteScreenshot(item);
                      }}
                      className="p-1.5 rounded-md bg-black/50 backdrop-blur-sm text-white/75 hover:text-red-400 opacity-0 group-hover:opacity-100 transition-opacity"
                      title="削除"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  {/* Footer info */}
                  <div className="px-2.5 py-2 flex items-center justify-between gap-2 text-[11px] text-[#9ca3af]">
                    <span className="truncate">
                      {formatTimestamp(item.captured_at)}
                    </span>
                    <span className="px-1.5 py-0.5 rounded bg-[#1d2028] text-[#c7cdd8] shrink-0">
                      {triggerLabel(item.trigger)}
                    </span>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </main>

      {/* Lightbox Modal */}
      {activeLightboxItem && lightboxIndex !== null && (
        <div
          className="fixed inset-0 z-50 bg-black/90 backdrop-blur-sm flex flex-col"
          onClick={() => setLightboxIndex(null)}
        >
          {/* Lightbox Top Bar */}
          <div
            className="px-5 py-3 flex items-center justify-between border-b border-white/10 bg-black/40"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center gap-3 text-xs text-[#d0d6e0]">
              <span className="font-semibold text-white">
                {lightboxIndex + 1} / {visibleItems.length}
              </span>
              <span>{formatTimestamp(activeLightboxItem.captured_at)}</span>
              <span className="px-2 py-0.5 rounded bg-white/10">
                {triggerLabel(activeLightboxItem.trigger)}
              </span>
              <span className="text-[#8a8f98]">
                {formatBytes(activeLightboxItem.bytes)}
              </span>
            </div>

            <div className="flex items-center gap-2">
              <button
                onClick={() => void handleToggleFavorite(activeLightboxItem)}
                className={`flex items-center gap-1.5 px-3 py-1.5 rounded text-xs font-medium border transition-colors ${
                  activeLightboxItem.is_favorite
                    ? "bg-amber-500/20 border-amber-400/50 text-amber-300"
                    : "bg-white/5 border-white/15 text-white/85 hover:bg-white/10"
                }`}
                title="お気に入り (F)"
              >
                <Star
                  className={`w-3.5 h-3.5 ${activeLightboxItem.is_favorite ? "fill-amber-400 text-amber-400" : ""}`}
                />
                <span>お気に入り</span>
              </button>
              <button
                onClick={() => void handleCopyImage(activeLightboxItem)}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded text-xs font-medium bg-white/5 border border-white/15 text-white/85 hover:bg-white/10 transition-colors"
              >
                {copiedFilename === activeLightboxItem.filename ? (
                  <>
                    <Check className="w-3.5 h-3.5 text-emerald-400" />
                    <span className="text-emerald-300">コピー済み</span>
                  </>
                ) : (
                  <>
                    <Copy className="w-3.5 h-3.5" />
                    <span>コピー</span>
                  </>
                )}
              </button>
              <button
                onClick={() => void handleDeleteScreenshot(activeLightboxItem)}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded text-xs font-medium bg-red-500/15 border border-red-500/30 text-red-300 hover:bg-red-500/25 transition-colors"
                title="削除 (Delete)"
              >
                <Trash2 className="w-3.5 h-3.5" />
                <span>削除</span>
              </button>
              <button
                onClick={() => setLightboxIndex(null)}
                className="p-1.5 rounded bg-white/5 hover:bg-white/15 text-white/80 hover:text-white ml-2"
                title="閉じる (Esc)"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          </div>

          {/* Lightbox Image + Prev/Next */}
          <div className="flex-1 relative flex items-center justify-center p-6 min-h-0">
            {visibleItems.length > 1 && (
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  setLightboxIndex(
                    (lightboxIndex - 1 + visibleItems.length) %
                      visibleItems.length,
                  );
                }}
                className="absolute left-4 z-10 p-3 rounded-full bg-black/60 hover:bg-black/80 border border-white/15 text-white transition-colors"
                title="前へ (←)"
              >
                <ChevronLeft className="w-6 h-6" />
              </button>
            )}

            <img
              src={convertFileSrc(activeLightboxItem.full_path)}
              alt={activeLightboxItem.filename}
              onClick={(e) => e.stopPropagation()}
              className="max-w-full max-h-full object-contain rounded shadow-2xl"
            />

            {visibleItems.length > 1 && (
              <button
                onClick={(e) => {
                  e.stopPropagation();
                  setLightboxIndex((lightboxIndex + 1) % visibleItems.length);
                }}
                className="absolute right-4 z-10 p-3 rounded-full bg-black/60 hover:bg-black/80 border border-white/15 text-white transition-colors"
                title="次へ (→)"
              >
                <ChevronRight className="w-6 h-6" />
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
