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
  Layout,
  Clock,
  Film,
  ExternalLink,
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
  stroke_width: 4,
  enable_shadow: true,
  shadow_color: "rgba(0, 0, 0, 0.75)",
  bubble_bg_color: "rgba(15, 17, 23, 0.85)",
  bubble_border_color: "rgba(255, 255, 255, 0.18)",
  bubble_border_radius: 16,
  bubble_padding: 18,
  display_mode: "typewriter",
  typewriter_speed: 40,
  hide_delay_seconds: 4,
  layout: "avatar_left",
  avatar_size: 180,
  avatar_border_radius: 16,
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

export const OverlayTab: React.FC = () => {
  const [settings, setSettings] = useState<OverlaySettings>(DEFAULT_SETTINGS);
  const [serverUrl, setServerUrl] = useState<string>("http://127.0.0.1:18085/overlay");
  const [copied, setCopied] = useState<boolean>(false);
  const [isTestingSpeech, setIsTestingSpeech] = useState<boolean>(false);
  const [previewSpeaking, setPreviewSpeaking] = useState<boolean>(false);
  const [previewText, setPreviewText] = useState<string>(
    "こんにちは！OBSオーバーレイの表示テストです。フォントや縁取りが反映されます！"
  );
  const [previewTypedText, setPreviewTypedText] = useState<string>("");
  const typingTimerRef = useRef<NodeJS.Timeout | null>(null);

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

  // Compute layered text shadow for stroke preview
  const w = settings.stroke_width || 0;
  const c = settings.stroke_color || "#000000";
  let previewTextShadow = "";
  if (w > 0) {
    previewTextShadow = `${-w}px ${-w}px 0 ${c}, ${w}px ${-w}px 0 ${c}, ${-w}px ${w}px 0 ${c}, ${w}px ${w}px 0 ${c}, 0 ${-w}px 0 ${c}, 0 ${w}px 0 ${c}, ${-w}px 0 0 ${c}, ${w}px 0 0 ${c}`;
  }
  if (settings.enable_shadow) {
    const shadowPart = `0 4px 16px ${settings.shadow_color || "rgba(0,0,0,0.8)"}`;
    previewTextShadow = previewTextShadow ? `${previewTextShadow}, ${shadowPart}` : shadowPart;
  }

  // Active preview media path
  const activeMediaPath = previewSpeaking
    ? settings.talking_media_path || settings.idle_media_path
    : settings.idle_media_path;

  const isVideo =
    activeMediaPath &&
    (activeMediaPath.toLowerCase().endsWith(".mp4") || activeMediaPath.toLowerCase().endsWith(".webm"));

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
          OBS Studio で <strong className="text-white">ソース追加 ➔ ブラウザ</strong> を選択し、上記URLを貼り付けてください。背景は自動で透過されます（幅1920 / 高さ1080 推奨）。
        </p>
      </div>

      {/* 2. Live Interactive Preview */}
      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Eye className="w-4 h-4 text-[#e4f222]" />
            <span className="font-semibold text-white">リアルタイムプレビュー</span>
          </div>
          <div className="flex items-center gap-3">
            <label className="flex items-center gap-1.5 cursor-pointer text-[#8a8f98] hover:text-white transition-colors">
              <input
                type="checkbox"
                checked={previewSpeaking}
                onChange={(e) => setPreviewSpeaking(e.target.checked)}
                className="w-3.5 h-3.5 rounded accent-[#e4f222]"
              />
              <span>発話中状態をシミュレート</span>
            </label>
            <button
              onClick={() => setPreviewText(previewText + " ")}
              className="text-[#8a8f98] hover:text-white"
              title="文字送りアニメーションを再生"
            >
              <RefreshCw className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Preview Frame with Checkered Background for Transparency */}
        <div
          className="relative w-full h-[240px] rounded-[10px] border border-[#23252a] overflow-hidden flex items-end p-6 select-none"
          style={{
            backgroundImage:
              "linear-gradient(45deg, #18191c 25%, transparent 25%), linear-gradient(-45deg, #18191c 25%, transparent 25%), linear-gradient(45deg, transparent 75%, #18191c 75%), linear-gradient(-45deg, transparent 75%, #18191c 75%)",
            backgroundSize: "20px 20px",
            backgroundPosition: "0 0, 0 10px, 10px -10px, -10px 0px",
            backgroundColor: "#0d0e10",
          }}
        >
          {/* Layout Container */}
          <div
            className={`w-full flex gap-4 items-end transition-all duration-300 ${
              settings.layout === "avatar_right"
                ? "flex-row-reverse"
                : settings.layout === "avatar_top"
                ? "flex-col items-start"
                : "flex-row"
            }`}
          >
            {/* Avatar Box (if not text_only and media set) */}
            {settings.layout !== "text_only" && (
              <div
                className="relative flex-shrink-0 flex items-center justify-center overflow-hidden bg-black/40 border border-white/10 shadow-lg"
                style={{
                  width: `${Math.min(130, settings.avatar_size * 0.7)}px`,
                  height: `${Math.min(130, settings.avatar_size * 0.7)}px`,
                  borderRadius: `${settings.avatar_border_radius}px`,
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
                      className="w-full h-full object-contain"
                    />
                  ) : (
                    <img
                      src={`http://127.0.0.1:${settings.port || 18085}/media?path=${encodeURIComponent(
                        activeMediaPath
                      )}`}
                      alt="Avatar"
                      className="w-full h-full object-contain"
                    />
                  )
                ) : (
                  <div className="flex flex-col items-center justify-center gap-1 text-[#8a8f98]">
                    <Film className="w-6 h-6 opacity-40" />
                    <span className="text-[10px] opacity-60">未設定</span>
                  </div>
                )}
                {/* Status indicator on avatar */}
                <div
                  className={`absolute top-1.5 right-1.5 w-2 h-2 rounded-full ${
                    previewSpeaking ? "bg-[#e4f222] shadow-[0_0_8px_#e4f222]" : "bg-[#8a8f98]/40"
                  }`}
                  title={previewSpeaking ? "発話中 (Talking)" : "待機中 (Idle)"}
                />
              </div>
            )}

            {/* Speech Bubble */}
            <div
              className="flex-1 max-w-[85%] border backdrop-blur-md shadow-2xl transition-all"
              style={{
                backgroundColor: settings.bubble_bg_color,
                borderColor: settings.bubble_border_color,
                borderRadius: `${settings.bubble_border_radius}px`,
                padding: `${settings.bubble_padding}px`,
              }}
            >
              <span
                style={{
                  fontFamily: settings.font_family,
                  fontSize: `${Math.max(16, settings.font_size * 0.65)}px`,
                  fontWeight: settings.font_weight,
                  color: settings.text_color,
                  WebkitTextStroke:
                    settings.stroke_width > 0
                      ? `${Math.max(1, settings.stroke_width * 0.7)}px ${settings.stroke_color}`
                      : "0",
                  textShadow: previewTextShadow,
                  lineHeight: "1.45",
                  letterSpacing: "0.03em",
                }}
              >
                {previewTypedText}
              </span>
              {settings.display_mode === "typewriter" && (
                <span className="inline-block w-1.5 h-3.5 bg-current ml-1 animate-pulse align-middle" />
              )}
            </div>
          </div>
        </div>
      </div>

      {/* 3. Motion Media (MP4 / GIF) */}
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
                className="flex items-center gap-1 px-3 py-1.5 rounded bg-[#23252a] hover:bg-[#2f3239] text-white text-xs whitespace-nowrap transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5 text-[#e4f222]" />
                <span>参照</span>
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
                className="flex items-center gap-1 px-3 py-1.5 rounded bg-[#23252a] hover:bg-[#2f3239] text-white text-xs whitespace-nowrap transition-colors"
              >
                <FolderOpen className="w-3.5 h-3.5 text-[#e4f222]" />
                <span>参照</span>
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* 4. Typography & Stroke (文字装飾) */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center gap-2 border-b border-[#23252a] pb-2">
          <Type className="w-4 h-4 text-[#e4f222]" />
          <h3 className="font-semibold text-white">フォント・文字装飾設定</h3>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Font Family */}
          <div className="flex flex-col gap-1.5">
            <label className="text-[#8a8f98] font-medium">フォント (Font Family)</label>
            <input
              type="text"
              value={settings.font_family}
              onChange={(e) => handleChange("font_family", e.target.value)}
              className="linear-input px-2.5 py-1.5 bg-[#0f1011] text-white text-xs"
            />
            <div className="flex flex-wrap gap-1 mt-1">
              {FONT_PRESETS.map((font) => (
                <button
                  key={font}
                  type="button"
                  onClick={() => handleChange("font_family", font)}
                  className={`px-2 py-0.5 rounded text-[10px] transition-colors ${
                    settings.font_family === font
                      ? "bg-[#e4f222]/20 text-[#e4f222] border border-[#e4f222]/40"
                      : "bg-[#23252a] text-[#8a8f98] hover:text-white"
                  }`}
                >
                  {font.split(",")[0]}
                </button>
              ))}
            </div>
          </div>

          {/* Font Size & Weight */}
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between">
                <label className="text-[#8a8f98] font-medium">サイズ (Font Size)</label>
                <span className="text-white font-mono">{settings.font_size}px</span>
              </div>
              <input
                type="range"
                min="16"
                max="72"
                step="2"
                value={settings.font_size}
                onChange={(e) => handleChange("font_size", Number(e.target.value))}
                className="w-full accent-[#e4f222] cursor-pointer"
              />
            </div>

            <div className="flex flex-col gap-1.5">
              <label className="text-[#8a8f98] font-medium">太さ (Weight)</label>
              <select
                value={settings.font_weight}
                onChange={(e) => handleChange("font_weight", e.target.value)}
                className="linear-input px-2 py-1.5 bg-[#0f1011] text-white text-xs"
              >
                <option value="normal">標準 (400)</option>
                <option value="600">中太 (600)</option>
                <option value="bold">太字 (700)</option>
                <option value="800">極太 (800)</option>
                <option value="900">超極太 (900)</option>
              </select>
            </div>
          </div>

          {/* Text Color & Stroke Color */}
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <label className="text-[#8a8f98] font-medium">文字色 (Color)</label>
              <div className="flex items-center gap-2">
                <input
                  type="color"
                  value={settings.text_color.startsWith("#") ? settings.text_color : "#ffffff"}
                  onChange={(e) => handleChange("text_color", e.target.value)}
                  className="w-8 h-8 rounded border-0 cursor-pointer bg-transparent"
                />
                <input
                  type="text"
                  value={settings.text_color}
                  onChange={(e) => handleChange("text_color", e.target.value)}
                  className="flex-1 linear-input px-2 py-1 bg-[#0f1011] text-white font-mono text-xs"
                />
              </div>
            </div>

            <div className="flex flex-col gap-1.5">
              <label className="text-[#8a8f98] font-medium">縁取り色 (Stroke)</label>
              <div className="flex items-center gap-2">
                <input
                  type="color"
                  value={settings.stroke_color.startsWith("#") ? settings.stroke_color : "#000000"}
                  onChange={(e) => handleChange("stroke_color", e.target.value)}
                  className="w-8 h-8 rounded border-0 cursor-pointer bg-transparent"
                />
                <input
                  type="text"
                  value={settings.stroke_color}
                  onChange={(e) => handleChange("stroke_color", e.target.value)}
                  className="flex-1 linear-input px-2 py-1 bg-[#0f1011] text-white font-mono text-xs"
                />
              </div>
            </div>
          </div>

          {/* Stroke Width & Shadow */}
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between">
                <label className="text-[#8a8f98] font-medium">縁取り幅 (Width)</label>
                <span className="text-white font-mono">{settings.stroke_width}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="12"
                step="1"
                value={settings.stroke_width}
                onChange={(e) => handleChange("stroke_width", Number(e.target.value))}
                className="w-full accent-[#e4f222] cursor-pointer"
              />
            </div>

            <div className="flex items-center justify-between p-2 rounded bg-[#0f1011] border border-[#23252a] mt-auto">
              <div className="flex flex-col">
                <span className="text-white font-medium">影効果 (Shadow)</span>
                <span className="text-[10px] text-[#8a8f98]">暗い背景での視認性向上</span>
              </div>
              <input
                type="checkbox"
                checked={settings.enable_shadow}
                onChange={(e) => handleChange("enable_shadow", e.target.checked)}
                className="w-4 h-4 rounded accent-[#e4f222] cursor-pointer"
              />
            </div>
          </div>
        </div>
      </div>

      {/* 5. Speech Bubble & Layout (吹き出し・配置) */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center gap-2 border-b border-[#23252a] pb-2">
          <Layout className="w-4 h-4 text-[#e4f222]" />
          <h3 className="font-semibold text-white">吹き出しスタイル・レイアウト設定</h3>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Layout Selection */}
          <div className="flex flex-col gap-1.5">
            <label className="text-[#8a8f98] font-medium">配置レイアウト (Layout)</label>
            <div className="grid grid-cols-2 gap-2">
              {[
                { id: "avatar_left", label: "アバター左 ➔ テキスト" },
                { id: "avatar_right", label: "テキスト ➔ アバター右" },
                { id: "avatar_top", label: "アバター上 ➔ テキスト下" },
                { id: "text_only", label: "テキストのみ (アバター非表示)" },
              ].map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => handleChange("layout", opt.id as any)}
                  className={`p-2 rounded-[6px] text-left text-xs transition-all ${
                    settings.layout === opt.id
                      ? "bg-[#e4f222]/15 text-[#e4f222] border border-[#e4f222]/50 font-medium"
                      : "bg-[#0f1011] text-[#8a8f98] border border-[#23252a] hover:text-white"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>

          {/* Avatar Size */}
          <div className="flex flex-col gap-3">
            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between">
                <label className="text-[#8a8f98] font-medium">アバター表示サイズ</label>
                <span className="text-white font-mono">{settings.avatar_size}px</span>
              </div>
              <input
                type="range"
                min="100"
                max="320"
                step="10"
                value={settings.avatar_size}
                onChange={(e) => handleChange("avatar_size", Number(e.target.value))}
                className="w-full accent-[#e4f222] cursor-pointer"
              />
            </div>

            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between">
                <label className="text-[#8a8f98] font-medium">アバターの角丸</label>
                <span className="text-white font-mono">{settings.avatar_border_radius}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="60"
                step="2"
                value={settings.avatar_border_radius}
                onChange={(e) => handleChange("avatar_border_radius", Number(e.target.value))}
                className="w-full accent-[#e4f222] cursor-pointer"
              />
            </div>
          </div>

          {/* Bubble Background Color */}
          <div className="flex flex-col gap-1.5">
            <label className="text-[#8a8f98] font-medium">吹き出し背景色 (CSS RGBA / Hex)</label>
            <input
              type="text"
              value={settings.bubble_bg_color}
              onChange={(e) => handleChange("bubble_bg_color", e.target.value)}
              className="linear-input px-2.5 py-1.5 bg-[#0f1011] text-white font-mono text-xs"
            />
            <div className="flex flex-wrap gap-1 mt-1">
              {[
                { label: "半透明ダーク", val: "rgba(15, 17, 23, 0.85)" },
                { label: "完全透過", val: "transparent" },
                { label: "漆黒", val: "rgba(0, 0, 0, 0.92)" },
                { label: "半透明ライト", val: "rgba(255, 255, 255, 0.2)" },
              ].map((p) => (
                <button
                  key={p.label}
                  type="button"
                  onClick={() => handleChange("bubble_bg_color", p.val)}
                  className="px-2 py-0.5 rounded text-[10px] bg-[#23252a] text-[#8a8f98] hover:text-white"
                >
                  {p.label}
                </button>
              ))}
            </div>
          </div>

          {/* Corner Radius & Padding */}
          <div className="grid grid-cols-2 gap-3">
            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between">
                <label className="text-[#8a8f98] font-medium">吹き出し角丸</label>
                <span className="text-white font-mono">{settings.bubble_border_radius}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="36"
                step="2"
                value={settings.bubble_border_radius}
                onChange={(e) => handleChange("bubble_border_radius", Number(e.target.value))}
                className="w-full accent-[#e4f222] cursor-pointer"
              />
            </div>

            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between">
                <label className="text-[#8a8f98] font-medium">内側余白 (Padding)</label>
                <span className="text-white font-mono">{settings.bubble_padding}px</span>
              </div>
              <input
                type="range"
                min="8"
                max="36"
                step="2"
                value={settings.bubble_padding}
                onChange={(e) => handleChange("bubble_padding", Number(e.target.value))}
                className="w-full accent-[#e4f222] cursor-pointer"
              />
            </div>
          </div>
        </div>
      </div>

      {/* 6. Animation & Timing (文字送り・消去ディレイ) */}
      <div className="p-4 rounded-[10px] bg-[#161718] border border-[#23252a] flex flex-col gap-4">
        <div className="flex items-center gap-2 border-b border-[#23252a] pb-2">
          <Clock className="w-4 h-4 text-[#e4f222]" />
          <h3 className="font-semibold text-white">アニメーション・消去タイミング設定</h3>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          {/* Display Mode */}
          <div className="flex flex-col gap-1.5">
            <label className="text-[#8a8f98] font-medium">表示アニメーション</label>
            <div className="grid grid-cols-2 gap-2">
              <button
                type="button"
                onClick={() => handleChange("display_mode", "typewriter")}
                className={`p-2 rounded-[6px] text-left text-xs transition-all ${
                  settings.display_mode === "typewriter"
                    ? "bg-[#e4f222]/15 text-[#e4f222] border border-[#e4f222]/50 font-medium"
                    : "bg-[#0f1011] text-[#8a8f98] border border-[#23252a] hover:text-white"
                }`}
              >
                タイプライター送り (文字送り)
              </button>
              <button
                type="button"
                onClick={() => handleChange("display_mode", "instant")}
                className={`p-2 rounded-[6px] text-left text-xs transition-all ${
                  settings.display_mode === "instant"
                    ? "bg-[#e4f222]/15 text-[#e4f222] border border-[#e4f222]/50 font-medium"
                    : "bg-[#0f1011] text-[#8a8f98] border border-[#23252a] hover:text-white"
                }`}
              >
                一括表示 (即座に表示)
              </button>
            </div>
          </div>

          {/* Typewriter Speed */}
          <div className="flex flex-col gap-1.5">
            <div className="flex justify-between">
              <label className="text-[#8a8f98] font-medium">文字送り速度 (Typewriter Speed)</label>
              <span className="text-white font-mono">{settings.typewriter_speed}ms / 文字</span>
            </div>
            <input
              type="range"
              min="15"
              max="90"
              step="5"
              value={settings.typewriter_speed}
              onChange={(e) => handleChange("typewriter_speed", Number(e.target.value))}
              disabled={settings.display_mode === "instant"}
              className={`w-full accent-[#e4f222] cursor-pointer ${
                settings.display_mode === "instant" ? "opacity-30 cursor-not-allowed" : ""
              }`}
            />
          </div>

          {/* Disappear Delay */}
          <div className="flex flex-col gap-1.5 md:col-span-2">
            <div className="flex justify-between">
              <label className="text-[#8a8f98] font-medium">
                発話終了後の非表示ディレイ (Hide Delay)
              </label>
              <span className="text-white font-mono">
                {settings.hide_delay_seconds < 0
                  ? "常時表示 (次の発話まで消さない)"
                  : `${settings.hide_delay_seconds} 秒後に自動消去`}
              </span>
            </div>
            <input
              type="range"
              min="-1"
              max="15"
              step="1"
              value={settings.hide_delay_seconds}
              onChange={(e) => handleChange("hide_delay_seconds", Number(e.target.value))}
              className="w-full accent-[#e4f222] cursor-pointer"
            />
            <span className="text-[10px] text-[#8a8f98]">
              ※ -1 に設定すると、次の発話があるまで字幕が消えずに残り続けます。
            </span>
          </div>
        </div>
      </div>

      {/* 7. Bottom Reset Controls */}
      <div className="flex items-center justify-between pt-2">
        <button
          type="button"
          onClick={handleResetDefaults}
          className="px-3 py-1.5 rounded text-xs text-[#8a8f98] hover:text-white hover:bg-[#23252a] transition-colors"
        >
          デフォルト設定に復元
        </button>

        <span className="text-[11px] text-[#27a644] flex items-center gap-1 font-medium">
          <Check className="w-3.5 h-3.5" />
          <span>設定はリアルタイムに自動保存＆OBSへ即時反映されます</span>
        </span>
      </div>
    </div>
  );
};
