use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{Monitor, PhysicalPosition, PhysicalSize, Position, Size, Window, WebviewWindow};

pub trait WindowLike {
    fn outer_size(&self) -> tauri::Result<PhysicalSize<u32>>;
    fn outer_position(&self) -> tauri::Result<PhysicalPosition<i32>>;
    fn is_maximized(&self) -> tauri::Result<bool>;
    fn available_monitors(&self) -> tauri::Result<Vec<Monitor>>;
    fn set_size(&self, size: Size) -> tauri::Result<()>;
    fn set_position(&self, position: Position) -> tauri::Result<()>;
    fn center(&self) -> tauri::Result<()>;
    fn maximize(&self) -> tauri::Result<()>;
}

impl WindowLike for Window {
    fn outer_size(&self) -> tauri::Result<PhysicalSize<u32>> { self.outer_size() }
    fn outer_position(&self) -> tauri::Result<PhysicalPosition<i32>> { self.outer_position() }
    fn is_maximized(&self) -> tauri::Result<bool> { self.is_maximized() }
    fn available_monitors(&self) -> tauri::Result<Vec<Monitor>> { self.available_monitors() }
    fn set_size(&self, size: Size) -> tauri::Result<()> { self.set_size(size) }
    fn set_position(&self, position: Position) -> tauri::Result<()> { self.set_position(position) }
    fn center(&self) -> tauri::Result<()> { self.center() }
    fn maximize(&self) -> tauri::Result<()> { self.maximize() }
}

impl WindowLike for WebviewWindow {
    fn outer_size(&self) -> tauri::Result<PhysicalSize<u32>> { self.outer_size() }
    fn outer_position(&self) -> tauri::Result<PhysicalPosition<i32>> { self.outer_position() }
    fn is_maximized(&self) -> tauri::Result<bool> { self.is_maximized() }
    fn available_monitors(&self) -> tauri::Result<Vec<Monitor>> { self.available_monitors() }
    fn set_size(&self, size: Size) -> tauri::Result<()> { self.set_size(size) }
    fn set_position(&self, position: Position) -> tauri::Result<()> { self.set_position(position) }
    fn center(&self) -> tauri::Result<()> { self.center() }
    fn maximize(&self) -> tauri::Result<()> { self.maximize() }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowState {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub is_maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 840,
            x: 100,
            y: 100,
            is_maximized: false,
        }
    }
}

#[derive(Clone)]
pub struct WindowStateManager {
    root_dir: PathBuf,
    current_state: Arc<RwLock<WindowState>>,
}

impl WindowStateManager {
    pub fn new(root_dir: PathBuf) -> Self {
        let initial = Self::load_from_disk(&root_dir).unwrap_or_default();
        Self {
            root_dir,
            current_state: Arc::new(RwLock::new(initial)),
        }
    }

    pub fn get_state(&self) -> WindowState {
        self.current_state.read().clone()
    }

    fn load_from_disk(root_dir: &Path) -> Option<WindowState> {
        let path = root_dir.join("window_state.json");
        if path.exists() {
            let content = fs::read_to_string(&path).ok()?;
            serde_json::from_str::<WindowState>(&content).ok()
        } else {
            None
        }
    }

    /// ウィンドウの位置・サイズ・最大化状態を読み取り、内部ステートを更新する
    pub fn update_from_window<W: WindowLike>(&self, window: &W) {
        let is_maximized = window.is_maximized().unwrap_or(false);

        if !is_maximized {
            if let (Ok(size), Ok(pos)) = (window.outer_size(), window.outer_position()) {
                if size.width >= 400 && size.height >= 300 {
                    let mut lock = self.current_state.write();
                    lock.width = size.width;
                    lock.height = size.height;
                    lock.x = pos.x;
                    lock.y = pos.y;
                    lock.is_maximized = false;
                }
            }
        } else {
            let mut lock = self.current_state.write();
            lock.is_maximized = true;
        }
    }

    /// ディスクに現在のウィンドウ状態を保存する
    pub fn save_to_disk(&self) {
        let state = self.current_state.read().clone();
        let path = self.root_dir.join("window_state.json");
        if let Ok(json) = serde_json::to_string_pretty(&state) {
            let _ = fs::write(path, json);
        }
    }

    /// 起動時に前回のウィンドウ位置・サイズ・最大化状態を復元する
    pub fn restore_state<W: WindowLike>(&self, window: &W) {
        let state = self.current_state.read().clone();

        // 最小サイズの保護（tauri.conf.json の minWidth: 1000, minHeight: 650 を基準）
        let width = state.width.max(1000);
        let height = state.height.max(650);

        // 1. サイズを設定
        let _ = window.set_size(Size::Physical(PhysicalSize::new(width, height)));

        // 2. 位置の安全検証（現在のモニタ群の表示領域内に収まっているか確認）
        let mut position_valid = false;
        if let Ok(monitors) = window.available_monitors() {
            for monitor in monitors {
                let m_pos = monitor.position();
                let m_size = monitor.size();
                let m_right = m_pos.x + m_size.width as i32;
                let m_bottom = m_pos.y + m_size.height as i32;

                // ウィンドウ上部バー（タイトルバー付近）がモニタ領域内に収まっているか
                if state.x >= m_pos.x - (width as i32 - 100)
                    && state.x < m_right - 100
                    && state.y >= m_pos.y
                    && state.y < m_bottom - 100
                {
                    position_valid = true;
                    break;
                }
            }
        }

        if position_valid {
            let _ = window.set_position(Position::Physical(PhysicalPosition::new(state.x, state.y)));
        } else {
            // モニタ外（マルチモニタ構成変更等）の場合は安全に画面中央に配置
            let _ = window.center();
        }

        // 3. 最大化状態の復元
        if state.is_maximized {
            let _ = window.maximize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_window_state_default() {
        let state = WindowState::default();
        assert_eq!(state.width, 1280);
        assert_eq!(state.height, 840);
        assert_eq!(state.x, 100);
        assert_eq!(state.y, 100);
        assert!(!state.is_maximized);
    }

    #[test]
    fn test_window_state_json_roundtrip() {
        let state = WindowState {
            width: 1400,
            height: 900,
            x: 250,
            y: 180,
            is_maximized: true,
        };

        let json = serde_json::to_string(&state).expect("serialize failed");
        let decoded: WindowState = serde_json::from_str(&json).expect("deserialize failed");
        assert_eq!(state, decoded);
    }

    #[test]
    fn test_window_state_manager_save_load() {
        let unique_name = format!(
            "ga_window_state_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let temp_dir = std::env::temp_dir().join(unique_name);
        let _ = fs::create_dir_all(&temp_dir);

        let mgr = WindowStateManager::new(temp_dir.clone());
        assert_eq!(mgr.get_state(), WindowState::default());

        {
            let mut lock = mgr.current_state.write();
            lock.width = 1600;
            lock.height = 1000;
            lock.x = 200;
            lock.y = 150;
            lock.is_maximized = false;
        }
        mgr.save_to_disk();

        // 別のマネージャーインスタンスで再読込確認
        let mgr_reloaded = WindowStateManager::new(temp_dir.clone());
        let loaded = mgr_reloaded.get_state();
        assert_eq!(loaded.width, 1600);
        assert_eq!(loaded.height, 1000);
        assert_eq!(loaded.x, 200);
        assert_eq!(loaded.y, 150);
        assert!(!loaded.is_maximized);

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
