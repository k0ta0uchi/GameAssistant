use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::broadcast;

// ----------------------------------------------------------------------------
// Overlay Configuration
// ----------------------------------------------------------------------------

fn default_true() -> bool {
    true
}

fn default_port() -> u16 {
    18085
}

fn default_font_family() -> String {
    "Noto Sans JP, Meiryo, sans-serif".to_string()
}

fn default_font_size() -> u32 {
    32
}

fn default_font_weight() -> String {
    "bold".to_string()
}

fn default_text_color() -> String {
    "#ffffff".to_string()
}

fn default_stroke_color() -> String {
    "#000000".to_string()
}

fn default_stroke_width() -> u32 {
    2
}

fn default_shadow_color() -> String {
    "rgba(0, 0, 0, 0.75)".to_string()
}

fn default_bubble_bg_color() -> String {
    "rgba(15, 17, 23, 0.85)".to_string()
}

fn default_bubble_border_color() -> String {
    "rgba(255, 255, 255, 0.18)".to_string()
}

fn default_bubble_border_radius() -> u32 {
    16
}

fn default_bubble_padding() -> u32 {
    18
}

fn default_display_mode() -> String {
    "typewriter".to_string()
}

fn default_typewriter_speed() -> u32 {
    40
}

fn default_hide_delay_seconds() -> i32 {
    4
}

fn default_layout() -> String {
    "custom".to_string()
}

fn default_avatar_size() -> u32 {
    200
}

fn default_avatar_border_radius() -> u32 {
    16
}

// Positioning defaults (1920x1080 canvas)
fn default_avatar_x() -> i32 {
    60
}

fn default_avatar_y() -> i32 {
    820
}

fn default_avatar_width() -> u32 {
    200
}

fn default_avatar_height() -> u32 {
    200
}

fn default_bubble_x() -> i32 {
    280
}

fn default_bubble_y() -> i32 {
    820
}

fn default_bubble_width() -> u32 {
    900
}

fn default_bubble_height() -> u32 {
    0 // 0 = auto
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlaySettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_port")]
    pub port: u16,

    // Typography
    #[serde(default = "default_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u32,
    #[serde(default = "default_font_weight")]
    pub font_weight: String,
    #[serde(default = "default_text_color")]
    pub text_color: String,
    #[serde(default = "default_stroke_color")]
    pub stroke_color: String,
    #[serde(default = "default_stroke_width")]
    pub stroke_width: u32,
    #[serde(default = "default_true")]
    pub enable_shadow: bool,
    #[serde(default = "default_shadow_color")]
    pub shadow_color: String,

    // Speech Bubble Styling
    #[serde(default = "default_bubble_bg_color")]
    pub bubble_bg_color: String,
    #[serde(default = "default_bubble_border_color")]
    pub bubble_border_color: String,
    #[serde(default = "default_bubble_border_radius")]
    pub bubble_border_radius: u32,
    #[serde(default = "default_bubble_padding")]
    pub bubble_padding: u32,

    // Animation & Timing
    #[serde(default = "default_display_mode")]
    pub display_mode: String,
    #[serde(default = "default_typewriter_speed")]
    pub typewriter_speed: u32,
    #[serde(default = "default_hide_delay_seconds")]
    pub hide_delay_seconds: i32,

    // Layout & Positioning (1920x1080 canvas)
    #[serde(default = "default_layout")]
    pub layout: String,
    #[serde(default = "default_avatar_size")]
    pub avatar_size: u32,
    #[serde(default = "default_avatar_border_radius")]
    pub avatar_border_radius: u32,

    #[serde(default = "default_avatar_x")]
    pub avatar_x: i32,
    #[serde(default = "default_avatar_y")]
    pub avatar_y: i32,
    #[serde(default = "default_avatar_width")]
    pub avatar_width: u32,
    #[serde(default = "default_avatar_height")]
    pub avatar_height: u32,

    #[serde(default = "default_bubble_x")]
    pub bubble_x: i32,
    #[serde(default = "default_bubble_y")]
    pub bubble_y: i32,
    #[serde(default = "default_bubble_width")]
    pub bubble_width: u32,
    #[serde(default = "default_bubble_height")]
    pub bubble_height: u32,

    // Motion Media (MP4 / GIF)
    #[serde(default)]
    pub idle_media_path: String,
    #[serde(default)]
    pub talking_media_path: String,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: default_true(),
            port: default_port(),
            font_family: default_font_family(),
            font_size: default_font_size(),
            font_weight: default_font_weight(),
            text_color: default_text_color(),
            stroke_color: default_stroke_color(),
            stroke_width: default_stroke_width(),
            enable_shadow: default_true(),
            shadow_color: default_shadow_color(),
            bubble_bg_color: default_bubble_bg_color(),
            bubble_border_color: default_bubble_border_color(),
            bubble_border_radius: default_bubble_border_radius(),
            bubble_padding: default_bubble_padding(),
            display_mode: default_display_mode(),
            typewriter_speed: default_typewriter_speed(),
            hide_delay_seconds: default_hide_delay_seconds(),
            layout: default_layout(),
            avatar_size: default_avatar_size(),
            avatar_border_radius: default_avatar_border_radius(),
            avatar_x: default_avatar_x(),
            avatar_y: default_avatar_y(),
            avatar_width: default_avatar_width(),
            avatar_height: default_avatar_height(),
            bubble_x: default_bubble_x(),
            bubble_y: default_bubble_y(),
            bubble_width: default_bubble_width(),
            bubble_height: default_bubble_height(),
            idle_media_path: String::new(),
            talking_media_path: String::new(),
        }
    }
}

// ----------------------------------------------------------------------------
// Overlay Server
// ----------------------------------------------------------------------------

pub struct OverlayServer {
    root_dir: PathBuf,
    settings: Arc<RwLock<OverlaySettings>>,
    event_tx: broadcast::Sender<String>,
    is_speaking: Arc<std::sync::atomic::AtomicBool>,
    current_text: Arc<RwLock<Option<String>>>,
}

impl OverlayServer {
    pub fn new(root_dir: PathBuf) -> Self {
        let saved_settings = Self::load_settings_from_disk(&root_dir);
        let (event_tx, _) = broadcast::channel(128);

        Self {
            root_dir,
            settings: Arc::new(RwLock::new(saved_settings)),
            event_tx,
            is_speaking: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            current_text: Arc::new(RwLock::new(None)),
        }
    }

    fn load_settings_from_disk(root_dir: &Path) -> OverlaySettings {
        let raw = crate::settings::load_settings_file(root_dir);
        if let Some(val) = raw.get("overlay") {
            if let Ok(st) = serde_json::from_value::<OverlaySettings>(val.clone()) {
                return st;
            }
        }
        OverlaySettings::default()
    }

    pub fn get_settings(&self) -> OverlaySettings {
        self.settings.read().clone()
    }

    pub fn update_settings(&self, new_settings: OverlaySettings) -> Result<(), String> {
        *self.settings.write() = new_settings.clone();

        // Save to settings.json
        let json_val = serde_json::to_value(&new_settings).map_err(|e| e.to_string())?;
        crate::settings::save_setting_key(&self.root_dir, "overlay", json_val)?;

        // Broadcast settings update to active OBS browsers
        let msg = serde_json::json!({
            "type": "settings",
            "settings": new_settings,
        });
        let _ = self.event_tx.send(msg.to_string());
        Ok(())
    }

    pub fn broadcast_speech_start(&self, text: String) {
        self.is_speaking
            .store(true, std::sync::atomic::Ordering::SeqCst);
        *self.current_text.write() = Some(text.clone());
        let receiver_count = self.event_tx.receiver_count();
        crate::logger::global_info(
            "Overlay",
            &format!(
                "broadcast_speech_start: receivers={} chars={}",
                receiver_count,
                text.chars().count()
            ),
        );
        let msg = serde_json::json!({
            "type": "speech_start",
            "text": text,
        });
        let _ = self.event_tx.send(msg.to_string());
    }

    pub fn broadcast_speech_end(&self) {
        self.is_speaking
            .store(false, std::sync::atomic::Ordering::SeqCst);
        *self.current_text.write() = None;
        let msg = serde_json::json!({
            "type": "speech_end",
        });
        let _ = self.event_tx.send(msg.to_string());
    }

    pub fn start(self: Arc<Self>) {
        let port = self.settings.read().port;
        let server = self.clone();

        tauri::async_runtime::spawn(async move {
            let addr = format!("127.0.0.1:{}", port);
            match TcpListener::bind(&addr).await {
                Ok(listener) => {
                    eprintln!("[OverlayServer] Listening on http://{}", addr);
                    loop {
                        match listener.accept().await {
                            Ok((stream, _)) => {
                                let s = server.clone();
                                tokio::spawn(async move {
                                    if let Err(e) = s.handle_connection(stream).await {
                                        // Connection closed or reset
                                        let _ = e;
                                    }
                                });
                            }
                            Err(e) => {
                                eprintln!("[OverlayServer] Accept error: {}", e);
                                tokio::time::sleep(Duration::from_millis(200)).await;
                            }
                        }
                    }
                }
                Err(e) => {
                    eprintln!(
                        "[OverlayServer] Failed to bind to {}: {}. Overlay server not started.",
                        addr, e
                    );
                }
            }
        });
    }

    async fn handle_connection(
        &self,
        mut stream: tokio::net::TcpStream,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            return Ok(());
        }

        let request = String::from_utf8_lossy(&buf[..n]);
        let mut lines = request.lines();
        let request_line = match lines.next() {
            Some(line) => line,
            None => return Ok(()),
        };

        let parts: Vec<&str> = request_line.split_whitespace().collect();
        if parts.len() < 2 {
            return Ok(());
        }

        let method = parts[0];
        let uri = parts[1];

        // Handle CORS preflight
        if method == "OPTIONS" {
            let resp = "HTTP/1.1 200 OK\r\n\
Access-Control-Allow-Origin: *\r\n\
Access-Control-Allow-Methods: GET, OPTIONS\r\n\
Access-Control-Allow-Headers: *\r\n\
Content-Length: 0\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
            return Ok(());
        }

        if method != "GET" {
            let resp = "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
            return Ok(());
        }

        let (path, query) = match uri.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (uri, None),
        };

        if path == "/" || path == "/overlay" {
            self.serve_overlay_html(&mut stream).await?;
        } else if path == "/events" {
            self.serve_sse_stream(&mut stream).await?;
        } else if path == "/media" {
            let query_str = query.unwrap_or("");
            self.serve_media(&mut stream, &request, query_str).await?;
        } else if path == "/status" || path == "/api/status" {
            let current = self.settings.read().clone();
            let json = serde_json::json!({
                "status": "ok",
                "port": current.port,
                "is_speaking": self.is_speaking.load(std::sync::atomic::Ordering::SeqCst),
                "overlay_url": format!("http://127.0.0.1:{}/overlay", current.port),
            });
            let body = serde_json::to_string(&json)?;
            let resp = format!(
                "HTTP/1.1 200 OK\r\n\
Content-Type: application/json\r\n\
Access-Control-Allow-Origin: *\r\n\
Content-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).await?;
        } else {
            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
        }

        Ok(())
    }

    async fn serve_overlay_html(
        &self,
        stream: &mut tokio::net::TcpStream,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let html = OVERLAY_HTML;
        let response = format!(
            "HTTP/1.1 200 OK\r\n\
Content-Type: text/html; charset=utf-8\r\n\
Cache-Control: no-store, no-cache, must-revalidate\r\n\
Access-Control-Allow-Origin: *\r\n\
Content-Length: {}\r\n\r\n{}",
            html.len(),
            html
        );
        stream.write_all(response.as_bytes()).await?;
        Ok(())
    }

    async fn serve_sse_stream(
        &self,
        stream: &mut tokio::net::TcpStream,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let initial_headers = "HTTP/1.1 200 OK\r\n\
Content-Type: text/event-stream\r\n\
Cache-Control: no-cache\r\n\
Connection: keep-alive\r\n\
Access-Control-Allow-Origin: *\r\n\r\n";
        stream.write_all(initial_headers.as_bytes()).await?;

        // Send initial state
        let init_msg = serde_json::json!({
            "type": "init",
            "settings": *self.settings.read(),
            "is_speaking": self.is_speaking.load(std::sync::atomic::Ordering::SeqCst),
            "text": self.current_text.read().clone(),
        });
        let payload = format!("data: {}\n\n", init_msg);
        stream.write_all(payload.as_bytes()).await?;

        let mut rx = self.event_tx.subscribe();
        let mut ping_interval = tokio::time::interval(Duration::from_secs(15));

        loop {
            tokio::select! {
                event = rx.recv() => {
                    match event {
                        Ok(data) => {
                            let frame = format!("data: {}\n\n", data);
                            if let Err(_) = stream.write_all(frame.as_bytes()).await {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
                _ = ping_interval.tick() => {
                    if let Err(_) = stream.write_all(b": keepalive\n\n").await {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    async fn serve_media(
        &self,
        stream: &mut tokio::net::TcpStream,
        raw_request: &str,
        query: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Extract "path=" parameter
        let mut raw_path = "";
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k == "path" {
                    raw_path = v;
                    break;
                }
            }
        }

        if raw_path.is_empty() {
            let resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
            return Ok(());
        }

        let decoded_path = match urlencoding::decode(raw_path) {
            Ok(p) => p.into_owned(),
            Err(_) => {
                let resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n";
                stream.write_all(resp.as_bytes()).await?;
                return Ok(());
            }
        };

        let file_path = PathBuf::from(&decoded_path);
        if !file_path.exists() || !file_path.is_file() {
            let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
            stream.write_all(resp.as_bytes()).await?;
            return Ok(());
        }

        let ext = file_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let mime = match ext.as_str() {
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            "gif" => "image/gif",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            _ => "application/octet-stream",
        };

        let mut file = tokio::fs::File::open(&file_path).await?;
        let metadata = file.metadata().await?;
        let file_len = metadata.len();

        // Check for HTTP Range header
        let mut range_header: Option<&str> = None;
        for line in raw_request.lines() {
            if line.to_ascii_lowercase().starts_with("range:") {
                if let Some((_, val)) = line.split_once(':') {
                    range_header = Some(val.trim());
                    break;
                }
            }
        }

        if let Some(range) = range_header {
            if let Some(spec) = range.strip_prefix("bytes=") {
                let (start_str, end_str) = spec.split_once('-').unwrap_or((spec, ""));
                let start: u64 = start_str.parse().unwrap_or(0);
                let end: u64 = if end_str.is_empty() {
                    file_len.saturating_sub(1)
                } else {
                    end_str.parse().unwrap_or(file_len.saturating_sub(1))
                };
                let end = end.min(file_len.saturating_sub(1));

                if start <= end && start < file_len {
                    let content_len = end - start + 1;
                    file.seek(std::io::SeekFrom::Start(start)).await?;

                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\n\
Content-Type: {}\r\n\
Content-Range: bytes {}-{}/{}\r\n\
Content-Length: {}\r\n\
Accept-Ranges: bytes\r\n\
Access-Control-Allow-Origin: *\r\n\r\n",
                        mime, start, end, file_len, content_len
                    );
                    stream.write_all(header.as_bytes()).await?;

                    let mut limited = file.take(content_len);
                    tokio::io::copy(&mut limited, stream).await?;
                    return Ok(());
                }
            }
        }

        // Full content response
        let header = format!(
            "HTTP/1.1 200 OK\r\n\
Content-Type: {}\r\n\
Content-Length: {}\r\n\
Accept-Ranges: bytes\r\n\
Access-Control-Allow-Origin: *\r\n\r\n",
            mime, file_len
        );
        stream.write_all(header.as_bytes()).await?;
        tokio::io::copy(&mut file, stream).await?;
        Ok(())
    }
}

// ----------------------------------------------------------------------------
// Embedded Overlay HTML, CSS, JS
// ----------------------------------------------------------------------------

const OVERLAY_HTML: &str = r#"<!DOCTYPE html>
<html lang="ja">
<head>
  <meta charset="UTF-8">
  <title>GameAssistant Overlay</title>
  <style>
    * {
      box-sizing: border-box;
      margin: 0;
      padding: 0;
    }
    html, body {
      background: transparent !important;
      overflow: hidden;
      width: 100vw;
      height: 100vh;
      position: relative;
      font-family: 'Noto Sans JP', Meiryo, sans-serif;
    }
    #overlay-viewport {
      position: relative;
      width: 1920px;
      height: 1080px;
      transform-origin: top left;
      overflow: hidden;
      pointer-events: none;
    }

    /* Avatar Motion Container */
    #avatar-box {
      position: absolute;
      overflow: hidden;
      display: flex;
      align-items: center;
      justify-content: center;
      transition: transform 0.25s ease, opacity 0.25s ease;
      z-index: 10;
    }
    #avatar-box video, #avatar-box img {
      width: 100%;
      height: 100%;
      object-fit: contain;
      display: block;
    }

    /* Speech Bubble Box */
    #bubble-box {
      position: absolute;
      opacity: 0;
      transform: translateY(10px) scale(0.98);
      transition: opacity 0.35s cubic-bezier(0.16, 1, 0.3, 1), transform 0.35s cubic-bezier(0.16, 1, 0.3, 1);
      backdrop-filter: blur(8px);
      -webkit-backdrop-filter: blur(8px);
      box-shadow: 0 8px 32px rgba(0, 0, 0, 0.35);
      border: 1px solid rgba(255, 255, 255, 0.18);
      word-break: break-word;
      line-height: 1.5;
      z-index: 20;
    }
    #bubble-box.visible {
      opacity: 1;
      transform: translateY(0) scale(1);
    }

    #bubble-text {
      display: inline;
      line-height: 1.45;
      letter-spacing: 0.03em;
      paint-order: stroke fill;
      -webkit-text-stroke: 2px #000000;
    }

    .typing-cursor {
      display: inline-block;
      width: 2px;
      height: 1em;
      vertical-align: -0.15em;
      margin-left: 2px;
      background: currentColor;
      animation: blink 0.8s infinite;
    }
    @keyframes blink {
      0%, 100% { opacity: 1; }
      50% { opacity: 0; }
    }
  </style>
</head>
<body>
  <div id="overlay-viewport">
    <div id="avatar-box">
      <video id="avatar-idle-video" playsinline muted loop style="display:none;"></video>
      <img id="avatar-idle-img" style="display:none;" />
      <video id="avatar-talking-video" playsinline muted loop style="display:none;"></video>
      <img id="avatar-talking-img" style="display:none;" />
    </div>
    <div id="bubble-box">
      <span id="bubble-text"></span><span id="cursor" class="typing-cursor" style="display:none;"></span>
    </div>
  </div>

  <script>
    const viewportEl = document.getElementById('overlay-viewport');
    const avatarBox = document.getElementById('avatar-box');
    const idleVideo = document.getElementById('avatar-idle-video');
    const idleImg = document.getElementById('avatar-idle-img');
    const talkingVideo = document.getElementById('avatar-talking-video');
    const talkingImg = document.getElementById('avatar-talking-img');
    const bubbleBox = document.getElementById('bubble-box');
    const bubbleText = document.getElementById('bubble-text');
    const cursorEl = document.getElementById('cursor');

    let currentSettings = null;
    let isSpeaking = false;
    let hideTimer = null;
    let typeInterval = null;
    let activeEventSource = null;

    function updateViewportScale() {
      const scale = Math.min(window.innerWidth / 1920, window.innerHeight / 1080);
      viewportEl.style.transform = 'scale(' + (scale > 0 ? scale : 1) + ')';
    }
    updateViewportScale();
    window.addEventListener('resize', updateViewportScale);

    function applySettings(settings) {
      if (!settings) return;
      currentSettings = settings;

      // Typography with paint-order to prevent text fill crushing
      bubbleText.style.fontFamily = settings.font_family || 'Noto Sans JP, Meiryo, sans-serif';
      bubbleText.style.fontSize = (settings.font_size || 32) + 'px';
      bubbleText.style.fontWeight = settings.font_weight || 'bold';
      bubbleText.style.color = settings.text_color || '#ffffff';
      bubbleText.style.paintOrder = 'stroke fill';

      // Outline (Stroke)
      const strokeWidth = Number(settings.stroke_width ?? 2);
      const strokeColor = settings.stroke_color || '#000000';
      bubbleText.style.webkitTextStroke = strokeWidth > 0 ? (strokeWidth + 'px ' + strokeColor) : '0';

      // Drop Shadow without layered offset crush
      if (settings.enable_shadow) {
        bubbleText.style.textShadow = '0 2px 10px ' + (settings.shadow_color || 'rgba(0, 0, 0, 0.75)');
      } else {
        bubbleText.style.textShadow = 'none';
      }

      // Bubble Box Style
      bubbleBox.style.backgroundColor = settings.bubble_bg_color || 'rgba(15, 17, 23, 0.85)';
      bubbleBox.style.borderColor = settings.bubble_border_color || 'rgba(255, 255, 255, 0.18)';
      bubbleBox.style.borderRadius = (settings.bubble_border_radius ?? 16) + 'px';
      bubbleBox.style.padding = (settings.bubble_padding ?? 18) + 'px';

      // Positioning & Sizing (1920x1080 canvas coordinates)
      const avX = settings.avatar_x ?? 60;
      const avY = settings.avatar_y ?? 820;
      const avW = settings.avatar_width || settings.avatar_size || 200;
      const avH = settings.avatar_height || settings.avatar_size || 200;
      avatarBox.style.left = avX + 'px';
      avatarBox.style.top = avY + 'px';
      avatarBox.style.width = avW + 'px';
      avatarBox.style.height = avH + 'px';
      avatarBox.style.borderRadius = (settings.avatar_border_radius ?? 16) + 'px';

      const bbX = settings.bubble_x ?? 280;
      const bbY = settings.bubble_y ?? 820;
      const bbW = settings.bubble_width || 900;
      bubbleBox.style.left = bbX + 'px';
      bubbleBox.style.top = bbY + 'px';
      bubbleBox.style.width = bbW + 'px';
      if (settings.bubble_height && settings.bubble_height > 0) {
        bubbleBox.style.height = settings.bubble_height + 'px';
      } else {
        bubbleBox.style.height = 'auto';
      }

      // Media sources
      setupMediaSource(idleVideo, idleImg, settings.idle_media_path);
      setupMediaSource(talkingVideo, talkingImg, settings.talking_media_path);

      updateAvatarVisibility();
    }

    function setupMediaSource(videoEl, imgEl, path) {
      if (!path || !path.trim()) {
        videoEl.style.display = 'none';
        videoEl.src = '';
        imgEl.style.display = 'none';
        imgEl.src = '';
        return;
      }
      const lower = path.toLowerCase();
      const isVideo = lower.endsWith('.mp4') || lower.endsWith('.webm');
      const mediaUrl = '/media?path=' + encodeURIComponent(path);

      if (isVideo) {
        imgEl.style.display = 'none';
        imgEl.src = '';
        if (videoEl.dataset.currentPath !== path) {
          videoEl.dataset.currentPath = path;
          videoEl.src = mediaUrl;
          videoEl.load();
        }
      } else {
        videoEl.style.display = 'none';
        videoEl.src = '';
        if (imgEl.dataset.currentPath !== path) {
          imgEl.dataset.currentPath = path;
          imgEl.src = mediaUrl;
        }
      }
    }

    function updateAvatarVisibility() {
      if (!currentSettings || currentSettings.layout === 'text_only') {
        avatarBox.style.display = 'none';
        return;
      }

      const hasIdle = currentSettings.idle_media_path && currentSettings.idle_media_path.trim();
      const hasTalking = currentSettings.talking_media_path && currentSettings.talking_media_path.trim();

      if (!hasIdle && !hasTalking) {
        avatarBox.style.display = 'none';
        return;
      }
      avatarBox.style.display = 'flex';

      if (isSpeaking && hasTalking) {
        // Show talking motion
        hideElement(idleVideo);
        hideElement(idleImg);
        showMediaElement(talkingVideo, talkingImg, currentSettings.talking_media_path);
      } else if (hasIdle) {
        // Show idle motion
        hideElement(talkingVideo);
        hideElement(talkingImg);
        showMediaElement(idleVideo, idleImg, currentSettings.idle_media_path);
      } else {
        hideElement(talkingVideo);
        hideElement(talkingImg);
        hideElement(idleVideo);
        hideElement(idleImg);
      }
    }

    function showMediaElement(videoEl, imgEl, path) {
      const isVideo = path.toLowerCase().endsWith('.mp4') || path.toLowerCase().endsWith('.webm');
      if (isVideo) {
        imgEl.style.display = 'none';
        videoEl.style.display = 'block';
        videoEl.play().catch(() => {});
      } else {
        videoEl.style.display = 'none';
        imgEl.style.display = 'block';
      }
    }

    function hideElement(el) {
      el.style.display = 'none';
      if (el.tagName === 'VIDEO') {
        el.pause();
      }
    }

    function startSpeech(fullText) {
      if (hideTimer) {
        clearTimeout(hideTimer);
        hideTimer = null;
      }
      if (typeInterval) {
        clearInterval(typeInterval);
        typeInterval = null;
      }

      isSpeaking = true;
      updateAvatarVisibility();
      bubbleBox.classList.add('visible');

      const isInstant = currentSettings && currentSettings.display_mode === 'instant';
      if (isInstant) {
        bubbleText.textContent = fullText;
        cursorEl.style.display = 'none';
      } else {
        // Typewriter animation
        bubbleText.textContent = '';
        cursorEl.style.display = 'inline-block';
        let idx = 0;
        const speed = (currentSettings && currentSettings.typewriter_speed) || 40;

        typeInterval = setInterval(() => {
          if (idx < fullText.length) {
            bubbleText.textContent += fullText.charAt(idx);
            idx++;
          } else {
            clearInterval(typeInterval);
            typeInterval = null;
            cursorEl.style.display = 'none';
          }
        }, speed);
      }
    }

    function endSpeech() {
      isSpeaking = false;
      updateAvatarVisibility();

      if (!currentSettings) return;
      const delay = currentSettings.hide_delay_seconds;

      if (delay >= 0) {
        hideTimer = setTimeout(() => {
          bubbleBox.classList.remove('visible');
        }, delay * 1000);
      }
    }

    // SSE connection with auto-reconnect
    function connectEvents() {
      if (activeEventSource) {
        try { activeEventSource.close(); } catch (_) {}
      }
      const es = new EventSource('/events');
      activeEventSource = es;
      es.onmessage = (event) => {
        try {
          const data = JSON.parse(event.data);
          if (data.type === 'init' || data.type === 'settings') {
            applySettings(data.settings);
            if (data.is_speaking) {
              if (data.text) {
                startSpeech(data.text);
              } else {
                isSpeaking = true;
                updateAvatarVisibility();
              }
            }
          } else if (data.type === 'speech_start') {
            startSpeech(data.text || '');
          } else if (data.type === 'speech_end') {
            endSpeech();
          }
        } catch (e) {
          console.error('[Overlay] Parse error:', e);
        }
      };
      es.onerror = () => {
        if (es.readyState === EventSource.CLOSED) {
          setTimeout(connectEvents, 2000);
        }
      };
    }

    connectEvents();
  </script>
</body>
</html>
"#;

// ----------------------------------------------------------------------------
// Helper: Native Windows File Picker
// ----------------------------------------------------------------------------

pub fn pick_media_file() -> Result<Option<String>, String> {
    let script = r#"
        Add-Type -AssemblyName System.Windows.Forms
        $dialog = New-Object System.Windows.Forms.OpenFileDialog
        $dialog.Filter = "Media Files (*.mp4;*.webm;*.gif)|*.mp4;*.webm;*.gif|Video (*.mp4;*.webm)|*.mp4;*.webm|GIF (*.gif)|*.gif|All Files (*.*)|*.*"
        $dialog.Title = "Select Overlay Media (MP4 or GIF)"
        $dialog.RestoreDirectory = $true
        if ($dialog.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
            Write-Output $dialog.FileName
        }
    "#;

    let output = std::process::Command::new("powershell")
        .args(&["-NoProfile", "-Command", script])
        .output()
        .map_err(|e| format!("Failed to launch file picker: {}", e))?;

    let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path_str.is_empty() {
        Ok(None)
    } else {
        Ok(Some(path_str))
    }
}

// ----------------------------------------------------------------------------
// Tests
// ----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_overlay_settings() {
        let settings = OverlaySettings::default();
        assert!(settings.enabled);
        assert_eq!(settings.port, 18085);
        assert_eq!(settings.font_size, 32);
        assert_eq!(settings.font_weight, "bold");
        assert_eq!(settings.text_color, "#ffffff");
        assert_eq!(settings.stroke_color, "#000000");
        assert_eq!(settings.stroke_width, 2);
        assert!(settings.enable_shadow);
        assert_eq!(settings.display_mode, "typewriter");
        assert_eq!(settings.typewriter_speed, 40);
        assert_eq!(settings.hide_delay_seconds, 4);
        assert_eq!(settings.layout, "custom");
        assert_eq!(settings.avatar_x, 60);
        assert_eq!(settings.avatar_y, 820);
        assert_eq!(settings.avatar_width, 200);
        assert_eq!(settings.avatar_height, 200);
        assert_eq!(settings.bubble_x, 280);
        assert_eq!(settings.bubble_y, 820);
        assert_eq!(settings.bubble_width, 900);
        assert_eq!(settings.bubble_height, 0);
        assert!(settings.idle_media_path.is_empty());
        assert!(settings.talking_media_path.is_empty());
    }

    #[test]
    fn test_overlay_settings_json_roundtrip() {
        let mut settings = OverlaySettings::default();
        settings.font_size = 48;
        settings.text_color = "#ffff00".to_string();
        settings.avatar_x = 100;
        settings.avatar_y = 700;
        settings.bubble_width = 1200;
        settings.idle_media_path = "C:/test/idle.gif".to_string();
        settings.talking_media_path = "C:/test/talking.mp4".to_string();

        let json = serde_json::to_string(&settings).expect("Serialization failed");
        let deserialized: OverlaySettings =
            serde_json::from_str(&json).expect("Deserialization failed");

        assert_eq!(deserialized.font_size, 48);
        assert_eq!(deserialized.text_color, "#ffff00");
        assert_eq!(deserialized.avatar_x, 100);
        assert_eq!(deserialized.avatar_y, 700);
        assert_eq!(deserialized.bubble_width, 1200);
        assert_eq!(deserialized.idle_media_path, "C:/test/idle.gif");
        assert_eq!(deserialized.talking_media_path, "C:/test/talking.mp4");
    }

    #[test]
    fn test_overlay_server_settings_management() {
        let unique_name = format!("ga_overlay_test_{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        let temp_dir = std::env::temp_dir().join(unique_name);
        let _ = std::fs::create_dir_all(&temp_dir);

        let server = OverlayServer::new(temp_dir.clone());

        let initial = server.get_settings();
        assert_eq!(initial.port, 18085);

        let mut updated = initial.clone();
        updated.font_size = 40;
        updated.stroke_width = 6;
        server.update_settings(updated).expect("Update failed");

        let current = server.get_settings();
        assert_eq!(current.font_size, 40);
        assert_eq!(current.stroke_width, 6);

        // Verify persistence
        let server_reloaded = OverlayServer::new(temp_dir.clone());
        assert_eq!(server_reloaded.get_settings().font_size, 40);
        assert_eq!(server_reloaded.get_settings().stroke_width, 6);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
