//! First-run runtime bootstrap for Pure Rust ONNX portable releases.
//!
//! All mutable runtime data is deliberately rooted at the directory containing the
//! executable in release builds. Debug builds use the project root so development
//! continues to use the checked-out models.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};

use crate::model_manager::ModelManager;

const SETUP_STATE_VERSION: u32 = 2;

static NOTICE_GEMMA: &[u8] = include_bytes!("../../NOTICE-GEMMA.txt");
static NOD_WAV_FILES: &[(&str, &[u8])] = &[
    ("wav/nod/0.wav", include_bytes!("../../wav/nod/0.wav")),
    ("wav/nod/1.wav", include_bytes!("../../wav/nod/1.wav")),
    ("wav/nod/2.wav", include_bytes!("../../wav/nod/2.wav")),
    ("wav/nod/4.wav", include_bytes!("../../wav/nod/4.wav")),
    ("wav/nod/5.wav", include_bytes!("../../wav/nod/5.wav")),
];
include!(concat!(env!("OUT_DIR"), "/llama_server_embed.rs"));

static CANCEL_SETUP: AtomicBool = AtomicBool::new(false);
static SETUP_RUNNING: AtomicBool = AtomicBool::new(false);
static SETUP_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupStage {
    Pending,
    Resources,
    Python,
    Venv,
    Dependencies,
    Models,
    Complete,
}

impl SetupStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Resources => "resources",
            Self::Python => "python",
            Self::Venv => "venv",
            Self::Dependencies => "dependencies",
            Self::Models => "models",
            Self::Complete => "complete",
        }
    }

    fn downstream(self) -> &'static [SetupStage] {
        match self {
            Self::Pending => &[SetupStage::Resources, SetupStage::Models, SetupStage::Complete],
            Self::Resources => &[SetupStage::Models, SetupStage::Complete],
            Self::Python | Self::Venv | Self::Dependencies => {
                &[SetupStage::Models, SetupStage::Complete]
            }
            Self::Models => &[SetupStage::Complete],
            Self::Complete => &[],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RuntimeValidationState {
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub python_import_ready: bool,
    #[serde(default)]
    pub tokenizer_ready: bool,
    #[serde(default)]
    pub embedding_ready: bool,
    #[serde(default)]
    pub diagnostics: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupState {
    pub state_version: u32,
    pub app_version: String,
    #[serde(default)]
    pub python_version: String,
    #[serde(default)]
    pub requirements_sha256: String,
    #[serde(default)]
    pub requirements_bundle_sha256: String,
    #[serde(default)]
    pub uv_sha256: String,
    #[serde(default)]
    pub scripts_sha256: String,
    #[serde(default)]
    pub lock_sha256: String,
    #[serde(default)]
    pub runtime_validation: RuntimeValidationState,
    #[serde(default)]
    pub gpu: bool,
    pub current_stage: SetupStage,
    pub completed_stages: BTreeSet<String>,
    pub last_error: Option<String>,
    pub updated_at: String,
}

impl Default for SetupState {
    fn default() -> Self {
        Self {
            state_version: SETUP_STATE_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            python_version: "rust-onnx".to_string(),
            requirements_sha256: String::new(),
            requirements_bundle_sha256: String::new(),
            uv_sha256: String::new(),
            scripts_sha256: String::new(),
            lock_sha256: String::new(),
            runtime_validation: RuntimeValidationState::default(),
            gpu: false,
            current_stage: SetupStage::Pending,
            completed_stages: BTreeSet::new(),
            last_error: None,
            updated_at: String::new(),
        }
    }
}

impl SetupState {
    fn stage_completed(&self, stage: SetupStage) -> bool {
        self.completed_stages.contains(stage.as_str())
    }

    fn mark_completed(&mut self, stage: SetupStage) {
        self.completed_stages.insert(stage.as_str().to_string());
        self.last_error = None;
        self.updated_at = now_string();
    }

    fn clear_from(&mut self, stage: SetupStage) {
        self.completed_stages.remove(stage.as_str());
        for downstream in stage.downstream() {
            self.completed_stages.remove(downstream.as_str());
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeStatus {
    pub root_dir: String,
    pub python_dir: String,
    pub venv_dir: String,
    pub models_dir: String,
    pub uv_cache_dir: String,
    pub logs_dir: String,
    pub setup_state: SetupState,
    pub ready: bool,
    pub setup_required: bool,
    pub running: bool,
    pub current_stage: Option<String>,
    pub progress: f64,
    pub message: Option<String>,
    pub error: Option<String>,
    pub status: String,
    pub cancelled: bool,
    pub stages: Vec<SetupStepStatus>,
    pub completed_stages: Vec<String>,
    pub required_models_ready: bool,
    pub required_models_missing: Vec<String>,
    pub writable: bool,
    pub elevation_required: bool,
    pub elevation_message: Option<String>,
    pub uv_present: bool,
    pub scripts_present: bool,
    pub python_present: bool,
    pub venv_present: bool,
    pub lock_present: bool,
    #[serde(default)]
    pub dependency_ready: bool,
    #[serde(default)]
    pub python_import_ready: bool,
    #[serde(default)]
    pub tokenizer_ready: bool,
    #[serde(default)]
    pub embedding_ready: bool,
    #[serde(default)]
    pub asr_websocket_ready: bool,
    #[serde(default)]
    pub diagnostics: BTreeMap<String, String>,
    #[serde(default)]
    pub llama_server_present: bool,
    pub gemma_terms_accepted: bool,
    pub gemma_terms_version: String,
    pub gemma_terms_model_sha256: String,
    pub gemma_terms_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupStepStatus {
    pub id: String,
    pub status: String,
    pub progress: f64,
    pub message: Option<String>,
    pub error: Option<String>,
}

pub fn resolve_runtime_root() -> PathBuf {
    #[cfg(debug_assertions)]
    {
        resolve_runtime_root_from_exe(None)
    }

    #[cfg(not(debug_assertions))]
    {
        return resolve_runtime_root_from_exe(std::env::current_exe().ok().as_deref());
    }
}

fn resolve_runtime_root_from_exe(exe: Option<&Path>) -> PathBuf {
    #[cfg(not(debug_assertions))]
    if let Some(exe_path) = exe {
        if let Some(parent) = exe_path.parent() {
            return parent.to_path_buf();
        }
    }
    let _ = exe;
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

struct RuntimeLayout {
    root: PathBuf,
    models_dir: PathBuf,
    logs_dir: PathBuf,
    llama_server_path: PathBuf,
    state_path: PathBuf,
    setup_log_path: PathBuf,
}

impl RuntimeLayout {
    fn for_root(root: PathBuf) -> Self {
        let models_dir = root.join("models");
        let logs_dir = root.join("logs");
        let llama_server_path = root.join("runtime").join("llama").join("llama-server.exe");
        let state_path = root.join("setup_state.json");
        let setup_log_path = logs_dir.join("setup.log");
        Self {
            root,
            models_dir,
            logs_dir,
            llama_server_path,
            state_path,
            setup_log_path,
        }
    }
}

fn non_empty_model_file(root: &Path, dir_name: &str, rel: &str) -> bool {
    let p = ModelManager::get_effective_models_dir(root, None)
        .join(dir_name)
        .join(rel);
    fs::metadata(&p)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

fn required_models_missing(root: &Path) -> Vec<String> {
    let models_dir = ModelManager::get_effective_models_dir(root, None);
    ModelManager::scan_models_status(root, Some(models_dir.to_string_lossy().into_owned()))
        .into_iter()
        .filter(|m| m.required && !m.is_installed)
        .map(|m| m.id)
        .collect()
}

fn resources_hash() -> String {
    let mut hasher = Sha256::new();
    hasher.update(NOTICE_GEMMA);
    for (rel, bytes) in NOD_WAV_FILES {
        hasher.update(rel.as_bytes());
        hasher.update(bytes);
    }
    for (rel, bytes) in LLAMA_RUNTIME_FILES {
        hasher.update(rel.as_bytes());
        hasher.update(bytes);
    }
    format!("{:x}", hasher.finalize())
}

pub fn runtime_status(root: &Path) -> Result<RuntimeStatus, String> {
    let layout = RuntimeLayout::for_root(root.to_path_buf());
    let effective_models_dir = ModelManager::get_effective_models_dir(root, None);
    let state = read_state(&layout.state_path)?;
    let (writable, elevation_message) = match probe_writable(&layout.root) {
        Ok(()) => (true, None),
        Err(error) => (false, Some(error)),
    };

    let expected_res_hash = resources_hash();
    let metadata_current = state.state_version == SETUP_STATE_VERSION
        && state.app_version == env!("CARGO_PKG_VERSION")
        && state.scripts_sha256 == expected_res_hash;

    let llama_server_present = validated_llama_server_path(root).is_some();
    let resources_ready = llama_server_present && state.stage_completed(SetupStage::Resources);
    let required_models_missing = required_models_missing(root);
    let required_models_ready = required_models_missing.is_empty();
    let gemma_terms_accepted = crate::model_manager::gemma_terms_accepted(root);

    let tokenizer_ready = non_empty_model_file(root, "cohere-transcribe-2.0-nano-onnx", "tokenizer.json")
        && non_empty_model_file(root, "multilingual-e5-base-onnx", "onnx/tokenizer.json");
    let embedding_ready =
        non_empty_model_file(root, "multilingual-e5-base-onnx", "onnx/model_qint8_avx512_vnni.onnx")
            && non_empty_model_file(root, "multilingual-e5-base-onnx", "onnx/tokenizer.json")
            && non_empty_model_file(root, "multilingual-e5-base-onnx", "onnx/config.json");

    let cancelled = state
        .last_error
        .as_deref()
        .map(is_cancelled_error)
        .unwrap_or(false);

    let mut diagnostics = BTreeMap::new();
    diagnostics.insert("runtime".to_string(), "pure_rust_onnx".to_string());
    diagnostics.insert(
        "resources".to_string(),
        if resources_ready {
            "resources_ready".to_string()
        } else {
            "resources_pending".to_string()
        },
    );
    diagnostics.insert(
        "tokenizer".to_string(),
        if tokenizer_ready {
            "tokenizer_ready".to_string()
        } else {
            "tokenizer_missing".to_string()
        },
    );
    diagnostics.insert(
        "embedding".to_string(),
        if embedding_ready {
            "embedding_ready".to_string()
        } else {
            "embedding_model_missing".to_string()
        },
    );

    let mut projected = state.clone();
    if !metadata_current {
        projected.completed_stages.clear();
        projected.current_stage = SetupStage::Pending;
    }
    if !resources_ready && projected.stage_completed(SetupStage::Resources) {
        projected.clear_from(SetupStage::Resources);
    }
    if (!required_models_ready || !tokenizer_ready || !embedding_ready)
        && projected.stage_completed(SetupStage::Models)
    {
        projected.clear_from(SetupStage::Models);
    }
    projected.last_error = state.last_error.clone();

    let ready = metadata_current
        && resources_ready
        && required_models_ready
        && tokenizer_ready
        && embedding_ready
        && gemma_terms_accepted
        && projected.stage_completed(SetupStage::Complete);

    let completed_stages: Vec<String> = [
        SetupStage::Resources,
        SetupStage::Models,
        SetupStage::Complete,
    ]
    .iter()
    .filter(|s| projected.stage_completed(**s))
    .map(|s| s.as_str().to_string())
    .collect();

    let running = SETUP_RUNNING.load(Ordering::SeqCst);
    let current_stage = if ready {
        Some(SetupStage::Complete.as_str().to_string())
    } else if running {
        Some(projected.current_stage.as_str().to_string())
    } else if !resources_ready {
        Some(SetupStage::Resources.as_str().to_string())
    } else if !gemma_terms_accepted {
        Some(SetupStage::Pending.as_str().to_string())
    } else {
        Some(SetupStage::Models.as_str().to_string())
    };

    let progress = if ready {
        100.0
    } else if resources_ready {
        35.0
    } else {
        0.0
    };

    let status_label = if ready {
        "ready"
    } else if running {
        "running"
    } else if cancelled {
        "cancelled"
    } else if projected.last_error.is_some() {
        "error"
    } else {
        "pending"
    }
    .to_string();

    let stages = vec![
        SetupStepStatus {
            id: SetupStage::Resources.as_str().to_string(),
            status: if resources_ready { "completed" } else { "pending" }.to_string(),
            progress: if resources_ready { 100.0 } else { 0.0 },
            message: None,
            error: None,
        },
        SetupStepStatus {
            id: SetupStage::Models.as_str().to_string(),
            status: if required_models_ready && tokenizer_ready && embedding_ready {
                "completed"
            } else {
                "pending"
            }
            .to_string(),
            progress: if required_models_ready && tokenizer_ready && embedding_ready {
                100.0
            } else {
                0.0
            },
            message: None,
            error: None,
        },
        SetupStepStatus {
            id: SetupStage::Complete.as_str().to_string(),
            status: if ready { "completed" } else { "pending" }.to_string(),
            progress: if ready { 100.0 } else { 0.0 },
            message: None,
            error: None,
        },
    ];

    Ok(RuntimeStatus {
        root_dir: layout.root.to_string_lossy().into_owned(),
        python_dir: String::new(),
        venv_dir: String::new(),
        models_dir: effective_models_dir.to_string_lossy().into_owned(),
        uv_cache_dir: String::new(),
        logs_dir: layout.logs_dir.to_string_lossy().into_owned(),
        setup_state: projected.clone(),
        ready,
        setup_required: !ready,
        running,
        current_stage,
        progress,
        message: if ready {
            Some("Pure Rust ONNX runtime ready".to_string())
        } else if !gemma_terms_accepted {
            Some("Gemma Terms acknowledgement is required before downloading models".to_string())
        } else {
            None
        },
        error: projected.last_error,
        status: status_label,
        cancelled,
        stages,
        completed_stages,
        required_models_ready,
        required_models_missing,
        writable,
        elevation_required: !writable,
        elevation_message,
        // Compatibility flags for legacy frontend guards (Python completely removed)
        uv_present: true,
        scripts_present: true,
        python_present: true,
        venv_present: true,
        lock_present: true,
        dependency_ready: true,
        python_import_ready: true,
        tokenizer_ready,
        embedding_ready,
        asr_websocket_ready: false,
        diagnostics,
        llama_server_present,
        gemma_terms_accepted,
        gemma_terms_version: crate::model_manager::GEMMA_TERMS_VERSION.to_string(),
        gemma_terms_model_sha256: crate::model_manager::GEMMA_EXPECTED_SHA256.to_string(),
        gemma_terms_source: crate::model_manager::GEMMA_TERMS_SOURCE.to_string(),
    })
}

pub fn runtime_is_ready(root: &Path) -> Result<(), String> {
    let status = runtime_status(root)?;
    if status.ready {
        Ok(())
    } else {
        Err(format!(
            "runtime setup is not ready (status: {})",
            status.status
        ))
    }
}

pub fn validated_llama_server_path(root: &Path) -> Option<PathBuf> {
    let layout = RuntimeLayout::for_root(root.to_path_buf());
    let state = read_state(&layout.state_path).ok()?;
    if !state.stage_completed(SetupStage::Resources) || !layout.llama_server_path.is_file() {
        return None;
    }
    let expected = LLAMA_RUNTIME_FILES
        .iter()
        .find(|(name, _)| *name == "llama-server.exe")
        .map(|(_, bytes)| sha256_hex(bytes))?;
    (file_sha256(&layout.llama_server_path).ok().as_deref() == Some(expected.as_str()))
        .then_some(layout.llama_server_path)
}

pub fn prepare_runtime(root: &Path) -> Result<RuntimeStatus, String> {
    let layout = RuntimeLayout::for_root(root.to_path_buf());
    ensure_root_writable(&layout.root)?;
    for dir in [&layout.models_dir, &layout.logs_dir] {
        fs::create_dir_all(dir).map_err(|error| map_io("create runtime directory", dir, error))?;
    }
    if let Some(parent) = layout.llama_server_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| map_io("create llama runtime directory", parent, error))?;
    }

    extract_embedded_resources(&layout)?;

    let res_hash = resources_hash();
    let mut state = read_state(&layout.state_path)?;
    if state.state_version != SETUP_STATE_VERSION
        || state.app_version != env!("CARGO_PKG_VERSION")
        || state.scripts_sha256 != res_hash
    {
        state.completed_stages.clear();
        state.current_stage = SetupStage::Pending;
        state.state_version = SETUP_STATE_VERSION;
        state.app_version = env!("CARGO_PKG_VERSION").to_string();
        state.scripts_sha256 = res_hash;
    }
    state.mark_completed(SetupStage::Resources);
    if state.current_stage == SetupStage::Pending {
        state.current_stage = SetupStage::Resources;
    }
    write_state_atomic(&layout.state_path, &state)?;
    runtime_status(root)
}

pub fn clear_setup_error(root: &Path) -> Result<(), String> {
    let layout = RuntimeLayout::for_root(root.to_path_buf());
    let mut state = read_state(&layout.state_path)?;
    if state.last_error.is_none() {
        return Ok(());
    }
    state.last_error = None;
    state.updated_at = now_string();
    write_state_atomic(&layout.state_path, &state)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElevationRequestResult {
    pub launched: bool,
    pub message: String,
}

pub fn relaunch_setup_elevated() -> Result<ElevationRequestResult, String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let exe = std::env::current_exe()
            .map_err(|error| format!("cannot resolve GameAssistant executable: {}", error))?;
        let to_wide =
            |value: &OsStr| -> Vec<u16> { value.encode_wide().chain(std::iter::once(0)).collect() };
        let operation = to_wide(OsStr::new("runas"));
        let executable = to_wide(exe.as_os_str());
        let arguments = to_wide(OsStr::new("--elevated-setup"));
        let directory = to_wide(exe.parent().unwrap_or_else(|| Path::new(".")).as_os_str());
        let instance = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(executable.as_ptr()),
                PCWSTR(arguments.as_ptr()),
                PCWSTR(directory.as_ptr()),
                SW_SHOWNORMAL,
            )
        };
        if instance.0 as usize <= 32 {
            return Err(
                "elevation_required: UAC request was rejected or could not be started".to_string(),
            );
        }
        Ok(ElevationRequestResult {
            launched: true,
            message: "Elevated setup process started; this process remains standard-user."
                .to_string(),
        })
    }

    #[cfg(not(windows))]
    {
        Err("elevation is only supported on Windows; choose a writable folder".to_string())
    }
}

pub async fn run_setup(
    root: &Path,
    model_mgr: Option<std::sync::Arc<ModelManager>>,
    app: Option<AppHandle>,
) -> Result<RuntimeStatus, String> {
    let lock = SETUP_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    CANCEL_SETUP.store(false, Ordering::SeqCst);
    SETUP_RUNNING.store(true, Ordering::SeqCst);
    let _running_guard = SetupRunningGuard;

    prepare_runtime(root)?;
    let layout = RuntimeLayout::for_root(root.to_path_buf());
    let mut state = read_state(&layout.state_path)?;

    if !crate::model_manager::gemma_terms_accepted(root) {
        state.current_stage = SetupStage::Pending;
        state.last_error = None;
        state.updated_at = now_string();
        write_state_atomic(&layout.state_path, &state)?;
        return runtime_status(root);
    }

    if !state.stage_completed(SetupStage::Models) || !required_models_missing(root).is_empty() {
        set_current_stage(&layout, &mut state, SetupStage::Models)?;
        emit_progress(&app, SetupStage::Models, "running", 0.0, None, None);

        let manager = model_mgr.ok_or_else(|| {
            fail_stage_event(
                &app,
                &layout,
                &mut state,
                SetupStage::Models,
                "required model setup needs the Models Manager".to_string(),
            )
        })?;
        let app_handle = app.clone().ok_or_else(|| {
            fail_stage_event(
                &app,
                &layout,
                &mut state,
                SetupStage::Models,
                "required model setup needs an application handle".to_string(),
            )
        })?;

        let required_models: Vec<_> = crate::model_manager::get_defined_models()
            .into_iter()
            .filter(|definition| definition.required)
            .collect();
        let model_total = required_models.len().max(1);
        for (model_index, definition) in required_models.into_iter().enumerate() {
            check_cancelled(&app, &layout, &mut state)?;
            let installed = ModelManager::scan_models_status(
                root,
                Some(layout.models_dir.to_string_lossy().into_owned()),
            )
            .into_iter()
            .find(|status| status.id == definition.id)
            .map(|status| status.is_installed)
            .unwrap_or(false);
            if installed {
                emit_progress(
                    &app,
                    SetupStage::Models,
                    "running",
                    ((model_index + 1) as f64 / model_total as f64) * 100.0,
                    Some(format!("Required model ready: {}", definition.id)),
                    None,
                );
                continue;
            }
            append_setup_log(
                &layout,
                &format!("Downloading required model: {}", definition.id),
            );
            manager
                .download_model(
                    app_handle.clone(),
                    root.to_path_buf(),
                    definition.id.clone(),
                    Some(layout.models_dir.to_string_lossy().into_owned()),
                )
                .await
                .map_err(|error| {
                    fail_stage_event(&app, &layout, &mut state, SetupStage::Models, error)
                })?;
            emit_progress(
                &app,
                SetupStage::Models,
                "running",
                ((model_index + 1) as f64 / model_total as f64) * 100.0,
                Some(format!("Downloaded: {}", definition.id)),
                None,
            );
        }
        state.mark_completed(SetupStage::Models);
        write_state_atomic(&layout.state_path, &state)?;
        emit_progress(&app, SetupStage::Models, "completed", 100.0, None, None);
    }

    check_cancelled(&app, &layout, &mut state)?;
    state.current_stage = SetupStage::Complete;
    state.mark_completed(SetupStage::Complete);
    write_state_atomic(&layout.state_path, &state)?;
    emit_progress(&app, SetupStage::Complete, "completed", 100.0, None, None);

    runtime_status(root)
}

pub fn cancel_setup() -> bool {
    CANCEL_SETUP.store(true, Ordering::SeqCst);
    SETUP_RUNNING.load(Ordering::SeqCst)
}

struct SetupRunningGuard;
impl Drop for SetupRunningGuard {
    fn drop(&mut self) {
        SETUP_RUNNING.store(false, Ordering::SeqCst);
    }
}

fn check_cancelled(
    app: &Option<AppHandle>,
    layout: &RuntimeLayout,
    state: &mut SetupState,
) -> Result<(), String> {
    if CANCEL_SETUP.load(Ordering::SeqCst) {
        let msg = "setup cancelled by user".to_string();
        state.last_error = Some(msg.clone());
        state.updated_at = now_string();
        let _ = write_state_atomic(&layout.state_path, state);
        emit_progress(
            app,
            state.current_stage,
            "cancelled",
            0.0,
            Some(msg.clone()),
            Some(msg.clone()),
        );
        return Err(msg);
    }
    Ok(())
}

fn set_current_stage(
    layout: &RuntimeLayout,
    state: &mut SetupState,
    stage: SetupStage,
) -> Result<(), String> {
    state.current_stage = stage;
    state.last_error = None;
    state.updated_at = now_string();
    write_state_atomic(&layout.state_path, state)
}

fn fail_stage_event(
    app: &Option<AppHandle>,
    layout: &RuntimeLayout,
    state: &mut SetupState,
    stage: SetupStage,
    error: String,
) -> String {
    state.last_error = Some(error.clone());
    state.updated_at = now_string();
    let _ = write_state_atomic(&layout.state_path, state);
    append_setup_log(layout, &format!("Stage {} failed: {}", stage.as_str(), error));
    emit_progress(
        app,
        stage,
        "error",
        0.0,
        Some(error.clone()),
        Some(error.clone()),
    );
    error
}

fn emit_progress(
    app: &Option<AppHandle>,
    stage: SetupStage,
    status: &str,
    progress: f64,
    message: Option<String>,
    error: Option<String>,
) {
    if let Some(handle) = app {
        let _ = handle.emit(
            "setup_progress",
            serde_json::json!({
                "stage": stage.as_str(),
                "status": status,
                "progress": progress,
                "message": message,
                "error": error,
            }),
        );
    }
}

fn extract_embedded_resources(layout: &RuntimeLayout) -> Result<(), String> {
    let mut resources: Vec<(PathBuf, &[u8])> = vec![
        (layout.root.join("NOTICE-GEMMA.txt"), NOTICE_GEMMA),
    ];
    let runtime_dir = layout
        .llama_server_path
        .parent()
        .ok_or_else(|| "llama runtime path has no parent".to_string())?;
    resources.extend(
        LLAMA_RUNTIME_FILES
            .iter()
            .map(|(name, bytes)| (runtime_dir.join(name), *bytes)),
    );
    resources.extend(
        NOD_WAV_FILES
            .iter()
            .map(|(relative_path, bytes)| (layout.root.join(relative_path), *bytes)),
    );
    for (target, bytes) in resources {
        if bytes.is_empty() {
            continue;
        }
        let expected = sha256_hex(bytes);
        if target.is_file() && file_sha256(&target).ok().as_deref() == Some(expected.as_str()) {
            continue;
        }
        write_bytes_atomic(&target, bytes)?;
        let actual = file_sha256(&target)?;
        if actual != expected {
            return Err(format!(
                "embedded resource hash mismatch for {}",
                target.display()
            ));
        }
    }
    Ok(())
}

fn write_bytes_atomic(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("target has no parent: {}", target.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| map_io("create resource directory", parent, error))?;
    let temp = parent.join(format!(
        ".{}.tmp-{}-{}",
        target.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let result = (|| -> Result<(), String> {
        let mut file = File::create(&temp)
            .map_err(|error| map_io("create temporary resource file", &temp, error))?;
        file.write_all(bytes)
            .map_err(|error| map_io("write temporary resource file", &temp, error))?;
        file.sync_all()
            .map_err(|error| map_io("sync temporary resource file", &temp, error))?;
        if target.exists() {
            let _ = fs::remove_file(target);
        }
        fs::rename(&temp, target)
            .map_err(|error| map_io("move temporary resource file", target, error))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn read_state(path: &Path) -> Result<SetupState, String> {
    if !path.is_file() {
        return Ok(SetupState::default());
    }
    let content = fs::read_to_string(path).map_err(|error| map_io("read setup state", path, error))?;
    serde_json::from_str(&content).or_else(|_| Ok(SetupState::default()))
}

fn write_state_atomic(path: &Path, state: &SetupState) -> Result<(), String> {
    let json =
        serde_json::to_vec_pretty(state).map_err(|error| format!("serialize setup state: {error}"))?;
    write_bytes_atomic(path, &json)
}

fn ensure_root_writable(root: &Path) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|error| map_io("create runtime root", root, error))?;
    probe_writable(root)
}

fn probe_writable(root: &Path) -> Result<(), String> {
    let probe = root.join(format!(".ga_write_probe_{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|error| map_io("probe writable runtime root", &probe, error))?;
    let _ = file.write_all(b"ok");
    drop(file);
    let _ = fs::remove_file(&probe);
    Ok(())
}

fn map_io(action: &str, path: &Path, error: std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        format!("elevation_required: {action} ({}): {error}", path.display())
    } else {
        format!("{action} ({}): {error}", path.display())
    }
}

fn is_cancelled_error(error: &str) -> bool {
    error.to_ascii_lowercase().contains("cancelled")
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| map_io("read file for sha256", path, error))?;
    Ok(sha256_hex(&bytes))
}

fn now_string() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn append_setup_log(layout: &RuntimeLayout, line: &str) {
    if let Some(parent) = layout.setup_log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&layout.setup_log_path)
    {
        let _ = writeln!(file, "[{}] {}", now_string(), line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "ga_bootstrap_{name}_{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn populate_all_required_models(root: &Path) {
        let models = ModelManager::get_effective_models_dir(root, None);
        for def in crate::model_manager::get_defined_models() {
            if !def.required {
                continue;
            }
            if def.id == crate::model_manager::GEMMA_MODEL_ID {
                let target = models.join(&def.id);
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::write(&target, b"GGUF_FAKE").unwrap();
                // Make validate_gemma_file fail/skip? Wait: Gemma validation checks exact size/sha256.
                // Let's check what scan_models_status requires in tests.
            } else {
                let dir = models.join(&def.id);
                for rel in &def.check_files {
                    let p = dir.join(rel);
                    fs::create_dir_all(p.parent().unwrap()).unwrap();
                    fs::write(&p, b"fixture").unwrap();
                }
            }
        }
    }

    #[test]
    fn prepare_runtime_extracts_native_assets_without_python_or_uv() {
        let root = temp_root("prepare");
        let status = prepare_runtime(&root).expect("prepare_runtime");
        assert!(root.join("NOTICE-GEMMA.txt").is_file());
        assert!(root.join("wav/nod/0.wav").is_file());
        assert!(validated_llama_server_path(&root).is_some());
        assert!(!root.join("uv.exe").exists());
        assert!(!root.join(".python").exists());
        assert!(!root.join("venv").exists());
        assert!(status.llama_server_present);
        assert!(status.setup_required);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn runtime_status_detects_missing_and_present_onnx_artifacts() {
        let root = temp_root("status");
        prepare_runtime(&root).unwrap();
        let before = runtime_status(&root).unwrap();
        assert!(!before.ready);
        assert!(!before.tokenizer_ready);
        assert!(!before.embedding_ready);
        assert!(before
            .required_models_missing
            .contains(&"cohere-transcribe-2.0-nano-onnx".to_string()));
        assert!(before
            .required_models_missing
            .contains(&"silero-vad".to_string()));
        assert!(before
            .required_models_missing
            .contains(&"multilingual-e5-base-onnx".to_string()));

        populate_all_required_models(&root);
        let after = runtime_status(&root).unwrap();
        assert!(after.tokenizer_ready);
        assert!(after.embedding_ready);
        assert!(!after
            .required_models_missing
            .contains(&"cohere-transcribe-2.0-nano-onnx".to_string()));
        assert!(!after
            .required_models_missing
            .contains(&"silero-vad".to_string()));
        assert!(!after
            .required_models_missing
            .contains(&"multilingual-e5-base-onnx".to_string()));
        let _ = fs::remove_dir_all(root);
    }
}
