import type React from "react";
import { useState, useEffect, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  X,
  Sliders,
  Radio,
  Cpu,
  BookOpen,
  MessageSquareCode,
  Copy,
  Check,
  Key,
  ExternalLink,
  Power,
  RefreshCw,
  HardDrive,
  Download,
  CheckCircle2,
  AlertTriangle,
  Loader2,
  XCircle,
  Info,
  Play,
  Tv,
} from "lucide-react";
import {
  type SkillsResponse,
  type PromptItem,
  type ModelStatus,
  type DownloadProgressEvent,
  GEMMA_MODEL_ID,
  GEMMA_TERMS_VERSION,
  GEMMA_TERMS_MODEL_SHA256,
  GEMMA_TERMS_SOURCE,
  type SetupStatus,
  hasValidGemmaTerms,
  type LocalSummaryState,
  type LocalSummaryStatus,
  type SummaryDecision,
  LOCAL_SUMMARY_TEST_TEXT,
} from "../../types";
import { normalizeLocalSummaryStatus } from "../../hooks/useAppState";
import { PromptsTab } from "./PromptsTab";
import { OverlayTab } from "./OverlayTab";

/** Presentation per backend summary state (spec §4: 稼働状態の表示). */
const LOCAL_SUMMARY_STATUS_VIEW: Record<
  LocalSummaryState,
  { label: string; tone: string; busy?: boolean }
> = {
  disabled: {
    label: "無効",
    tone: "text-[#8a8f98] bg-[#161718] border-[#23252a]",
  },
  model_missing: {
    label: "モデル未導入",
    tone: "text-amber-300 bg-amber-500/10 border-amber-500/30",
  },
  starting: {
    label: "起動中",
    tone: "text-cyan-400 bg-cyan-500/10 border-cyan-500/30",
    busy: true,
  },
  ready: {
    label: "待機中",
    tone: "text-[#4ade80] bg-[#27a644]/10 border-[#27a644]/30",
  },
  busy: {
    label: "要約中",
    tone: "text-amber-300 bg-amber-500/10 border-amber-500/30",
    busy: true,
  },
  error: {
    label: "エラー",
    tone: "text-red-400 bg-red-950/30 border-red-500/30",
  },
};

interface SettingsModalProps {
  isOpen: boolean;
  onClose: () => void;
  settings: Record<string, unknown>;
  onUpdateSetting: (
    key: string,
    value: unknown,
    options?: { throwOnError?: boolean },
  ) => Promise<void>;
  setupStatus?: SetupStatus | null;
  onRefreshSetupStatus?: () => Promise<SetupStatus | null>;
  discordDevices: string[];
  prompts?: PromptItem[];
  onSavePrompt?: (id: string, value: string) => Promise<boolean>;
  onResetPrompt?: (id: string) => Promise<boolean>;
  initialTab?:
    | "engines"
    | "models"
    | "prompts"
    | "twitch"
    | "preferences"
    | "blog_skills"
    | "overlay";
  onRefreshModelsStatus?: () => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  isOpen,
  onClose,
  settings,
  onUpdateSetting,
  setupStatus = null,
  onRefreshSetupStatus,
  discordDevices,
  prompts = [],
  onSavePrompt = async () => true,
  onResetPrompt = async () => true,
  initialTab = "engines",
  onRefreshModelsStatus,
}) => {
  const switchBusy = useRef(false);
  const [switching, setSwitching] = useState(false);
  const [switchMessage, setSwitchMessage] = useState("");
  const [workerStatus, setWorkerStatus] = useState<{device: string; ready: boolean} | null>(null);
  const [voicevoxSpeakers, setVoicevoxSpeakers] = useState<
    Array<{ id: number; name: string; style_name: string; label: string }>
  >([]);
  const [isLoadingSpeakers, setIsLoadingSpeakers] = useState(false);
  const [speakerLoadError, setSpeakerLoadError] = useState<string | null>(null);
  const fetchVoicevoxSpeakers = useCallback(async () => {
    setIsLoadingSpeakers(true);
    setSpeakerLoadError(null);
    try {
      const speakers = await invoke<
        Array<{ id: number; name: string; style_name: string; label: string }>
      >("get_voicevox_speakers", {
        voicevoxUrl:
          typeof settings.voicevox_url === "string" && settings.voicevox_url.trim()
            ? settings.voicevox_url.trim()
            : null,
      });
      setVoicevoxSpeakers(Array.isArray(speakers) ? speakers : []);
    } catch (error) {
      setSpeakerLoadError(String(error));
    } finally {
      setIsLoadingSpeakers(false);
    }
  }, [settings.voicevox_url]);
  useEffect(() => {
    if (!isOpen) return;
    if ((settings.tts_engine || "voicevox") === "voicevox") {
      void fetchVoicevoxSpeakers();
    }
  }, [isOpen, settings.tts_engine, fetchVoicevoxSpeakers]);
  const refreshWhisperStatus = async () => {
    try { setWorkerStatus(await invoke("get_whisper_status")); }
    catch { setWorkerStatus(null); }
  };
  useEffect(() => {
    if (!isOpen) return;
    void refreshWhisperStatus();
    const timer = setInterval(() => void refreshWhisperStatus(), 1000);
    return () => clearInterval(timer);
  }, [isOpen]);
  const switchWhisper = async (device: "cpu" | "cuda") => {
    if (switchBusy.current) return;
    switchBusy.current = true;
    setSwitching(true);
    setSwitchMessage(`Switching to ${device === "cpu" ? "CPU" : "GPU"}...`);
    try {
      await onUpdateSetting("whisper_device", device, { throwOnError: true });
      setSwitchMessage("Restarting / Warming up...");
      await invoke("restart_whisper");
      await refreshWhisperStatus();
      setSwitchMessage("Warmup complete");
    } catch (error) {
      await refreshWhisperStatus();
      setSwitchMessage(`Switch failed: ${String(error)} — 再試行できます`);
    } finally {
      switchBusy.current = false;
      setSwitching(false);
    }
  };
  const [activeTab, setActiveTab] = useState<
    "engines" | "models" | "prompts" | "twitch" | "preferences" | "blog_skills" | "overlay"
  >(initialTab);
  const [skillsData, setSkillsData] = useState<SkillsResponse | null>(null);
  const [editingSkillId, setEditingSkillId] = useState<string | null>(null);
  const [editingSkillContent, setEditingSkillContent] = useState<string>("");
  const [isSavingSkill, setIsSavingSkill] = useState<boolean>(false);

  // モデル管理 state
  const [modelsList, setModelsList] = useState<ModelStatus[]>([]);
  const [downloadProgressMap, setDownloadProgressMap] = useState<
    Record<string, DownloadProgressEvent>
  >({});
  const [isRefreshingModels, setIsRefreshingModels] = useState<boolean>(false);
  const [geminiModelOptions, setGeminiModelOptions] = useState<string[]>([]);
  const [loadingGeminiModels, setLoadingGeminiModels] =
    useState<boolean>(false);
  const [geminiModelsError, setGeminiModelsError] = useState<string | null>(
    null,
  );

  const refreshGeminiModels = async () => {
    setLoadingGeminiModels(true);
    setGeminiModelsError(null);
    try {
      const models = await invoke<string[]>("gemini_list_models");
      setGeminiModelOptions(models);
    } catch (e) {
      setGeminiModelsError(
        typeof e === "string" ? e : e instanceof Error ? e.message : String(e),
      );
    } finally {
      setLoadingGeminiModels(false);
    }
  };

  useEffect(() => {
    if (isOpen && initialTab === "models") {
      void refreshGeminiModels();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, initialTab]);

  const geminiModelValue = String(settings.gemini_model || "latest");
  const needsManualGeminiModel =
    geminiModelValue !== "latest" &&
    !geminiModelOptions.includes(geminiModelValue);
  const blogGeminiModelValue = String(settings.blog_gemini_model || "");
  const needsManualBlogGeminiModel =
    blogGeminiModelValue !== "" &&
    blogGeminiModelValue !== "latest" &&
    !geminiModelOptions.includes(blogGeminiModelValue);

  // API Key 入力 state (暗号化ストア credentials.enc への保存用)
  const [geminiApiKeyInput, setGeminiApiKeyInput] = useState<string>("");
  const [braveApiKeyInput, setBraveApiKeyInput] = useState<string>("");
  const [showGeminiKey, setShowGeminiKey] = useState<boolean>(false);
  const [showBraveKey, setShowBraveKey] = useState<boolean>(false);
  const [savingApiKey, setSavingApiKey] = useState<"gemini" | "brave" | null>(
    null,
  );
  const [apiKeyMessage, setApiKeyMessage] = useState<string>("");

  const handleSaveApiKey = async (
    kind: "gemini" | "brave",
    value: string,
  ) => {
    const settingKey = kind === "gemini" ? "gemini_api_key" : "brave_api_key";
    setSavingApiKey(kind);
    setApiKeyMessage("");
    try {
      await onUpdateSetting(settingKey, value.trim(), { throwOnError: true });
      if (kind === "gemini") setGeminiApiKeyInput("");
      else setBraveApiKeyInput("");
      setApiKeyMessage(
        value.trim()
          ? `${kind === "gemini" ? "Gemini" : "Brave"} APIキーを暗号化保存しました`
          : `${kind === "gemini" ? "Gemini" : "Brave"} APIキーを削除しました`,
      );
    } catch (e) {
      setApiKeyMessage(`保存に失敗しました: ${String(e)}`);
    } finally {
      setSavingApiKey(null);
    }
  };

  // ローカル記憶要約 (Gemma) state
  const [localSummaryStatus, setLocalSummaryStatus] =
    useState<LocalSummaryStatus | null>(null);
  const [isUnloadingSummaryModel, setIsUnloadingSummaryModel] =
    useState<boolean>(false);
  const [isRunningSummaryTest, setIsRunningSummaryTest] =
    useState<boolean>(false);
  const [summaryTestResult, setSummaryTestResult] = useState<{
    decision: SummaryDecision | null;
    error: string | null;
  } | null>(null);
  const mountedRef = useRef(true);
  const normalizePercent = (value: unknown): number => {
    if (typeof value !== "number" || !Number.isFinite(value)) return 0;
    return Math.max(0, Math.min(100, value));
  };

  // Sup-SimCSE is no longer part of the supported model set. Keep the UI
  // defensive for older Rust binaries that may still return it.
  const isHiddenModel = (model: ModelStatus): boolean => {
    const modelKey = `${model.id} ${model.name} ${model.hf_repo}`.toLowerCase();
    return modelKey.includes("sup-simcse") || modelKey.includes("sup_simcse");
  };

  const fetchModels = useCallback(async () => {
    setIsRefreshingModels(true);
    try {
      const list = await invoke<ModelStatus[]>("get_models_status", {
        customDir: null,
      });
      if (!mountedRef.current) return;
      setModelsList(list.filter((model) => !isHiddenModel(model)));
      onRefreshModelsStatus?.();
    } catch (e) {
      console.error("Failed to fetch models status:", e);
    } finally {
      if (mountedRef.current) setIsRefreshingModels(false);
    }
  }, [onRefreshModelsStatus]);

  useEffect(
    () => () => {
      mountedRef.current = false;
    },
    [],
  );

  // 記憶要約の稼働状態を取得。コマンドは統合フェーズで登録されるため、
  // 未登録のビルドでは失敗を握りつぶして UI をクラッシュさせない。
  const refreshLocalSummaryStatus = useCallback(async () => {
    try {
      const status = normalizeLocalSummaryStatus(
        await invoke<unknown>("get_local_summary_status"),
      );
      if (!mountedRef.current) return;
      // 不正な形状は無視し、直前の正常な表示を維持する。
      if (status) setLocalSummaryStatus(status);
    } catch (error) {
      console.error("Failed to fetch local summary status:", error);
    }
  }, []);

  useEffect(() => {
    if (isOpen) void refreshLocalSummaryStatus();
  }, [isOpen, refreshLocalSummaryStatus]);

  // 稼働状態イベントのリスナー（バックエンドからの状態変化を反映する）
  useEffect(() => {
    let disposed = false;
    const unlistenFns: Array<() => void> = [];
    void (async () => {
      try {
        const remove = await listen<LocalSummaryStatus>(
          "local-summary-status",
          (event) => {
            if (disposed) return;
            const next = normalizeLocalSummaryStatus(event.payload);
            // 不正なペイロードは無視して現在の稼働状態表示を維持する。
            if (!next) return;
            setLocalSummaryStatus(next);
          },
        );
        if (disposed) remove();
        else unlistenFns.push(remove);
      } catch (error) {
        console.error("Failed to listen for local summary status:", error);
      }
    })();
    return () => {
      disposed = true;
      unlistenFns.splice(0).forEach((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    if (isOpen) {
      setActiveTab(initialTab);
      fetchModels();
      invoke<SkillsResponse>("list_skills")
        .then((data) => setSkillsData(data))
        .catch((err) => console.error("Failed to fetch skills:", err));
    }
  }, [isOpen, initialTab, fetchModels]);

  // ダウンロード進捗イベントのリスナー
  useEffect(() => {
    let disposed = false;
    const unlistenFns: Array<() => void> = [];
    const once = (remove: () => void) => {
      let called = false;
      return () => {
        if (called) return;
        called = true;
        remove();
      };
    };
    void (async () => {
      try {
        const remove = once(
          await listen<DownloadProgressEvent>("download_progress", (event) => {
            if (disposed) return;
            const payload = event.payload;
            if (!payload || typeof payload.model_id !== "string") return;
            const percent = normalizePercent(payload.percent);
            const normalizedPayload = { ...payload, percent };
            setDownloadProgressMap((prev) => ({
              ...prev,
              [payload.model_id]: normalizedPayload,
            }));

            if (
              payload.status === "completed" ||
              payload.status === "error" ||
              payload.status === "cancelled"
            ) {
              void fetchModels();
            }
          }),
        );
        if (disposed) remove();
        else unlistenFns.push(remove);
      } catch (error) {
        console.error("Failed to listen for model downloads:", error);
      }
    })();

    return () => {
      disposed = true;
      unlistenFns.splice(0).forEach((unlisten) => unlisten());
    };
  }, [fetchModels]);

  if (!isOpen) return null;

  const handleToggleSkill = async (skillId: string, enabled: boolean) => {
    if (!skillsData) return;
    const currentEnabled = skillsData.enabled_skills || [];
    const nextEnabled = enabled
      ? [...currentEnabled, skillId]
      : currentEnabled.filter((id) => id !== skillId);

    setSkillsData({ ...skillsData, enabled_skills: nextEnabled });
    await onUpdateSetting("enabled_blog_skills", nextEnabled);
  };

  const handleStartEditSkill = async (skillId: string) => {
    try {
      const content = await invoke<string>("get_skill_content", {
        id: skillId,
      });
      setEditingSkillId(skillId);
      setEditingSkillContent(content);
    } catch (e) {
      console.error("Failed to get skill content:", e);
    }
  };

  const handleSaveSkillContent = async () => {
    if (!editingSkillId) return;
    setIsSavingSkill(true);
    try {
      const updated = await invoke<SkillsResponse>("save_skill_content", {
        id: editingSkillId,
        content: editingSkillContent,
      });
      setSkillsData(updated);
      setEditingSkillId(null);
    } catch (e) {
      console.error("Failed to save skill content:", e);
    } finally {
      setIsSavingSkill(false);
    }
  };

  const handleStartDownloadModel = async (modelId: string) => {
    try {
      if (modelId === GEMMA_MODEL_ID) {
        const hasCurrentGemmaTerms = hasValidGemmaTerms(settings);
        if (!hasCurrentGemmaTerms) {
          const accepted = window.confirm(
            "Gemmaモデルをダウンロードする前に利用規約を確認してください。\n\nhttps://ai.google.dev/gemma/terms\n\n規約を確認し、同意してダウンロードを開始しますか？",
          );
          if (!accepted) return;
          await onUpdateSetting("gemma_terms_accepted", true, {
            throwOnError: true,
          });
          await onUpdateSetting("gemma_terms_version", GEMMA_TERMS_VERSION, {
            throwOnError: true,
          });
          await onUpdateSetting(
            "gemma_terms_model_sha256",
            GEMMA_TERMS_MODEL_SHA256,
            { throwOnError: true },
          );
          await onUpdateSetting("gemma_terms_source", GEMMA_TERMS_SOURCE, {
            throwOnError: true,
          });
        }
        // RuntimeStatus is authoritative after persistence. required_models_ready
        // may remain false here because this action is downloading that model.
        const refreshedStatus = onRefreshSetupStatus
          ? await onRefreshSetupStatus()
          : setupStatus;
        const setupActionAllowed = Boolean(
          refreshedStatus &&
            refreshedStatus.ready === false &&
            refreshedStatus.setup_required === true &&
            !refreshedStatus.error &&
            hasValidGemmaTerms(refreshedStatus),
        );
        if (!setupActionAllowed) {
          throw new Error(
            "Gemma Terms またはランタイムセットアップ状態を確認できないため、ダウンロードを開始できません。",
          );
        }
      }
      setDownloadProgressMap((prev) => ({
        ...prev,
        [modelId]: {
          model_id: modelId,
          current_bytes: 0,
          total_bytes: 100,
          speed_mbps: 0,
          percent: 0,
          status: "downloading",
        },
      }));
      await invoke("download_model", {
        modelId,
        customDir: null,
      });
    } catch (e) {
      console.error(`Failed to start download for ${modelId}:`, e);
      setDownloadProgressMap((prev) => ({
        ...prev,
        [modelId]: {
          ...(prev[modelId] || {
            model_id: modelId,
            current_bytes: 0,
            total_bytes: 0,
            speed_mbps: 0,
            percent: 0,
          }),
          status: "error",
          error_message: String(e),
        },
      }));
    }
  };

  const handleUnloadSummaryModel = async () => {
    setIsUnloadingSummaryModel(true);
    try {
      await invoke("unload_local_summary_model");
    } catch (e) {
      console.error("Failed to unload local summary model:", e);
    } finally {
      setIsUnloadingSummaryModel(false);
      void refreshLocalSummaryStatus();
    }
  };

  const handleRunSummaryTest = async () => {
    setIsRunningSummaryTest(true);
    setSummaryTestResult(null);
    try {
      const rawDecision = await invoke<SummaryDecision>("test_local_summary", {
        text: LOCAL_SUMMARY_TEST_TEXT,
      });
      if (!mountedRef.current) return;
      setSummaryTestResult({
        decision: {
          should_store: rawDecision?.should_store === true,
          summary:
            typeof rawDecision?.summary === "string"
              ? rawDecision.summary
              : null,
        },
        error: null,
      });
    } catch (e) {
      console.error("Failed to run local summary test:", e);
      if (mountedRef.current)
        setSummaryTestResult({ decision: null, error: String(e) });
    } finally {
      if (mountedRef.current) setIsRunningSummaryTest(false);
    }
  };

  const handleCancelDownloadModel = async (modelId: string) => {
    try {
      await invoke("cancel_download_model", { modelId });
      setDownloadProgressMap((prev) => ({
        ...prev,
        [modelId]: {
          ...(prev[modelId] || {
            model_id: modelId,
            current_bytes: 0,
            total_bytes: 100,
            speed_mbps: 0,
            percent: 0,
          }),
          status: "cancelled",
        },
      }));
    } catch (e) {
      console.error(`Failed to cancel download for ${modelId}:`, e);
      setDownloadProgressMap((prev) => ({
        ...prev,
        [modelId]: {
          ...(prev[modelId] || {
            model_id: modelId,
            current_bytes: 0,
            total_bytes: 0,
            speed_mbps: 0,
            percent: 0,
          }),
          status: "error",
          error_message: `キャンセルに失敗しました: ${String(e)}`,
        },
      }));
    }
  };

  const handleDownloadAllMissing = async () => {
    const missing = modelsList.filter((m) => m.required && !m.is_installed);
    for (const m of missing) {
      const currentProg = downloadProgressMap[m.id];
      if (!currentProg || currentProg.status !== "downloading") {
        await handleStartDownloadModel(m.id);
      }
    }
  };

  const requiredModels = modelsList.filter((model) => model.required);
  const optionalModels = modelsList.filter((model) => !model.required);
  const requiredReady = requiredModels.filter(
    (model) => model.is_installed,
  ).length;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-sm animate-fade-in select-none">
      <div className="w-[840px] max-h-[88vh] bg-[#0f1011] border border-[#23252a] rounded-[12px] shadow-2xl flex flex-col overflow-hidden">
        {/* ヘッダー */}
        <div className="px-5 py-3.5 border-b border-[#23252a] flex items-center justify-between bg-[#161718]">
          <div className="flex items-center gap-2">
            <Sliders className="w-4 h-4 text-[#e4f222]" />
            <h2 className="text-sm font-semibold text-white">Settings</h2>
          </div>
          <button
            onClick={onClose}
            className="p-1 text-[#8a8f98] hover:text-white hover:bg-[#23252a] rounded transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* タブバー */}
        <div className="px-5 border-b border-[#23252a] flex gap-4 bg-[#0f1011]">
          {[
            { id: "engines", label: "Engines", icon: Cpu },
            { id: "models", label: "Models", icon: HardDrive },
            { id: "prompts", label: "System Prompts", icon: MessageSquareCode },
            { id: "twitch", label: "Twitch", icon: Radio },
            { id: "preferences", label: "Preferences", icon: Sliders },
            { id: "blog_skills", label: "Blog & Skills", icon: BookOpen },
            { id: "overlay", label: "OBS Overlay", icon: Tv },
          ].map((tab) => {
            const Icon = tab.icon;
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                onClick={() => setActiveTab(tab.id as any)}
                className={`flex items-center gap-1.5 py-2.5 text-xs font-medium border-b-2 transition-all ${
                  isActive
                    ? "border-[#e4f222] text-[#e4f222]"
                    : "border-transparent text-[#8a8f98] hover:text-[#d0d6e0]"
                }`}
              >
                <Icon className="w-3.5 h-3.5" />
                <span>{tab.label}</span>
              </button>
            );
          })}
        </div>

        {/* コンテンツエリア */}
        <div className="flex-1 p-5 overflow-y-auto flex flex-col gap-4 text-xs">
          {/* 1. Engines タブ */}
          {activeTab === "engines" && (
            <div className="flex flex-col gap-4">
              {/* TTS Engine */}
              <div className="flex flex-col gap-1.5">
                <label className="text-[#8a8f98] font-medium">
                  TTS Engine (音声合成)
                </label>
                <select
                  value={String(settings.tts_engine || "voicevox")}
                  onChange={(e) =>
                    onUpdateSetting("tts_engine", e.target.value)
                  }
                  className="linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
                >
                  <option
                    value="voicevox"
                    className="bg-[#161718] text-[#d0d6e0]"
                  >
                    VOICEVOX (Local)
                  </option>
                  <option
                    value="gemini"
                    className="bg-[#161718] text-[#d0d6e0]"
                  >
                    Gemini Live TTS (Cloud)
                  </option>
                  <option
                    value="style_bert_vits2"
                    className="bg-[#161718] text-[#d0d6e0]"
                  >
                    Style-Bert-VITS2 (Local Server)
                  </option>
                </select>
              </div>
              {String(settings.tts_engine || "voicevox") === "voicevox" && (
                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between">
                    <label className="text-[#8a8f98] font-medium">
                      VOICEVOX 話者 (Speaker)
                    </label>
                    <button
                      type="button"
                      onClick={() => void fetchVoicevoxSpeakers()}
                      disabled={isLoadingSpeakers}
                      className="flex items-center gap-1 text-[11px] text-[#8a8f98] hover:text-[#f7f8f8] disabled:opacity-50 transition-colors"
                      title="VOICEVOXから話者一覧を再読み込み"
                    >
                      <RefreshCw
                        className={`w-3 h-3 ${isLoadingSpeakers ? "animate-spin" : ""}`}
                      />
                      <span>再読み込み</span>
                    </button>
                  </div>
                  <select
                    value={Number(settings.speaker_id ?? 46)}
                    onChange={(e) =>
                      onUpdateSetting("speaker_id", Number(e.target.value))
                    }
                    className="linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
                  >
                    {!voicevoxSpeakers.some(
                      (s) => s.id === Number(settings.speaker_id ?? 46),
                    ) && (
                      <option
                        value={Number(settings.speaker_id ?? 46)}
                        className="bg-[#161718] text-[#d0d6e0]"
                      >
                        {`Speaker ID: ${Number(settings.speaker_id ?? 46)}`}
                      </option>
                    )}
                    {voicevoxSpeakers.map((speaker) => (
                      <option
                        key={speaker.id}
                        value={speaker.id}
                        className="bg-[#161718] text-[#d0d6e0]"
                      >
                        {speaker.label}
                      </option>
                    ))}
                  </select>
                  {speakerLoadError && (
                    <span className="text-[11px] text-amber-400">
                      VOICEVOX話者一覧の取得に失敗しました（VOICEVOXが起動しているか確認してください）
                    </span>
                  )}
                </div>
              )}

              {/* ASR Engine */}
              <div className="flex flex-col gap-1.5">
                <label className="text-[#8a8f98] font-medium">
                  ASR Engine (Whisper Model)
                </label>
                <select
                  value={String(settings.asr_engine || "kotoba")}
                  onChange={(e) =>
                    onUpdateSetting("asr_engine", e.target.value)
                  }
                  className="linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
                >
                  <option
                    value="kotoba"
                    className="bg-[#161718] text-[#d0d6e0]"
                  >
                    Kotoba-Whisper-v2.0-faster (High Precision Japanese ASR)
                  </option>
                </select>
              </div>

              {/* Preload Whisper on Startup Option */}
              <div className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#161718] border border-[#23252a]">
                <div className="flex flex-col gap-0.5">
                  <span className="text-xs text-white font-medium">
                    起動時にWhisperモデルを事前ロード (高速ウォームアップ)
                  </span>
                  <span className="text-[10px] text-[#8a8f98]">
                    GUI起動直後にバックグラウンドで重みをロードし、最初の発話からゼロ遅延で認識
                  </span>
                </div>
                <input
                  type="checkbox"
                  checked={settings.preload_whisper_on_startup !== false}
                  onChange={(e) =>
                    onUpdateSetting(
                      "preload_whisper_on_startup",
                      e.target.checked,
                    )
                  }
                  className="w-4 h-4 rounded border-[#383b3f] bg-[#0f1011] text-[#e4f222] focus:ring-0 cursor-pointer"
                />
              </div>

              <div className="p-2.5 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <div className="text-white font-medium">Whisper 実行モード</div>
                <div className="flex gap-2 mt-2">
                  {(["cuda", "cpu"] as const).map(device => (
                    <button key={device} aria-label={`Whisper ${device === "cuda" ? "GPU" : "CPU"}`}
                      aria-pressed={(settings.whisper_device === "cpu" ? "cpu" : "cuda") === device}
                      className={(settings.whisper_device === "cpu" ? "cpu" : "cuda") === device ? "linear-btn-primary px-3 py-1" : "linear-btn-ghost px-3 py-1"}
                      disabled={switching}
                      onClick={() => switchWhisper(device)}>
                      {device === "cuda" ? "GPU" : "CPU"}
                    </button>
                  ))}
                </div>
                <p role="status" className="text-[11px] text-[#8a8f98] mt-2">
                  Selected: {settings.whisper_device === "cpu" ? "CPU" : "GPU"} / Running: {workerStatus?.ready ? (workerStatus.device === "cpu" ? `CPU${settings.whisper_device !== "cpu" ? " (Fallback)" : ""} Ready` : "GPU Ready") : "Unavailable / Warming up"}
                  {switchMessage && <span className="block">{switchMessage}</span>}
                </p>
              </div>

              <label className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#08090a] border border-[#23252a] cursor-pointer">
                <div>
                  <div className="text-white font-medium">
                    Auto-Restart Slow Whisper (遅延自動検知＆再起動)
                  </div>
                  <div className="text-[11px] text-[#62666d]">
                    VRAM 蓄積による Whisper の推論遅延（&gt;
                    2.5秒）を検知した際、GPU ワーカーを自動再起動して VRAM
                    と速度を回復します（手動/自動切り替え可能）
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={settings.auto_restart_whisper !== false}
                  onChange={(e) =>
                    onUpdateSetting("auto_restart_whisper", e.target.checked)
                  }
                  className="w-4 h-4 rounded accent-[#e4f222]"
                />
              </label>

              {/* Wake Word Engine */}
              <div className="flex flex-col gap-1.5">
                <label className="text-[#8a8f98] font-medium">
                  Wake Word Engine
                </label>
                <select
                  value="whisper_vad"
                  onChange={(e) =>
                    onUpdateSetting("wake_word_engine", e.target.value)
                  }
                  className="linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
                >
                  <option
                    value="whisper_vad"
                    className="bg-[#161718] text-[#d0d6e0]"
                  >
                    Whisper VAD (無音検出)
                  </option>
                </select>
                <span className="text-[10px] text-[#62666d]">
                  openWakeWordは現在未実装のため、Whisper VADを使用します。
                </span>
              </div>

              {/* Whisper VAD Wake Words 設定 (カンマ区切り編集) */}
              <div className="flex flex-col gap-1.5 bg-[#0f1011] p-3 rounded-[6px] border border-[#23252a]">
                <div className="flex items-center justify-between">
                  <label className="text-[#8a8f98] font-medium">
                    Whisper VAD Wake Words (カンマ区切り)
                  </label>
                  <span className="text-[10px] text-[#525866]">
                    複数単語指定可能
                  </span>
                </div>
                <input
                  type="text"
                  value={String(
                    settings.custom_wake_words ??
                      "ねえぐり, ねぐり, ネグリ, ねーぐり, ねぇぐり, ね〜ぐり, neguri",
                  )}
                  onChange={(e) =>
                    onUpdateSetting("custom_wake_words", e.target.value)
                  }
                  placeholder="例: ねえぐり, ねぐり, ネグリ, neguri, アシスタント"
                  className="linear-input py-1.5 px-2 bg-[#161718] text-[#d0d6e0] font-mono text-[11px] border border-[#2a2e37] focus:border-[#e4f222]"
                />
                <span className="text-[10px] text-[#62666d]">
                  Whisper VADモードで呼びかけとして検知する単語をカンマ（,
                  または 、）区切りで追加・編集できます。
                </span>
              </div>

              {/* Discord Audio Device */}
              <div className="flex flex-col gap-1.5">
                <label className="text-[#8a8f98] font-medium">
                  Discord Capture Device
                </label>
                <select
                  value={String(
                    settings.discord_audio_device ||
                      "Auto (Discord App / System Loopback)",
                  )}
                  onChange={(e) =>
                    onUpdateSetting("discord_audio_device", e.target.value)
                  }
                  className="linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
                >
                  {discordDevices.map((dev) => (
                    <option
                      key={dev}
                      value={dev}
                      className="bg-[#161718] text-[#d0d6e0]"
                    >
                      {dev}
                    </option>
                  ))}
                </select>
              </div>

              {/* API Keys (Gemini / Brave Search) */}
              <div className="p-3 rounded-[8px] bg-[#08090a] border border-[#23252a] flex flex-col gap-3">
                <div className="flex items-center gap-2 text-white font-semibold">
                  <Key className="w-3.5 h-3.5 text-[#e4f222]" />
                  <span>API Keys (credentials.enc 暗号化保存)</span>
                </div>

                {/* Gemini API Key */}
                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between">
                    <label className="text-[#8a8f98] font-medium">
                      Gemini API Key
                    </label>
                    <span
                      className={`text-[10px] px-1.5 py-0.5 rounded border ${
                        settings.has_gemini_api_key
                          ? "text-[#4ade80] bg-[#27a644]/10 border-[#27a644]/30"
                          : "text-[#8a8f98] bg-[#161718] border-[#23252a]"
                      }`}
                    >
                      {settings.has_gemini_api_key
                        ? "設定済み"
                        : "未設定 (.env参照)"}
                    </span>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <input
                      type={showGeminiKey ? "text" : "password"}
                      value={geminiApiKeyInput}
                      onChange={(e) => setGeminiApiKeyInput(e.target.value)}
                      placeholder="AIza... (カンマ区切りで複数登録可)"
                      className="flex-1 linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs"
                    />
                    <button
                      type="button"
                      onClick={() => setShowGeminiKey((v) => !v)}
                      className="px-2 py-1.5 rounded text-[11px] bg-[#161718] border border-[#2a2e36] text-[#8a8f98] hover:text-white"
                    >
                      {showGeminiKey ? "隠す" : "表示"}
                    </button>
                    <button
                      type="button"
                      disabled={
                        savingApiKey !== null || !geminiApiKeyInput.trim()
                      }
                      onClick={() =>
                        void handleSaveApiKey("gemini", geminiApiKeyInput)
                      }
                      className="px-2.5 py-1.5 rounded text-[11px] font-medium bg-[#e4f222] text-black hover:bg-[#d5e31d] disabled:opacity-40"
                    >
                      {savingApiKey === "gemini" ? "保存中..." : "保存"}
                    </button>
                    {Boolean(settings.has_gemini_api_key) && (
                      <button
                        type="button"
                        disabled={savingApiKey !== null}
                        onClick={() => void handleSaveApiKey("gemini", "")}
                        className="px-2 py-1.5 rounded text-[11px] bg-[#161718] border border-red-500/30 text-red-400 hover:bg-red-950/30 disabled:opacity-40"
                      >
                        削除
                      </button>
                    )}
                  </div>
                </div>

                {/* Brave Search API Key */}
                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between">
                    <label className="text-[#8a8f98] font-medium">
                      Brave Search API Key (任意)
                    </label>
                    <span
                      className={`text-[10px] px-1.5 py-0.5 rounded border ${
                        settings.has_brave_api_key
                          ? "text-[#4ade80] bg-[#27a644]/10 border-[#27a644]/30"
                          : "text-[#8a8f98] bg-[#161718] border-[#23252a]"
                      }`}
                    >
                      {settings.has_brave_api_key
                        ? "設定済み"
                        : "未設定 (.env参照)"}
                    </span>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <input
                      type={showBraveKey ? "text" : "password"}
                      value={braveApiKeyInput}
                      onChange={(e) => setBraveApiKeyInput(e.target.value)}
                      placeholder="BSA..."
                      className="flex-1 linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs"
                    />
                    <button
                      type="button"
                      onClick={() => setShowBraveKey((v) => !v)}
                      className="px-2 py-1.5 rounded text-[11px] bg-[#161718] border border-[#2a2e36] text-[#8a8f98] hover:text-white"
                    >
                      {showBraveKey ? "隠す" : "表示"}
                    </button>
                    <button
                      type="button"
                      disabled={
                        savingApiKey !== null || !braveApiKeyInput.trim()
                      }
                      onClick={() =>
                        void handleSaveApiKey("brave", braveApiKeyInput)
                      }
                      className="px-2.5 py-1.5 rounded text-[11px] font-medium bg-[#e4f222] text-black hover:bg-[#d5e31d] disabled:opacity-40"
                    >
                      {savingApiKey === "brave" ? "保存中..." : "保存"}
                    </button>
                    {Boolean(settings.has_brave_api_key) && (
                      <button
                        type="button"
                        disabled={savingApiKey !== null}
                        onClick={() => void handleSaveApiKey("brave", "")}
                        className="px-2 py-1.5 rounded text-[11px] bg-[#161718] border border-red-500/30 text-red-400 hover:bg-red-950/30 disabled:opacity-40"
                      >
                        削除
                      </button>
                    )}
                  </div>
                </div>

                {apiKeyMessage && (
                  <div className="text-[11px] text-[#4ade80]">
                    {apiKeyMessage}
                  </div>
                )}
                <div className="text-[10px] text-[#62666d] leading-relaxed">
                  保存したキーは Windows DPAPI で暗号化され EXE 隣の{" "}
                  <span className="font-mono">credentials.enc</span>{" "}
                  に保存されます（セキュリティ保護のため既存のキー値は画面に表示されません）。
                </div>
              </div>
            </div>
          )}

          {/* 2. Models タブ */}
          {activeTab === "models" && (
            <div className="flex flex-col gap-4">
              {/* Gemini 応答モデル (ListModels から取得して選択) */}
              <div className="p-3 rounded-[8px] bg-[#08090a] border border-[#23252a] flex flex-col gap-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-white font-semibold">
                    Gemini 応答モデル（アシスタント応答・自動実況）
                  </span>
                  <button
                    type="button"
                    onClick={() => void refreshGeminiModels()}
                    disabled={loadingGeminiModels}
                    className="px-2 py-1 rounded text-[10px] font-medium bg-[#16181b] border border-[#2a2e36] text-[#8a8f98] hover:text-white disabled:opacity-50"
                  >
                    {loadingGeminiModels ? "取得中..." : "モデル一覧を再取得"}
                  </button>
                </div>
                <select
                  value={geminiModelValue}
                  onChange={(e) =>
                    onUpdateSetting("gemini_model", e.target.value)
                  }
                  disabled={loadingGeminiModels}
                  className="w-full px-2.5 py-2 rounded-[6px] bg-[#0f1011] border border-[#2a2e36] text-xs text-white"
                >
                  <option value="latest">最新モデルを自動選択 (推奨)</option>
                  {needsManualGeminiModel && (
                    <option value={geminiModelValue}>
                      {geminiModelValue} (手動設定)
                    </option>
                  )}
                  {geminiModelOptions.map((model) => (
                    <option key={model} value={model}>
                      {model}
                    </option>
                  ))}
                </select>
                {geminiModelsError && (
                  <div className="text-[10px] text-[#eb5757] leading-relaxed">
                    モデル一覧の取得に失敗しました: {geminiModelsError}
                    <div className="mt-1.5 text-[#8a8f98]">
                      手動でモデル名を入力してください:
                      <input
                        value={
                          geminiModelValue === "latest" ? "" : geminiModelValue
                        }
                        onChange={(e) =>
                          onUpdateSetting("gemini_model", e.target.value)
                        }
                        placeholder="gemini-2.5-flash"
                        className="mt-1 w-full px-2 py-1 rounded bg-[#0f1011] border border-[#2a2e36] text-xs text-white font-mono"
                      />
                    </div>
                  </div>
                )}
                <div className="text-[11px] text-[#62666d] leading-relaxed">
                  通常の会話応答・自動実況で使用するモデルです。「最新モデルを自動選択」は
                  Gemini API のモデル一覧から最新のモデルを使用します。
                </div>
              </div>

              {/* ブログ作成用 Gemini モデル */}
              <div className="p-3 rounded-[8px] bg-[#08090a] border border-[#23252a] flex flex-col gap-2.5">
                <div className="flex items-center justify-between">
                  <span className="text-white font-semibold">
                    ブログ作成用 Gemini モデル
                  </span>
                </div>
                <select
                  aria-label="ブログ作成用 Gemini モデル"
                  value={blogGeminiModelValue}
                  onChange={(e) =>
                    onUpdateSetting("blog_gemini_model", e.target.value)
                  }
                  disabled={loadingGeminiModels}
                  className="w-full px-2.5 py-2 rounded-[6px] bg-[#0f1011] border border-[#2a2e36] text-xs text-white"
                >
                  <option value="">
                    アシスタント応答と同じモデルを使用 (デフォルト)
                  </option>
                  <option value="latest">最新モデルを自動選択</option>
                  {needsManualBlogGeminiModel && (
                    <option value={blogGeminiModelValue}>
                      {blogGeminiModelValue} (手動設定)
                    </option>
                  )}
                  {geminiModelOptions.map((model) => (
                    <option key={`blog-${model}`} value={model}>
                      {model}
                    </option>
                  ))}
                </select>
                {geminiModelsError && (
                  <div className="text-[10px] text-[#8a8f98] leading-relaxed">
                    手動でブログ用モデル名を入力してください（空欄でアシスタント応答と同じモデルを使用）:
                    <input
                      value={
                        blogGeminiModelValue === "latest"
                          ? ""
                          : blogGeminiModelValue
                      }
                      onChange={(e) =>
                        onUpdateSetting("blog_gemini_model", e.target.value)
                      }
                      placeholder="gemini-2.5-pro"
                      className="mt-1 w-full px-2 py-1 rounded bg-[#0f1011] border border-[#2a2e36] text-xs text-white font-mono"
                    />
                  </div>
                )}
                <div className="text-[11px] text-[#62666d] leading-relaxed">
                  セッション終了時の自動ブログ生成・選択メモリーからのブログ生成で使用するモデルを指定します。
                </div>
              </div>
              {/* モデル保存先（バックエンド契約に合わせて読み取り専用） */}
              <div className="p-3 rounded-[8px] bg-[#08090a] border border-[#23252a] flex flex-col gap-2.5">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2">
                    <span className="text-white font-semibold">
                      Model Storage Directory (モデル保存先)
                    </span>
                  </div>
                  <span className="text-[11px] text-[#62666d]">
                    固定: EXE 隣/models
                  </span>
                </div>
                <div className="rounded border border-[#23252a] bg-[#0f1011] px-2.5 py-1.5 font-mono text-xs text-[#d0d6e0]">
                  EXE 隣の <span className="text-[#e4f222]">models</span>{" "}
                  ディレクトリ
                </div>
                <div className="text-[11px] text-[#62666d] leading-relaxed">
                  必須モデル（Kotoba-Whisper / GLuCoSE /
                  Gemma）の重みファイルが保存・参照されます。ポータブルランタイムの契約により、保存先は
                  EXE 隣に固定されています。
                </div>
              </div>

              {/* 一括操作 & ステータスバー */}
              <div className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#161718] border border-[#23252a]">
                <div className="flex items-center gap-3">
                  <span className="text-xs text-[#d0d6e0] font-medium">
                    Required Ready:{" "}
                    <span className="text-[#e4f222] font-semibold">
                      {requiredReady}
                    </span>{" "}
                    / {requiredModels.length}
                  </span>
                  {optionalModels.length > 0 && (
                    <span className="text-[10px] text-[#8a8f98]">
                      Optional:{" "}
                      {optionalModels.map((model) => model.name).join(", ")}
                    </span>
                  )}
                  {requiredModels.some((m) => !m.is_installed) && (
                    <span className="px-2 py-0.5 rounded text-[10px] font-semibold bg-red-500/20 text-red-400 border border-red-500/30">
                      ⚠️ 必須モデルが不足しています
                    </span>
                  )}
                </div>

                <div className="flex items-center gap-2">
                  <button
                    onClick={() => fetchModels()}
                    disabled={isRefreshingModels}
                    className="px-2.5 py-1 linear-btn-ghost text-xs text-[#8a8f98] hover:text-white flex items-center gap-1.5"
                  >
                    <RefreshCw
                      className={`w-3.5 h-3.5 ${isRefreshingModels ? "animate-spin" : ""}`}
                    />
                    <span>Check</span>
                  </button>
                  {modelsList.some((m) => m.required && !m.is_installed) && (
                    <button
                      onClick={handleDownloadAllMissing}
                      className="px-3.5 py-1 linear-btn-primary text-xs font-semibold flex items-center gap-1.5 shadow-lg shadow-[#e4f222]/10"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>Download Missing Required</span>
                    </button>
                  )}
                </div>
              </div>

              {/* モデル一覧カード */}
              <div className="flex flex-col gap-3">
                {modelsList.map((model) => {
                  const prog = downloadProgressMap[model.id];
                  const isDownloading = prog?.status === "downloading";
                  const isError = prog?.status === "error";
                  const isCancelled = prog?.status === "cancelled";

                  const formatBytes = (bytes: number) => {
                    if (bytes === 0) return "0 B";
                    const k = 1024;
                    const sizes = ["B", "KB", "MB", "GB"];
                    const i = Math.floor(Math.log(bytes) / Math.log(k));
                    return `${(bytes / k ** i).toFixed(1)} ${sizes[i]}`;
                  };

                  return (
                    <div
                      key={model.id}
                      className={`p-3.5 rounded-[8px] bg-[#08090a] border transition-all flex flex-col gap-2.5 ${
                        isDownloading
                          ? "border-[#e4f222]/50 ring-1 ring-[#e4f222]/20"
                          : model.is_installed
                            ? "border-[#23252a] hover:border-[#383b3f]"
                            : model.required
                              ? "border-red-500/30 bg-red-950/5"
                              : "border-amber-500/20 hover:border-amber-500/40"
                      }`}
                    >
                      {/* 上段: タイトル & バッジ & アクション */}
                      <div className="flex items-start justify-between gap-3">
                        <div className="flex-1">
                          <div className="flex items-center gap-2 flex-wrap">
                            <span className="text-white font-semibold text-xs">
                              {model.name}
                            </span>
                            <span
                              className={`px-1.5 py-0.2 rounded text-[10px] font-mono ${
                                model.category === "ASR"
                                  ? "bg-cyan-500/15 text-cyan-400 border border-cyan-500/30"
                                  : model.category === "Embedding"
                                    ? "bg-purple-500/15 text-purple-400 border border-purple-500/30"
                                    : "bg-amber-500/15 text-amber-400 border border-amber-500/30"
                              }`}
                            >
                              {model.category}
                            </span>
                            {model.required && (
                              <span className="px-1.5 py-0.2 rounded text-[10px] font-semibold bg-red-500/20 text-red-400 border border-red-500/30">
                                Required
                              </span>
                            )}
                            {!model.required && (
                              <span className="px-1.5 py-0.2 rounded text-[10px] font-semibold bg-amber-500/15 text-amber-300 border border-amber-500/30">
                                Optional
                              </span>
                            )}
                          </div>
                          <div className="text-[11px] text-[#8a8f98] mt-1 leading-relaxed">
                            {model.description}
                          </div>
                          <div className="flex items-center gap-3 text-[10px] font-mono text-[#62666d] mt-1.5">
                            <span>HF: {model.hf_repo}</span>
                            <span>•</span>
                            <span>
                              Size:{" "}
                              {model.is_installed
                                ? formatBytes(model.actual_size_bytes)
                                : `~${formatBytes(model.estimated_size_bytes)}`}
                            </span>
                          </div>
                          {model.id === GEMMA_MODEL_ID &&
                            !model.is_installed && (
                              <div className="mt-1.5 text-[10px] text-amber-300/90 bg-amber-500/5 border border-amber-500/20 rounded px-2 py-1 flex items-start gap-1.5">
                                <Info className="w-3 h-3 shrink-0 mt-0.5" />
                                <span>
                                  約800MBのダウンロードが必要です（CPU
                                  推論）。未導入でも生テキストで記憶します。
                                </span>
                              </div>
                            )}
                        </div>

                        {/* ステータス & ボタン */}
                        <div className="flex flex-col items-end gap-2 shrink-0">
                          {isDownloading ? (
                            <button
                              onClick={() =>
                                handleCancelDownloadModel(model.id)
                              }
                              className="px-3 py-1 rounded bg-red-500/20 text-red-400 hover:bg-red-500/30 border border-red-500/40 text-xs font-semibold flex items-center gap-1"
                            >
                              <XCircle className="w-3.5 h-3.5" />
                              <span>Cancel</span>
                            </button>
                          ) : model.is_installed ? (
                            <div className="flex items-center gap-2">
                              <span className="flex items-center gap-1 text-[11px] text-[#4ade80] font-medium bg-[#27a644]/10 border border-[#27a644]/30 px-2 py-0.5 rounded-full">
                                <CheckCircle2 className="w-3 h-3" />
                                <span>Ready</span>
                              </span>
                              <button
                                onClick={() =>
                                  handleStartDownloadModel(model.id)
                                }
                                className="px-2 py-0.5 linear-btn-ghost text-[10px] text-[#8a8f98] hover:text-white"
                                title="モデルを再ダウンロードします"
                              >
                                Re-download
                              </button>
                            </div>
                          ) : (
                            <button
                              onClick={() => handleStartDownloadModel(model.id)}
                              className="px-3 py-1 linear-btn-primary text-xs font-semibold flex items-center gap-1.5 shadow-md shadow-[#e4f222]/15"
                            >
                              <Download className="w-3.5 h-3.5" />
                              <span>Download</span>
                            </button>
                          )}
                        </div>
                      </div>

                      {/* ダウンロード進捗バー */}
                      {isDownloading && (
                        <div className="mt-1 p-2.5 rounded-[6px] bg-[#0f1011] border border-[#23252a] flex flex-col gap-1.5 animate-fade-in">
                          <div className="flex items-center justify-between text-[11px]">
                            <span className="text-[#d0d6e0] font-mono flex items-center gap-1.5">
                              <Loader2 className="w-3.5 h-3.5 text-[#e4f222] animate-spin" />
                              <span>Downloading from Hugging Face...</span>
                            </span>
                            <div className="flex items-center gap-2 font-mono text-[#e4f222] font-semibold">
                              <span>{prog.speed_mbps.toFixed(1)} MB/s</span>
                              <span>•</span>
                              <span>{prog.percent.toFixed(1)}%</span>
                            </div>
                          </div>
                          {/* プログレスバー */}
                          <div className="w-full h-1.5 bg-[#161718] rounded-full overflow-hidden border border-[#23252a]">
                            <div
                              className="h-full bg-[#e4f222] transition-all duration-200"
                              style={{ width: `${Math.max(2, prog.percent)}%` }}
                            />
                          </div>
                          <div className="flex justify-between text-[10px] font-mono text-[#62666d]">
                            <span>{formatBytes(prog.current_bytes)}</span>
                            <span>{formatBytes(prog.total_bytes)}</span>
                          </div>
                        </div>
                      )}

                      {/* エラー表示 */}
                      {isError && (
                        <div className="text-[11px] text-red-400 bg-red-950/30 p-2 rounded border border-red-500/30 flex items-center gap-1.5">
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                          <span>
                            エラー:{" "}
                            {prog.error_message ||
                              "ダウンロードに失敗しました (ミラーの接続を確認してください)"}
                          </span>
                        </div>
                      )}

                      {isCancelled && (
                        <div className="text-[11px] text-[#8a8f98] bg-[#161718] p-1.5 rounded border border-[#23252a]">
                          ダウンロードがキャンセルされました
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {/* 3. System Prompts タブ */}
          {activeTab === "prompts" && (
            <PromptsTab
              prompts={prompts}
              onSavePrompt={onSavePrompt}
              onResetPrompt={onResetPrompt}
            />
          )}

          {/* 3. Twitch タブ */}
          {activeTab === "twitch" && (
            <TwitchTab settings={settings} onUpdateSetting={onUpdateSetting} />
          )}

          {/* 3. Preferences タブ */}
          {activeTab === "preferences" && (
            <div className="flex flex-col gap-3">
              {/* User Name / ID 設定 */}
              <div className="flex flex-col gap-1.5 p-3 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <label className="text-white font-medium flex items-center justify-between">
                  <span>User Name / User ID</span>
                  <span className="text-[10px] font-mono text-[#8a8f98]">
                    LanceDB 記録・プロンプト識別名
                  </span>
                </label>
                <input
                  type="text"
                  value={String(settings.user_name || "User")}
                  onChange={(e) => onUpdateSetting("user_name", e.target.value)}
                  className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-sans text-xs"
                  placeholder="e.g. User"
                />
                <span className="text-[10px] text-[#62666d]">
                  発話記憶（LanceDB）や AI
                  応答時に記録されるユーザー名です（デフォルト: User）
                </span>
              </div>

              {/* Discord 参加者名設定 */}
              <div className="flex flex-col gap-1.5 p-3 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <label className="text-white font-medium flex items-center justify-between">
                  <span>Discord 参加者名 (Discord User Name)</span>
                  <span className="text-[10px] font-mono text-[#8a8f98]">
                    Discord 話者識別名
                  </span>
                </label>
                <input
                  type="text"
                  value={String(settings.discord_user_name ?? "")}
                  onChange={(e) => onUpdateSetting("discord_user_name", e.target.value)}
                  className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-sans text-xs"
                  placeholder="e.g. Discord / フレンド名"
                />
                <span className="text-[10px] text-[#62666d]">
                  Discord 音声入力時に画面表示や発話記憶（AI会話履歴）に記録される話者名です（未入力時: Discord）
                </span>
              </div>

              <label className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#08090a] border border-[#23252a] cursor-pointer">
                <div>
                  <div className="text-white font-medium">
                    Disable Thinking Mode
                  </div>
                  <div className="text-[11px] text-[#62666d]">
                    Gemini の思考プロセスをスキップし、超高速に応答を生成します
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={Boolean(settings.disable_thinking_mode)}
                  onChange={(e) =>
                    onUpdateSetting("disable_thinking_mode", e.target.checked)
                  }
                  className="w-4 h-4 rounded accent-[#e4f222]"
                />
              </label>

              {/* Local Memory Summary (Gemma・任意) 設定 */}
              <div className="flex flex-col gap-2.5 p-3 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <div className="text-white font-medium">
                      Local Memory Summary (Gemma・任意)
                    </div>
                    <div className="text-[11px] text-[#62666d] mt-0.5">
                      人間の発話（発言 / Discord /
                      Twitchコメント）から長期記憶に残す事実だけを抽出します（AI応答・自動コメントは対象外）。
                    </div>
                  </div>
                  <select
                    value={String(settings.memory_summary_mode || "auto")}
                    onChange={(e) =>
                      onUpdateSetting("memory_summary_mode", e.target.value)
                    }
                    className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] text-xs shrink-0"
                  >
                    <option value="auto">Auto</option>
                    <option value="off">Off</option>
                  </select>
                </div>

                {/* モード説明 */}
                <div className="text-[10px] text-[#62666d] leading-relaxed">
                  {(settings.memory_summary_mode || "auto") === "off"
                    ? "Off: Gemma を起動せず、要約せずに発話を生テキストのまま記憶・検索します。"
                    : "Auto（既定）: モデルが利用可能なら発話を要約して記憶し、未導入・無効のときは生テキストのまま記憶します。モデルを自動ダウンロードすることはありません。"}
                </div>

                {/* GPU 推論設定 (Vulkan オフロード) */}
                <div className="flex items-center justify-between gap-3 pt-1 border-t border-[#23252a]">
                  <div className="text-[10px] text-[#62666d] leading-relaxed">
                    GPU 推論（Vulkan）:
                    Autoのとき、GPUの空きVRAMが十分な場合だけ全レイヤーをGPUへオフロードし、不足・非対応環境では自動でCPUへフォールバックします（Whisper/GLuCoSEのGPU利用を優先）。
                  </div>
                  <select
                    value={String(settings.memory_summary_gpu || "auto")}
                    onChange={(e) =>
                      onUpdateSetting("memory_summary_gpu", e.target.value)
                    }
                    className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] text-xs shrink-0"
                  >
                    <option value="auto">Auto</option>
                    <option value="off">Off (CPU)</option>
                  </select>
                </div>

                {/* Gemma モデルの注記 */}
                <div className="text-[10px] text-[#62666d] leading-relaxed flex items-start gap-1">
                  <Info className="w-3 h-3 shrink-0 mt-0.5" />
                  <span>
                    Gemma モデルは約800MBの別途ダウンロードが必要です（Models
                    タブから取得）。要約はバックグラウンドで逐次実行され（GPU
                    Off 時はCPU推論）、未導入でも生テキストで記憶されます。
                  </span>
                </div>

                {/* 稼働状態表示 */}
                {localSummaryStatus && (
                  <div className="flex flex-col gap-1.5 pt-1 border-t border-[#23252a]">
                    <div className="flex items-center gap-2 flex-wrap">
                      <span className="text-[11px] text-[#8a8f98]">
                        稼働状態:
                      </span>
                      <span
                        className={`px-2 py-0.5 rounded text-[10px] font-semibold border flex items-center gap-1 ${LOCAL_SUMMARY_STATUS_VIEW[localSummaryStatus.state].tone}`}
                      >
                        {LOCAL_SUMMARY_STATUS_VIEW[localSummaryStatus.state]
                          .busy && <Loader2 className="w-3 h-3 animate-spin" />}
                        <span>
                          {localSummaryStatus.state === "busy" &&
                          localSummaryStatus.queueDepth > 0
                            ? `要約中（待ち ${localSummaryStatus.queueDepth} 件）`
                            : LOCAL_SUMMARY_STATUS_VIEW[
                                localSummaryStatus.state
                              ].label}
                        </span>
                      </span>
                      {localSummaryStatus.message && (
                        <span className="text-[10px] text-[#8a8f98]">
                          {localSummaryStatus.message}
                        </span>
                      )}
                    </div>

                    {localSummaryStatus.state === "model_missing" && (
                      <div className="text-[11px] text-amber-300/90 bg-amber-500/5 border border-amber-500/20 rounded px-2 py-1.5 flex items-center gap-1.5">
                        <Info className="w-3.5 h-3.5 shrink-0" />
                        <span>
                          Gemma（任意）未導入 - 生テキストで記憶します
                        </span>
                      </div>
                    )}

                    {localSummaryStatus.fallbackActive && (
                      <div className="text-[11px] text-amber-300 bg-amber-500/10 border border-amber-500/30 rounded px-2 py-1.5 flex items-center gap-1.5">
                        <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                        <span>
                          生テキストへフォールバック中 -
                          要約に失敗しても記憶と会話は継続します
                        </span>
                      </div>
                    )}
                  </div>
                )}

                {/* 操作ボタン */}
                <div className="flex items-center gap-2 flex-wrap">
                  <button
                    onClick={handleUnloadSummaryModel}
                    disabled={
                      isUnloadingSummaryModel ||
                      localSummaryStatus?.state === "disabled" ||
                      localSummaryStatus?.state === "model_missing"
                    }
                    className="px-2.5 py-1 rounded bg-[#161718] border border-[#23252a] text-[11px] text-[#8a8f98] hover:text-white hover:border-[#383b3f] disabled:opacity-40 disabled:cursor-not-allowed flex items-center gap-1.5"
                  >
                    {isUnloadingSummaryModel ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <Power className="w-3 h-3" />
                    )}
                    <span>要約モデルを停止</span>
                  </button>
                  <button
                    onClick={handleRunSummaryTest}
                    disabled={isRunningSummaryTest}
                    className="px-2.5 py-1 rounded bg-[#161718] border border-[#23252a] text-[11px] text-[#8a8f98] hover:text-white hover:border-[#383b3f] disabled:opacity-40 disabled:cursor-not-allowed flex items-center gap-1.5"
                  >
                    {isRunningSummaryTest ? (
                      <Loader2 className="w-3 h-3 animate-spin" />
                    ) : (
                      <Play className="w-3 h-3" />
                    )}
                    <span>テスト要約</span>
                  </button>
                  <span className="text-[10px] text-[#62666d]">
                    テスト要約の結果は記憶DBには保存されません
                  </span>
                </div>

                {isRunningSummaryTest && (
                  <div className="text-[11px] text-[#8a8f98] flex items-center gap-1.5">
                    <Loader2 className="w-3 h-3 animate-spin" />
                    <span>
                      テスト要約を実行中です（CPU推論のため数十秒かかることがあります）...
                    </span>
                  </div>
                )}

                {/* テスト結果（1行表示・記憶DBには保存されない） */}
                {summaryTestResult &&
                  !summaryTestResult.error &&
                  summaryTestResult.decision && (
                    <div className="text-[11px] bg-[#0f1011] border border-[#23252a] rounded px-2 py-1.5 flex items-center gap-1.5 overflow-hidden">
                      {summaryTestResult.decision.should_store ? (
                        <>
                          <CheckCircle2 className="w-3.5 h-3.5 text-[#4ade80] shrink-0" />
                          <span className="text-[#d0d6e0] truncate">
                            保存対象:{" "}
                            {summaryTestResult.decision.summary ||
                              "（要約は空でした）"}
                          </span>
                        </>
                      ) : (
                        <>
                          <XCircle className="w-3.5 h-3.5 text-[#8a8f98] shrink-0" />
                          <span className="text-[#8a8f98]">
                            保存不要と判定されました（長期記憶には保存されません）
                          </span>
                        </>
                      )}
                    </div>
                  )}

                {summaryTestResult?.error && (
                  <div className="text-[11px] text-red-400 bg-red-950/30 border border-red-500/30 rounded px-2 py-1.5 flex items-center gap-1.5">
                    <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                    <span>
                      テスト要約に失敗しました: {summaryTestResult.error}
                    </span>
                  </div>
                )}
              </div>

              {/* Auto Commentary 設定グループ */}
              <div className="flex flex-col gap-2.5 p-3 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <label className="flex items-center justify-between cursor-pointer">
                  <div>
                    <div className="text-white font-medium">
                      Enable Auto Commentary (自立型実況・ツッコミ)
                    </div>
                    <div className="text-[11px] text-[#62666d]">
                      沈黙時間が続いた際に AI
                      がゲーム画面を見て自動で配信ツッコミ・コメントを入れます
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={Boolean(settings.enable_auto_commentary)}
                    onChange={(e) =>
                      onUpdateSetting(
                        "enable_auto_commentary",
                        e.target.checked,
                      )
                    }
                    className="w-4 h-4 rounded accent-[#e4f222]"
                  />
                </label>

                {Boolean(settings.enable_auto_commentary) && (
                  <div className="mt-1 pt-2.5 border-t border-[#23252a] grid grid-cols-3 gap-3">
                    <div className="flex flex-col gap-1">
                      <label className="text-[11px] text-[#8a8f98] font-medium">
                        Min Interval (最短間隔)
                      </label>
                      <div className="flex items-center gap-1.5">
                        <input
                          type="number"
                          min="10"
                          max="3600"
                          value={Number(settings.auto_commentary_min ?? 200)}
                          onChange={(e) =>
                            onUpdateSetting(
                              "auto_commentary_min",
                              parseInt(e.target.value) || 200,
                            )
                          }
                          className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs w-full"
                        />
                        <span className="text-[11px] text-[#62666d] shrink-0">
                          秒
                        </span>
                      </div>
                    </div>

                    <div className="flex flex-col gap-1">
                      <label className="text-[11px] text-[#8a8f98] font-medium">
                        Max Interval (最長間隔)
                      </label>
                      <div className="flex items-center gap-1.5">
                        <input
                          type="number"
                          min="10"
                          max="3600"
                          value={Number(settings.auto_commentary_max ?? 400)}
                          onChange={(e) =>
                            onUpdateSetting(
                              "auto_commentary_max",
                              parseInt(e.target.value) || 400,
                            )
                          }
                          className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs w-full"
                        />
                        <span className="text-[11px] text-[#62666d] shrink-0">
                          秒
                        </span>
                      </div>
                    </div>

                    <div className="flex flex-col gap-1">
                      <label className="text-[11px] text-[#8a8f98] font-medium">
                        Silence Avoid (被り回避)
                      </label>
                      <div className="flex items-center gap-1.5">
                        <input
                          type="number"
                          min="1"
                          max="60"
                          value={Number(
                            settings.auto_commentary_avoid_duration ?? 5,
                          )}
                          onChange={(e) =>
                            onUpdateSetting(
                              "auto_commentary_avoid_duration",
                              parseInt(e.target.value) || 5,
                            )
                          }
                          className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs w-full"
                        />
                        <span className="text-[11px] text-[#62666d] shrink-0">
                          秒
                        </span>
                      </div>
                    </div>
                  </div>
                )}
              </div>

              {/* 自動スクリーンショット & ギャラリー設定 */}
              <div className="flex flex-col gap-2.5 p-3 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <div className="flex items-center justify-between">
                  <div>
                    <div className="text-white font-medium">
                      自動スクリーンショット & ギャラリー
                    </div>
                    <div className="text-[11px] text-[#62666d]">
                      セッション中に対象ウィンドウをランダム間隔＋AI応答時に WebP 形式で保存します
                    </div>
                  </div>
                  <input
                    type="checkbox"
                    checked={settings.auto_screenshot_enabled !== false}
                    onChange={(e) =>
                      onUpdateSetting("auto_screenshot_enabled", e.target.checked)
                    }
                    className="w-4 h-4 rounded accent-[#e4f222]"
                  />
                </div>

                {settings.auto_screenshot_enabled !== false && (
                  <div className="flex flex-col gap-2.5 pt-2 border-t border-[#23252a]">
                    <label className="flex items-center justify-between cursor-pointer">
                      <div>
                        <div className="text-[12px] text-[#d0d6e0]">
                          セッション終了時にギャラリーを自動で開く
                        </div>
                        <div className="text-[10px] text-[#62666d]">
                          1枚以上保存された場合、別ウィンドウでサムネイル一覧を表示します
                        </div>
                      </div>
                      <input
                        type="checkbox"
                        checked={settings.screenshot_gallery_auto_open !== false}
                        onChange={(e) =>
                          onUpdateSetting(
                            "screenshot_gallery_auto_open",
                            e.target.checked,
                          )
                        }
                        className="w-4 h-4 rounded accent-[#e4f222]"
                      />
                    </label>

                    <div className="grid grid-cols-3 gap-2.5">
                      <div className="flex flex-col gap-1">
                        <label className="text-[11px] text-[#8a8f98] font-medium">
                          最小間隔 (秒)
                        </label>
                        <input
                          type="number"
                          min="5"
                          max="3600"
                          value={Number(
                            settings.screenshot_min_interval_sec ?? 30,
                          )}
                          onChange={(e) =>
                            onUpdateSetting(
                              "screenshot_min_interval_sec",
                              Math.max(5, parseInt(e.target.value) || 30),
                            )
                          }
                          className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs w-full"
                        />
                      </div>

                      <div className="flex flex-col gap-1">
                        <label className="text-[11px] text-[#8a8f98] font-medium">
                          最大間隔 (秒)
                        </label>
                        <input
                          type="number"
                          min="5"
                          max="3600"
                          value={Number(
                            settings.screenshot_max_interval_sec ?? 120,
                          )}
                          onChange={(e) =>
                            onUpdateSetting(
                              "screenshot_max_interval_sec",
                              Math.max(5, parseInt(e.target.value) || 120),
                            )
                          }
                          className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs w-full"
                        />
                      </div>

                      <div className="flex flex-col gap-1">
                        <label className="text-[11px] text-[#8a8f98] font-medium">
                          容量上限 (MB)
                        </label>
                        <input
                          type="number"
                          min="100"
                          max="51200"
                          value={Number(
                            settings.screenshot_max_storage_mb ?? 2048,
                          )}
                          onChange={(e) =>
                            onUpdateSetting(
                              "screenshot_max_storage_mb",
                              Math.max(100, parseInt(e.target.value) || 2048),
                            )
                          }
                          className="linear-input py-1 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs w-full"
                        />
                      </div>
                    </div>
                  </div>
                )}
              </div>

              {/* プッシュ・トゥ・トーク (PTT) ホットキー設定 */}
              <div className="flex flex-col gap-2 p-3 rounded-[6px] bg-[#08090a] border border-[#23252a]">
                <div className="flex items-center justify-between gap-3">
                  <div>
                    <div className="text-white font-medium">
                      Push-to-Talk (PTT) ホットキー
                    </div>
                    <div className="text-[11px] text-[#62666d] mt-0.5">
                      押している間の発話をウェイクワード無しで直接 AI へ送信します（Ctrl / Shift / Alt 組み合わせ・マウスサイドボタン対応）
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      onKeyDown={(e) => {
                        if (e.currentTarget.dataset.recording !== "1") return;
                        e.preventDefault();
                        e.stopPropagation();
                        if (e.key === "Escape") {
                          e.currentTarget.dataset.recording = "0";
                          e.currentTarget.textContent = String(settings.ptt_hotkey || "F9");
                          return;
                        }
                        if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) {
                          return;
                        }
                        const parts: string[] = [];
                        if (e.ctrlKey) parts.push("Ctrl");
                        if (e.shiftKey) parts.push("Shift");
                        if (e.altKey) parts.push("Alt");
                        let mainKey = "";
                        if (e.code === "Space") mainKey = "Space";
                        else if (/^F([1-9]|1[0-2])$/.test(e.key)) mainKey = e.key;
                        else if (/^[a-zA-Z0-9]$/.test(e.key)) mainKey = e.key.toUpperCase();
                        else if (["Tab", "Enter", "Insert", "Delete", "Home", "End", "PageUp", "PageDown", "CapsLock"].includes(e.key)) mainKey = e.key;
                        else if (e.code === "Backquote") mainKey = "Backquote";
                        else if (/^Numpad[0-9]$/.test(e.code)) mainKey = e.code;
                        if (!mainKey) return;
                        parts.push(mainKey);
                        const combo = parts.join("+");
                        e.currentTarget.dataset.recording = "0";
                        e.currentTarget.textContent = combo;
                        onUpdateSetting("ptt_hotkey", combo);
                      }}
                      onMouseDown={(e) => {
                        if (e.currentTarget.dataset.recording !== "1") return;
                        if (e.button !== 1 && e.button !== 3 && e.button !== 4) return;
                        e.preventDefault();
                        e.stopPropagation();
                        const parts: string[] = [];
                        if (e.ctrlKey) parts.push("Ctrl");
                        if (e.shiftKey) parts.push("Shift");
                        if (e.altKey) parts.push("Alt");
                        parts.push(e.button === 3 ? "Mouse4" : e.button === 4 ? "Mouse5" : "Mouse3");
                        const combo = parts.join("+");
                        e.currentTarget.dataset.recording = "0";
                        e.currentTarget.textContent = combo;
                        onUpdateSetting("ptt_hotkey", combo);
                      }}
                      onClick={(e) => {
                        const btn = e.currentTarget;
                        if (btn.dataset.recording === "1") {
                          btn.dataset.recording = "0";
                          btn.textContent = String(settings.ptt_hotkey || "F9");
                        } else {
                          btn.dataset.recording = "1";
                          btn.textContent = "キー / ボタンを入力... (Escで取消)";
                        }
                      }}
                      onBlur={(e) => {
                        if (e.currentTarget.dataset.recording === "1") {
                          e.currentTarget.dataset.recording = "0";
                          e.currentTarget.textContent = String(settings.ptt_hotkey || "F9");
                        }
                      }}
                      className="linear-input py-1.5 px-3 bg-[#0f1011] hover:border-[#5e6ad2] text-[#e4f222] font-mono text-xs min-w-[140px] text-center cursor-pointer"
                      title="クリックして任意のキー・組み合わせを入力"
                    >
                      {String(settings.ptt_hotkey || "F9")}
                    </button>
                    <button
                      type="button"
                      onClick={() => onUpdateSetting("ptt_hotkey", "F9")}
                      className="linear-btn-ghost py-1.5 px-2 text-[11px]"
                      title="F9 にリセット"
                    >
                      F9
                    </button>
                    <button
                      type="button"
                      onClick={() => onUpdateSetting("ptt_hotkey", "None")}
                      className="linear-btn-ghost py-1.5 px-2 text-[11px] text-[#8a8f98]"
                      title="PTT を無効化"
                    >
                      無効
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* 4. Blog & Skills タブ */}
          {activeTab === "blog_skills" && (
            <div className="flex flex-col gap-3.5">
              {/* ブログ生成の自動実行 */}
              <label className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#08090a] border border-[#23252a] cursor-pointer hover:border-[#383b3f]">
                <div>
                  <div className="text-white font-medium">
                    Generate Blog Post on Stop (ブログ自動生成)
                  </div>
                  <div className="text-[11px] text-[#62666d]">
                    セッション終了時にプレイログ・会話履歴からnoteブログ記事を自動生成して
                    blogs/ ディレクトリに保存します
                  </div>
                </div>
                <input
                  type="checkbox"
                  // New/legacy portable installs may not have this key yet;
                  // automatic blog generation is enabled by default and an
                  // explicit false remains the opt-out.
                  checked={settings.create_blog_post !== false}
                  onChange={(e) =>
                    onUpdateSetting("create_blog_post", e.target.checked)
                  }
                  className="w-4 h-4 rounded accent-[#e4f222]"
                />
              </label>

              {/* ブログ生成時の Thinking モード切り替え */}
              <label className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#08090a] border border-[#23252a] cursor-pointer hover:border-[#383b3f]">
                <div>
                  <div className="text-white font-medium">
                    Blog Thinking Mode (ブログ思考モード)
                  </div>
                  <div className="text-[11px] text-[#62666d]">
                    Gemini 2.0 Flash の
                    Thinking（思考）機能を有効化し、より長文で論理的なプレイ日記記事を執筆します
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={settings.blog_use_thinking !== false}
                  onChange={(e) =>
                    onUpdateSetting("blog_use_thinking", e.target.checked)
                  }
                  className="w-4 h-4 rounded accent-[#e4f222]"
                />
              </label>

              {/* スキル適用マスタースイッチ */}
              <label className="flex items-center justify-between p-2.5 rounded-[6px] bg-[#08090a] border border-[#23252a] cursor-pointer hover:border-[#383b3f]">
                <div>
                  <div className="text-white font-medium">
                    Enable Blog Skills (執筆スキルの適用)
                  </div>
                  <div className="text-[11px] text-[#62666d]">
                    記事生成時に以下の文体・ペルソナ・構成ガイドラインスキルをシステムプロンプトに注入します
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={settings.enable_blog_skills !== false}
                  onChange={(e) =>
                    onUpdateSetting("enable_blog_skills", e.target.checked)
                  }
                  className="w-4 h-4 rounded accent-[#e4f222]"
                />
              </label>

              {/* 利用可能なスキル一覧 */}
              <div className="pt-2">
                <div className="flex items-center justify-between mb-2">
                  <div className="text-[#8a8f98] font-medium">
                    Available Skills (利用可能なスキル一覧)
                  </div>
                  <span className="text-[11px] text-[#62666d]">
                    skills/ ディレクトリ配下を自動検出
                  </span>
                </div>

                {skillsData?.skills && skillsData.skills.length > 0 ? (
                  <div className="flex flex-col gap-2.5">
                    {skillsData.skills.map((skill) => {
                      const isChecked = (
                        skillsData.enabled_skills || []
                      ).includes(skill.id);
                      const isEditing = editingSkillId === skill.id;

                      return (
                        <div
                          key={skill.id}
                          className={`flex flex-col p-3 rounded-[6px] bg-[#08090a] border transition-all ${
                            isChecked
                              ? "border-[#e4f222]/40 ring-1 ring-[#e4f222]/20"
                              : "border-[#23252a]"
                          }`}
                        >
                          <div className="flex items-start justify-between gap-3">
                            <div className="flex items-start gap-2.5 flex-1">
                              <input
                                type="checkbox"
                                checked={isChecked}
                                onChange={(e) =>
                                  handleToggleSkill(skill.id, e.target.checked)
                                }
                                className="w-4 h-4 mt-0.5 rounded accent-[#e4f222] shrink-0 cursor-pointer"
                              />
                              <div className="flex-1">
                                <div className="flex items-center gap-2">
                                  <span className="text-[#d0d6e0] font-semibold text-xs">
                                    {skill.name}
                                  </span>
                                  <span className="text-[10px] font-mono px-1.5 py-0.5 rounded bg-[#161718] border border-[#23252a] text-[#8a8f98]">
                                    {skill.id}
                                  </span>
                                </div>
                                <div className="text-[11px] text-[#8a8f98] mt-1 leading-relaxed">
                                  {skill.description}
                                </div>
                              </div>
                            </div>

                            <button
                              onClick={() => {
                                if (isEditing) {
                                  setEditingSkillId(null);
                                } else {
                                  handleStartEditSkill(skill.id);
                                }
                              }}
                              className="px-2.5 py-1 linear-btn-ghost text-xs text-[#8a8f98] hover:text-[#d0d6e0] shrink-0"
                            >
                              {isEditing ? "Close" : "Edit Skill"}
                            </button>
                          </div>

                          {/* スキル編集エリア */}
                          {isEditing && (
                            <div className="mt-3 pt-3 border-t border-[#23252a] flex flex-col gap-2">
                              <label className="text-[11px] font-mono text-[#8a8f98]">
                                Edit SKILL.md ({skill.id}):
                              </label>
                              <textarea
                                value={editingSkillContent}
                                onChange={(e) =>
                                  setEditingSkillContent(e.target.value)
                                }
                                className="w-full h-56 p-2.5 bg-[#0f1011] border border-[#23252a] rounded-[6px] font-mono text-xs text-[#d0d6e0] focus:border-[#e4f222] focus:outline-none resize-y leading-relaxed"
                                placeholder="Skill content in Markdown..."
                              />
                              <div className="flex justify-end gap-2">
                                <button
                                  onClick={() => setEditingSkillId(null)}
                                  className="px-3 py-1 text-xs text-[#8a8f98] hover:text-white"
                                >
                                  Cancel
                                </button>
                                <button
                                  onClick={handleSaveSkillContent}
                                  disabled={isSavingSkill}
                                  className="px-3.5 py-1 linear-btn-primary text-xs font-semibold"
                                >
                                  {isSavingSkill ? "Saving..." : "Save Skill"}
                                </button>
                              </div>
                            </div>
                          )}
                        </div>
                      );
                    })}
                  </div>
                ) : (
                  <div className="p-4 rounded-[6px] bg-[#08090a] border border-[#23252a] text-center text-[#62666d] italic">
                    利用可能なスキルが見つかりません (skills/
                    ディレクトリを確認してください)
                  </div>
                )}
              </div>
            </div>
          )}
          {/* OBS Overlay タブ */}
          {activeTab === "overlay" && <OverlayTab />}
        </div>

        {/* フッター */}
        <div className="px-5 py-3 border-t border-[#23252a] flex justify-end bg-[#161718]">
          <button
            onClick={onClose}
            className="px-4 py-1.5 linear-btn-primary text-xs font-semibold"
          >
            Done
          </button>
        </div>
      </div>
    </div>
  );
};

// =====================================================================
// Twitch 設定 & 認証 & 接続管理タブ
// =====================================================================
interface TwitchTabProps {
  settings: Record<string, unknown>;
  onUpdateSetting: (key: string, value: any) => Promise<void>;
}

const TwitchTab: React.FC<TwitchTabProps> = ({ settings, onUpdateSetting }) => {
  const [authCode, setAuthCode] = useState<string>("");
  const [copiedUrl, setCopiedUrl] = useState<boolean>(false);
  const [clientSecretInput, setClientSecretInput] = useState<string>("");
  const [isRegistering, setIsRegistering] = useState<boolean>(false);
  const [isToggling, setIsToggling] = useState<boolean>(false);
  const hasSavedSecret =
    !!settings.has_twitch_client_secret ||
    !!settings.has_client_secret ||
    !!settings.twitch_client_secret;
  const [twitchStatus, setTwitchStatus] = useState<{
    connected: boolean;
    bot_username: string;
    bot_id: string;
    has_client_id: boolean;
    has_client_secret: boolean;
  }>({
    connected: false,
    bot_username: String(settings.twitch_bot_username || ""),
    bot_id: String(settings.twitch_bot_id || ""),
    has_client_id: !!settings.twitch_client_id,
    has_client_secret: hasSavedSecret,
  });
  const [message, setMessage] = useState<{
    text: string;
    type: "success" | "error" | "info";
  } | null>(null);

  const fetchStatus = async () => {
    try {
      const data: any = await invoke("twitch_get_status");
      setTwitchStatus((prev) => ({
        ...prev,
        connected: !!data?.connected,
        bot_username: String(settings.twitch_bot_username || ""),
        bot_id: String(settings.twitch_bot_id || ""),
        has_client_id: !!settings.twitch_client_id,
        has_client_secret:
          !!settings.has_twitch_client_secret ||
          !!settings.has_client_secret ||
          !!settings.twitch_client_secret,
      }));
    } catch {
      // ignore
    }
  };

  useEffect(() => {
    fetchStatus();
    const interval = setInterval(fetchStatus, 3000);
    return () => clearInterval(interval);
  }, []);

  const handleCopyAuthUrl = async () => {
    const clientId = String(settings.twitch_client_id || "").trim();
    if (!clientId) {
      setMessage({ text: "Client ID を入力してください。", type: "error" });
      return;
    }
    try {
      const authUrl: string = await invoke("twitch_get_auth_url", { clientId });
      if (authUrl) {
        await navigator.clipboard.writeText(authUrl);
        setCopiedUrl(true);
        setMessage({
          text: "認可URLをクリップボードにコピーしました！ブラウザで開いて認可を完了してください。",
          type: "success",
        });
        setTimeout(() => setCopiedUrl(false), 3000);
      } else {
        setMessage({
          text: "認可URLの生成に失敗しました。Client ID を確認してください。",
          type: "error",
        });
      }
    } catch (e) {
      setMessage({ text: `認可URL生成エラー: ${e}`, type: "error" });
    }
  };

  const handleOpenAuthUrl = async () => {
    const clientId = String(settings.twitch_client_id || "").trim();
    if (!clientId) {
      setMessage({ text: "Client ID を入力してください。", type: "error" });
      return;
    }
    try {
      const authUrl: string = await invoke("twitch_get_auth_url", { clientId });
      if (authUrl) {
        window.open(authUrl, "_blank");
        setMessage({
          text: "ブラウザで Twitch 認可ページを開きました。認可後に表示されるコードをコピーしてください。",
          type: "info",
        });
      }
    } catch (e) {
      setMessage({ text: `認可ページオープンエラー: ${e}`, type: "error" });
    }
  };

  const handleRegisterCode = async () => {
    const rawInput = authCode.trim();
    if (!rawInput) {
      setMessage({ text: "認証コードを入力してください。", type: "error" });
      return;
    }
    const clientId = String(settings.twitch_client_id || "").trim();
    const clientSecret = clientSecretInput.trim();
    if (!clientId || (!clientSecret && !hasSavedSecret)) {
      setMessage({
        text: "Client ID と Client Secret の両方を入力してください。",
        type: "error",
      });
      return;
    }

    // code と state の抽出（URL、code#state、code:state、または code 単体）
    let parsedCode = rawInput;
    let parsedState: string | undefined = undefined;

    if (rawInput.startsWith("http://") || rawInput.startsWith("https://")) {
      try {
        const url = new URL(rawInput);
        parsedCode = url.searchParams.get("code") || rawInput;
        parsedState = url.searchParams.get("state") || undefined;
      } catch {
        // fallback
      }
    } else if (rawInput.includes("#")) {
      const [c, s] = rawInput.split("#", 2);
      parsedCode = c.trim();
      parsedState = s.trim() || undefined;
    } else if (rawInput.includes(":")) {
      const [c, s] = rawInput.split(":", 2);
      parsedCode = c.trim();
      parsedState = s.trim() || undefined;
    }

    setIsRegistering(true);
    setMessage(null);
    try {
      const tokenRes: any = await invoke("twitch_register_code", {
        clientId,
        clientSecret,
        code: parsedCode,
        state: parsedState,
      });
      if (tokenRes?.success && tokenRes.has_access_token) {
        await onUpdateSetting("twitch_bot_id", tokenRes.user_id);
        await onUpdateSetting("twitch_bot_username", tokenRes.login);
        setMessage({
          text: "✅ トークンの登録と検証に成功しました！",
          type: "success",
        });
        setAuthCode("");
        await fetchStatus();
      } else {
        setMessage({
          text: "トークンの取得に失敗しました。認証コードを確認してください。",
          type: "error",
        });
      }
    } catch (e) {
      setMessage({ text: `トークン登録エラー: ${e}`, type: "error" });
    } finally {
      setIsRegistering(false);
    }
  };

  const handleTestConnection = async () => {
    setIsToggling(true);
    setMessage(null);
    try {
      const channel = String(
        settings.twitch_channel || settings.user_name || "Kota",
      ).trim();
      const botNick = String(
        settings.twitch_bot_username || "justinfan12345",
      ).trim();
      const oauthToken = "";

      await invoke("twitch_connect", {
        settings: {
          channel,
          bot_nick: botNick,
          oauth_token: oauthToken,
        },
      });
      setMessage({
        text: `✅ Twitch チャンネル '#${channel}' への接続テストに成功しました！（※実際の配信セッション開始時に自動接続されます）`,
        type: "success",
      });
      await fetchStatus();
    } catch (e) {
      setMessage({ text: `Twitch 接続テスト失敗: ${e}`, type: "error" });
    } finally {
      setIsToggling(false);
    }
  };

  return (
    <div className="flex flex-col gap-4 font-sans text-xs">
      {/* 接続ステータスバー */}
      <div className="flex items-center justify-between p-3 rounded-[8px] bg-[#08090a] border border-[#23252a]">
        <div className="flex items-center gap-2.5">
          <div
            className={`w-2.5 h-2.5 rounded-full ${
              twitchStatus.connected
                ? "bg-[#27a644] shadow-[0_0_8px_#27a644]"
                : "bg-[#62666d]"
            }`}
          />
          <div>
            <div className="text-white font-medium flex items-center gap-2">
              <span>Twitch Bot Status:</span>
              <span
                className={`font-mono text-[11px] px-1.5 py-0.5 rounded ${
                  twitchStatus.connected
                    ? "bg-[#27a644]/20 text-[#27a644] border border-[#27a644]/40"
                    : "bg-[#23252a] text-[#8a8f98]"
                }`}
              >
                {twitchStatus.connected
                  ? "CONNECTED (ONLINE)"
                  : "READY (Auto-connects on Session Start)"}
              </span>
            </div>
            <div className="text-[11px] text-[#8a8f98] mt-0.5 flex flex-wrap gap-x-3">
              <span>
                Target Channel:{" "}
                <span className="text-[#e4f222] font-mono">
                  #
                  {String(
                    settings.twitch_channel || settings.user_name || "Kota",
                  )}
                </span>
              </span>
              {Boolean(settings.twitch_bot_username) && (
                <span>
                  Bot:{" "}
                  <span className="text-[#d0d6e0] font-mono">
                    {String(settings.twitch_bot_username)}
                  </span>
                  {settings.twitch_bot_id
                    ? ` (ID: ${String(settings.twitch_bot_id)})`
                    : null}
                </span>
              )}
            </div>
          </div>
        </div>

        {/* 接続テストボタン */}
        <button
          onClick={handleTestConnection}
          disabled={isToggling}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-[6px] font-semibold bg-[#e4f222] text-[#08090a] hover:bg-[#e4f222]/90 disabled:opacity-50 transition-all shadow-sm"
        >
          {isToggling ? (
            <RefreshCw className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <Power className="w-3.5 h-3.5" />
          )}
          <span>{isToggling ? "Testing..." : "Test Connection"}</span>
        </button>
      </div>

      {/* メッセージ通知 */}
      {message && (
        <div
          className={`p-2.5 rounded-[6px] text-[11px] border leading-relaxed ${
            message.type === "success"
              ? "bg-[#27a644]/10 text-[#27a644] border-[#27a644]/30"
              : message.type === "error"
                ? "bg-[#eb5757]/10 text-[#eb5757] border-[#eb5757]/30"
                : "bg-[#02b8cc]/10 text-[#02b8cc] border-[#02b8cc]/30"
          }`}
        >
          {message.text}
        </div>
      )}

      {/* 1. API 認証クレデンシャル */}
      <div className="flex flex-col gap-3 p-3.5 rounded-[8px] bg-[#08090a] border border-[#23252a]">
        <div className="text-[#d0d6e0] font-semibold flex items-center gap-1.5">
          <Key className="w-3.5 h-3.5 text-[#e4f222]" />
          <span>Twitch API Credentials</span>
        </div>

        <div className="grid grid-cols-2 gap-3">
          <div className="col-span-2">
            <label className="block text-[#8a8f98] mb-1 font-medium flex items-center justify-between">
              <span>Channel (配信チャンネル名)</span>
              <span className="text-[#62666d] text-[10px]">
                未入力時は User Name ({String(settings.user_name || "Kota")})
                を自動使用
              </span>
            </label>
            <input
              type="text"
              value={String(settings.twitch_channel || "")}
              onChange={(e) =>
                onUpdateSetting("twitch_channel", e.target.value)
              }
              className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
              placeholder="e.g. your_twitch_channel"
            />
          </div>

          <div>
            <label className="block text-[#8a8f98] mb-1 font-medium">
              Bot Username
            </label>
            <input
              type="text"
              value={String(settings.twitch_bot_username || "")}
              onChange={(e) =>
                onUpdateSetting("twitch_bot_username", e.target.value)
              }
              className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0]"
              placeholder="e.g. MyTwitchBot"
            />
          </div>

          <div>
            <label className="block text-[#8a8f98] mb-1 font-medium">
              Bot ID{" "}
              <span className="text-[#62666d] text-[10px]">
                (Token登録時に自動設定)
              </span>
            </label>
            <input
              type="text"
              value={String(settings.twitch_bot_id || "")}
              onChange={(e) => onUpdateSetting("twitch_bot_id", e.target.value)}
              className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono"
              placeholder="e.g. 123456789"
            />
          </div>

          <div>
            <label className="block text-[#8a8f98] mb-1 font-medium">
              Client ID
            </label>
            <input
              type="password"
              value={String(settings.twitch_client_id || "")}
              onChange={(e) =>
                onUpdateSetting("twitch_client_id", e.target.value)
              }
              className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono"
              placeholder="Twitch Developer Console Client ID"
            />
          </div>

          <div>
            <label className="block text-[#8a8f98] mb-1 font-medium flex items-center justify-between">
              <span>Client Secret</span>
              {hasSavedSecret && (
                <span className="text-[#27a644] text-[10px] font-normal">
                  ✓ OS資格情報ストアに安全に保存済み
                </span>
              )}
            </label>
            <input
              type="password"
              value={clientSecretInput}
              onChange={(e) => {
                setClientSecretInput(e.target.value);
                onUpdateSetting("twitch_client_secret", e.target.value);
              }}
              className="w-full linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono"
              placeholder={
                hasSavedSecret
                  ? "•••••••• (安全に保存済み・変更時のみ入力)"
                  : "Twitch Developer Console Secret"
              }
            />
          </div>
        </div>
      </div>

      {/* 2. OAuth 認証 & トークン登録手順 */}
      <div className="flex flex-col gap-3 p-3.5 rounded-[8px] bg-[#08090a] border border-[#23252a]">
        <div className="text-[#d0d6e0] font-semibold flex items-center gap-1.5">
          <ExternalLink className="w-3.5 h-3.5 text-[#02b8cc]" />
          <span>OAuth 2.0 Token Setup</span>
        </div>

        <div className="flex flex-col gap-2.5 text-[11px] text-[#8a8f98]">
          <div className="flex items-center justify-between">
            <span>
              Step 1: Twitch 認可ページを開いてアカウントを認可します。
            </span>
            <div className="flex gap-1.5">
              <button
                onClick={handleOpenAuthUrl}
                className="flex items-center gap-1.5 px-2.5 py-1 bg-[#02b8cc]/20 hover:bg-[#02b8cc]/30 text-[#02b8cc] border border-[#02b8cc]/40 rounded-[4px] font-semibold transition-colors"
              >
                <ExternalLink className="w-3 h-3" />
                <span>Open Auth Page</span>
              </button>
              <button
                onClick={handleCopyAuthUrl}
                className="flex items-center gap-1.5 px-2.5 py-1 bg-[#161718] hover:bg-[#23252a] text-[#d0d6e0] border border-[#383b3f] rounded-[4px] transition-colors"
              >
                {copiedUrl ? (
                  <Check className="w-3 h-3 text-[#27a644]" />
                ) : (
                  <Copy className="w-3 h-3" />
                )}
                <span>{copiedUrl ? "Copied URL!" : "Copy URL"}</span>
              </button>
            </div>
          </div>

          <div>
            <span>
              Step 2:
              認可後にリダイレクトされたページに表示される認証コード（code）を貼り付けて登録します。
            </span>
            <div className="flex gap-2 mt-1.5">
              <input
                type="text"
                placeholder="Paste authorization code here..."
                value={authCode}
                onChange={(e) => setAuthCode(e.target.value)}
                className="flex-1 linear-input py-1.5 px-2 bg-[#0f1011] text-[#d0d6e0] font-mono text-xs"
              />
              <button
                onClick={handleRegisterCode}
                disabled={isRegistering || !authCode.trim()}
                className="flex items-center gap-1.5 px-3 py-1.5 bg-[#27a644] hover:bg-[#27a644]/90 disabled:opacity-50 text-white font-semibold rounded-[4px] transition-all"
              >
                {isRegistering ? (
                  <RefreshCw className="w-3 h-3 animate-spin" />
                ) : (
                  <Key className="w-3 h-3" />
                )}
                <span>Register Token</span>
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
