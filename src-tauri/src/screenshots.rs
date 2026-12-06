//! Session screenshot recording, Lossy WebP optimization, and gallery management.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Local;
use image::{imageops::FilterType, RgbaImage};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

const SAMPLE_W: u32 = 32;
const SAMPLE_H: u32 = 18;
const MAX_LONG_EDGE: u32 = 1920;
const WEBP_QUALITY: f32 = 82.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScreenshotSessionInfo {
    pub folder_name: String,
    pub session_id: String,
    pub started_at: String,
    pub window_title: String,
    pub count: usize,
    pub favorite_count: usize,
    pub total_bytes: u64,
    pub cover_path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScreenshotItem {
    pub filename: String,
    pub full_path: String,
    pub captured_at: String,
    pub trigger: String,
    pub is_favorite: bool,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct SessionMetadata {
    pub session_id: String,
    pub started_at: String,
    pub window_title: String,
    #[serde(default)]
    pub favorites: BTreeSet<String>,
    #[serde(default)]
    pub triggers: BTreeMap<String, String>,
}

pub struct ActiveScreenshotSession {
    pub session_id: String,
    pub folder_name: String,
    pub folder_path: PathBuf,
    pub window_title: String,
    pub saved_count: usize,
    prev_luma: Option<Vec<u8>>,
}

#[derive(Clone, Default)]
pub struct ScreenshotManager {
    active: std::sync::Arc<Mutex<Option<ActiveScreenshotSession>>>,
}

impl ScreenshotManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_session(&self, root_dir: &Path, session_id: &str, window_title: &str) {
        let now = Local::now();
        let stamp = now.format("%Y-%m-%d_%H-%M-%S").to_string();
        let safe_title = sanitize_folder_label(window_title);
        let base_name = if safe_title.is_empty() {
            stamp.clone()
        } else {
            format!("{stamp}_{safe_title}")
        };
        let screenshots_root = root_dir.join("screenshots");
        let _ = fs::create_dir_all(&screenshots_root);
        let folder_path = unique_dir_path(&screenshots_root, &base_name);
        let folder_name = folder_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&base_name)
            .to_string();

        if fs::create_dir_all(&folder_path).is_ok() {
            let meta = SessionMetadata {
                session_id: session_id.to_string(),
                started_at: now.to_rfc3339(),
                window_title: window_title.to_string(),
                favorites: BTreeSet::new(),
                triggers: BTreeMap::new(),
            };
            let _ = write_metadata(&folder_path, &meta);
        }

        *self.active.lock() = Some(ActiveScreenshotSession {
            session_id: session_id.to_string(),
            folder_name,
            folder_path,
            window_title: window_title.to_string(),
            saved_count: 0,
            prev_luma: None,
        });
    }

    /// Returns `(folder_name, saved_count)` when ending the session if matching.
    pub fn end_session(&self, session_id: &str) -> Option<(String, usize)> {
        let mut guard = self.active.lock();
        if let Some(current) = guard.as_ref() {
            if current.session_id == session_id {
                let info = (current.folder_name.clone(), current.saved_count);
                *guard = None;
                return Some(info);
            }
        }
        None
    }

    pub fn is_active_for(&self, session_id: &str) -> bool {
        self.active
            .lock()
            .as_ref()
            .is_some_and(|s| s.session_id == session_id)
    }

    pub fn update_window_title(&self, session_id: &str, window_title: &str) {
        let trimmed = window_title.trim();
        if trimmed.is_empty() {
            return;
        }
        let folder_path = {
            let guard = self.active.lock();
            let Some(active) = guard.as_ref().filter(|s| s.session_id == session_id) else {
                return;
            };
            active.folder_path.clone()
        };
        let _meta_guard = metadata_lock();
        if let Some(mut meta) = read_metadata(&folder_path) {
            if meta.window_title != trimmed {
                meta.window_title = trimmed.to_string();
                let _ = write_metadata(&folder_path, &meta);
            }
        }
    }

    pub fn save_rgba_frame(
        &self,
        root_dir: &Path,
        session_id: &str,
        img: &RgbaImage,
        trigger: &str,
        max_storage_mb: u64,
    ) -> Result<Option<String>, String> {
        let (folder_path, prev_luma) = {
            let guard = self.active.lock();
            let Some(active) = guard.as_ref().filter(|s| s.session_id == session_id) else {
                return Ok(None);
            };
            (active.folder_path.clone(), active.prev_luma.clone())
        };

        let sample = compute_luma_sample(img);
        if is_black_frame(&sample) {
            return Ok(None);
        }
        if let Some(prev) = prev_luma.as_deref() {
            let diff = mean_abs_diff(&sample, prev);
            let threshold = if trigger == "random" { 2.5 } else { 0.8 };
            if diff < threshold {
                return Ok(None);
            }
        }

        let resized = resize_if_needed(img);
        let encoder = webp::Encoder::from_rgba(resized.as_raw(), resized.width(), resized.height());
        let webp_mem = encoder.encode(WEBP_QUALITY);

        fs::create_dir_all(&folder_path).map_err(|e| e.to_string())?;
        let now = Local::now();
        let stamp = now.format("%H-%M-%S_%3f").to_string();
        let safe_trigger = sanitize_folder_label(trigger);
        let filename = unique_webp_filename(&folder_path, &format!("{stamp}_{safe_trigger}"));
        let target_path = folder_path.join(&filename);
        fs::write(&target_path, &*webp_mem).map_err(|e| e.to_string())?;

        // Update session state and metadata
        {
            let mut guard = self.active.lock();
            if let Some(active) = guard.as_mut().filter(|s| s.session_id == session_id) {
                active.prev_luma = Some(sample);
                active.saved_count += 1;
            }
        }
        {
            let _meta_guard = metadata_lock();
            let mut meta = read_metadata(&folder_path).unwrap_or_default();
            meta.triggers.insert(filename.clone(), trigger.to_string());
            let _ = write_metadata(&folder_path, &meta);
        }

        if max_storage_mb > 0 {
            let current_folder = folder_path
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string());
            let _ = enforce_storage_limit(root_dir, max_storage_mb, current_folder.as_deref());
        }

        Ok(Some(filename))
    }

    pub fn save_data_url_frame(
        &self,
        root_dir: &Path,
        session_id: &str,
        data_url: &str,
        trigger: &str,
        max_storage_mb: u64,
    ) -> Result<Option<String>, String> {
        let b64 = data_url
            .split_once(',')
            .map(|(_, rhs)| rhs)
            .unwrap_or(data_url);
        let bytes = BASE64
            .decode(b64)
            .map_err(|e| format!("base64 decode failed: {e}"))?;
        let dyn_img = image::load_from_memory(&bytes)
            .map_err(|e| format!("image decode failed: {e}"))?;
        let rgba = dyn_img.to_rgba8();
        self.save_rgba_frame(root_dir, session_id, &rgba, trigger, max_storage_mb)
    }
}

fn sanitize_folder_label(input: &str) -> String {
    let mut out = String::new();
    for ch in input.trim().chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_whitespace() {
            if !out.ends_with('_') {
                out.push('_');
            }
        }
        if out.chars().count() >= 32 {
            break;
        }
    }
    out.trim_matches('_').to_string()
}

fn unique_dir_path(parent: &Path, base: &str) -> PathBuf {
    let first = parent.join(base);
    if !first.exists() {
        return first;
    }
    for i in 2..1000 {
        let cand = parent.join(format!("{base}_{i}"));
        if !cand.exists() {
            return cand;
        }
    }
    parent.join(format!("{base}_{}", uuid::Uuid::new_v4().simple()))
}

fn unique_webp_filename(dir: &Path, stem: &str) -> String {
    let first = format!("{stem}.webp");
    if !dir.join(&first).exists() {
        return first;
    }
    for i in 2..1000 {
        let cand = format!("{stem}_{i}.webp");
        if !dir.join(&cand).exists() {
            return cand;
        }
    }
    format!("{stem}_{}.webp", uuid::Uuid::new_v4().simple())
}

fn validate_single_component(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
    {
        return Err("invalid path component".to_string());
    }
    Ok(())
}

fn compute_luma_sample(img: &RgbaImage) -> Vec<u8> {
    let w = img.width().max(1);
    let h = img.height().max(1);
    let mut out = Vec::with_capacity((SAMPLE_W * SAMPLE_H) as usize);
    for sy in 0..SAMPLE_H {
        let y = ((sy as u64 * h as u64) / SAMPLE_H as u64).min((h - 1) as u64) as u32;
        for sx in 0..SAMPLE_W {
            let x = ((sx as u64 * w as u64) / SAMPLE_W as u64).min((w - 1) as u64) as u32;
            let p = img.get_pixel(x, y).0;
            // BT.601 luma approximation
            let luma = ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
            out.push(luma);
        }
    }
    out
}

fn is_black_frame(sample: &[u8]) -> bool {
    if sample.is_empty() {
        return true;
    }
    let sum: u64 = sample.iter().map(|&v| v as u64).sum();
    let max_val = sample.iter().copied().max().unwrap_or(0);
    let avg = sum as f64 / sample.len() as f64;
    avg < 4.0 && max_val < 12
}

fn mean_abs_diff(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 255.0;
    }
    let sum: u64 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| x.abs_diff(y) as u64)
        .sum();
    sum as f64 / a.len() as f64
}

fn resize_if_needed(img: &RgbaImage) -> std::borrow::Cow<'_, RgbaImage> {
    let (w, h) = (img.width(), img.height());
    let long = w.max(h);
    if long <= MAX_LONG_EDGE || w == 0 || h == 0 {
        return std::borrow::Cow::Borrowed(img);
    }
    let scale = MAX_LONG_EDGE as f64 / long as f64;
    let new_w = ((w as f64 * scale).round() as u32).max(1);
    let new_h = ((h as f64 * scale).round() as u32).max(1);
    std::borrow::Cow::Owned(image::imageops::resize(
        img,
        new_w,
        new_h,
        FilterType::Triangle,
    ))
}

fn metadata_path(folder_path: &Path) -> PathBuf {
    folder_path.join("session.json")
}

fn read_metadata(folder_path: &Path) -> Option<SessionMetadata> {
    let text = fs::read_to_string(metadata_path(folder_path)).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_metadata(folder_path: &Path, meta: &SessionMetadata) -> Result<(), String> {
    let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    fs::write(metadata_path(folder_path), text).map_err(|e| e.to_string())
}

static METADATA_LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();

fn metadata_lock() -> parking_lot::MutexGuard<'static, ()> {
    METADATA_LOCK.get_or_init(|| Mutex::new(())).lock()
}

pub fn list_sessions(root_dir: &Path) -> Result<Vec<ScreenshotSessionInfo>, String> {
    let base = root_dir.join("screenshots");
    if !base.exists() {
        return Ok(Vec::new());
    }
    let mut sessions = Vec::new();
    let entries = fs::read_dir(&base).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let folder_name = entry.file_name().to_string_lossy().to_string();
        let meta = read_metadata(&path).unwrap_or_else(|| SessionMetadata {
            session_id: String::new(),
            started_at: folder_name.clone(),
            window_title: String::new(),
            favorites: BTreeSet::new(),
            triggers: BTreeMap::new(),
        });

        let mut webps: Vec<(String, u64)> = Vec::new();
        if let Ok(files) = fs::read_dir(&path) {
            for f in files.flatten() {
                let fp = f.path();
                if fp.is_file()
                    && fp
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("webp"))
                {
                    let fname = f.file_name().to_string_lossy().to_string();
                    let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
                    webps.push((fname, sz));
                }
            }
        }
        webps.sort_by(|a, b| a.0.cmp(&b.0));
        let count = webps.len();
        let total_bytes: u64 = webps.iter().map(|(_, s)| *s).sum();
        let favorite_count = webps
            .iter()
            .filter(|(name, _)| meta.favorites.contains(name))
            .count();
        let cover_path = webps
            .first()
            .map(|(name, _)| path.join(name).to_string_lossy().to_string());

        sessions.push(ScreenshotSessionInfo {
            folder_name,
            session_id: meta.session_id,
            started_at: meta.started_at,
            window_title: meta.window_title,
            count,
            favorite_count,
            total_bytes,
            cover_path,
        });
    }
    sessions.sort_by(|a, b| b.folder_name.cmp(&a.folder_name));
    Ok(sessions)
}

pub fn list_session_screenshots(
    root_dir: &Path,
    folder_name: &str,
) -> Result<Vec<ScreenshotItem>, String> {
    validate_single_component(folder_name)?;
    let path = root_dir.join("screenshots").join(folder_name);
    if !path.is_dir() {
        return Ok(Vec::new());
    }
    let meta = read_metadata(&path).unwrap_or_default();
    let mut items = Vec::new();
    let files = fs::read_dir(&path).map_err(|e| e.to_string())?;
    for f in files.flatten() {
        let fp = f.path();
        if !fp.is_file()
            || !fp
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("webp"))
        {
            continue;
        }
        let filename = f.file_name().to_string_lossy().to_string();
        let bytes = f.metadata().map(|m| m.len()).unwrap_or(0);
        let captured_at = f
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .map(|t| {
                let dt: chrono::DateTime<Local> = t.into();
                dt.format("%Y-%m-%d %H:%M:%S").to_string()
            })
            .unwrap_or_else(|| filename.clone());
        let trigger = meta
            .triggers
            .get(&filename)
            .cloned()
            .unwrap_or_else(|| "random".to_string());
        let is_favorite = meta.favorites.contains(&filename);
        items.push(ScreenshotItem {
            filename,
            full_path: fp.to_string_lossy().to_string(),
            captured_at,
            trigger,
            is_favorite,
            bytes,
        });
    }
    items.sort_by(|a, b| a.filename.cmp(&b.filename));
    Ok(items)
}

pub fn toggle_favorite(
    root_dir: &Path,
    folder_name: &str,
    filename: &str,
) -> Result<bool, String> {
    validate_single_component(folder_name)?;
    validate_single_component(filename)?;
    let path = root_dir.join("screenshots").join(folder_name);
    if !path.is_dir() {
        return Err("session folder not found".to_string());
    }
    let _meta_guard = metadata_lock();
    let mut meta = read_metadata(&path).unwrap_or_default();
    let now_fav = if meta.favorites.contains(filename) {
        meta.favorites.remove(filename);
        false
    } else {
        meta.favorites.insert(filename.to_string());
        true
    };
    write_metadata(&path, &meta)?;
    Ok(now_fav)
}

pub fn delete_screenshot(
    root_dir: &Path,
    folder_name: &str,
    filename: &str,
) -> Result<(), String> {
    validate_single_component(folder_name)?;
    validate_single_component(filename)?;
    let folder = root_dir.join("screenshots").join(folder_name);
    let target = folder.join(filename);
    if target.is_file() {
        fs::remove_file(&target).map_err(|e| e.to_string())?;
    }
    let _meta_guard = metadata_lock();
    if let Some(mut meta) = read_metadata(&folder) {
        meta.favorites.remove(filename);
        meta.triggers.remove(filename);
        let _ = write_metadata(&folder, &meta);
    }
    Ok(())
}

pub fn delete_session(root_dir: &Path, folder_name: &str) -> Result<(), String> {
    validate_single_component(folder_name)?;
    let folder = root_dir.join("screenshots").join(folder_name);
    if folder.is_dir() {
        fs::remove_dir_all(&folder).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn read_screenshot_png_base64(
    root_dir: &Path,
    folder_name: &str,
    filename: &str,
) -> Result<String, String> {
    validate_single_component(folder_name)?;
    validate_single_component(filename)?;
    let target = root_dir.join("screenshots").join(folder_name).join(filename);
    let bytes = fs::read(&target).map_err(|e| e.to_string())?;
    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
    let mut png_bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png_bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(BASE64.encode(png_bytes.into_inner()))
}

fn enforce_storage_limit(
    root_dir: &Path,
    max_storage_mb: u64,
    active_folder: Option<&str>,
) -> Result<(), String> {
    let limit_bytes = max_storage_mb.saturating_mul(1024 * 1024);
    let mut sessions = list_sessions(root_dir)?;
    let mut total: u64 = sessions.iter().map(|s| s.total_bytes).sum();
    if total <= limit_bytes {
        return Ok(());
    }
    // Oldest first
    sessions.reverse();
    for s in sessions {
        if total <= limit_bytes {
            break;
        }
        if active_folder == Some(s.folder_name.as_str()) {
            continue;
        }
        if s.favorite_count == 0 {
            let _ = delete_session(root_dir, &s.folder_name);
            total = total.saturating_sub(s.total_bytes);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn black_and_static_frames_are_skipped_and_changed_frames_saved() {
        let temp = std::env::temp_dir().join(format!("ga-ss-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp).unwrap();
        let mgr = ScreenshotManager::new();
        mgr.begin_session(&temp, "sess-1", "Test Game: DX12");

        // 1. Black frame skipped
        let black = RgbaImage::from_pixel(64, 36, Rgba([0, 0, 0, 255]));
        assert!(mgr
            .save_rgba_frame(&temp, "sess-1", &black, "random", 2048)
            .unwrap()
            .is_none());

        // 2. First bright frame saved as webp
        let mut frame1 = RgbaImage::from_pixel(64, 36, Rgba([80, 120, 200, 255]));
        frame1.put_pixel(10, 10, Rgba([255, 255, 255, 255]));
        let saved1 = mgr
            .save_rgba_frame(&temp, "sess-1", &frame1, "random", 2048)
            .unwrap();
        assert!(saved1.as_ref().is_some_and(|n| n.ends_with(".webp")));

        // 3. Identical frame skipped
        assert!(mgr
            .save_rgba_frame(&temp, "sess-1", &frame1, "random", 2048)
            .unwrap()
            .is_none());

        // 4. Significantly different frame saved
        let frame2 = RgbaImage::from_pixel(64, 36, Rgba([220, 50, 40, 255]));
        let saved2 = mgr
            .save_rgba_frame(&temp, "sess-1", &frame2, "ai_response", 2048)
            .unwrap();
        assert!(saved2.is_some());

        let sessions = list_sessions(&temp).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].count, 2);

        let items = list_session_screenshots(&temp, &sessions[0].folder_name).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].trigger, "random");
        assert_eq!(items[1].trigger, "ai_response");

        // Favorite toggle & delete
        let fav = toggle_favorite(&temp, &sessions[0].folder_name, &items[0].filename).unwrap();
        assert!(fav);
        delete_screenshot(&temp, &sessions[0].folder_name, &items[1].filename).unwrap();
        assert_eq!(
            list_session_screenshots(&temp, &sessions[0].folder_name)
                .unwrap()
                .len(),
            1
        );

        let _ = fs::remove_dir_all(&temp);
    }
}
