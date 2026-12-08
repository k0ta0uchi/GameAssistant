use crate::session::normalize_kana;
use hound::{WavSpec, WavWriter};
use parking_lot::Mutex;
use std::io::Cursor;
use std::sync::Arc;

pub const DEFAULT_WAKE_WORD_COOLDOWN_MS: u64 = 1_800;
pub const WAKE_WORD_ENGINE: &str = "silero_vad";

/// The wake-word path is intentionally explicit about its policy.  The
/// default product mode requires one of the configured/default wake words;
/// callers may opt into forwarding every final utterance or disabling the
/// path entirely without relying on an implicit empty-list branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WakeWordMode {
    #[default]
    RequireWakeWord,
    AllFinalSpeech,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WakeWordPhase {
    #[default]
    Idle,
    Armed,
    AwaitingPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeWordAction {
    Ignored,
    PartialWakeDetected,
    PartialPromptCandidate,
    FinalWakeOnly,
    PromptDetected,
    PromptReceived,
    FinalSpeech,
    DuplicateSuppressed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeWordConfig {
    pub custom_wake_words: Vec<String>,
    pub mode: WakeWordMode,
    pub cooldown_ms: u64,
}

impl Default for WakeWordConfig {
    fn default() -> Self {
        Self {
            custom_wake_words: Vec::new(),
            mode: WakeWordMode::RequireWakeWord,
            cooldown_ms: DEFAULT_WAKE_WORD_COOLDOWN_MS,
        }
    }
}

impl WakeWordConfig {
    pub fn new(custom_wake_words: Vec<String>) -> Self {
        Self {
            custom_wake_words,
            ..Self::default()
        }
    }

    pub fn with_mode(mut self, mode: WakeWordMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_cooldown_ms(mut self, cooldown_ms: u64) -> Self {
        self.cooldown_ms = cooldown_ms;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeWordDecision {
    pub stream: String,
    pub engine: &'static str,
    pub session_generation: u64,
    pub is_final: bool,
    pub phase: WakeWordPhase,
    pub wake_word_checked: bool,
    pub wake_word_detected: bool,
    pub clean_prompt: String,
    pub action: WakeWordAction,
    pub should_acknowledge: bool,
    pub is_prompt: bool,
    pub cooldown_active: bool,
    pub duplicate_suppressed: bool,
}

impl WakeWordDecision {
    fn ignored(
        stream: &str,
        is_final: bool,
        phase: WakeWordPhase,
        session_generation: u64,
        clean_prompt: String,
        cooldown_active: bool,
    ) -> Self {
        Self {
            stream: stream.to_string(),
            engine: WAKE_WORD_ENGINE,
            session_generation,
            is_final,
            phase,
            wake_word_checked: false,
            wake_word_detected: false,
            clean_prompt,
            action: WakeWordAction::Ignored,
            should_acknowledge: false,
            is_prompt: false,
            cooldown_active,
            duplicate_suppressed: false,
        }
    }
}

/// Deterministic partial/final wake-word state machine.
///
/// `handle_asr` is safe to call from the ASR callback for every WebSocket
/// message.  Partial messages may arm an utterance and request one
/// acknowledgement, but only final messages produce `PromptDetected` or
/// `PromptReceived`.  The caller supplies a monotonic millisecond timestamp
/// so tests and the native session callback share exactly the same cooldown
/// semantics without sleeping.
pub struct WakeWordStateMachine {
    config: WakeWordConfig,
    session_generation: u64,
    phase: WakeWordPhase,
    provisional_clean_prompt: String,
    acknowledgement_sent: bool,
    cooldown_until_ms: Option<u64>,
    last_final_key: Option<String>,
    last_final_ms: Option<u64>,
    last_final_wake_related: bool,
}

impl Default for WakeWordStateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl WakeWordStateMachine {
    pub fn new() -> Self {
        Self::with_config(WakeWordConfig::default())
    }

    pub fn with_config(config: WakeWordConfig) -> Self {
        Self {
            config,
            session_generation: 0,
            phase: WakeWordPhase::Idle,
            provisional_clean_prompt: String::new(),
            acknowledgement_sent: false,
            cooldown_until_ms: None,
            last_final_key: None,
            last_final_ms: None,
            last_final_wake_related: false,
        }
    }

    pub fn begin_session(&mut self, generation: u64) {
        self.session_generation = generation;
        self.reset_all();
    }

    pub fn on_generation_changed(&mut self, generation: u64) -> bool {
        if self.session_generation == generation {
            return false;
        }
        self.session_generation = generation;
        self.reset_all();
        true
    }

    pub fn set_config(&mut self, config: WakeWordConfig) {
        self.config = config;
        self.reset_all();
    }

    pub fn config(&self) -> &WakeWordConfig {
        &self.config
    }

    pub fn session_generation(&self) -> u64 {
        self.session_generation
    }

    pub fn phase(&self) -> WakeWordPhase {
        self.phase
    }

    pub fn is_armed(&self) -> bool {
        self.phase == WakeWordPhase::Armed
    }

    pub fn is_collecting_prompt(&self) -> bool {
        self.phase == WakeWordPhase::AwaitingPrompt
            || (self.phase == WakeWordPhase::Armed && self.provisional_clean_prompt.is_empty())
    }

    pub fn in_cooldown(&self, now_ms: u64) -> bool {
        self.cooldown_until_ms
            .map(|until| now_ms < until)
            .unwrap_or(false)
    }

    pub fn reset_on_silence(&mut self) {
        if self.phase == WakeWordPhase::Armed {
            self.phase = WakeWordPhase::Idle;
        }
        self.provisional_clean_prompt.clear();
        self.acknowledgement_sent = false;
    }

    pub fn reset_on_stop(&mut self) {
        self.reset_all();
    }

    fn reset_all(&mut self) {
        self.phase = WakeWordPhase::Idle;
        self.provisional_clean_prompt.clear();
        self.acknowledgement_sent = false;
        self.cooldown_until_ms = None;
        self.last_final_key = None;
        self.last_final_ms = None;
        self.last_final_wake_related = false;
    }

    /// Process one ASR result.
    pub fn handle_asr(
        &mut self,
        stream: &str,
        text: &str,
        is_final: bool,
        now_ms: u64,
    ) -> WakeWordDecision {
        let cooldown_active = self.in_cooldown(now_ms);

        // The ASR callback is shared by microphone and Discord streams.  A
        // non-mic result must never inspect or mutate the mic wake state.
        if stream != "mic" || self.config.mode == WakeWordMode::Disabled {
            return WakeWordDecision::ignored(
                stream,
                is_final,
                self.phase,
                self.session_generation,
                text.to_string(),
                cooldown_active,
            );
        }

        // Empty partial/final messages are valid transport messages but are
        // not wake-word candidates.  A final empty message still closes a
        // provisional armed utterance, while an already committed prompt
        // collection remains available for the next sufficient utterance.
        if text.trim().is_empty() {
            if is_final {
                self.finish_provisional();
            }
            return WakeWordDecision::ignored(
                stream,
                is_final,
                self.phase,
                self.session_generation,
                text.to_string(),
                self.in_cooldown(now_ms),
            );
        }

        // This explicit mode is useful for deployments that intentionally do
        // not require a wake word.  It still keeps partials provisional and
        // only promotes final text to a prompt.
        if self.config.mode == WakeWordMode::AllFinalSpeech {
            if !is_final {
                if self.phase == WakeWordPhase::AwaitingPrompt {
                    return self.decision(
                        stream,
                        false,
                        true,
                        false,
                        text.to_string(),
                        WakeWordAction::PartialPromptCandidate,
                        false,
                        true,
                        cooldown_active,
                        false,
                    );
                }
                return self.decision(
                    stream,
                    false,
                    false,
                    false,
                    text.to_string(),
                    WakeWordAction::Ignored,
                    false,
                    false,
                    cooldown_active,
                    false,
                );
            }

            self.finish_provisional();
            self.phase = WakeWordPhase::Idle;
            return self.decision(
                stream,
                true,
                false,
                false,
                text.to_string(),
                WakeWordAction::PromptReceived,
                false,
                true,
                self.in_cooldown(now_ms),
                false,
            );
        }

        let (matched, clean_prompt) =
            AsrEngine::check_wake_word(text, &self.config.custom_wake_words);

        if !is_final {
            if matched {
                if self.phase == WakeWordPhase::Armed {
                    // Whisper partials are revised frequently.  Keep the
                    // newest useful candidate, but never acknowledge twice.
                    if !clean_prompt.is_empty() {
                        self.provisional_clean_prompt = clean_prompt.clone();
                    }
                    return self.decision(
                        stream,
                        false,
                        true,
                        true,
                        clean_prompt,
                        WakeWordAction::PartialWakeDetected,
                        false,
                        false,
                        self.in_cooldown(now_ms),
                        true,
                    );
                }

                if cooldown_active {
                    // A residual/echo wake during the cooldown is observable
                    // but cannot arm another acknowledgement.
                    return self.decision(
                        stream,
                        false,
                        true,
                        true,
                        clean_prompt,
                        WakeWordAction::DuplicateSuppressed,
                        false,
                        false,
                        true,
                        true,
                    );
                }

                self.phase = WakeWordPhase::Armed;
                self.provisional_clean_prompt = clean_prompt.clone();
                // A partial that already contains trailing words is only a
                // candidate.  Acknowledge immediately only for a standalone
                // wake word; the final result owns prompt confirmation.
                let should_acknowledge = clean_prompt.is_empty();
                self.acknowledgement_sent = should_acknowledge;
                self.set_cooldown(now_ms);
                return self.decision(
                    stream,
                    false,
                    true,
                    true,
                    clean_prompt,
                    WakeWordAction::PartialWakeDetected,
                    should_acknowledge,
                    false,
                    true,
                    false,
                );
            }

            if self.phase == WakeWordPhase::AwaitingPrompt {
                return self.decision(
                    stream,
                    false,
                    true,
                    false,
                    text.to_string(),
                    WakeWordAction::PartialPromptCandidate,
                    false,
                    true,
                    cooldown_active,
                    false,
                );
            }

            return self.decision(
                stream,
                false,
                true,
                false,
                text.to_string(),
                WakeWordAction::Ignored,
                false,
                false,
                cooldown_active,
                false,
            );
        }

        let final_key = normalize_wake_word_key(text);
        let duplicate_final = !final_key.is_empty()
            && self.last_final_wake_related
            && self.last_final_key.as_deref() == Some(final_key.as_str())
            && self
                .last_final_ms
                .map(|last| now_ms.saturating_sub(last) <= self.config.cooldown_ms)
                .unwrap_or(false);
        if duplicate_final {
            self.finish_provisional();
            return self.decision(
                stream,
                true,
                true,
                matched,
                clean_prompt,
                WakeWordAction::DuplicateSuppressed,
                false,
                false,
                self.in_cooldown(now_ms),
                true,
            );
        }

        let was_armed = self.phase == WakeWordPhase::Armed;
        let was_waiting = self.phase == WakeWordPhase::AwaitingPrompt;
        let acknowledgement_was_sent = self.acknowledgement_sent;

        if matched {
            // A final result is the only point at which a prompt can be
            // promoted.  A partial arm therefore suppresses the final ack,
            // but never suppresses final prompt processing.
            if !was_armed && !was_waiting && cooldown_active {
                self.finish_provisional();
                return self.decision(
                    stream,
                    true,
                    true,
                    true,
                    clean_prompt,
                    WakeWordAction::DuplicateSuppressed,
                    false,
                    false,
                    true,
                    true,
                );
            }

            self.finish_provisional();
            self.set_cooldown(now_ms);
            self.remember_final(&final_key, now_ms, true);

            if clean_prompt.is_empty() {
                self.phase = WakeWordPhase::AwaitingPrompt;
                self.acknowledgement_sent = true;
                return self.decision(
                    stream,
                    true,
                    true,
                    true,
                    String::new(),
                    WakeWordAction::FinalWakeOnly,
                    !acknowledgement_was_sent,
                    false,
                    true,
                    false,
                );
            }

            self.phase = WakeWordPhase::Idle;
            return self.decision(
                stream,
                true,
                true,
                true,
                clean_prompt,
                WakeWordAction::PromptDetected,
                !acknowledgement_was_sent,
                true,
                true,
                false,
            );
        }

        self.finish_provisional();
        if was_waiting {
            self.phase = WakeWordPhase::Idle;
            self.remember_final(&final_key, now_ms, true);
            return self.decision(
                stream,
                true,
                true,
                false,
                text.to_string(),
                WakeWordAction::PromptReceived,
                // A prompt spoken after a standalone wake word is a distinct
                // acknowledgement boundary.  The wake transition may have
                // already been acknowledged by a partial/final wake result,
                // but the received prompt still gets exactly one nod.  The
                // duplicate-final guard above suppresses retries.
                true,
                true,
                self.in_cooldown(now_ms),
                false,
            );
        }

        self.phase = WakeWordPhase::Idle;
        self.decision(
            stream,
            true,
            true,
            false,
            text.to_string(),
            WakeWordAction::FinalSpeech,
            false,
            false,
            self.in_cooldown(now_ms),
            false,
        )
    }

    fn decision(
        &self,
        stream: &str,
        is_final: bool,
        wake_word_checked: bool,
        wake_word_detected: bool,
        clean_prompt: String,
        action: WakeWordAction,
        should_acknowledge: bool,
        is_prompt: bool,
        cooldown_active: bool,
        duplicate_suppressed: bool,
    ) -> WakeWordDecision {
        WakeWordDecision {
            stream: stream.to_string(),
            engine: WAKE_WORD_ENGINE,
            session_generation: self.session_generation,
            is_final,
            phase: self.phase,
            wake_word_checked,
            wake_word_detected,
            clean_prompt,
            action,
            should_acknowledge,
            is_prompt,
            cooldown_active,
            duplicate_suppressed,
        }
    }

    fn finish_provisional(&mut self) {
        if self.phase == WakeWordPhase::Armed {
            self.phase = WakeWordPhase::Idle;
        }
        self.provisional_clean_prompt.clear();
        self.acknowledgement_sent = false;
    }

    fn set_cooldown(&mut self, now_ms: u64) {
        self.cooldown_until_ms = Some(now_ms.saturating_add(self.config.cooldown_ms));
    }

    fn remember_final(&mut self, final_key: &str, now_ms: u64, wake_related: bool) {
        if final_key.is_empty() {
            self.last_final_key = None;
            self.last_final_ms = None;
            self.last_final_wake_related = false;
        } else {
            self.last_final_key = Some(final_key.to_string());
            self.last_final_ms = Some(now_ms);
            self.last_final_wake_related = wake_related;
        }
    }
}

pub struct AsrEngine {
    wake_word_state: Arc<Mutex<WakeWordStateMachine>>,
}

impl Default for AsrEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AsrEngine {
    pub fn new() -> Self {
        Self {
            wake_word_state: Arc::new(Mutex::new(WakeWordStateMachine::new())),
        }
    }

    /// Configure the shared wake-word state used by the native session
    /// callback.  Configuration changes intentionally start a fresh state so
    /// an old session cannot leak its cooldown or prompt-collection mode.
    pub fn configure_wake_word(&self, config: WakeWordConfig) {
        self.wake_word_state.lock().set_config(config);
    }

    /// Start a new session generation and clear all provisional wake state.
    pub fn begin_wake_word_session(&self, generation: u64) {
        self.wake_word_state.lock().begin_session(generation);
    }

    /// Reset the detector when a newer session generation is observed.
    pub fn on_wake_word_generation_changed(&self, generation: u64) -> bool {
        self.wake_word_state
            .lock()
            .on_generation_changed(generation)
    }

    /// Release an incomplete utterance after VAD silence without cancelling a
    /// prompt collection that was already committed by a final wake-only
    /// result.
    pub fn reset_wake_word_on_silence(&self) {
        self.wake_word_state.lock().reset_on_silence();
    }

    /// Stop-session hook.  This clears the generation's cooldown, duplicate
    /// fingerprint, and prompt-collection state.
    pub fn reset_wake_word_on_stop(&self) {
        self.wake_word_state.lock().reset_on_stop();
    }

    /// Process one ASR partial/final result through the shared detector.
    pub fn handle_wake_word(
        &self,
        stream: &str,
        text: &str,
        is_final: bool,
        now_ms: u64,
    ) -> WakeWordDecision {
        self.wake_word_state
            .lock()
            .handle_asr(stream, text, is_final, now_ms)
    }

    /// f32 PCM サンプル列を 16kHz モノラル 16bit PCM WAV バイト列に変換
    pub fn pcm_to_wav(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>, String> {
        let spec = WavSpec {
            channels: 1,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };

        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = WavWriter::new(&mut cursor, spec)
                .map_err(|e| format!("WavWriter init error: {}", e))?;

            for &sample in samples {
                let clamped = sample.clamp(-1.0, 1.0);
                let sample_i16 = (clamped * 32767.0) as i16;
                writer
                    .write_sample(sample_i16)
                    .map_err(|e| format!("WavWriter write error: {}", e))?;
            }
            writer
                .finalize()
                .map_err(|e| format!("WavWriter finalize error: {}", e))?;
        }

        Ok(cursor.into_inner())
    }

    /// ウェイクワードが含まれているか判定
    pub fn check_wake_word(text: &str, custom_wake_words: &[String]) -> (bool, String) {
        for wake_word in custom_wake_words {
            if let Some(clean_prompt) = remove_wake_word_source(text, wake_word) {
                return (true, clean_prompt);
            }
        }

        // Keep aliases in one list so callers using the legacy matcher and
        // the state machine share the exact same built-in vocabulary.
        for wake_word in DEFAULT_WAKE_WORDS {
            if let Some(clean_prompt) = remove_wake_word_source(text, wake_word) {
                return (true, clean_prompt);
            }
        }

        (false, text.to_string())
    }
}

/// Normalize the characters used for wake-word matching while retaining the
/// byte range of every source character. Whisper may insert spaces between
/// kana, so whitespace is ignored for matching but remains part of the range
/// removed from the original transcription.
fn normalized_wake_word_chars(text: &str) -> (Vec<char>, Vec<(usize, usize)>) {
    let mut normalized = Vec::new();
    let mut source_ranges = Vec::new();
    let mut previous = None;

    let mut source_chars = text.char_indices().peekable();
    while let Some((start, source_char)) = source_chars.next() {
        let end = start + source_char.len_utf8();
        let (source_end, normalized_piece) =
            if let Some(halfwidth_base) = normalize_halfwidth_kana(source_char) {
                let mut source_end = end;
                let mut mark = None;
                if let Some(&(mark_start, mark_char)) = source_chars.peek() {
                    if matches!(mark_char, 'ﾞ' | 'ﾟ') {
                        source_chars.next();
                        source_end = mark_start + mark_char.len_utf8();
                        mark = Some(mark_char);
                    }
                }
                let voiced = apply_halfwidth_diacritic(halfwidth_base, mark);
                (source_end, voiced.to_string())
            } else {
                let source_char = normalize_fullwidth_ascii(source_char);
                // Katakana conversion can produce a small hiragana character (for
                // example ェ -> ぇ); normalize once more so it follows the same
                // small-kana folding rule as a directly written hiragana source.
                let normalized_piece = normalize_kana(&normalize_kana(&source_char.to_string()));
                (end, normalized_piece)
            };

        for normalized_char in normalized_piece.chars() {
            if normalized_char.is_whitespace() {
                continue;
            }

            let normalized_char = if is_wake_long_mark(normalized_char) {
                long_vowel_for(previous)
            } else {
                normalized_char
            };
            normalized.push(normalized_char);
            source_ranges.push((start, source_end));
            previous = Some(normalized_char);
        }
    }

    canonicalize_wake_aliases(normalized, source_ranges)
}

fn normalize_fullwidth_ascii(source_char: char) -> char {
    match source_char {
        '\u{ff01}'..='\u{ff5e}' => {
            char::from_u32(source_char as u32 - 0xfee0).unwrap_or(source_char)
        }
        '\u{3000}' => ' ',
        _ => source_char,
    }
}

/// Convert half-width katakana to hiragana before applying the normal kana
/// folding rules.  The optional dakuten/handakuten is consumed by the caller
/// so a pair such as ｸﾞ maps to one source-aware character (ぐ).
fn normalize_halfwidth_kana(source_char: char) -> Option<char> {
    Some(match source_char {
        'ｦ' => 'を',
        'ｧ' => 'あ',
        'ｨ' => 'い',
        'ｩ' => 'う',
        'ｪ' => 'え',
        'ｫ' => 'お',
        'ｬ' => 'や',
        'ｭ' => 'ゆ',
        'ｮ' => 'よ',
        'ｯ' => 'つ',
        'ｰ' => 'ー',
        'ｱ' => 'あ',
        'ｲ' => 'い',
        'ｳ' => 'う',
        'ｴ' => 'え',
        'ｵ' => 'お',
        'ｶ' => 'か',
        'ｷ' => 'き',
        'ｸ' => 'く',
        'ｹ' => 'け',
        'ｺ' => 'こ',
        'ｻ' => 'さ',
        'ｼ' => 'し',
        'ｽ' => 'す',
        'ｾ' => 'せ',
        'ｿ' => 'そ',
        'ﾀ' => 'た',
        'ﾁ' => 'ち',
        'ﾂ' => 'つ',
        'ﾃ' => 'て',
        'ﾄ' => 'と',
        'ﾅ' => 'な',
        'ﾆ' => 'に',
        'ﾇ' => 'ぬ',
        'ﾈ' => 'ね',
        'ﾉ' => 'の',
        'ﾊ' => 'は',
        'ﾋ' => 'ひ',
        'ﾌ' => 'ふ',
        'ﾍ' => 'へ',
        'ﾎ' => 'ほ',
        'ﾏ' => 'ま',
        'ﾐ' => 'み',
        'ﾑ' => 'む',
        'ﾒ' => 'め',
        'ﾓ' => 'も',
        'ﾔ' => 'や',
        'ﾕ' => 'ゆ',
        'ﾖ' => 'よ',
        'ﾗ' => 'ら',
        'ﾘ' => 'り',
        'ﾙ' => 'る',
        'ﾚ' => 'れ',
        'ﾛ' => 'ろ',
        'ﾜ' => 'わ',
        'ﾝ' => 'ん',
        _ => return None,
    })
}

fn apply_halfwidth_diacritic(base: char, mark: Option<char>) -> char {
    match (base, mark) {
        ('う', Some('ﾞ')) => 'ゔ',
        ('か', Some('ﾞ')) => 'が',
        ('き', Some('ﾞ')) => 'ぎ',
        ('く', Some('ﾞ')) => 'ぐ',
        ('け', Some('ﾞ')) => 'げ',
        ('こ', Some('ﾞ')) => 'ご',
        ('さ', Some('ﾞ')) => 'ざ',
        ('し', Some('ﾞ')) => 'じ',
        ('す', Some('ﾞ')) => 'ず',
        ('せ', Some('ﾞ')) => 'ぜ',
        ('そ', Some('ﾞ')) => 'ぞ',
        ('た', Some('ﾞ')) => 'だ',
        ('ち', Some('ﾞ')) => 'ぢ',
        ('つ', Some('ﾞ')) => 'づ',
        ('て', Some('ﾞ')) => 'で',
        ('と', Some('ﾞ')) => 'ど',
        ('は', Some('ﾞ')) => 'ば',
        ('ひ', Some('ﾞ')) => 'び',
        ('ふ', Some('ﾞ')) => 'ぶ',
        ('へ', Some('ﾞ')) => 'べ',
        ('ほ', Some('ﾞ')) => 'ぼ',
        ('は', Some('ﾟ')) => 'ぱ',
        ('ひ', Some('ﾟ')) => 'ぴ',
        ('ふ', Some('ﾟ')) => 'ぷ',
        ('へ', Some('ﾟ')) => 'ぺ',
        ('ほ', Some('ﾟ')) => 'ぽ',
        _ => base,
    }
}

fn is_wake_long_mark(source_char: char) -> bool {
    matches!(source_char, 'ー' | '〜' | '～' | '-' | '~')
}

/// Expand a Japanese long-vowel mark according to the preceding kana. This
/// makes ねーぐり / ね〜ぐり equivalent to ねえぐり while keeping the rule
/// useful for custom kana wake words as well.
fn long_vowel_for(previous: Option<char>) -> char {
    match previous {
        Some(
            'あ' | 'か' | 'が' | 'さ' | 'ざ' | 'た' | 'だ' | 'な' | 'は' | 'ば' | 'ぱ' | 'ま'
            | 'や' | 'ら' | 'わ' | 'ぁ' | 'ゃ',
        ) => 'あ',
        Some(
            'い' | 'き' | 'ぎ' | 'し' | 'じ' | 'ち' | 'ぢ' | 'に' | 'ひ' | 'び' | 'ぴ' | 'み'
            | 'り' | 'ゐ' | 'ぃ' | 'ゅ',
        ) => 'い',
        Some(
            'う' | 'く' | 'ぐ' | 'す' | 'ず' | 'つ' | 'づ' | 'ぬ' | 'ふ' | 'ぶ' | 'ぷ' | 'む'
            | 'ゆ' | 'る' | 'ゔ' | 'ぅ',
        ) => 'う',
        Some(
            'え' | 'け' | 'げ' | 'せ' | 'ぜ' | 'て' | 'で' | 'ね' | 'へ' | 'べ' | 'ぺ' | 'め'
            | 'れ' | 'ゑ' | 'ぇ',
        ) => 'え',
        Some(
            'お' | 'こ' | 'ご' | 'そ' | 'ぞ' | 'と' | 'ど' | 'の' | 'ほ' | 'ぼ' | 'ぽ' | 'も'
            | 'よ' | 'ろ' | 'を' | 'ぉ',
        ) => 'お',
        _ => 'ー',
    }
}

/// Collapse the known Japanese/Latin aliases to one matching key. The source
/// range is carried over the whole alias so cleanup still removes exactly the
/// characters Whisper returned, including any spaces between kana.
fn canonicalize_wake_aliases(
    normalized: Vec<char>,
    source_ranges: Vec<(usize, usize)>,
) -> (Vec<char>, Vec<(usize, usize)>) {
    let mut canonical = Vec::with_capacity(normalized.len());
    let mut canonical_ranges = Vec::with_capacity(source_ranges.len());
    let mut index = 0;

    while index < normalized.len() {
        let alias_len = if normalized[index..].starts_with(&['ね', 'え', 'ぐ', 'り']) {
            Some(4)
        } else if normalized[index..].starts_with(&['n', 'e', 'g', 'u', 'r', 'i']) {
            Some(6)
        } else {
            None
        };

        if let Some(alias_len) = alias_len {
            let range = (
                source_ranges[index].0,
                source_ranges[index + alias_len - 1].1,
            );
            canonical.extend(['ね', 'ぐ', 'り']);
            canonical_ranges.extend([range; 3]);
            index += alias_len;
        } else {
            canonical.push(normalized[index]);
            canonical_ranges.push(source_ranges[index]);
            index += 1;
        }
    }

    (canonical, canonical_ranges)
}

fn normalize_wake_word_key(text: &str) -> String {
    normalized_wake_word_chars(text).0.into_iter().collect()
}

/// Return the source byte range corresponding to a normalized wake word.
/// Matching is kana/case normalized and whitespace-insensitive, while source
/// offsets make cleanup work for the exact phrase Whisper returned.
fn wake_word_source_range(text: &str, wake_word: &str) -> Option<(usize, usize)> {
    let (normalized_text, source_ranges) = normalized_wake_word_chars(text);
    let (normalized_wake_word, _) = normalized_wake_word_chars(wake_word);

    if normalized_wake_word.is_empty() || normalized_wake_word.len() > normalized_text.len() {
        return None;
    }

    normalized_text
        .windows(normalized_wake_word.len())
        .position(|window| window == normalized_wake_word.as_slice())
        .map(|start| {
            let end = start + normalized_wake_word.len() - 1;
            (source_ranges[start].0, source_ranges[end].1)
        })
}

/// Remove the source phrase that matched a wake word. Using the matched byte
/// range (instead of `str::replace`) keeps cleanup consistent when the
/// transcription uses a different kana form or inserts spaces.
fn remove_wake_word_source(text: &str, wake_word: &str) -> Option<String> {
    let (start, end) = wake_word_source_range(text, wake_word)?;
    let mut clean_prompt = String::with_capacity(text.len() - (end - start));
    clean_prompt.push_str(&text[..start]);
    clean_prompt.push_str(&text[end..]);
    Some(clean_prompt.trim().to_string())
}

/// Built-in wake words shown in the UI. This constant is the single source of
/// truth for the default vocabulary: the ASR state machine and the Twitch
/// comment admission path must always agree on it.
pub const DEFAULT_WAKE_WORDS: [&str; 11] = [
    "ねえぐり",
    "ねぐり",
    "ネグリ",
    "ねーぐり",
    "ねぇぐり",
    "ね〜ぐり",
    "ね～ぐり",
    "ね~ぐり",
    "neguri",
    "アシスタント",
    "ヘイぐり",
];

/// Match `text` against the caller-resolved wake word list only (no implicit
/// defaults are appended) and return the source text with the first matched
/// phrase removed. Twitch comment admission uses this so a custom list is
/// authoritative and fixed defaults never fire behind the user's back.
pub fn match_wake_word_in_source(text: &str, wake_words: &[String]) -> Option<String> {
    for wake_word in wake_words {
        if let Some(clean_prompt) = remove_wake_word_source(text, wake_word) {
            return Some(clean_prompt);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_wake_word_removes_a_spaced_kana_source_phrase() {
        let custom = vec!["ねえぐり".to_string()];

        let result = AsrEngine::check_wake_word("ネ エ グ リ 今日はどう?", &custom);

        assert_eq!(result, (true, "今日はどう?".to_string()));
    }

    #[test]
    fn default_wake_word_matches_kana_and_space_variants() {
        let result = AsrEngine::check_wake_word("ネグ リ 明日の天気は?", &[]);

        assert_eq!(result, (true, "明日の天気は?".to_string()));
    }

    #[test]
    fn wake_word_only_returns_an_empty_prompt() {
        let custom = vec!["ねえぐり".to_string()];

        let result = AsrEngine::check_wake_word("ねえ ぐり", &custom);

        assert_eq!(result, (true, String::new()));
    }

    #[test]
    fn one_breath_wake_word_prompt_is_left_after_source_phrase_removal() {
        let custom = vec!["ねえぐり".to_string()];

        let (matched, clean_prompt) =
            AsrEngine::check_wake_word("ネェグリ ゲームを起動して", &custom);

        assert!(matched);
        assert_eq!(clean_prompt, "ゲームを起動して");
        assert!(clean_prompt.chars().count() >= 2);
    }

    #[test]
    fn partial_short_wake_word_arms_once_before_final() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(7);

        let empty = detector.handle_asr("mic", "   ", false, 0);
        assert_eq!(empty.action, WakeWordAction::Ignored);
        assert!(!empty.wake_word_checked);
        assert!(!empty.wake_word_detected);

        let first = detector.handle_asr("mic", "ねえぐり", false, 1);
        assert_eq!(first.session_generation, 7);
        assert!(first.wake_word_detected);
        assert!(first.should_acknowledge);
        assert!(detector.is_armed());

        let repeated = detector.handle_asr("mic", "ねえぐり", false, 100);
        assert!(repeated.wake_word_detected);
        assert!(!repeated.should_acknowledge);
        assert!(repeated.duplicate_suppressed);
        assert!(detector.is_armed());
    }

    #[test]
    fn final_without_partial_still_detects_wake_and_prompt() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(8);

        let result = detector.handle_asr("mic", "ねえぐり 明日の天気は?", true, 0);
        assert_eq!(result.action, WakeWordAction::PromptDetected);
        assert!(result.wake_word_checked);
        assert!(result.wake_word_detected);
        assert!(result.is_prompt);
        assert!(result.should_acknowledge);
        assert_eq!(result.clean_prompt, "明日の天気は?");

        let duplicate = detector.handle_asr("mic", "ねえぐり 明日の天気は?", true, 100);
        assert_eq!(duplicate.action, WakeWordAction::DuplicateSuppressed);
        assert!(duplicate.duplicate_suppressed);
        assert!(!duplicate.is_prompt);
    }

    #[test]
    fn partial_and_final_one_breath_prompt_produce_one_final_action() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(9);

        let partial_wake = detector.handle_asr("mic", "ねえぐり", false, 0);
        assert_eq!(partial_wake.action, WakeWordAction::PartialWakeDetected);
        assert!(partial_wake.should_acknowledge);

        let partial_prompt = detector.handle_asr("mic", "ねえぐり ゲームを起動して", false, 100);
        assert_eq!(partial_prompt.action, WakeWordAction::PartialWakeDetected);
        assert!(!partial_prompt.should_acknowledge);
        assert!(partial_prompt.duplicate_suppressed);

        let final_prompt = detector.handle_asr("mic", "ねえぐり ゲームを起動して", true, 800);
        assert_eq!(final_prompt.action, WakeWordAction::PromptDetected);
        assert!(!final_prompt.should_acknowledge);
        assert_eq!(final_prompt.clean_prompt, "ゲームを起動して");

        let duplicate_final = detector.handle_asr("mic", "ねえぐり ゲームを起動して", true, 900);
        assert_eq!(duplicate_final.action, WakeWordAction::DuplicateSuppressed);
        assert!(duplicate_final.duplicate_suppressed);
    }

    #[test]
    fn partial_wake_with_trailing_prompt_is_only_a_candidate_until_final() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(90);

        let partial = detector.handle_asr("mic", "ねえぐり ゲームを起動して", false, 0);
        assert_eq!(partial.action, WakeWordAction::PartialWakeDetected);
        assert!(partial.wake_word_detected);
        assert!(!partial.is_prompt);
        assert!(!partial.should_acknowledge);
        assert!(detector.is_armed());

        let final_result = detector.handle_asr("mic", "ねえぐり ゲームを起動して", true, 700);
        assert_eq!(final_result.action, WakeWordAction::PromptDetected);
        assert!(final_result.is_prompt);
        assert!(final_result.should_acknowledge);
        assert_eq!(final_result.clean_prompt, "ゲームを起動して");
    }

    #[test]
    fn wake_only_commits_prompt_collection_and_next_final_is_prompt() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(10);

        let partial = detector.handle_asr("mic", "ねえぐり", false, 0);
        assert!(partial.should_acknowledge);
        assert!(detector.is_armed());
        assert!(detector.is_collecting_prompt());

        let wake_only = detector.handle_asr("mic", "ねえぐり", true, 700);
        assert_eq!(wake_only.action, WakeWordAction::FinalWakeOnly);
        assert!(!wake_only.should_acknowledge);
        assert!(detector.is_collecting_prompt());

        let prompt = detector.handle_asr("mic", "続きの指示", true, 1_000);
        assert_eq!(prompt.action, WakeWordAction::PromptReceived);
        assert!(prompt.is_prompt);
        assert_eq!(prompt.clean_prompt, "続きの指示");
        assert!(prompt.should_acknowledge);
        assert!(!detector.is_collecting_prompt());
    }

    #[test]
    fn prompt_received_acknowledgement_is_one_shot_after_two_stage_wake() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(12);

        let _ = detector.handle_asr("mic", "ねえぐり", false, 0);
        let wake_only = detector.handle_asr("mic", "ねえぐり", true, 700);
        assert_eq!(wake_only.action, WakeWordAction::FinalWakeOnly);

        let first_prompt = detector.handle_asr("mic", "最初の指示", true, 1_000);
        assert_eq!(first_prompt.action, WakeWordAction::PromptReceived);
        assert!(first_prompt.should_acknowledge);

        let duplicate_prompt = detector.handle_asr("mic", "最初の指示", true, 1_100);
        assert_eq!(duplicate_prompt.action, WakeWordAction::DuplicateSuppressed);
        assert!(!duplicate_prompt.should_acknowledge);
    }

    #[test]
    fn silence_stop_and_generation_change_release_provisional_state() {
        let mut detector = WakeWordStateMachine::new();
        detector.begin_session(11);
        let _ = detector.handle_asr("mic", "ねえぐり", false, 0);
        detector.reset_on_silence();
        assert!(!detector.is_armed());
        assert_eq!(detector.phase(), WakeWordPhase::Idle);

        let still_cooling = detector.handle_asr("mic", "ねえぐり", false, 100);
        assert_eq!(still_cooling.action, WakeWordAction::DuplicateSuppressed);
        let rearmed = detector.handle_asr("mic", "ねえぐり", false, 1_800);
        assert_eq!(rearmed.action, WakeWordAction::PartialWakeDetected);
        assert!(rearmed.should_acknowledge);

        detector.reset_on_stop();
        assert_eq!(detector.phase(), WakeWordPhase::Idle);
        assert!(!detector.in_cooldown(1_800));

        let _ = detector.handle_asr("mic", "ねえぐり", false, 2_000);
        assert!(detector.is_armed());
        assert!(detector.on_generation_changed(12));
        assert_eq!(detector.phase(), WakeWordPhase::Idle);
        assert!(!detector.is_collecting_prompt());
        assert!(!detector.in_cooldown(2_001));
    }

    #[test]
    fn discord_wake_word_is_ignored_without_mutating_mic_state() {
        let mut detector = WakeWordStateMachine::new();

        let discord = detector.handle_asr("discord", "ねえぐり", false, 0);
        assert_eq!(discord.action, WakeWordAction::Ignored);
        assert!(!discord.wake_word_checked);
        assert!(!discord.wake_word_detected);
        assert!(!detector.is_armed());

        let mic = detector.handle_asr("mic", "ねえぐり", false, 0);
        assert_eq!(mic.action, WakeWordAction::PartialWakeDetected);
        assert!(mic.should_acknowledge);
    }

    #[test]
    fn default_and_custom_wake_words_share_kana_long_space_width_and_latin_rules() {
        let variants = [
            "ねえぐり",
            "ねぐり",
            "ネグリ",
            "ねーぐり",
            "ねぇぐり",
            "ね〜ぐり",
            "neguri",
            "ＮＥＧＵＲＩ",
            "ﾈｸﾞﾘ",
            "ﾈｰｸﾞﾘ",
        ];
        let custom = vec![" ねえぐり ".to_string()];

        for variant in variants {
            let source = format!("  {variant}  ゲームを起動して");
            let result = AsrEngine::check_wake_word(&source, &custom);
            assert_eq!(result, (true, "ゲームを起動して".to_string()), "{variant}");
        }

        let custom_latin = vec!["ＮＥＧＵＲＩ".to_string()];
        let result = AsrEngine::check_wake_word("ネ エ グ リ 今日は?", &custom_latin);
        assert_eq!(result, (true, "今日は?".to_string()));
    }

    #[test]
    fn platform_asr_engine_wrapper_exposes_state_machine_for_session_callbacks() {
        let engine = AsrEngine::new();
        engine.configure_wake_word(WakeWordConfig::new(vec!["ねえぐり".to_string()]));
        engine.begin_wake_word_session(42);

        let partial = engine.handle_wake_word("mic", "ねえぐり", false, 0);
        assert!(partial.wake_word_detected);
        assert!(partial.should_acknowledge);

        let final_result = engine.handle_wake_word("mic", "ねえぐり 起動", true, 700);
        assert_eq!(final_result.action, WakeWordAction::PromptDetected);
        assert_eq!(final_result.clean_prompt, "起動");
    }


    #[test]
    fn empty_wake_word_policy_is_explicitly_selectable() {
        let config = WakeWordConfig::default()
            .with_mode(WakeWordMode::AllFinalSpeech)
            .with_cooldown_ms(0);
        let mut detector = WakeWordStateMachine::with_config(config);

        let partial = detector.handle_asr("mic", "通常の暫定文", false, 0);
        assert_eq!(partial.action, WakeWordAction::Ignored);
        assert!(!partial.wake_word_checked);

        let final_result = detector.handle_asr("mic", "通常の確定文", true, 1);
        assert_eq!(final_result.action, WakeWordAction::PromptReceived);
        assert!(final_result.is_prompt);

        detector.set_config(WakeWordConfig::default().with_mode(WakeWordMode::Disabled));
        let disabled = detector.handle_asr("mic", "ねえぐり 起動", true, 2);
        assert_eq!(disabled.action, WakeWordAction::Ignored);
        assert!(!disabled.wake_word_checked);
    }
}
