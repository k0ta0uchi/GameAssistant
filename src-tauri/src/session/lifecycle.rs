use chrono::{Local, Utc};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter};

use crate::asr::WakeWordAction;

use super::blog::unique_blog_path;
use super::commentary::auto_commentary_enabled;
use super::input_pipeline::{
    admit_twitch_comment, effective_wake_words, wake_word_config_from_settings,
};
use super::types::*;
use super::SessionManager;

pub(crate) fn automatic_blog_post_enabled(settings: &serde_json::Value) -> bool {
    settings
        .get("create_blog_post")
        .and_then(|value| value.as_bool())
        .unwrap_or(true)
}

pub(crate) fn resolve_effective_twitch_channel(settings: &serde_json::Value) -> String {
    let explicit = settings
        .get("twitch_channel")
        .or_else(|| settings.get("twitch_bot_channel"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    if !explicit.is_empty() {
        return explicit.trim_start_matches('#').to_string();
    }

    if let Some(u) = settings.get("user_name").and_then(|v| v.as_str()) {
        let trimmed = u.trim().trim_start_matches('#');
        if !trimmed.is_empty()
            && trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return trimmed.to_string();
        }
    }

    String::new()
}

pub(crate) fn session_context_fields(
    manager: &SessionManager,
    context: Option<&SessionContext>,
) -> (String, u64) {
    context
        .map(|context| (context.session_id.clone(), context.generation))
        .unwrap_or_else(|| {
            let session_id = manager.session_id.lock().clone();
            (
                if session_id.is_empty() {
                    "-".to_string()
                } else {
                    session_id
                },
                manager.session_generation.load(Ordering::SeqCst),
            )
        })
}

impl SessionManager {
    pub(crate) fn current_session_context(&self) -> Option<SessionContext> {
        if !self.is_active.load(Ordering::SeqCst) {
            return None;
        }
        let session_id = self.session_id.lock().clone();
        let started_at = (*self.session_started_at.lock())?;
        if session_id.is_empty() {
            return None;
        }
        Some(SessionContext {
            session_id,
            generation: self.session_generation.load(Ordering::SeqCst),
            started_at,
        })
    }

    pub(crate) fn is_current_session(&self, context: &SessionContext) -> bool {
        self.is_active.load(Ordering::SeqCst)
            && self.session_generation.load(Ordering::SeqCst) == context.generation
            && self.session_id.lock().as_str() == context.session_id
    }

    pub(crate) fn context_allows_ui(&self, context: Option<&SessionContext>) -> bool {
        context
            .map(|value| self.is_current_session(value))
            .unwrap_or(true)
    }

    pub(crate) fn allows_fact_ui_emit(&self, context: &SessionContext) -> bool {
        let _lifecycle_guard = self.session_lifecycle.lock();
        if !self.is_active.load(Ordering::SeqCst) {
            return true;
        }
        self.session_generation.load(Ordering::SeqCst) == context.generation
            && self.session_id.lock().as_str() == context.session_id
    }

    pub(crate) fn begin_session(&self) -> Option<SessionContext> {
        let _lifecycle_guard = self.session_lifecycle.lock();
        if self.is_active.swap(true, Ordering::SeqCst) {
            return None;
        }

        let previous_id = std::mem::take(&mut *self.session_id.lock());
        let previous_events = {
            let mut events = self.events.lock();
            std::mem::take(&mut *events)
        };
        if !previous_id.is_empty() && !previous_events.is_empty() {
            self.session_archives
                .lock()
                .insert(previous_id, previous_events);
        }

        let generation = self
            .session_generation
            .fetch_add(1, Ordering::SeqCst)
            .saturating_add(1);
        let session_id = uuid::Uuid::new_v4().to_string();
        let started_at = Utc::now();
        *self.session_id.lock() = session_id.clone();
        *self.session_started_instant.lock() = Some(Instant::now());
        *self.session_start_request_id.lock() = None;
        self.first_asr_finalized_logged
            .store(false, Ordering::SeqCst);
        *self.session_started_at.lock() = Some(started_at);
        *self.last_speak_time.lock() = Instant::now();
        self.is_collecting_prompt.store(false, Ordering::SeqCst);
        self.asr_engine.begin_wake_word_session(generation);

        Some(SessionContext {
            session_id,
            generation,
            started_at,
        })
    }

    pub(crate) fn append_event_to_session(
        &self,
        event: SessionEvent,
        context: Option<&SessionContext>,
    ) {
        let _lifecycle_guard = self.session_lifecycle.lock();
        let current_id = self.session_id.lock().clone();
        let target_archive = context
            .filter(|ctx| ctx.session_id != current_id)
            .map(|ctx| ctx.session_id.clone());
        if let Some(session_id) = target_archive {
            let mut archives = self.session_archives.lock();
            let archived = archives.entry(session_id).or_default();
            if archived.iter().any(|item| item.id == event.id) {
                return;
            }
            archived.push(event);
            if archived.len() > 1000 {
                let remove = archived.len() - 1000;
                archived.drain(..remove);
            }
            return;
        }

        let mut events = self.events.lock();
        if events.iter().any(|item| item.id == event.id) {
            return;
        }
        events.push(event);
        if events.len() > 100 {
            events.remove(0);
        }
    }

    pub(crate) fn stop_session_internal(&self) -> Option<SessionContext> {
        let _lifecycle_guard = self.session_lifecycle.lock();
        let context = self.current_session_context();

        // Deactivate first so callbacks racing the capture shutdown are
        // rejected; then stop capture and invalidate the generation. Raw
        // tasks that already passed the callback admission gate are still
        // drained by stop_session_with_services.
        self.is_active.store(false, Ordering::SeqCst);
        self.auto_commentary_active.store(false, Ordering::SeqCst);
        self.audio_input_mgr.stop();
        self.cohere_asr.reset_audio();
        self.asr_engine.reset_wake_word_on_stop();
        self.is_collecting_prompt.store(false, Ordering::SeqCst);
        self.session_generation.fetch_add(1, Ordering::SeqCst);

        if let Some(ref ctx) = context {
            let mut current_events = self.events.lock();
            let events = std::mem::take(&mut *current_events);
            if !events.is_empty() {
                self.session_archives
                    .lock()
                    .insert(ctx.session_id.clone(), events);
            }
        }
        self.session_id.lock().clear();
        self.ptt_active.store(false, Ordering::SeqCst);
        self.ptt_grace_until_ms.store(0, Ordering::SeqCst);
        *self.session_started_at.lock() = None;
        *self.session_started_instant.lock() = None;
        *self.session_start_request_id.lock() = None;
        self.tts_mgr.stop_playback();
        self.log_mgr
            .info("Session", "Game Assistant AI Session stopped");
        context
    }

    pub fn start_session(&self) {
        if let Some(context) = self.begin_session() {
            let settings = crate::settings::load_settings_file(&self.root_dir);
            let (wake_word_config, wake_engine_supported) =
                wake_word_config_from_settings(&settings);
            self.asr_engine.configure_wake_word(wake_word_config);
            if !wake_engine_supported {
                self.log_mgr.warn(
                    "ASR",
                    "wake_word_engine is not implemented; using silero_vad for this session",
                );
            }
            self.log_mgr.info(
                "Session",
                &format!(
                    "Game Assistant AI Session started session_id={} generation={} readiness_id=-",
                    context.session_id, context.generation
                ),
            );
        }
    }

    pub async fn ensure_asr_ready(&self) -> Result<(), String> {
        self.cohere_asr.warmup().await
    }

    pub fn start_session_with_services(
        self: &Arc<Self>,
        app_handle: Option<AppHandle>,
        twitch_service: Option<Arc<crate::twitch::TwitchService>>,
    ) {
        self.start_session_with_services_for_request(app_handle, twitch_service, None);
    }

    /// Start a session after a readiness-gated request.  The request identity
    /// is carried into the first finalized-ASR log so startup latency can be
    /// joined without relying on wall-clock ordering.
    pub fn start_session_with_request_id(
        self: &Arc<Self>,
        app_handle: Option<AppHandle>,
        twitch_service: Option<Arc<crate::twitch::TwitchService>>,
        request_id: String,
    ) {
        self.start_session_with_services_for_request(app_handle, twitch_service, Some(request_id));
    }

    pub(crate) fn start_session_with_services_for_request(
        self: &Arc<Self>,
        app_handle: Option<AppHandle>,
        twitch_service: Option<Arc<crate::twitch::TwitchService>>,
        request_id: Option<String>,
    ) {
        let Some(session_context) = self.begin_session() else {
            return;
        };
        *self.session_start_request_id.lock() = request_id;
        let readiness_id = self
            .session_start_request_id
            .lock()
            .clone()
            .unwrap_or_else(|| "-".to_string());
        self.log_mgr.info(
            "Session",
            &format!(
                "Game Assistant AI Session started session_id={} generation={} readiness_id={}",
                session_context.session_id, session_context.generation, readiness_id
            ),
        );

        let settings = crate::settings::load_settings_file(&self.root_dir);
        let (wake_word_config, wake_engine_supported) = wake_word_config_from_settings(&settings);
        self.asr_engine.configure_wake_word(wake_word_config);
        if !wake_engine_supported {
            self.log_mgr.warn(
                "ASR",
                "wake_word_engine is not implemented; using silero_vad for this session",
            );
            if let Some(ref handle) = app_handle {
                let _ = handle.emit(
                    "toast_notice",
                    serde_json::json!({
                        "message": "⚠️ 選択されたWake Wordエンジンは未実装のため、Silero VADを使用します。",
                        "type": "warning"
                    }),
                );
            }
        }

        // 0. セッション中ランダムスクリーンショット録画
        {
            let ss_enabled = settings
                .get("auto_screenshot_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let target_win = settings
                .get("window")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if ss_enabled && !target_win.is_empty() {
                self.screenshot_mgr.begin_session(
                    &self.root_dir,
                    &session_context.session_id,
                    &target_win,
                );
                let session_for_ss = Arc::clone(self);
                let ss_ctx = session_context.clone();
                let log_ss = self.log_mgr.clone();
                tauri::async_runtime::spawn(async move {
                    use rand::Rng;
                    loop {
                        let st_now = crate::settings::load_settings_file(&session_for_ss.root_dir);
                        let min_s = st_now
                            .get("screenshot_min_interval_sec")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(30)
                            .max(5);
                        let max_s = st_now
                            .get("screenshot_max_interval_sec")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(120)
                            .max(min_s);
                        let wait_sec = rand::thread_rng().gen_range(min_s..=max_s);
                        tokio::time::sleep(tokio::time::Duration::from_secs(wait_sec)).await;

                        if !session_for_ss.is_current_session(&ss_ctx) {
                            return;
                        }
                        let st_cap = crate::settings::load_settings_file(&session_for_ss.root_dir);
                        let enabled = st_cap
                            .get("auto_screenshot_enabled")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(true);
                        if !enabled {
                            continue;
                        }
                        let win_title = st_cap
                            .get("window")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if win_title.is_empty() {
                            continue;
                        }
                        let max_mb = st_cap
                            .get("screenshot_max_storage_mb")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(2048);
                        let mgr = session_for_ss.screenshot_mgr.clone();
                        let root = session_for_ss.root_dir.clone();
                        let sid = ss_ctx.session_id.clone();
                        let log_bg = log_ss.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            if let Ok((identity, img)) =
                                crate::window_capture::capture_window_rgba_non_blocking(&win_title)
                            {
                                let effective_title = if !identity.title.trim().is_empty() {
                                    identity.title.as_str()
                                } else {
                                    win_title.as_str()
                                };
                                mgr.update_window_title(&sid, effective_title);
                                if let Err(e) =
                                    mgr.save_rgba_frame(&root, &sid, &img, "random", max_mb)
                                {
                                    log_bg.warn(
                                        "Screenshot",
                                        &format!("random screenshot save failed: {e}"),
                                    );
                                }
                            }
                        })
                        .await;
                    }
                });
            }
        }

        // 0.6 PTT (Push-to-Talk) ホットキー監視ループ
        #[cfg(target_os = "windows")]
        {
            let ptt_session = self.clone();
            let ptt_ctx = session_context.clone();
            let ptt_app = app_handle.clone();
            tokio::spawn(async move {
                use windows::Win32::UI::Input::KeyboardAndMouse::{
                    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
                };
                #[derive(Clone, Copy)]
                struct PttBinding {
                    ctrl: bool,
                    shift: bool,
                    alt: bool,
                    main_vk: i32,
                }
                fn parse_single_vk(token: &str) -> Option<i32> {
                    let t = token.trim().to_ascii_lowercase();
                    if t.len() == 1 {
                        let ch = t.as_bytes()[0];
                        if ch.is_ascii_alphanumeric() {
                            return Some(ch.to_ascii_uppercase() as i32);
                        }
                    }
                    if let Some(num) = t.strip_prefix('f').and_then(|s| s.parse::<i32>().ok()) {
                        if (1..=12).contains(&num) {
                            return Some(0x70 + num - 1);
                        }
                    }
                    if let Some(num) = t.strip_prefix("numpad").and_then(|s| s.parse::<i32>().ok()) {
                        if (0..=9).contains(&num) {
                            return Some(0x60 + num);
                        }
                    }
                    match t.as_str() {
                        "space" => Some(0x20),
                        "tab" => Some(0x09),
                        "enter" | "return" => Some(0x0D),
                        "insert" | "ins" => Some(0x2D),
                        "delete" | "del" => Some(0x2E),
                        "home" => Some(0x24),
                        "end" => Some(0x23),
                        "pageup" | "pgup" => Some(0x21),
                        "pagedown" | "pgdn" => Some(0x22),
                        "capslock" => Some(0x14),
                        "backquote" | "`" => Some(0xC0),
                        "mouse3" | "middle" => Some(0x04),
                        "mouse4" | "xbutton1" => Some(0x05),
                        "mouse5" | "xbutton2" => Some(0x06),
                        "rctrl" | "rightctrl" | "rightcontrol" => Some(0xA3),
                        "rshift" | "rightshift" => Some(0xA1),
                        "ralt" | "rightalt" => Some(0xA5),
                        _ => None,
                    }
                }
                fn parse_ptt_binding(spec: &str) -> Option<PttBinding> {
                    let trimmed = spec.trim();
                    if trimmed.is_empty() {
                        return Some(PttBinding {
                            ctrl: false,
                            shift: false,
                            alt: false,
                            main_vk: 0x78, // VK_F9
                        });
                    }
                    let lower = trimmed.to_ascii_lowercase();
                    if matches!(lower.as_str(), "none" | "off" | "disabled") {
                        return None;
                    }
                    let mut ctrl = false;
                    let mut shift = false;
                    let mut alt = false;
                    let mut main_vk: Option<i32> = None;
                    for part in trimmed.split('+') {
                        let p = part.trim().to_ascii_lowercase();
                        match p.as_str() {
                            "ctrl" | "control" => ctrl = true,
                            "shift" => shift = true,
                            "alt" => alt = true,
                            _ => {
                                if let Some(vk) = parse_single_vk(&p) {
                                    main_vk = Some(vk);
                                }
                            }
                        }
                    }
                    main_vk.map(|vk| PttBinding {
                        ctrl,
                        shift,
                        alt,
                        main_vk: vk,
                    })
                }
                #[inline]
                unsafe fn vk_down(vk: i32) -> bool {
                    (GetAsyncKeyState(vk) as u16 & 0x8000) != 0
                }
                let mut was_pressed = false;
                let mut cached_key_name = String::new();
                let mut tick_count: u32 = 0;
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                    if !ptt_session.is_current_session(&ptt_ctx) {
                        ptt_session.ptt_active.store(false, Ordering::SeqCst);
                        break;
                    }
                    if tick_count == 0 {
                        let st = crate::settings::load_settings_file(&ptt_session.root_dir);
                        cached_key_name = st
                            .get("ptt_hotkey")
                            .and_then(|v| v.as_str())
                            .unwrap_or("F9")
                            .to_string();
                    }
                    tick_count = (tick_count + 1) % 50;
                    let Some(binding) = parse_ptt_binding(&cached_key_name) else {
                        if was_pressed {
                            was_pressed = false;
                            ptt_session.ptt_active.store(false, Ordering::SeqCst);
                        }
                        continue;
                    };
                    let is_pressed = unsafe {
                        vk_down(binding.main_vk)
                            && (!binding.ctrl || vk_down(VK_CONTROL.0 as i32))
                            && (!binding.shift || vk_down(VK_SHIFT.0 as i32))
                            && (!binding.alt || vk_down(VK_MENU.0 as i32))
                    };
                    if is_pressed && !was_pressed {
                        was_pressed = true;
                        ptt_session.ptt_active.store(true, Ordering::SeqCst);
                        ptt_session.ptt_grace_until_ms.store(0, Ordering::SeqCst);
                        let tts = ptt_session.tts_mgr.clone();
                        tokio::spawn(async move {
                            let _ = tts.play_state_se(crate::tts::StateSeKind::WakeStart).await;
                        });
                        if let Some(ref handle) = ptt_app {
                            let _ = handle.emit("ptt_status", serde_json::json!({ "active": true }));
                        }
                    } else if !is_pressed && was_pressed {
                        was_pressed = false;
                        let now_ms = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0);
                        ptt_session
                            .ptt_grace_until_ms
                            .store(now_ms.saturating_add(1_800), Ordering::SeqCst);
                        ptt_session.ptt_active.store(false, Ordering::SeqCst);
                        if let Some(ref handle) = ptt_app {
                            let _ = handle.emit("ptt_status", serde_json::json!({ "active": false }));
                        }
                    }
                }
            });
        }

        // 1. Twitch サービス連携
        if let Some(twitch_svc) = twitch_service {
            let twitch_channel = resolve_effective_twitch_channel(&settings);

            let twitch_bot_username = settings
                .get("twitch_bot_username")
                .and_then(|v| v.as_str())
                .unwrap_or("justinfan12345")
                .trim()
                .to_string();

            let twitch_bot_token =
                crate::credentials::get_secret(&self.root_dir, "twitch_access_token")
                    .or_else(|| crate::credentials::get_secret(&self.root_dir, "twitch_bot_token"))
                    .unwrap_or_default();

            if !twitch_channel.is_empty() {
                let log_mgr_twitch = self.log_mgr.clone();
                let app_h = app_handle.clone();
                let session_self = self.clone();
                let twitch_context = session_context.clone();

                let auth_desc = if twitch_bot_token.is_empty() {
                    "anonymous reader (justinfan)".to_string()
                } else {
                    format!("authenticated nick='{}'", twitch_bot_username)
                };
                log_mgr_twitch.info(
                    "Twitch",
                    &format!(
                        "Attempting Twitch IRC connection as {} to channel '#{}'...",
                        auth_desc, twitch_channel
                    ),
                );

                let twitch_client_id = settings
                    .get("twitch_client_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let twitch_client_secret =
                    crate::credentials::get_secret(&self.root_dir, "twitch_client_secret");
                let twitch_refresh_token =
                    crate::credentials::get_secret(&self.root_dir, "twitch_refresh_token");

                tauri::async_runtime::spawn(async move {
                    let bot_settings = crate::twitch::TwitchBotSettings {
                        channel: twitch_channel.clone(),
                        bot_nick: twitch_bot_username.clone(),
                        oauth_token: twitch_bot_token,
                        client_id: twitch_client_id,
                        client_secret: twitch_client_secret,
                        refresh_token: twitch_refresh_token,
                    };

                    let session_for_msg = session_self.clone();
                    let app_for_msg = app_h.clone();
                    let context_for_msg = twitch_context.clone();
                    let on_msg = Arc::new(move |msg: crate::twitch::TwitchChatMessage| {
                        let sess = session_for_msg.clone();
                        let app_m = app_for_msg.clone();
                        let context = context_for_msg.clone();
                        sess.log_mgr.info(
                            "Twitch",
                            &format!(
                                "Received Twitch chat from '{}' in session={}: {}",
                                msg.author, context.session_id, msg.content
                            ),
                        );
                        if !sess.is_current_session(&context) {
                            sess.log_mgr.info(
                                "Session",
                                &format!(
                                    "session_id={} generation={} status=stale_twitch_callback_accepted_for_raw",
                                    context.session_id, context.generation
                                ),
                            );
                        }
                        let task_guard = sess.begin_event_task();
                        tauri::async_runtime::spawn(async move {
                            let _task_guard = task_guard;
                            // Twitch メッセージをイベント＆LanceDB に保存
                            let tw_event = SessionEvent {
                                id: uuid::Uuid::new_v4().to_string(),
                                r#type: "twitch_chat".to_string(),
                                author: msg.author.clone(),
                                content: msg.content.clone(),
                                timestamp: Local::now().to_rfc3339(),
                            };
                            sess.append_event_to_session(tw_event.clone(), Some(&context));
                            if sess.is_current_session(&context) {
                                if let Some(ref handle) = app_m {
                                    let _ = handle.emit("session-event", &tw_event);
                                }
                            }
                            let persisted = sess
                                .save_event_to_memory_with_app_context(
                                    &tw_event,
                                    app_m.clone(),
                                    Some(context.clone()),
                                )
                                .await;
                            // The raw Twitch event is durable now; do not
                            // hold the stop-drain gate across Gemini/TTS work.
                            drop(_task_guard);
                            if !persisted || !sess.is_current_session(&context) {
                                return;
                            }

                            let st = crate::settings::load_settings_file(&sess.root_dir);
                            // 会話応答の受付判定 (trigger=twitch_wake_word): 最新設定の
                            // 有効ウェイクワードで「コメント本文だけ」を照合する (表示名・
                            // チャンネル名は対象外)。一致しないコメントは保存・表示のみで
                            // Gemini/TTS には渡さない (正常な抑止なのでトーストも出さない)。
                            let wake_words = effective_wake_words(&st);
                            let comment_prompt = match admit_twitch_comment(
                                &wake_words,
                                &msg.content,
                            ) {
                                Some(prompt) => prompt,
                                None => {
                                    sess.log_mgr.info(
                                        "Session",
                                        &format!(
                                            "session_id={} generation={} trigger=twitch_wake_word source_event_id={} status=skipped reason=wake_word_missing",
                                            context.session_id, context.generation, tw_event.id
                                        ),
                                    );
                                    return;
                                }
                            };
                            let gemini_key = sess.get_effective_gemini_key();
                            let brave_key =
                                crate::credentials::get_secret(&sess.root_dir, "brave_api_key")
                                    .unwrap_or_default();
                            let model = st
                                .get("gemini_model")
                                .and_then(|v| v.as_str())
                                .unwrap_or("latest")
                                .to_string();
                            let sys_prompt = crate::prompts::apply_prompt_placeholders(
                                &crate::prompts::get_prompt(
                                    &sess.root_dir,
                                    "system_instruction_character",
                                ),
                                st.get("user_name").and_then(|v| v.as_str()).unwrap_or(""),
                            );
                            let tts_cfg = extract_tts_settings(&st);

                            let _ = sess
                                .process_user_input_for_session(
                                    &context,
                                    &tw_event,
                                    &comment_prompt,
                                    &gemini_key,
                                    &brave_key,
                                    &model,
                                    &sys_prompt,
                                    &tts_cfg,
                                    app_m.as_ref(),
                                )
                                .await;
                        });
                    });

                    if let Err(e) = twitch_svc.connect(bot_settings, app_h, Some(on_msg)).await {
                        log_mgr_twitch.error("Twitch", &format!("Twitch connection error: {}", e));
                    } else {
                        log_mgr_twitch.info(
                            "Twitch",
                            &format!(
                                "Connected to Twitch channel '{}' successfully",
                                twitch_channel
                            ),
                        );
                    }
                });
            } else {
                self.log_mgr.warn(
                    "Twitch",
                    "Twitch channel not configured (or user_name is not ASCII alphanumeric); skipping Twitch IRC connection. Please set 'twitch_channel' in Settings.",
                );
            }
        }

        // 2. 音声入力 & Faster-Whisper GPU IPC ワーカーの起動 & コールバック登録
        let audio_device = settings
            .get("audio_device")
            .and_then(|v| v.as_str())
            .unwrap_or("Default")
            .to_string();
        let session_for_callback = self.clone();
        let app_for_callback = app_handle.clone();
        let log_mgr_callback = self.log_mgr.clone();
        let callback_context = session_context.clone();

        if let Some(vad_threshold) = settings.get("vad_threshold").and_then(|v| v.as_f64()) {
            self.cohere_asr.set_vad_threshold(vad_threshold as f32);
        }
        let on_asr_result: Arc<dyn Fn(String, String, bool, Option<f64>) + Send + Sync> = Arc::new(
            move |stream: String, text: String, is_final: bool, latency_ms: Option<f64>| {
                let session_cl = session_for_callback.clone();
                let app_cl = app_for_callback.clone();
                let log_cl = log_mgr_callback.clone();
                let context = callback_context.clone();
                if !session_cl.admit_asr_callback(&context, is_final) {
                    return;
                }
                let task_guard = session_cl.begin_event_task();

                tauri::async_runtime::spawn(async move {
                    let _task_guard = task_guard;
                    // Partials are provisional and must be discarded once the
                    // session boundary changes.  A finalized callback admitted
                    // while the session was active is different: its raw write
                    // must still complete so Stop Session can drain it.
                    if !is_final && !session_cl.is_current_session(&context) {
                        log_cl.info(
                            "Session",
                            &format!(
                                "session_id={} generation={} status=stale_asr_task_dropped",
                                context.session_id, context.generation
                            ),
                        );
                        log_cl.info(
                            "TTS",
                            &format!(
                                "session_id={} generation={} event_id=- status=nod_not_requested phase=partial reason=stale_task",
                                context.session_id, context.generation
                            ),
                        );
                        return;
                    }

                    // The detector is the sole owner of partial/final wake state.
                    // A partial can request one acknowledgement, but only a
                    // final result is allowed to persist or reach Gemini.
                    if !is_final {
                        let decision = session_cl.handle_partial_asr_result(
                            &context,
                            &stream,
                            &text,
                            latency_ms,
                            app_cl.as_ref(),
                        );
                        drop(_task_guard);
                        if decision.should_acknowledge {
                            session_cl.schedule_nod_ack(
                                &context,
                                "-",
                                "partial",
                                decision.action,
                            );
                        } else {
                            let reason = if stream != "mic" {
                                "mic_only"
                            } else if decision.duplicate_suppressed {
                                "duplicate_suppressed"
                            } else if decision.cooldown_active {
                                "cooldown_active"
                            } else {
                                match decision.action {
                                    WakeWordAction::PartialWakeDetected => {
                                        "already_acknowledged"
                                    }
                                    WakeWordAction::PartialPromptCandidate => {
                                        "prompt_candidate_not_final"
                                    }
                                    _ => "action_not_acknowledged",
                                }
                            };
                            session_cl.log_nod_not_requested(
                                &context,
                                "-",
                                "partial",
                                &stream,
                                &decision,
                                reason,
                            );
                        }
                        return;
                    }

                    let persisted = session_cl
                        .persist_final_asr_result(
                            &context,
                            &stream,
                            &text,
                            latency_ms,
                            app_cl.as_ref(),
                        )
                        .await;
                    // Stop Session waits only for the raw-save portion. Prompt
                    // handling, Gemini and TTS must not extend the drain window.
                    drop(_task_guard);
                    if let Some(result) = persisted {
                        let _ = session_cl
                            .process_asr_followup(&context, result, &text, app_cl.as_ref())
                            .await;
                    }
                });
            },
        );

        self.log_mgr.info(
            "ASR",
            "Starting Cohere Transcribe 2.0 Nano (Pure Rust ONNX + Silero VAD)...",
        );
        let cb_cohere = on_asr_result.clone();
        self.cohere_asr.start(move |s, t, f, l| cb_cohere(s, t, f, l));

        // マイク音声ストリーム開始 -> Cohere ASR へサンプルを即座にパイプ
        let cohere_for_mic = self.cohere_asr.clone();
        let _ = self.audio_input_mgr.start_mic_stream(
            Some(audio_device),
            app_handle.clone(),
            Some(Arc::new(move |samples: Vec<f32>| {
                cohere_for_mic.send_audio("mic", &samples);
            })),
        );

        // 3. Discord 音声ループバックキャプチャ＆文字起こし開始 (オプション)
        let enable_discord = settings
            .get("enable_discord_capture")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if enable_discord {
            let discord_device = settings
                .get("discord_audio_device")
                .and_then(|v| v.as_str())
                .unwrap_or("Default")
                .to_string();
            let cohere_for_discord = self.cohere_asr.clone();

            let _ = self.audio_input_mgr.start_discord_stream(
                Some(discord_device),
                app_handle.clone(),
                Some(Arc::new(move |samples: Vec<f32>| {
                    cohere_for_discord.send_audio("discord", &samples);
                })),
            );
        }

        // 4. 自動ツッコミ・実況ループ (Auto Commentary Loop)
        self.auto_commentary_active.store(true, Ordering::SeqCst);
        let session_for_comm = self.clone();
        let app_for_comm = app_handle.clone();
        let log_mgr_comm = self.log_mgr.clone();
        let commentary_context = session_context.clone();

        tauri::async_runtime::spawn(async move {
            log_mgr_comm.info(
                "Commentary",
                "Autonomous Live Commentary & Visual Context engine activated",
            );

            while session_for_comm.is_current_session(&commentary_context)
                && session_for_comm
                    .auto_commentary_active
                    .load(Ordering::SeqCst)
            {
                let st = crate::settings::load_settings_file(&session_for_comm.root_dir);
                if !auto_commentary_enabled(&st) {
                    tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
                    continue;
                }

                let min_sec = st
                    .get("auto_commentary_min")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200);
                let max_sec = st
                    .get("auto_commentary_max")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(400)
                    .max(min_sec);
                let avoid_dur = st
                    .get("auto_commentary_avoid_duration")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5);

                let cycle_sec = {
                    let mut rng = rand::thread_rng();
                    use rand::Rng;
                    rng.gen_range(min_sec..=max_sec)
                };

                log_mgr_comm.info(
                    "Commentary",
                    &format!(
                        "Next autonomous commentary scheduled in {} seconds",
                        cycle_sec
                    ),
                );

                let start_time = Instant::now();

                while start_time.elapsed().as_secs() < cycle_sec {
                    if !session_for_comm.is_current_session(&commentary_context)
                        || !session_for_comm
                            .auto_commentary_active
                            .load(Ordering::SeqCst)
                    {
                        return;
                    }
                    let elapsed = start_time.elapsed().as_secs();
                    let remaining = cycle_sec.saturating_sub(elapsed);

                    if let Some(ref handle) = app_for_comm {
                        let _ = handle.emit(
                            "auto_commentary_status",
                            serde_json::json!({
                                "is_running": true,
                                "remaining_sec": remaining,
                                "total_sec": cycle_sec
                            }),
                        );
                    }

                    tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
                }

                // 割り込み回避チェック（誰かが直前に発話中またはTTS再生中か）
                loop {
                    if !session_for_comm.is_current_session(&commentary_context)
                        || !session_for_comm
                            .auto_commentary_active
                            .load(Ordering::SeqCst)
                    {
                        return;
                    }

                    let elapsed_since_last_speak =
                        session_for_comm.last_speak_time.lock().elapsed().as_secs();
                    if elapsed_since_last_speak >= avoid_dur {
                        break;
                    }

                    log_mgr_comm.info(
                        "Commentary",
                        &format!(
                            "Speech activity detected, delaying commentary by {}s...",
                            avoid_dur
                        ),
                    );
                    tokio::time::sleep(tokio::time::Duration::from_secs(avoid_dur)).await;
                }

                // 生成開始直前にも有効設定を再確認する (待機中にOFFへ変更された
                // 場合は生成せず、理由を記録する)。
                if !auto_commentary_enabled(&crate::settings::load_settings_file(
                    &session_for_comm.root_dir,
                )) {
                    log_mgr_comm.info(
                        "Commentary",
                        "status=skipped reason=auto_commentary_disabled (disabled during wait)",
                    );
                    continue;
                }

                let gemini_key = session_for_comm.get_effective_gemini_key();
                let model = st
                    .get("gemini_model")
                    .and_then(|v| v.as_str())
                    .unwrap_or("latest")
                    .to_string();
                let tts_cfg = extract_tts_settings(&st);

                if !session_for_comm.is_current_session(&commentary_context) {
                    return;
                }
                let _ = session_for_comm
                    .execute_auto_commentary_for_session(
                        &commentary_context,
                        &gemini_key,
                        &model,
                        &tts_cfg,
                        app_for_comm.as_ref(),
                    )
                    .await;
            }
        });
    }

    pub fn stop_session(&self) {
        let _ = self.stop_session_internal();
    }

    pub fn start_audio_preview(
        &self,
        mic_device: Option<String>,
        discord_device: Option<String>,
        enable_discord: bool,
        app_handle: AppHandle,
    ) {
        if !self.is_active.load(Ordering::SeqCst) {
            let _ =
                self.audio_input_mgr
                    .start_mic_stream(mic_device, Some(app_handle.clone()), None);

            if enable_discord {
                let _ = self.audio_input_mgr.start_discord_stream(
                    discord_device,
                    Some(app_handle),
                    None,
                );
            } else {
                self.audio_input_mgr.stop_discord();
            }
        }
    }

    pub fn stop_audio_preview(&self) {
        if !self.is_active.load(Ordering::SeqCst) {
            self.audio_input_mgr.stop();
        }
    }

    pub fn stop_session_with_services(
        &self,
        twitch_service: Option<&crate::twitch::TwitchService>,
        app_handle: Option<AppHandle>,
    ) {
        let stopped_context = self.stop_session_internal();
        if let Some(twitch) = twitch_service {
            twitch.disconnect();
        }
        {
            let opt_root = self.root_dir.clone();
            let opt_log = self.log_mgr.clone();
            tauri::async_runtime::spawn(async move {
                match crate::lance_memory::optimize_lance_db(&opt_root, 1).await {
                    Ok(report) if report.tables_optimized > 0 => opt_log.info(
                        "LanceDB",
                        &format!(
                            "Post-session optimization ({} tables): {:.2} MB -> {:.2} MB",
                            report.tables_optimized,
                            report.before_bytes as f64 / (1024.0 * 1024.0),
                            report.after_bytes as f64 / (1024.0 * 1024.0)
                        ),
                    ),
                    Ok(_) => {}
                    Err(e) => opt_log.warn(
                        "LanceDB",
                        &format!("Post-session optimization skipped: {e}"),
                    ),
                }
            });
        }

        let st = crate::settings::load_settings_file(&self.root_dir);
        let create_blog = automatic_blog_post_enabled(&st);
        if let Some(ref stopped) = stopped_context {
            if let Some((folder_name, saved_count)) =
                self.screenshot_mgr.end_session(&stopped.session_id)
            {
                let auto_open = st
                    .get("screenshot_gallery_auto_open")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                self.log_mgr.info(
                    "Screenshot",
                    &format!(
                        "session screenshot recording ended: folder={} count={} auto_open={}",
                        folder_name, saved_count, auto_open
                    ),
                );
                if saved_count > 0 && auto_open {
                    if let Some(handle) = app_handle.clone() {
                        let folder_for_gallery = folder_name.clone();
                        let log_for_gallery = self.log_mgr.clone();
                        tauri::async_runtime::spawn(async move {
                            if let Err(err) = crate::open_or_focus_gallery_window(
                                &handle,
                                Some(&folder_for_gallery),
                            ) {
                                log_for_gallery.warn(
                                    "Screenshot",
                                    &format!("failed to open gallery window: {err}"),
                                );
                            }
                        });
                    }
                }
            }
        }

        if create_blog {
            let Some(stopped_context) = stopped_context else {
                self.log_mgr.info(
                    "Blog",
                    "ブログ記事生成をスキップしました: activeなセッションがありません",
                );
                return;
            };
            let session_clone = self.clone();
            let app_h = app_handle;
            let log_mgr = self.log_mgr.clone();
            // Capture both boundaries before a subsequent Start Session can
            // overwrite shared state while this detached blog task runs.
            let session_id = Some(stopped_context.session_id.clone());
            let session_started_at = Some(stopped_context.started_at);

            tauri::async_runtime::spawn(async move {
                // ASR/Twitch callbacks are detached from the stop command.
                // Drain their event writes before taking the blog snapshot so
                // the final utterance cannot disappear from the article. The
                // wait is bounded: guards are RAII, so a timeout here means a
                // hung backend write, and generation still proceeds from the
                // already durable events.
                log_mgr.info(
                    "Blog",
                    "セッション停止後のイベント保存完了を待っています (最大10秒)...",
                );
                let outstanding = session_clone.wait_for_event_tasks_bounded().await;
                if outstanding > 0 {
                    log_mgr.warn(
                        "Blog",
                        &format!(
                            "イベント保存の待機がタイムアウトしました (未完了タスク {}件)。保存済みイベントのみでブログ生成を開始します。",
                            outstanding
                        ),
                    );
                    if let Some(ref h) = app_h {
                        let _ = h.emit(
                            "toast_notice",
                            serde_json::json!({
                                "message": "⚠️ 一部の発話の保存待ちがタイムアウトしました。保存済みの内容でブログを生成します。",
                                "type": "warning"
                            }),
                        );
                    }
                } else {
                    log_mgr.info(
                        "Blog",
                        "イベント保存が完了しました。ブログ生成を開始します。",
                    );
                }

                let gemini_key = session_clone.get_effective_gemini_key();
                let model = session_clone.resolve_blog_gemini_model();
                let blog_prompt = crate::prompts::get_prompt(
                    &session_clone.root_dir,
                    "blog_writer_system_prompt",
                );

                log_mgr.info(
                    "Blog",
                    "自動ブログ記事生成を開始します (create_blog_post: true)...",
                );
                if let Some(ref h) = app_h {
                    let _ = h.emit("toast_notice", serde_json::json!({
                        "message": "📝 セッション終了を検知しました。AIがnoteブログ記事を自動執筆中...",
                        "type": "info"
                    }));
                }

                if gemini_key.trim().is_empty() {
                    // No blog call will consume the stopped-session archive;
                    // raw events are already durable, so release this bounded
                    // in-memory copy on the key-missing path as well.
                    if let Some(ref id) = session_id {
                        session_clone.session_archives.lock().remove(id);
                    }
                    log_mgr.error(
                        "Blog",
                        "ブログ記事を生成できません: Gemini API キーが未設定です (設定または GEMINI_API_KEY を確認してください)",
                    );
                    if let Some(ref h) = app_h {
                        let _ = h.emit(
                            "toast_notice",
                            serde_json::json!({
                                "message": "⚠️ Gemini APIキーが未設定のため、ブログ記事を生成できませんでした。設定画面でAPIキーを保存してください。",
                                "type": "warning"
                            }),
                        );
                    }
                    return;
                }

                match session_clone
                    .generate_blog_article_for_session(
                        &gemini_key,
                        &model,
                        &blog_prompt,
                        session_started_at,
                        session_id,
                    )
                    .await
                {
                    Ok(article) => {
                        let blogs_dir = session_clone.root_dir.join("blogs");
                        let _ = std::fs::create_dir_all(&blogs_dir);
                        let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
                        let filepath = unique_blog_path(&blogs_dir, &stamp);
                        let filename = filepath
                            .file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_else(|| format!("{}.md", stamp));

                        if let Err(e) = std::fs::write(&filepath, &article) {
                            log_mgr.error(
                                "Blog",
                                &format!("ブログ記事のファイル書き込みに失敗しました: {}", e),
                            );
                            if let Some(ref h) = app_h {
                                let _ = h.emit(
                                    "toast_notice",
                                    serde_json::json!({
                                        "message": format!("⚠️ ブログ記事の保存に失敗しました: {}", e),
                                        "type": "warning"
                                    }),
                                );
                            }
                        } else {
                            log_mgr.info(
                                "Blog",
                                &format!("✅ ブログ記事を自動保存しました: {:?}", filepath),
                            );
                            if let Some(ref h) = app_h {
                                let _ = h.emit("toast_notice", serde_json::json!({
                                    "message": format!("✅ ブログ記事を自動保存しました！ (blogs/{})", filename),
                                    "type": "success"
                                }));
                            }
                        }
                    }
                    Err(e) => {
                        log_mgr.error("Blog", &format!("ブログ記事の自動生成エラー: {}", e));
                        if let Some(ref h) = app_h {
                            let _ = h.emit(
                                "toast_notice",
                                serde_json::json!({
                                    "message": format!("⚠️ ブログ記事の生成に失敗しました: {}", e),
                                    "type": "warning"
                                }),
                            );
                        }
                    }
                }
            });
        } else {
            // Stop still archives the in-memory ring before the bounded raw
            // drain.  When automatic blog generation is explicitly disabled
            // there is no later blog task that can consume that archive, so
            // release it immediately; authoritative raw rows remain durable
            // in LanceDB and are the source for any future manual export.
            if let Some(context) = stopped_context {
                self.session_archives.lock().remove(&context.session_id);
            }
            self.log_mgr.info(
                "Blog",
                "自動ブログ記事生成をスキップしました: create_blog_post=false (Settings > Blog & Skills で再度有効化できます)",
            );
        }
    }
}
