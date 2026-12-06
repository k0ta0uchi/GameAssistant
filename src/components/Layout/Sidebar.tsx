import React from 'react';
import { Settings, Database, Camera } from 'lucide-react';
import { ActionButtons } from '../Controls/ActionButtons';
import { AudioCard } from '../Controls/AudioCard';
import { TargetWindowCard } from '../Controls/TargetWindowCard';
import { ResourceCard } from '../Controls/ResourceCard';
import { ResourceInfo } from '../../types';

interface SidebarProps {
  sessionRunning: boolean;
  sessionStarting?: boolean;
  enginesReady?: boolean;
  enginesInitializing?: boolean;
  onStartSession: () => void;
  onStopSession: () => void;
  onRestartWhisper: () => void;
  autoCommentaryEnabled: boolean;
  onToggleAutoCommentary: (enabled: boolean) => Promise<void>;

  inputDevices: string[];
  selectedDevice: string;
  onDeviceChange: (dev: string) => void;
  levelMeter: number;
  enableDiscordCapture: boolean;
  onToggleDiscordCapture: (enabled: boolean) => void;
  discordDevices: string[];
  selectedDiscordDevice: string;
  onDiscordDeviceChange: (dev: string) => void;
  discordLevelMeter?: number;

  windows: string[];
  selectedWindow: string;
  onWindowChange: (win: string) => void;
  onRefreshWindows: () => void;
  previewImage: string | null;
  onFetchPreview: () => void;

  vram: ResourceInfo;
  ram: ResourceInfo;

  onOpenSettings: () => void;
  onOpenMemory: () => void;
  onOpenScreenshots?: () => void;
  isConnected: boolean;
}

export const Sidebar: React.FC<SidebarProps> = ({
  sessionRunning,
  sessionStarting = false,
  enginesReady = true,
  enginesInitializing = false,
  onStartSession,
  onStopSession,
  onRestartWhisper,
  autoCommentaryEnabled,
  onToggleAutoCommentary,
  inputDevices,
  selectedDevice,
  onDeviceChange,
  levelMeter,
  enableDiscordCapture,
  onToggleDiscordCapture,
  discordDevices,
  selectedDiscordDevice,
  onDiscordDeviceChange,
  discordLevelMeter = 0,
  windows,
  selectedWindow,
  onWindowChange,
  onRefreshWindows,
  previewImage,
  onFetchPreview,
  vram,
  ram,
  onOpenSettings,
  onOpenMemory,
  onOpenScreenshots,
  isConnected,
}) => {
  return (
    <aside className="w-80 h-screen bg-[#08090a] border-r border-[#23252a] flex flex-col justify-between p-3.5 gap-3 overflow-y-auto shrink-0 select-none">
      <div className="flex flex-col gap-3">
        {/* アプリタイトル & 接続インジケーター */}
        <div className="flex items-center justify-between pb-2 border-b border-[#23252a]">
          <div className="flex items-center gap-2">
            <div className="w-2.5 h-2.5 rounded-full bg-[#e4f222] shadow-[0_0_8px_#e4f222]" />
            <h1 className="text-sm font-semibold tracking-wide text-white">GameAssistant</h1>
          </div>
          <div className="flex items-center gap-1.5 text-[11px] font-mono">
            <span
              className={`w-1.5 h-1.5 rounded-full ${
                isConnected ? 'bg-[#27a644]' : 'bg-[#eb5757]'
              }`}
            />
            <span className="text-[#8a8f98]">{isConnected ? 'ONLINE' : 'OFFLINE'}</span>
          </div>
        </div>

        {/* セッション操作ボタン */}
        <ActionButtons
          sessionRunning={sessionRunning}
          sessionStarting={sessionStarting}
          enginesReady={enginesReady}
          enginesInitializing={enginesInitializing}
          onStart={onStartSession}
          onStop={onStopSession}
          onRestartWhisper={onRestartWhisper}
          autoCommentaryEnabled={autoCommentaryEnabled}
          onToggleAutoCommentary={onToggleAutoCommentary}
        />

        {/* オーディオカード */}
        <AudioCard
          inputDevices={inputDevices}
          selectedDevice={selectedDevice}
          onDeviceChange={onDeviceChange}
          levelMeter={levelMeter}
          enableDiscordCapture={enableDiscordCapture}
          onToggleDiscordCapture={onToggleDiscordCapture}
          discordDevices={discordDevices}
          selectedDiscordDevice={selectedDiscordDevice}
          onDiscordDeviceChange={onDiscordDeviceChange}
          discordLevelMeter={discordLevelMeter}
        />

        {/* ターゲットウィンドウカード */}
        <TargetWindowCard
          windows={windows}
          selectedWindow={selectedWindow}
          onWindowChange={onWindowChange}
          onRefresh={onRefreshWindows}
          previewImage={previewImage}
          onFetchPreview={onFetchPreview}
        />

        {/* リソースカード */}
        <ResourceCard vram={vram} ram={ram} />
      </div>

      {/* フッターナビゲーション (Settings / Memory / Gallery) */}
      <div className="pt-2 border-t border-[#23252a] grid grid-cols-3 gap-1.5">
        <button
          onClick={onOpenSettings}
          className="flex items-center justify-center gap-1 py-2 px-2 linear-btn-ghost text-xs font-medium"
        >
          <Settings className="w-3.5 h-3.5 shrink-0" />
          <span>Settings</span>
        </button>
        <button
          onClick={onOpenMemory}
          className="flex items-center justify-center gap-1 py-2 px-2 linear-btn-ghost text-xs font-medium"
        >
          <Database className="w-3.5 h-3.5 shrink-0" />
          <span>Memory</span>
        </button>
        <button
          onClick={onOpenScreenshots}
          className="flex items-center justify-center gap-1 py-2 px-2 linear-btn-ghost text-xs font-medium"
          title="Screenshot Gallery"
        >
          <Camera className="w-3.5 h-3.5 shrink-0" />
          <span>Gallery</span>
        </button>
      </div>
    </aside>
  );
};

