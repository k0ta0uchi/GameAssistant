import React, { useState, useEffect, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Tv,
  Copy,
  Check,
  Play,
  Square,
  RefreshCw,
  FolderOpen,
  Eye,
  Type,
  Clock,
  Film,
  ExternalLink,
  Move,
  Sliders,
  Grid,
  RotateCcw,
} from "lucide-react";
import { OverlaySettings, OverlayStatusResponse } from "../../types";

const DEFAULT_SETTINGS: OverlaySettings = {
  enabled: true,
  port: 18085,
  font_family: "Noto Sans JP, Meiryo, sans-serif",
  font_size: 32,
  font_weight: "bold",
  text_color: "#ffffff",
  stroke_color: "#000000",
  stroke_width: 2,
  enable_shadow: true,
  shadow_color: "rgba(0, 0, 0, 0.75)",
  bubble_bg_color: "rgba(15, 17, 23, 0.85)",
  bubble_border_color: "rgba(255, 255, 255, 0.18)",
  bubble_border_radius: 16,
  bubble_padding: 18,
  display_mode: "typewriter",
  typewriter_speed: 40,
  hide_delay_seconds: 4,
  layout: "custom",
  avatar_size: 200,
  avatar_border_radius: 16,
  avatar_x: 60,
  avatar_y: 820,
  avatar_width: 200,
  avatar_height: 200,
  bubble_x: 280,
  bubble_y: 820,
  bubble_width: 900,
  bubble_height: 0,
  idle_media_path: "",
  talking_media_path: "",
};

const FONT_PRESETS = [
  "Noto Sans JP, sans-serif",
  "M PLUS Rounded 1c, sans-serif",
  "Meiryo, sans-serif",
  "Yu Gothic, sans-serif",
  "sans-serif",
];

interface DragState {
  target: "avatar" | "bubble";
  startX: number;
  startY: number;
  origX: number;
  origY: number;
}

export const OverlayTab: React.FC = () => {
  const [settings, setSettings] = useState<OverlaySettings>(DEFAULT_SETTINGS);
  const [serverUrl, setServerUrl] = useState<string>("http://127.0.0.1:18085/overlay");
  const [copied, setCopied] = useState<boolean>(false);
  const [isTestingSpeech, setIsTestingSpeech] = useState<boolean>(false);
  const [previewSpeaking, setPreviewSpeaking] = useState<boolean>(false);
  const [showGridGuide, setShowGridGuide] = useState<boolean>(true);
  const [previewText, setPreviewText] = useState<string>(
    "こんにちは！OBSオーバーレイの表示テストです。文字の縁取りや位置を自由に調整できます！"
  );
  const [previewTypedText, setPreviewTypedText] = useState<string>("");
  const typingTimerRef = useRef<NodeJS.Timeout | null>(null);

  // 1920x1080 preview scaling
  const previewContainerRef = useRef<HTMLDivElement>(null);
  const [previewScale, setPreviewScale] = useState<number>(0.4);

  // Drag state for interactive placement
  const [dragState, setDragState] = useState<DragState | null>(null);

  // Measure container and compute 1920x1080 scale
  useEffect(() => {
    const updateScale = () => {
      if (previewContainerRef.current) {
        const width = previewContainerRef.current.clientWidth;
        setPreviewScale(width / 1920);
      }
    };

    updateScale();
    const observer = new ResizeObserver(() => updateScale());
    if (previewContainerRef.current) {
      observer.observe(previewContainerRef.current);
    }
    return () => observer.disconnect();
  }, []);

  // Load status and settings on mount
  const fetchStatus = useCallback(async () => {
    try {
      const res = await invoke<OverlayStatusResponse>("get_overlay_status");
      if (res && res.settings) {
        setSettings({ ...DEFAULT_SETTINGS, ...res.settings });
        setServerUrl(res.url || `http://127.0.0.1:${res.port || 18085}/overlay`);
      }
    } catch (err) {
      console.error("Failed to load overlay status:", err);
    }
  }, []);

  useEffect(() => {
    void fetchStatus();
  }, [fetchStatus]);

  // Update backend settings
  const saveSettings = useCallback(async (newSettings: OverlaySettings) => {
    try {
      await invoke("update_overlay_settings", { settings: newSettings });
    } catch (err) {
      console.error("Failed to update overlay settings:", err);
    }
  }, []);

  const handleChange = <K extends keyof OverlaySettings>(key: K, value: OverlaySettings[K]) => {
    setSettings((prev) => {
      const updated = { ...prev, [key]: value };
      void saveSettings(updated);
      return updated;
    });
  };

  const handleCopyUrl = async () => {
    try {
      await navigator.clipboard.writeText(serverUrl);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch (err) {
      console.error("Failed to copy URL:", err);
    }
  };

  const handleTestSpeech = async () => {
    setIsTestingSpeech(true);
    setPreviewSpeaking(true);
    try {
      await invoke("test_overlay_speech", {
        text: "こんにちは！OBSオーバーレイのテスト発話です。文字送りやモーションを確認できます！",
      });
      setTimeout(() => {
        setIsTestingSpeech(false);
        setPreviewSpeaking(false);
      }, 5000);
    } catch (err) {
      console.error("Failed to test overlay speech:", err);
      setIsTestingSpeech(false);
      setPreviewSpeaking(false);
    }
  };

  const handlePickFile = async (type: "idle" | "talking") => {
    try {
      const path = await invoke<string | null>("select_overlay_media_file");
      if (path) {
        if (type === "idle") {
          handleChange("idle_media_path", path);
        } else {
          handleChange("talking_media_path", path);
        }
      }
    } catch (err) {
      console.error("Failed to pick media file:", err);
    }
  };

  const handleResetDefaults = () => {
    if (window.confirm("OBSオーバーレイの設定を初期状態に戻しますか？")) {
      setSettings(DEFAULT_SETTINGS);
      void saveSettings(DEFAULT_SETTINGS);
    }
  };

  // Preset positioning
  const applyPresetLayout = (preset: "bottom_left" | "bottom_right" | "bottom_center" | "top_left" | "top_right") => {
    let newSettings: OverlaySettings;
    const avW = settings.avatar_width || 200;
    const avH = settings.avatar_height || 200;
    const bbW = settings.bubble_width || 900;

    switch (preset) {
      case "bottom_left":
        newSettings = {
          ...settings,
          layout: "custom",
          avatar_x: 60,
          avatar_y: 1080 - avH - 60,
          bubble_x: 60 + avW + 20,
          bubble_y: 1080 - avH - 60,
        };
        break;
      case "bottom_right":
        newSettings = {
          ...settings,
          layout: "custom",
          avatar_x: 1920 - avW - 60,
          avatar_y: 1080 - avH - 60,
          bubble_x: 1920 - avW - 60 - bbW - 20,
          bubble_y: 1080 - avH - 60,
        };
        break;
      case "bottom_center":
        const totalW = avW + 20 + bbW;
        const startX = Math.round((1920 - totalW) / 2);
        newSettings = {
          ...settings,
          layout: "custom",
          avatar_x: startX,
          avatar_y: 1080 - avH - 60,
          bubble_x: startX + avW + 20,
          bubble_y: 1080 - avH - 60,
        };
        break;
      case "top_left":
        newSettings = {
          ...settings,
          layout: "custom",
          avatar_x: 60,
          avatar_y: 60,
          bubble_x: 60 + avW + 20,
          bubble_y: 60,
        };
        break;
      case "top_right":
        newSettings = {
          ...settings,
          layout: "custom",
          avatar_x: 1920 - avW - 60,
          avatar_y: 60,
          bubble_x: 1920 - avW - 60 - bbW - 20,
          bubble_y: 60,
        };
        break;
    }

    setSettings(newSettings);
    void saveSettings(newSettings);
  };

  // Preview typewriter animation simulation
  useEffect(() => {
    if (typingTimerRef.current) {
      clearInterval(typingTimerRef.current);
      typingTimerRef.current = null;
    }

    if (settings.display_mode === "instant") {
      setPreviewTypedText(previewText);
    } else {
      let idx = 0;
      setPreviewTypedText("");
      const speed = Math.max(15, settings.typewriter_speed || 40);
      typingTimerRef.current = setInterval(() => {
        if (idx < previewText.length) {
          setPreviewTypedText(previewText.slice(0, idx + 1));
          idx++;
        } else {
          if (typingTimerRef.current) clearInterval(typingTimerRef.current);
        }
      }, speed);
    }

    return () => {
      if (typingTimerRef.current) clearInterval(typingTimerRef.current);
    };
  }, [previewText, settings.display_mode, settings.typewriter_speed]);

  // Active preview media path
  const activeMediaPath = previewSpeaking
    ? settings.talking_media_path || settings.idle_media_path
    : settings.idle_media_path;

  const isVideo =
    activeMediaPath &&
    (activeMediaPath.toLowerCase().endsWith(".mp4") || activeMediaPath.toLowerCase().endsWith(".webm"));

  // Interactive mouse drag handler on 1920x1080 preview
  const handleMouseDown = (e: React.MouseEvent, target: "avatar" | "bubble") => {
    e.preventDefault();
    e.stopPropagation();
    const origX = target === "avatar" ? settings.avatar_x ?? 60 : settings.bubble_x ?? 280;
    const origY = target === "avatar" ? settings.avatar_y ?? 820 : settings.bubble_y ?? 820;
    setDragState({
      target,
      startX: e.clientX,
      startY: e.clientY,
      origX,
      origY,
    });
  };

  useEffect(() => {
    if (!dragState) return;

    const handleMouseMove = (e: MouseEvent) => {
      if (!dragState || previewScale <= 0) return;
      const dx = (e.clientX - dragState.startX) / previewScale;
      const dy = (e.clientY - dragState.startY) / previewScale;
      const nextX = Math.round(Math.max(0, Math.min(1920, dragState.origX + dx)));
      const nextY = Math.round(Math.max(0, Math.min(1080, dragState.origY + dy)));

      setSettings((prev) => {
        if (dragState.target === "avatar") {
          return { ...prev, avatar_x: nextX, avatar_y: nextY };
        } else {
          return { ...prev, bubble_x: nextX, bubble_y: nextY };
        }
      });
    };

    const handleMouseUp = () => {
      if (dragState) {
        setDragState(null);
        void saveSettings(settings);
      }
    };

    window.addEventListener("mousemove", handleMouseMove);
    window.addEventListener("mouseup", handleMouseUp);
    return () => {
      window.removeEventListener("mousemove", handleMouseMove);
      window.removeEventListener("mouseup", handleMouseUp);
    };
  }, [dragState, previewScale, settings, saveSettings]);

  const currentAvatarX = settings.avatar_x ?? 60;
  const currentAvatarY = settings.avatar_y ?? 820;
  const currentAvatarW = settings.avatar_width || settings.avatar_size || 200;
  const currentAvatarH = settings.avatar_height || settings.avatar_size || 200;

  const currentBubbleX = settings.bubble_x ?? 280;
  const currentBubbleY = settings.bubble_y ?? 820;
  const currentBubbleW = settings.bubble_width || 900;
  const currentBubbleH = settings.bubble_height && settings.bubble_height > 0 ? settings.bubble_height : undefined;

  return (
    <div className="flex flex-col gap-6 text-xs text-[#d0d6e0] pb-6">
      {/* 1. OBS URL & Banner */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Tv className="w-4 h-4 text-[#e4f222]" />
            <span className="text-sm font-semibold text-white">OBS ブラウザソース URL</span>
            <span className="px-2 py-0.5 text-[10px] rounded-full bg-[#4ade80]/10 text-[#4ade80] border border-[#4ade80]/30 font-medium">
              サーバー稼働中
            </span>
          </div>
          <div className="flex items-center gap-2">
            <button
              onClick={() => window.open(serverUrl, "_blank")}
              className="flex items-center gap-1.5 px-2.5 py-1 text-xs rounded bg-[#23252a] text-[#8a8f98] hover:text-white hover:bg-[#2e3138] transition-colors"
              title="既定のブラウザで開く"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              <span>ブラウザで開く</span>
            </button>
            <button
              onClick={handleTestSpeech}
              disabled={isTestingSpeech}
              className={`flex items-center gap-1.5 px-3 py-1 text-xs rounded font-medium transition-all ${
                isTestingSpeech
                  ? "bg-[#27a644]/20 text-[#4ade80] border border-[#27a644]/40"
                  : "linear-btn-primary"
              }`}
            >
              {isTestingSpeech ? (
                <>
                  <Square className="w-3.5 h-3.5 animate-pulse" />
                  <span>テスト発話中 (5s)</span>
                </>
              ) : (
                <>
                  <Play className="w-3.5 h-3.5" />
                  <span>テスト発話</span>
                </>
              )}
            </button>
          </div>
        </div>

        <div className="flex items-center gap-2">
          <input
            type="text"
            readOnly
            value={serverUrl}
            className="flex-1 px-3 py-2 bg-[#0f1011] border border-[#23252a] rounded-[6px] text-white font-mono text-xs select-all focus:outline-none focus:border-[#e4f222]"
          />
          <button
            onClick={handleCopyUrl}
            className={`flex items-center gap-1.5 px-4 py-2 rounded-[6px] font-medium transition-all ${
              copied
                ? "bg-[#27a644] text-white"
                : "bg-[#23252a] text-white hover:bg-[#2f3239]"
            }`}
          >
            {copied ? (
              <>
                <Check className="w-4 h-4" />
                <span>コピー完了!</span>
              </>
            ) : (
              <>
                <Copy className="w-4 h-4" />
                <span>URLをコピー</span>
              </>
            )}
          </button>
        </div>

        <p className="text-[11px] text-[#8a8f98] leading-relaxed">
          OBS Studio で <strong className="text-white">ソース追加 ➔ ブラウザ</strong> を選択し、上記URLを貼り付けてください。
          推奨解像度は <strong className="text-white">幅 1920 / 高さ 1080</strong> です（背景は自動で完全透過されます）。
        </p>
      </div>

      {/* 2. 1920x1080 Full HD Live Interactive Preview */}
      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Eye className="w-4 h-4 text-[#e4f222]" />
            <span className="font-semibold text-white">1920 × 1080 FHD リアルタイム配置プレビュー</span>
            <span className="px-2 py-0.5 text-[10px] rounded bg-[#23252a] text-[#8a8f98]">
              {Math.round(previewScale * 100)}% 表示
            </span>
          </div>
          <div className="flex items-center gap-3">
            <label className="flex items-center gap-1.5 cursor-pointer text-[#8a8f98] hover:text-white transition-colors">
              <Grid className="w-3.5 h-3.5" />
              <input
                type="checkbox"
                checked={showGridGuide}
                onChange={(e) => setShowGridGuide(e.target.checked)}
                className="w-3.5 h-3.5 rounded accent-[#e4f222]"
              />
              <span>ガイド線</span>
            </label>
            <label className="flex items-center gap-1.5 cursor-pointer text-[#8a8f98] hover:text-white transition-colors">
              <input
                type="checkbox"
                checked={previewSpeaking}
                onChange={(e) => setPreviewSpeaking(e.target.checked)}
                className="w-3.5 h-3.5 rounded accent-[#e4f222]"
              />
              <span>発話中をシミュレート</span>
            </label>
            <button
              onClick={() => setPreviewText(previewText + " ")}
              className="text-[#8a8f98] hover:text-white"
              title="文字送りアニメーションを再実行"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* 16:9 Aspect Video Container */}
        <div
          ref={previewContainerRef}
          className="relative w-full aspect-video rounded-[10px] border border-[#23252a] overflow-hidden select-none bg-[#0a0b0d]"
          style={{
            backgroundImage:
              "linear-gradient(45deg, #141518 25%, transparent 25%), linear-gradient(-45deg, #141518 25%, transparent 25%), linear-gradient(45deg, transparent 75%, #141518 75%), linear-gradient(-45deg, transparent 75%, #141518 75%)",
            backgroundSize: "24px 24px",
            backgroundPosition: "0 0, 0 12px, 12px -12px, -12px 0px",
          }}
        >
          {/* Virtual 1920x1080 Screen Container */}
          <div
            className="absolute top-0 left-0 w-[1920px] h-[1080px] pointer-events-auto"
            style={{
              transform: `scale(${previewScale})`,
              transformOrigin: "top left",
            }}
          >
            {/* Guide Grid (1/3 lines & Safe zones) */}
            {showGridGuide && (
              <div className="absolute inset-0 pointer-events-none">
                {/* 1/3 Lines */}
                <div className="absolute top-[360px] left-0 right-0 h-px bg-white/10 border-t border-dashed border-white/20" />
                <div className="absolute top-[720px] left-0 right-0 h-px bg-white/10 border-t border-dashed border-white/20" />
                <div className="absolute left-[640px] top-0 bottom-0 w-px bg-white/10 border-l border-dashed border-white/20" />
                <div className="absolute left-[1280px] top-0 bottom-0 w-px bg-white/10 border-l border-dashed border-white/20" />
                {/* Safe Frame Margins */}
                <div className="absolute inset-[60px] border border-white/10 rounded-lg pointer-events-none" />
                {/* Corner Resolution Label */}
                <div className="absolute top-4 left-4 px-2.5 py-1 rounded bg-black/60 border border-white/15 text-white/70 font-mono text-sm tracking-wider">
                  1920 × 1080 FHD CANVAS
                </div>
              </div>
            )}

            {/* Avatar Box (Interactive Drag) */}
            <div
              onMouseDown={(e) => handleMouseDown(e, "avatar")}
              className={`absolute cursor-move overflow-hidden flex items-center justify-center bg-black/40 border transition-shadow group ${
                dragState?.target === "avatar"
                  ? "border-[#e4f222] ring-2 ring-[#e4f222]/50 shadow-[0_0_24px_rgba(228,242,34,0.4)]"
                  : "border-white/20 hover:border-[#e4f222]/70 shadow-lg"
              }`}
              style={{
                left: `${currentAvatarX}px`,
                top: `${currentAvatarY}px`,
                width: `${currentAvatarW}px`,
                height: `${currentAvatarH}px`,
                borderRadius: `${settings.avatar_border_radius}px`,
                zIndex: 10,
              }}
            >
              {activeMediaPath ? (
                isVideo ? (
                  <video
                    src={`http://127.0.0.1:${settings.port || 18085}/media?path=${encodeURIComponent(
                      activeMediaPath
                    )}`}
                    autoPlay
                    muted
                    loop
                    className="w-full h-full object-contain pointer-events-none"
                  />
                ) : (
                  <img
                    src={`http://127.0.0.1:${settings.port || 18085}/media?path=${encodeURIComponent(
                      activeMediaPath
                    )}`}
                    alt="Avatar"
                    className="w-full h-full object-contain pointer-events-none"
                  />
                )
              ) : (
                <div className="flex flex-col items-center justify-center gap-2 text-[#8a8f98] pointer-events-none">
                  <Film className="w-12 h-12 opacity-50 text-[#e4f222]" />
                  <span className="text-sm font-medium">アバター動画/画像</span>
                  <span className="text-xs opacity-60">ドラッグで移動</span>
                </div>
              )}

              {/* Status Badge */}
              <div
                className={`absolute top-2 right-2 w-3.5 h-3.5 rounded-full ${
                  previewSpeaking ? "bg-[#e4f222] shadow-[0_0_10px_#e4f222]" : "bg-[#8a8f98]/40"
                }`}
                title={previewSpeaking ? "発話中" : "待機中"}
              />

              {/* Drag Handle Label */}
              <div className="absolute bottom-2 left-2 px-2 py-0.5 rounded bg-black/80 text-[11px] font-mono text-white/80 opacity-0 group-hover:opacity-100 transition-opacity flex items-center gap-1">
                <Move className="w-3 h-3" />
                <span>
                  {currentAvatarX}, {currentAvatarY}
                </span>
              </div>
            </div>

            {/* Speech Bubble (Interactive Drag) */}
            <div
              onMouseDown={(e) => handleMouseDown(e, "bubble")}
              className={`absolute cursor-move border backdrop-blur-md shadow-2xl transition-shadow group ${
                dragState?.target === "bubble"
                  ? "border-[#e4f222] ring-2 ring-[#e4f222]/50 shadow-[0_0_24px_rgba(228,242,34,0.4)]"
                  : "hover:border-[#e4f222]/70"
              }`}
              style={{
                left: `${currentBubbleX}px`,
                top: `${currentBubbleY}px`,
                width: `${currentBubbleW}px`,
                height: currentBubbleH ? `${currentBubbleH}px` : "auto",
                backgroundColor: settings.bubble_bg_color,
                borderColor: settings.bubble_border_color,
                borderRadius: `${settings.bubble_border_radius}px`,
                padding: `${settings.bubble_padding}px`,
                zIndex: 20,
              }}
            >
              <span
                style={{
                  fontFamily: settings.font_family,
                  fontSize: `${settings.font_size}px`,
                  fontWeight: settings.font_weight,
                  color: settings.text_color,
                  paintOrder: "stroke fill",
                  WebkitTextStroke:
                    settings.stroke_width > 0
                      ? `${settings.stroke_width}px ${settings.stroke_color}`
                      : "0",
                  textShadow: settings.enable_shadow
                    ? `0 2px 10px ${settings.shadow_color || "rgba(0, 0, 0, 0.75)"}`
                    : "none",
                  lineHeight: "1.45",
                  letterSpacing: "0.03em",
                }}
              >
                {previewTypedText}
              </span>
              {settings.display_mode === "typewriter" && (
                <span className="inline-block w-2 h-6 bg-current ml-1 animate-pulse align-middle" />
              )}

              {/* Drag Handle Label */}
              <div className="absolute -top-6 left-0 px-2 py-0.5 rounded bg-black/80 text-[11px] font-mono text-white/80 opacity-0 group-hover:opacity-100 transition-opacity flex items-center gap-1">
                <Move className="w-3 h-3" />
                <span>
                  吹き出し ({currentBubbleX}, {currentBubbleY}) W:{currentBubbleW}
                </span>
              </div>
            </div>
          </div>
        </div>
        <p className="text-[11px] text-[#8a8f98] flex items-center gap-1">
          <Move className="w-3 h-3 text-[#e4f222]" />
          <span>プレビュー画面上のアバターや吹き出しをマウスで直接ドラッグして自由な位置に配置できます。</span>
        </p>
      </div>

      {/* 3. Position & Sizing Controls (X/Y, Width/Height, Presets) */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center justify-between border-b border-[#23252a] pb-2">
          <div className="flex items-center gap-2">
            <Sliders className="w-4 h-4 text-[#e4f222]" />
            <h3 className="font-semibold text-white">配置とサイズ（位置調整）</h3>
          </div>
          {/* Quick Presets */}
          <div className="flex items-center gap-1.5">
            <span className="text-[11px] text-[#8a8f98] mr-1">ワンクリック配置:</span>
            <button
              onClick={() => applyPresetLayout("bottom_left")}
              className="px-2 py-1 text-[11px] rounded bg-[#23252a] hover:bg-[#2f3239] text-white transition-colors"
            >
              左下 (標準)
            </button>
            <button
              onClick={() => applyPresetLayout("bottom_right")}
              className="px-2 py-1 text-[11px] rounded bg-[#23252a] hover:bg-[#2f3239] text-white transition-colors"
            >
              右下
            </button>
            <button
              onClick={() => applyPresetLayout("bottom_center")}
              className="px-2 py-1 text-[11px] rounded bg-[#23252a] hover:bg-[#2f3239] text-white transition-colors"
            >
              中央下
            </button>
            <button
              onClick={() => applyPresetLayout("top_left")}
              className="px-2 py-1 text-[11px] rounded bg-[#23252a] hover:bg-[#2f3239] text-white transition-colors"
            >
              左上
            </button>
            <button
              onClick={() => applyPresetLayout("top_right")}
              className="px-2 py-1 text-[11px] rounded bg-[#23252a] hover:bg-[#2f3239] text-white transition-colors"
            >
              右上
            </button>
          </div>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Avatar Position & Size */}
          <div className="p-3 rounded-[8px] bg-[#0f1011] border border-[#23252a] flex flex-col gap-3">
            <div className="flex items-center justify-between">
              <span className="text-white font-medium flex items-center gap-1.5">
                <Film className="w-3.5 h-3.5 text-[#e4f222]" />
                <span>アバター動画・画像（位置＆サイズ）</span>
              </span>
              <span className="text-[10px] text-[#8a8f98] font-mono">
                {currentAvatarW}×{currentAvatarH} px
              </span>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">X 座標 (横位置): {currentAvatarX}px</span>
                <input
                  type="range"
                  min="0"
                  max="1920"
                  step="5"
                  value={currentAvatarX}
                  onChange={(e) => handleChange("avatar_x", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">Y 座標 (縦位置): {currentAvatarY}px</span>
                <input
                  type="range"
                  min="0"
                  max="1080"
                  step="5"
                  value={currentAvatarY}
                  onChange={(e) => handleChange("avatar_y", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">横幅: {currentAvatarW}px</span>
                <input
                  type="range"
                  min="60"
                  max="600"
                  step="10"
                  value={currentAvatarW}
                  onChange={(e) => {
                    const val = parseInt(e.target.value, 10);
                    handleChange("avatar_width", val);
                    handleChange("avatar_size", val);
                  }}
                  className="w-full accent-[#e4f222]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">高さ: {currentAvatarH}px</span>
                <input
                  type="range"
                  min="60"
                  max="600"
                  step="10"
                  value={currentAvatarH}
                  onChange={(e) => handleChange("avatar_height", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
            </div>

            <div className="flex flex-col gap-1">
              <span className="text-[#8a8f98] text-[10px]">アバターの角丸: {settings.avatar_border_radius}px</span>
              <input
                type="range"
                min="0"
                max="100"
                value={settings.avatar_border_radius}
                onChange={(e) => handleChange("avatar_border_radius", parseInt(e.target.value, 10))}
                className="w-full accent-[#e4f222]"
              />
            </div>
          </div>

          {/* Speech Bubble Position & Size */}
          <div className="p-3 rounded-[8px] bg-[#0f1011] border border-[#23252a] flex flex-col gap-3">
            <div className="flex items-center justify-between">
              <span className="text-white font-medium flex items-center gap-1.5">
                <Type className="w-3.5 h-3.5 text-[#e4f222]" />
                <span>文字スペース・吹き出し（位置＆サイズ）</span>
              </span>
              <span className="text-[10px] text-[#8a8f98] font-mono">
                {currentBubbleW}px
              </span>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">X 座標 (横位置): {currentBubbleX}px</span>
                <input
                  type="range"
                  min="0"
                  max="1920"
                  step="5"
                  value={currentBubbleX}
                  onChange={(e) => handleChange("bubble_x", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">Y 座標 (縦位置): {currentBubbleY}px</span>
                <input
                  type="range"
                  min="0"
                  max="1080"
                  step="5"
                  value={currentBubbleY}
                  onChange={(e) => handleChange("bubble_y", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">吹き出しの横幅: {currentBubbleW}px</span>
                <input
                  type="range"
                  min="200"
                  max="1800"
                  step="20"
                  value={currentBubbleW}
                  onChange={(e) => handleChange("bubble_width", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">
                  縦幅 (高さ): {settings.bubble_height && settings.bubble_height > 0 ? `${settings.bubble_height}px` : "自動 (Auto)"}
                </span>
                <input
                  type="range"
                  min="0"
                  max="600"
                  step="20"
                  value={settings.bubble_height || 0}
                  onChange={(e) => handleChange("bubble_height", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">吹き出しの角丸: {settings.bubble_border_radius}px</span>
                <input
                  type="range"
                  min="0"
                  max="40"
                  value={settings.bubble_border_radius}
                  onChange={(e) => handleChange("bubble_border_radius", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">内側余白 (パディング): {settings.bubble_padding}px</span>
                <input
                  type="range"
                  min="8"
                  max="48"
                  value={settings.bubble_padding}
                  onChange={(e) => handleChange("bubble_padding", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* 4. Motion Media (MP4 / GIF) */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center gap-2 border-b border-[#23252a] pb-2">
          <Film className="w-4 h-4 text-[#e4f222]" />
          <h3 className="font-semibold text-white">モーション動画・画像設定 (MP4 / GIF)</h3>
          <span className="text-[10px] text-[#8a8f98]">※未設定でもテキストのみで利用可能</span>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Idle Motion */}
          <div className="flex flex-col gap-2 p-3 rounded-[8px] bg-[#0f1011] border border-[#23252a]">
            <div className="flex items-center justify-between">
              <label className="text-white font-medium flex items-center gap-1.5">
                <span>待機中モーション (Idle)</span>
              </label>
              {settings.idle_media_path && (
                <button
                  onClick={() => handleChange("idle_media_path", "")}
                  className="text-[10px] text-red-400 hover:underline"
                >
                  解除
                </button>
              )}
            </div>
            <p className="text-[10px] text-[#8a8f98]">
              文字が流れていない（待機中）時にループ再生する動画またはGIF
            </p>
            <div className="flex gap-2">
              <input
                type="text"
                placeholder="未設定 (ファイルを選択)"
                value={settings.idle_media_path}
                onChange={(e) => handleChange("idle_media_path", e.target.value)}
                className="flex-1 linear-input px-2 py-1.5 text-xs text-[#d0d6e0] bg-[#161718]"
              />
              <button
                onClick={() => handlePickFile("idle")}
                className="flex items-center gap-1 px-3 py-1.5 bg-[#23252a] hover:bg-[#2f3239] text-white rounded text-xs font-medium transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                <span>参照...</span>
              </button>
            </div>
          </div>

          {/* Talking Motion */}
          <div className="flex flex-col gap-2 p-3 rounded-[8px] bg-[#0f1011] border border-[#23252a]">
            <div className="flex items-center justify-between">
              <label className="text-white font-medium flex items-center gap-1.5">
                <span>発話中モーション (Talking)</span>
              </label>
              {settings.talking_media_path && (
                <button
                  onClick={() => handleChange("talking_media_path", "")}
                  className="text-[10px] text-red-400 hover:underline"
                >
                  解除
                </button>
              )}
            </div>
            <p className="text-[10px] text-[#8a8f98]">
              アシスタントの発話中（文字送り中）にループ再生する動画またはGIF
            </p>
            <div className="flex gap-2">
              <input
                type="text"
                placeholder="未設定 (ファイルを選択)"
                value={settings.talking_media_path}
                onChange={(e) => handleChange("talking_media_path", e.target.value)}
                className="flex-1 linear-input px-2 py-1.5 text-xs text-[#d0d6e0] bg-[#161718]"
              />
              <button
                onClick={() => handlePickFile("talking")}
                className="flex items-center gap-1 px-3 py-1.5 bg-[#23252a] hover:bg-[#2f3239] text-white rounded text-xs font-medium transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                <span>参照...</span>
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* 5. Typography & Text Styling (No Crushing) */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center gap-2 border-b border-[#23252a] pb-2">
          <Type className="w-4 h-4 text-[#e4f222]" />
          <h3 className="font-semibold text-white">文字装飾・フォント設定（高視認性字幕）</h3>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Font Family & Weight */}
          <div className="flex flex-col gap-3">
            <div className="flex flex-col gap-1.5">
              <label className="text-white font-medium">フォント (Font Family)</label>
              <select
                value={settings.font_family}
                onChange={(e) => handleChange("font_family", e.target.value)}
                className="linear-input px-2 py-1.5 text-xs bg-[#0f1011] text-[#d0d6e0]"
              >
                {FONT_PRESETS.map((f) => (
                  <option key={f} value={f}>
                    {f}
                  </option>
                ))}
              </select>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">文字サイズ: {settings.font_size}px</span>
                <input
                  type="range"
                  min="16"
                  max="72"
                  value={settings.font_size}
                  onChange={(e) => handleChange("font_size", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">文字の太さ (Weight)</span>
                <select
                  value={settings.font_weight}
                  onChange={(e) => handleChange("font_weight", e.target.value)}
                  className="linear-input px-2 py-1 text-xs bg-[#0f1011] text-[#d0d6e0]"
                >
                  <option value="normal">Normal (400)</option>
                  <option value="bold">Bold (700)</option>
                  <option value="800">Extra Bold (800)</option>
                  <option value="900">Black (900)</option>
                </select>
              </div>
            </div>
          </div>

          {/* Color & Stroke & Shadow */}
          <div className="flex flex-col gap-3">
            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1.5">
                <label className="text-white font-medium">文字色</label>
                <div className="flex items-center gap-2">
                  <input
                    type="color"
                    value={settings.text_color}
                    onChange={(e) => handleChange("text_color", e.target.value)}
                    className="w-7 h-7 rounded border border-[#23252a] bg-transparent cursor-pointer"
                  />
                  <input
                    type="text"
                    value={settings.text_color}
                    onChange={(e) => handleChange("text_color", e.target.value)}
                    className="flex-1 linear-input px-2 py-1 text-xs font-mono bg-[#0f1011]"
                  />
                </div>
              </div>

              <div className="flex flex-col gap-1.5">
                <label className="text-white font-medium">縁取り色 (Stroke)</label>
                <div className="flex items-center gap-2">
                  <input
                    type="color"
                    value={settings.stroke_color}
                    onChange={(e) => handleChange("stroke_color", e.target.value)}
                    className="w-7 h-7 rounded border border-[#23252a] bg-transparent cursor-pointer"
                  />
                  <input
                    type="text"
                    value={settings.stroke_color}
                    onChange={(e) => handleChange("stroke_color", e.target.value)}
                    className="flex-1 linear-input px-2 py-1 text-xs font-mono bg-[#0f1011]"
                  />
                </div>
              </div>
            </div>

            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">縁取りの太さ: {settings.stroke_width}px</span>
                <input
                  type="range"
                  min="0"
                  max="8"
                  value={settings.stroke_width}
                  onChange={(e) => handleChange("stroke_width", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>

              <div className="flex flex-col gap-1">
                <div className="flex items-center justify-between">
                  <span className="text-[#8a8f98] text-[10px]">ドロップシャドウ</span>
                  <label className="flex items-center gap-1 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={settings.enable_shadow}
                      onChange={(e) => handleChange("enable_shadow", e.target.checked)}
                      className="w-3.5 h-3.5 rounded accent-[#e4f222]"
                    />
                    <span className="text-[10px]">有効</span>
                  </label>
                </div>
                <input
                  type="text"
                  placeholder="rgba(0,0,0,0.75)"
                  value={settings.shadow_color}
                  onChange={(e) => handleChange("shadow_color", e.target.value)}
                  className="linear-input px-2 py-1 text-xs font-mono bg-[#0f1011]"
                />
              </div>
            </div>
          </div>
        </div>
      </div>

      {/* 6. Speech Bubble Appearance & Animation Mode */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center gap-2 border-b border-[#23252a] pb-2">
          <Clock className="w-4 h-4 text-[#e4f222]" />
          <h3 className="font-semibold text-white">吹き出しカラー＆アニメーション</h3>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Bubble Background Colors */}
          <div className="flex flex-col gap-2">
            <label className="text-white font-medium">吹き出し背景色 (透過設定可能)</label>
            <input
              type="text"
              value={settings.bubble_bg_color}
              onChange={(e) => handleChange("bubble_bg_color", e.target.value)}
              className="linear-input px-2 py-1.5 text-xs font-mono bg-[#0f1011]"
            />
            <div className="flex gap-1.5 mt-1">
              <button
                onClick={() => handleChange("bubble_bg_color", "rgba(15, 17, 23, 0.85)")}
                className="px-2 py-0.5 rounded bg-[#23252a] text-[10px] hover:text-white"
              >
                ダーク (85%)
              </button>
              <button
                onClick={() => handleChange("bubble_bg_color", "rgba(0, 0, 0, 0.5)")}
                className="px-2 py-0.5 rounded bg-[#23252a] text-[10px] hover:text-white"
              >
                半透明 (50%)
              </button>
              <button
                onClick={() => handleChange("bubble_bg_color", "transparent")}
                className="px-2 py-0.5 rounded bg-[#23252a] text-[10px] hover:text-white"
              >
                完全透過 (なし)
              </button>
            </div>
          </div>

          {/* Animation & Timing */}
          <div className="flex flex-col gap-3">
            <div className="grid grid-cols-2 gap-2">
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">文字送りモード</span>
                <select
                  value={settings.display_mode}
                  onChange={(e) =>
                    handleChange("display_mode", e.target.value as "typewriter" | "instant")
                  }
                  className="linear-input px-2 py-1 text-xs bg-[#0f1011] text-[#d0d6e0]"
                >
                  <option value="typewriter">タイプライター風</option>
                  <option value="instant">一括表示</option>
                </select>
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[#8a8f98] text-[10px]">
                  送り速度: {settings.typewriter_speed}ms/文字
                </span>
                <input
                  type="range"
                  min="15"
                  max="120"
                  step="5"
                  value={settings.typewriter_speed}
                  onChange={(e) => handleChange("typewriter_speed", parseInt(e.target.value, 10))}
                  className="w-full accent-[#e4f222]"
                />
              </div>
            </div>

            <div className="flex flex-col gap-1">
              <span className="text-[#8a8f98] text-[10px]">
                発話終了後の非表示タイマー:{" "}
                {settings.hide_delay_seconds < 0 ? "常時表示" : `${settings.hide_delay_seconds}秒後`}
              </span>
              <input
                type="range"
                min="-1"
                max="20"
                value={settings.hide_delay_seconds}
                onChange={(e) => handleChange("hide_delay_seconds", parseInt(e.target.value, 10))}
                className="w-full accent-[#e4f222]"
              />
            </div>
          </div>
        </div>
      </div>

      {/* 7. Reset to Defaults */}
      <div className="flex justify-end">
        <button
          onClick={handleResetDefaults}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded bg-[#23252a] text-[#8a8f98] hover:text-white hover:bg-[#2f3239] transition-colors"
        >
          <RotateCcw className="w-3.5 h-3.5" />
          <span>デフォルト設定にリセット</span>
        </button>
      </div>
    </div>
  );
};
