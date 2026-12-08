use crate::logger::LogManager;
use ort::session::Session;
use ort::value::Value;
use parking_lot::Mutex;
use rustfft::{num_complex::Complex, FftPlanner};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Instant;
use tokenizers::Tokenizer;

const MODEL_DIR_NAME: &str = "cohere-transcribe-2.0-nano-onnx";
const HF_BASE_URL: &str = "https://huggingface.co/melser/cohere-transcribe-2.0-nano-onnx/resolve/main";

const SILERO_VAD_DIR_NAME: &str = "silero-vad";
const SILERO_VAD_REL_PATH: &str = "onnx/model.onnx";
const SILERO_VAD_URL: &str = "https://huggingface.co/onnx-community/silero-vad/resolve/main/onnx/model.onnx";
const SILERO_CHUNK_SAMPLES: usize = 512;
const SILERO_CONTEXT_SAMPLES: usize = 64;
const DEFAULT_VAD_THRESHOLD: f32 = 0.50;

const REQUIRED_FILES: &[&str] = &[
    "manifest.json",
    "model_io.json",
    "frontend.f32",
    "tokenizer.json",
    "encoder/model.onnx",
    "encoder/model.onnx.data",
    "cache_init/model.onnx",
    "cache_init/model.onnx.data",
    "decoder/model.onnx",
    "decoder/model.onnx.data",
];

// VAD parameters (16 kHz mono PCM)
const SAMPLE_RATE: usize = 16_000;
const PREROLL_SAMPLES: usize = 4_800; // 300ms
const MIN_SPEECH_SAMPLES: usize = 4_800; // 300ms
const SILENCE_FINALIZE_SAMPLES: usize = 9_600; // 600ms
const MAX_UTTERANCE_SAMPLES: usize = 448_000; // 28s
const VAD_RMS_THRESHOLD: f32 = 0.012;

type AsrCallback = Arc<dyn Fn(String, String, bool, Option<f64>) + Send + Sync>;

static ORT_ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();

pub(crate) fn shared_ort_env() -> Result<&'static ort::environment::Environment, String> {
    let res = ORT_ENV.get_or_init(|| {
        ort::init()
            .with_name("gameassistant_ort")
            .build()
            .map_err(|e| format!("Failed to initialize ONNX Runtime environment: {e}"))
    });
    res.as_ref().map_err(|e| e.clone())
}

fn get_ort_env() -> Result<&'static ort::environment::Environment, String> {
    shared_ort_env()
}

fn cache_key(name: &str) -> &str {
    name.strip_prefix("input.")
        .or_else(|| name.strip_prefix("output."))
        .unwrap_or(name)
}

fn model_dir(root_dir: &Path) -> PathBuf {
    root_dir.join("models").join(MODEL_DIR_NAME)
}

pub fn ensure_model_files(root_dir: &Path, log_mgr: &LogManager) -> Result<PathBuf, String> {
    let dir = model_dir(root_dir);
    let mut missing: Vec<&str> = Vec::new();
    for rel in REQUIRED_FILES {
        let p = dir.join(rel);
        let ok = fs::metadata(&p).map(|m| m.is_file() && m.len() > 0).unwrap_or(false);
        if !ok {
            missing.push(rel);
        }
    }
    if missing.is_empty() {
        return Ok(dir);
    }

    log_mgr.info(
        "ASR",
        &format!(
            "Cohere Transcribe 2.0 Nano ONNX: downloading {} missing file(s)...",
            missing.len()
        ),
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Tokio runtime build failed: {e}"))?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("HTTP client build failed: {e}"))?;

    for rel in missing {
        let target = dir.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        let part = target.with_extension("part");
        let url = format!("{HF_BASE_URL}/{rel}");
        log_mgr.info("ASR", &format!("Downloading Cohere ONNX asset: {rel}"));
        rt.block_on(async {
            let mut resp = client
                .get(&url)
                .send()
                .await
                .map_err(|e| format!("Download failed for {rel}: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Download HTTP {} for {rel}", resp.status()));
            }
            let mut out = fs::File::create(&part).map_err(|e| format!("Create {rel}.part: {e}"))?;
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| format!("Download chunk failed for {rel}: {e}"))?
            {
                use std::io::Write;
                out.write_all(&chunk)
                    .map_err(|e| format!("Write {rel}.part: {e}"))?;
            }
            Ok::<(), String>(())
        })?;
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&part, &target).map_err(|e| format!("Rename {rel}: {e}"))?;
    }
    log_mgr.info("ASR", "Cohere Transcribe 2.0 Nano ONNX model files ready.");
    Ok(dir)
}

pub(crate) fn extract_features(
    samples: &[f32],
    window: &[f32],
    mel_matrix: &[f32],
) -> Result<(Vec<f32>, Vec<bool>, usize), String> {
    if window.len() != 400 || mel_matrix.len() != 128 * 257 {
        return Err("invalid frontend.f32 dimensions".to_string());
    }
    let n = samples.len();
    if n < 160 {
        return Err("audio too short".to_string());
    }

    let mut pre = vec![0.0f32; n];
    pre[0] = samples[0];
    for t in 1..n {
        pre[t] = samples[t] - 0.97 * samples[t - 1];
    }

    let valid_frames = n / 160;
    let total_frames = valid_frames + 1;

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(512);
    let mut fft_buf = vec![Complex::new(0.0f32, 0.0f32); 512];
    let mut power = [0.0f32; 257];
    let eps = 2.0f32.powi(-24);

    let mut feats = vec![0.0f32; total_frames * 128];

    for f in 0..valid_frames {
        let center = (f * 160) as isize;
        for v in fft_buf.iter_mut() {
            *v = Complex::new(0.0, 0.0);
        }
        for i in 0..400usize {
            let idx = center - 200 + i as isize;
            let sample = if idx >= 0 && (idx as usize) < n {
                pre[idx as usize]
            } else {
                0.0
            };
            fft_buf[56 + i] = Complex::new(sample * window[i], 0.0);
        }
        fft.process(&mut fft_buf);
        for k in 0..257 {
            power[k] = fft_buf[k].re * fft_buf[k].re + fft_buf[k].im * fft_buf[k].im;
        }
        let row_offset = f * 128;
        for m in 0..128 {
            let mel_row = &mel_matrix[m * 257..(m + 1) * 257];
            let mut sum = 0.0f32;
            for k in 0..257 {
                sum += mel_row[k] * power[k];
            }
            feats[row_offset + m] = (sum + eps).ln();
        }
    }

    let denom_std = if valid_frames > 1 {
        (valid_frames - 1) as f32
    } else {
        1.0
    };
    for m in 0..128 {
        let mut mean = 0.0f32;
        for f in 0..valid_frames {
            mean += feats[f * 128 + m];
        }
        mean /= valid_frames as f32;
        let mut var = 0.0f32;
        for f in 0..valid_frames {
            let d = feats[f * 128 + m] - mean;
            var += d * d;
        }
        let std = (var / denom_std).sqrt() + 1e-5;
        for f in 0..valid_frames {
            feats[f * 128 + m] = (feats[f * 128 + m] - mean) / std;
        }
        feats[valid_frames * 128 + m] = 0.0;
    }

    let mut mask = vec![true; total_frames];
    mask[valid_frames] = false;

    Ok((feats, mask, total_frames))
}

struct CohereModel {
    encoder: Session,
    cache_init: Session,
    decoder: Session,
    tokenizer: Tokenizer,
    window: Vec<f32>,
    mel_matrix: Vec<f32>,
    prompt: Vec<i64>,
    eos_token_id: i64,
    max_length: usize,
    self_in_names: Vec<String>,
    cross_in_names: Vec<String>,
}

impl CohereModel {
    fn load(model_dir: &Path) -> Result<Self, String> {
        let ort_env = get_ort_env()?;
        let build_session = |rel: &str| -> Result<Session, String> {
            let builder = Session::builder(ort_env).map_err(|e| format!("ORT builder {rel}: {e}"))?;
            let mut builder = builder
                .with_intra_threads(8)
                .map_err(|e| format!("ORT threads {rel}: {e}"))?;
            builder
                .commit_from_file(model_dir.join(rel))
                .map_err(|e| format!("ORT load {rel}: {e}"))
        };

        let encoder = build_session("encoder/model.onnx")?;
        let cache_init = build_session("cache_init/model.onnx")?;
        let decoder = build_session("decoder/model.onnx")?;
        let tokenizer = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|e| format!("tokenizer load: {e}"))?;

        let manifest_str = fs::read_to_string(model_dir.join("manifest.json"))
            .map_err(|e| format!("manifest read: {e}"))?;
        let manifest: serde_json::Value =
            serde_json::from_str(&manifest_str).map_err(|e| format!("manifest parse: {e}"))?;
        let eos_token_id = manifest["eos_token_id"].as_i64().unwrap_or(3);
        let max_length = manifest["max_length"].as_u64().unwrap_or(512) as usize;
        let prompt: Vec<i64> = manifest["prompts"]["ja"]["clean"]
            .as_array()
            .ok_or_else(|| "missing ja.clean prompt in manifest.json".to_string())?
            .iter()
            .filter_map(|v| v.as_i64())
            .collect();

        let bytes = fs::read(model_dir.join("frontend.f32"))
            .map_err(|e| format!("frontend.f32 read: {e}"))?;
        if bytes.len() != (400 + 128 * 257) * 4 {
            return Err(format!("unexpected frontend.f32 size: {}", bytes.len()));
        }
        let mut floats = Vec::with_capacity(400 + 128 * 257);
        for chunk in bytes.chunks_exact(4) {
            floats.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        let window = floats[0..400].to_vec();
        let mel_matrix = floats[400..].to_vec();

        let dec_input_names: Vec<String> = decoder
            .inputs()
            .iter()
            .map(|i| i.name().to_string())
            .collect();
        let self_in_names: Vec<String> = dec_input_names
            .iter()
            .filter(|n| n.starts_with("input.cache.self_attention_cache."))
            .cloned()
            .collect();
        let cross_in_names: Vec<String> = dec_input_names
            .iter()
            .filter(|n| n.starts_with("input.cache.cross_attention_cache."))
            .cloned()
            .collect();

        Ok(Self {
            encoder,
            cache_init,
            decoder,
            tokenizer,
            window,
            mel_matrix,
            prompt,
            eos_token_id,
            max_length,
            self_in_names,
            cross_in_names,
        })
    }

    fn transcribe_pcm(&mut self, samples: &[f32]) -> Result<String, String> {
        let (feats, mask, total_frames) =
            extract_features(samples, &self.window, &self.mel_matrix)?;

        let feat_val = Value::from_array(([1usize, total_frames, 128usize], feats))
            .map_err(|e| format!("feat tensor: {e}"))?;
        let mask_val = Value::from_array(([1usize, total_frames], mask))
            .map_err(|e| format!("mask tensor: {e}"))?;
        let enc_outputs = self
            .encoder
            .run(ort::inputs![
                "input_features" => feat_val,
                "input.attention_mask" => mask_val
            ])
            .map_err(|e| format!("encoder run: {e}"))?;

        let (hidden_shape, hidden_data) = enc_outputs["last_hidden_state"]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("extract hidden: {e}"))?;
        let hidden_dims: Vec<usize> = hidden_shape.iter().map(|&d| d as usize).collect();
        let hidden_vec = hidden_data.to_vec();

        let (outmask_shape, outmask_data) = enc_outputs["output.attention_mask"]
            .try_extract_tensor::<i32>()
            .map_err(|e| format!("extract outmask: {e}"))?;
        let outmask_dims: Vec<usize> = outmask_shape.iter().map(|&d| d as usize).collect();
        let outmask_vec = outmask_data.to_vec();
        drop(enc_outputs);

        let hidden_val = Value::from_array((hidden_dims, hidden_vec))
            .map_err(|e| format!("hidden tensor: {e}"))?;
        let outmask_val_ci = Value::from_array((outmask_dims.clone(), outmask_vec.clone()))
            .map_err(|e| format!("outmask tensor: {e}"))?;
        let ci_outputs = self
            .cache_init
            .run(ort::inputs![
                "encoder_outputs.last_hidden_state" => hidden_val,
                "encoder_outputs.attention_mask" => outmask_val_ci
            ])
            .map_err(|e| format!("cache_init run: {e}"))?;

        let mut cross_map: HashMap<String, (Vec<usize>, Vec<f32>)> = HashMap::new();
        for (name, val) in ci_outputs.iter() {
            let (s, d) = val
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("extract cross: {e}"))?;
            cross_map.insert(
                name.to_string(),
                (s.iter().map(|&x| x as usize).collect(), d.to_vec()),
            );
        }
        drop(ci_outputs);

        let mut self_map: HashMap<String, (Vec<usize>, Vec<f32>)> = HashMap::new();
        for name in &self.self_in_names {
            self_map.insert(
                cache_key(name).to_string(),
                (vec![1, 8, 0, 128], Vec::new()),
            );
        }

        let mut generated: Vec<u32> = Vec::new();
        let mut next_token: Option<i64> = None;

        for step in 0..self.max_length {
            let token = if step < self.prompt.len() {
                self.prompt[step]
            } else {
                next_token.unwrap_or(self.eos_token_id)
            };

            let mut inputs_vec: Vec<(String, Value)> =
                Vec::with_capacity(2 + self.self_in_names.len() + self.cross_in_names.len());
            inputs_vec.push((
                "decoder_input_ids".to_string(),
                Value::from_array(([1usize, 1usize], vec![token]))
                    .map_err(|e| format!("token tensor: {e}"))?
                    .into(),
            ));
            inputs_vec.push((
                "encoder_outputs.attention_mask".to_string(),
                Value::from_array((outmask_dims.clone(), outmask_vec.clone()))
                    .map_err(|e| format!("dec mask tensor: {e}"))?
                    .into(),
            ));
            for name in &self.self_in_names {
                let key = cache_key(name);
                let (shape, data) = &self_map[key];
                inputs_vec.push((
                    name.clone(),
                    Value::from_array((shape.clone(), data.clone()))
                        .map_err(|e| format!("self cache tensor: {e}"))?
                        .into(),
                ));
            }
            for name in &self.cross_in_names {
                let key = cache_key(name);
                let (shape, data) = &cross_map[key];
                inputs_vec.push((
                    name.clone(),
                    Value::from_array((shape.clone(), data.clone()))
                        .map_err(|e| format!("cross cache tensor: {e}"))?
                        .into(),
                ));
            }

            let dec_outputs = self
                .decoder
                .run(inputs_vec)
                .map_err(|e| format!("decoder run: {e}"))?;
            let (_logits_shape, logits_data) = dec_outputs["logits"]
                .try_extract_tensor::<f32>()
                .map_err(|e| format!("extract logits: {e}"))?;
            let mut best_id = 0usize;
            let mut best_val = f32::NEG_INFINITY;
            for (idx, &v) in logits_data.iter().enumerate() {
                if v > best_val {
                    best_val = v;
                    best_id = idx;
                }
            }
            for (name, val) in dec_outputs.iter() {
                if name.starts_with("output.cache.self_attention_cache.") {
                    let (s, d) = val
                        .try_extract_tensor::<f32>()
                        .map_err(|e| format!("extract self cache: {e}"))?;
                    self_map.insert(
                        cache_key(name).to_string(),
                        (s.iter().map(|&x| x as usize).collect(), d.to_vec()),
                    );
                }
            }
            next_token = Some(best_id as i64);
            if step + 1 >= self.prompt.len() {
                if best_id as i64 == self.eos_token_id {
                    break;
                }
                generated.push(best_id as u32);
            }
        }

        self.tokenizer
            .decode(&generated, true)
            .map_err(|e| format!("decode: {e}"))
    }
}

pub fn ensure_silero_vad_file(root_dir: &Path, log_mgr: &LogManager) -> Result<PathBuf, String> {
    let path = root_dir
        .join("models")
        .join(SILERO_VAD_DIR_NAME)
        .join(SILERO_VAD_REL_PATH);
    let ok = fs::metadata(&path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false);
    if ok {
        return Ok(path);
    }

    log_mgr.info("ASR", "Silero VAD ONNX: downloading onnx/model.onnx...");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("silero mkdir failed: {e}"))?;
    }
    let part = path.with_extension("part");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Tokio runtime build failed: {e}"))?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| format!("HTTP client build failed: {e}"))?;

    rt.block_on(async {
        let mut resp = client
            .get(SILERO_VAD_URL)
            .send()
            .await
            .map_err(|e| format!("Silero VAD download failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Silero VAD download HTTP {}", resp.status()));
        }
        let mut out = fs::File::create(&part).map_err(|e| format!("Create silero .part: {e}"))?;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("Silero VAD chunk failed: {e}"))?
        {
            use std::io::Write;
            out.write_all(&chunk)
                .map_err(|e| format!("Write silero .part: {e}"))?;
        }
        Ok::<(), String>(())
    })?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&part, &path).map_err(|e| format!("Rename silero model: {e}"))?;
    log_mgr.info("ASR", "Silero VAD ONNX model ready.");
    Ok(path)
}

enum SileroVersion {
    V5 {
        state: Vec<f32>,   // [2, 1, 128]
        context: Vec<f32>, // [64]
    },
    V4 {
        h: Vec<f32>, // [2, 1, 64]
        c: Vec<f32>, // [2, 1, 64]
    },
}

pub(crate) struct SileroVad {
    session: Session,
    version: SileroVersion,
}

impl SileroVad {
    pub(crate) fn load(model_path: &Path) -> Result<Self, String> {
        let env = shared_ort_env()?;
        let builder = Session::builder(env).map_err(|e| format!("Silero ORT builder: {e}"))?;
        let mut builder = builder
            .with_intra_threads(1)
            .map_err(|e| format!("Silero ORT threads: {e}"))?;
        let session = builder
            .commit_from_file(model_path)
            .map_err(|e| format!("Silero ORT load: {e}"))?;

        let input_names: Vec<String> = session
            .inputs()
            .iter()
            .map(|i| i.name().to_string())
            .collect();
        let is_v5 = input_names.iter().any(|n| n == "state");
        let version = if is_v5 {
            SileroVersion::V5 {
                state: vec![0.0f32; 2 * 1 * 128],
                context: vec![0.0f32; SILERO_CONTEXT_SAMPLES],
            }
        } else {
            SileroVersion::V4 {
                h: vec![0.0f32; 2 * 1 * 64],
                c: vec![0.0f32; 2 * 1 * 64],
            }
        };
        Ok(Self { session, version })
    }

    pub(crate) fn reset_states(&mut self) {
        match &mut self.version {
            SileroVersion::V5 { state, context } => {
                state.fill(0.0);
                context.fill(0.0);
            }
            SileroVersion::V4 { h, c } => {
                h.fill(0.0);
                c.fill(0.0);
            }
        }
    }

    pub(crate) fn process_chunk(&mut self, chunk_512: &[f32]) -> Result<f32, String> {
        if chunk_512.len() != SILERO_CHUNK_SAMPLES {
            return Err(format!(
                "Silero VAD expects {SILERO_CHUNK_SAMPLES} samples, got {}",
                chunk_512.len()
            ));
        }

        match &mut self.version {
            SileroVersion::V5 { state, context } => {
                let mut input_buf = Vec::with_capacity(SILERO_CONTEXT_SAMPLES + SILERO_CHUNK_SAMPLES);
                input_buf.extend_from_slice(context);
                input_buf.extend_from_slice(chunk_512);
                let in_len = input_buf.len();

                let input_val = Value::from_array(([1usize, in_len], input_buf))
                    .map_err(|e| format!("silero input tensor: {e}"))?;
                let state_val = Value::from_array(([2usize, 1usize, 128usize], state.clone()))
                    .map_err(|e| format!("silero state tensor: {e}"))?;
                let sr_val = Value::from_array(([1usize], vec![SAMPLE_RATE as i64]))
                    .map_err(|e| format!("silero sr tensor: {e}"))?;

                let outputs = self
                    .session
                    .run(ort::inputs![
                        "input" => input_val,
                        "state" => state_val,
                        "sr" => sr_val
                    ])
                    .map_err(|e| format!("silero run: {e}"))?;

                let (_, out_data) = outputs["output"]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("silero extract output: {e}"))?;
                let prob = out_data.first().copied().unwrap_or(0.0);

                let state_out_name = if outputs.contains_key("stateN") {
                    "stateN"
                } else {
                    "state"
                };
                let (_, new_state) = outputs[state_out_name]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("silero extract stateN: {e}"))?;
                if new_state.len() == state.len() {
                    state.copy_from_slice(new_state);
                }
                context.copy_from_slice(&chunk_512[SILERO_CHUNK_SAMPLES - SILERO_CONTEXT_SAMPLES..]);
                Ok(prob)
            }
            SileroVersion::V4 { h, c } => {
                let input_val = Value::from_array(([1usize, SILERO_CHUNK_SAMPLES], chunk_512.to_vec()))
                    .map_err(|e| format!("silero v4 input tensor: {e}"))?;
                let sr_val = Value::from_array(([1usize], vec![SAMPLE_RATE as i64]))
                    .map_err(|e| format!("silero v4 sr tensor: {e}"))?;
                let h_val = Value::from_array(([2usize, 1usize, 64usize], h.clone()))
                    .map_err(|e| format!("silero v4 h tensor: {e}"))?;
                let c_val = Value::from_array(([2usize, 1usize, 64usize], c.clone()))
                    .map_err(|e| format!("silero v4 c tensor: {e}"))?;

                let outputs = self
                    .session
                    .run(ort::inputs![
                        "input" => input_val,
                        "sr" => sr_val,
                        "h" => h_val,
                        "c" => c_val
                    ])
                    .map_err(|e| format!("silero v4 run: {e}"))?;

                let (_, out_data) = outputs["output"]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("silero v4 extract output: {e}"))?;
                let prob = out_data.first().copied().unwrap_or(0.0);

                let (_, new_h) = outputs["hn"]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("silero v4 extract hn: {e}"))?;
                let (_, new_c) = outputs["cn"]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| format!("silero v4 extract cn: {e}"))?;
                if new_h.len() == h.len() {
                    h.copy_from_slice(new_h);
                }
                if new_c.len() == c.len() {
                    c.copy_from_slice(new_c);
                }
                Ok(prob)
            }
        }
    }
}

pub(crate) struct StreamVadState {
    preroll: VecDeque<f32>,
    pending: Vec<f32>,
    utterance: Vec<f32>,
    in_speech: bool,
    silence_samples: usize,
    silero: Option<SileroVad>,
    silero_warned: bool,
}

impl StreamVadState {
    pub(crate) fn new() -> Self {
        Self::with_silero(None)
    }

    pub(crate) fn with_silero(silero: Option<SileroVad>) -> Self {
        Self {
            preroll: VecDeque::with_capacity(PREROLL_SAMPLES + 1024),
            pending: Vec::with_capacity(SILERO_CHUNK_SAMPLES * 2),
            utterance: Vec::new(),
            in_speech: false,
            silence_samples: 0,
            silero,
            silero_warned: false,
        }
    }

    fn rms_is_voice(chunk: &[f32]) -> bool {
        let mut sum_sq = 0.0f32;
        for &s in chunk {
            sum_sq += s * s;
        }
        let rms = (sum_sq / chunk.len().max(1) as f32).sqrt();
        rms >= VAD_RMS_THRESHOLD
    }

    fn chunk_is_voice(&mut self, chunk: &[f32], threshold: f32) -> bool {
        if let Some(silero) = self.silero.as_mut() {
            match silero.process_chunk(chunk) {
                Ok(prob) => return prob >= threshold,
                Err(e) => {
                    if !self.silero_warned {
                        self.silero_warned = true;
                        eprintln!("[SileroVAD] fallback to RMS due to inference error: {e}");
                    }
                }
            }
        }
        Self::rms_is_voice(chunk)
    }

    pub(crate) fn push_samples(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        self.push_samples_with_threshold(samples, DEFAULT_VAD_THRESHOLD)
    }

    pub(crate) fn push_samples_with_threshold(
        &mut self,
        samples: &[f32],
        threshold: f32,
    ) -> Option<Vec<f32>> {
        if samples.is_empty() {
            return None;
        }
        self.pending.extend_from_slice(samples);
        let mut finalized: Option<Vec<f32>> = None;

        while self.pending.len() >= SILERO_CHUNK_SAMPLES {
            let chunk: Vec<f32> = self.pending.drain(..SILERO_CHUNK_SAMPLES).collect();
            let is_voice = self.chunk_is_voice(&chunk, threshold);

            if !self.in_speech {
                if is_voice {
                    self.in_speech = true;
                    self.silence_samples = 0;
                    self.utterance.clear();
                    self.utterance.extend(self.preroll.iter().copied());
                    self.utterance.extend_from_slice(&chunk);
                    self.preroll.clear();
                } else {
                    for &s in &chunk {
                        if self.preroll.len() >= PREROLL_SAMPLES {
                            self.preroll.pop_front();
                        }
                        self.preroll.push_back(s);
                    }
                }
                continue;
            }

            self.utterance.extend_from_slice(&chunk);
            if is_voice {
                self.silence_samples = 0;
            } else {
                self.silence_samples = self.silence_samples.saturating_add(chunk.len());
            }

            if self.silence_samples >= SILENCE_FINALIZE_SAMPLES
                || self.utterance.len() >= MAX_UTTERANCE_SAMPLES
            {
                self.in_speech = false;
                self.silence_samples = 0;
                if let Some(silero) = self.silero.as_mut() {
                    silero.reset_states();
                }
                let taken = std::mem::take(&mut self.utterance);
                if taken.len() >= MIN_SPEECH_SAMPLES && finalized.is_none() {
                    finalized = Some(taken);
                }
            }
        }
        finalized
    }

    pub(crate) fn reset(&mut self) {
        self.preroll.clear();
        self.pending.clear();
        self.utterance.clear();
        self.in_speech = false;
        self.silence_samples = 0;
        if let Some(silero) = self.silero.as_mut() {
            silero.reset_states();
        }
    }
}

enum WorkerMsg {
    Transcribe {
        stream: String,
        pcm: Vec<f32>,
    },
    Warmup(tokio::sync::oneshot::Sender<Result<(), String>>),
    Restart(tokio::sync::oneshot::Sender<Result<(), String>>),
}

pub struct CohereAsrEngine {
    root_dir: PathBuf,
    log_mgr: Arc<LogManager>,
    active: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    vad_threshold_bits: Arc<AtomicU32>,
    silero_model_path: Arc<Mutex<Option<PathBuf>>>,
    callback: Arc<Mutex<Option<AsrCallback>>>,
    vad_states: Arc<Mutex<HashMap<String, StreamVadState>>>,
    worker_tx: Mutex<Option<mpsc::Sender<WorkerMsg>>>,
}

fn ensure_cohere_model_loaded<'a>(
    model: &'a mut Option<CohereModel>,
    root: &Path,
    log: &LogManager,
    ready: &AtomicBool,
) -> Result<&'a mut CohereModel, String> {
    if model.is_none() {
        let t0 = Instant::now();
        let dir = ensure_model_files(root, log)?;
        let loaded = CohereModel::load(&dir)?;
        log.info(
            "ASR",
            &format!(
                "Cohere Transcribe 2.0 Nano (Rust ONNX) loaded in {} ms",
                t0.elapsed().as_millis()
            ),
        );
        *model = Some(loaded);
    }
    ready.store(true, Ordering::SeqCst);
    Ok(model.as_mut().expect("model loaded"))
}

impl CohereAsrEngine {
    pub fn new(root_dir: PathBuf, log_mgr: Arc<LogManager>) -> Self {
        Self {
            root_dir,
            log_mgr,
            active: Arc::new(AtomicBool::new(false)),
            ready: Arc::new(AtomicBool::new(false)),
            vad_threshold_bits: Arc::new(AtomicU32::new(DEFAULT_VAD_THRESHOLD.to_bits())),
            silero_model_path: Arc::new(Mutex::new(None)),
            callback: Arc::new(Mutex::new(None)),
            vad_states: Arc::new(Mutex::new(HashMap::new())),
            worker_tx: Mutex::new(None),
        }
    }

    pub fn set_vad_threshold(&self, threshold: f32) {
        let clamped = if threshold.is_finite() {
            threshold.clamp(0.10, 0.95)
        } else {
            DEFAULT_VAD_THRESHOLD
        };
        self.vad_threshold_bits
            .store(clamped.to_bits(), Ordering::SeqCst);
    }

    pub fn vad_threshold(&self) -> f32 {
        f32::from_bits(self.vad_threshold_bits.load(Ordering::SeqCst))
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    fn ensure_worker_started(&self) {
        let mut tx_guard = self.worker_tx.lock();
        if tx_guard.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        *tx_guard = Some(tx);

        let root = self.root_dir.clone();
        let log = self.log_mgr.clone();
        let active = self.active.clone();
        let ready = self.ready.clone();
        let silero_path_cache = self.silero_model_path.clone();
        let callback = self.callback.clone();

        std::thread::Builder::new()
            .name("cohere-asr-worker".to_string())
            .spawn(move || {
                let mut model: Option<CohereModel> = None;

                while let Ok(msg) = rx.recv() {
                    match msg {
                        WorkerMsg::Warmup(reply) => {
                            let res = ensure_cohere_model_loaded(&mut model, &root, &log, &ready)
                                .map(|_| ());
                            if res.is_ok() {
                                match ensure_silero_vad_file(&root, &log) {
                                    Ok(p) => {
                                        *silero_path_cache.lock() = Some(p);
                                    }
                                    Err(e) => {
                                        log.warn(
                                            "ASR",
                                            &format!("Silero VAD unavailable (RMS fallback): {e}"),
                                        );
                                    }
                                }
                            } else if let Err(ref e) = res {
                                ready.store(false, Ordering::SeqCst);
                                log.error("ASR", &format!("Cohere ASR warmup failed: {e}"));
                            }
                            let _ = reply.send(res);
                        }
                        WorkerMsg::Restart(reply) => {
                            ready.store(false, Ordering::SeqCst);
                            model = None;
                            *silero_path_cache.lock() = None;
                            let res = ensure_cohere_model_loaded(&mut model, &root, &log, &ready)
                                .map(|_| ());
                            if res.is_ok() {
                                if let Ok(p) = ensure_silero_vad_file(&root, &log) {
                                    *silero_path_cache.lock() = Some(p);
                                }
                            } else if let Err(ref e) = res {
                                log.error("ASR", &format!("Cohere ASR restart failed: {e}"));
                            }
                            let _ = reply.send(res);
                        }
                        WorkerMsg::Transcribe { stream, pcm } => {
                            if !active.load(Ordering::SeqCst) {
                                continue;
                            }
                            let m = match ensure_cohere_model_loaded(&mut model, &root, &log, &ready)
                            {
                                Ok(m) => m,
                                Err(e) => {
                                    ready.store(false, Ordering::SeqCst);
                                    log.error(
                                        "ASR",
                                        &format!("Failed to load Cohere Transcribe 2.0 Nano: {e}"),
                                    );
                                    continue;
                                }
                            };
                            let t_inf = Instant::now();
                            let audio_s = pcm.len() as f64 / SAMPLE_RATE as f64;
                            match m.transcribe_pcm(&pcm) {
                                Ok(text) => {
                                    let clean = text.trim().to_string();
                                    let latency_ms = t_inf.elapsed().as_secs_f64() * 1000.0;
                                    if clean.is_empty() {
                                        continue;
                                    }
                                    log.info(
                                        "ASR",
                                        &format!(
                                            "Cohere Nano finalized: stream={} audio_s={:.2} latency_ms={:.1} text={:?}",
                                            stream, audio_s, latency_ms, clean
                                        ),
                                    );
                                    if active.load(Ordering::SeqCst) {
                                        if let Some(cb) = callback.lock().clone() {
                                            cb(stream, clean, true, Some(latency_ms));
                                        }
                                    }
                                }
                                Err(e) => {
                                    log.warn(
                                        "ASR",
                                        &format!("Cohere Nano inference failed ({stream}): {e}"),
                                    );
                                }
                            }
                        }
                    }
                }
            })
            .ok();
    }

    pub async fn warmup(&self) -> Result<(), String> {
        self.ensure_worker_started();
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let guard = self.worker_tx.lock();
            let worker = guard
                .as_ref()
                .ok_or_else(|| "Cohere ASR worker thread not available".to_string())?;
            worker
                .send(WorkerMsg::Warmup(tx))
                .map_err(|_| "Failed to send warmup request to Cohere ASR worker".to_string())?;
        }
        rx.await
            .map_err(|_| "Cohere ASR warmup channel closed unexpectedly".to_string())?
    }

    pub async fn restart(&self) -> Result<(), String> {
        self.ensure_worker_started();
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let guard = self.worker_tx.lock();
            let worker = guard
                .as_ref()
                .ok_or_else(|| "Cohere ASR worker thread not available".to_string())?;
            worker
                .send(WorkerMsg::Restart(tx))
                .map_err(|_| "Failed to send restart request to Cohere ASR worker".to_string())?;
        }
        rx.await
            .map_err(|_| "Cohere ASR restart channel closed unexpectedly".to_string())?
    }

    fn build_stream_vad_state(&self) -> StreamVadState {
        let cached_path = { self.silero_model_path.lock().clone() };
        let path = cached_path.or_else(|| {
            let p = self
                .root_dir
                .join("models")
                .join(SILERO_VAD_DIR_NAME)
                .join(SILERO_VAD_REL_PATH);
            if p.is_file() {
                Some(p)
            } else {
                None
            }
        });
        if let Some(p) = path {
            match SileroVad::load(&p) {
                Ok(silero) => return StreamVadState::with_silero(Some(silero)),
                Err(e) => {
                    self.log_mgr.warn(
                        "ASR",
                        &format!("Silero VAD load failed (using RMS fallback): {e}"),
                    );
                }
            }
        }
        StreamVadState::new()
    }

    pub fn start<F>(&self, on_result: F)
    where
        F: Fn(String, String, bool, Option<f64>) + Send + Sync + 'static,
    {
        *self.callback.lock() = Some(Arc::new(on_result));
        self.vad_states.lock().clear();
        self.active.store(true, Ordering::SeqCst);
        self.ensure_worker_started();
        let (tx, _rx) = tokio::sync::oneshot::channel();
        if let Some(ref worker) = *self.worker_tx.lock() {
            let _ = worker.send(WorkerMsg::Warmup(tx));
        }
    }

    pub fn send_audio(&self, stream: &str, samples: &[f32]) {
        if !self.active.load(Ordering::SeqCst) || samples.is_empty() {
            return;
        }
        let threshold = self.vad_threshold();
        let maybe_utterance = {
            let mut states = self.vad_states.lock();
            if !states.contains_key(stream) {
                let st = self.build_stream_vad_state();
                states.insert(stream.to_string(), st);
            }
            let state = states.get_mut(stream).expect("inserted above");
            state.push_samples_with_threshold(samples, threshold)
        };
        if let Some(utt) = maybe_utterance {
            if let Some(ref tx) = *self.worker_tx.lock() {
                let _ = tx.send(WorkerMsg::Transcribe {
                    stream: stream.to_string(),
                    pcm: utt,
                });
            }
        }
    }

    pub fn reset_audio(&self) {
        self.active.store(false, Ordering::SeqCst);
        *self.callback.lock() = None;
        let mut states = self.vad_states.lock();
        for s in states.values_mut() {
            s.reset();
        }
        states.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vad_segments_speech_utterance_with_preroll() {
        let mut vad = StreamVadState::new();
        let silence = vec![0.0f32; 1600];
        let voice: Vec<f32> = (0..1600)
            .map(|i| 0.2 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16000.0).sin())
            .collect();

        assert!(vad.push_samples(&silence).is_none());
        for _ in 0..4 {
            assert!(vad.push_samples(&voice).is_none());
        }
        let mut emitted = None;
        for _ in 0..10 {
            if let Some(utt) = vad.push_samples(&silence) {
                emitted = Some(utt);
                break;
            }
        }
        let utt = emitted.expect("expected VAD to emit finalized utterance after silence");
        assert!(utt.len() >= MIN_SPEECH_SAMPLES + PREROLL_SAMPLES);
    }

    #[test]
    fn silero_vad_downloads_and_scores_silence_lower_than_speech() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let log = LogManager::new(root.join("logs"));
        let model_path = ensure_silero_vad_file(&root, &log).expect("download silero_vad");
        let mut silero = SileroVad::load(&model_path).expect("load silero_vad");

        let silence = vec![0.0f32; SILERO_CHUNK_SAMPLES];
        let mut silence_prob = 0.0f32;
        for _ in 0..5 {
            silence_prob = silero.process_chunk(&silence).expect("silero silence");
        }
        assert!(
            silence_prob < 0.3,
            "expected silence prob < 0.3, got {silence_prob}"
        );
        silero.reset_states();

        // Multi-harmonic speech-like signal (fundamental 150 Hz + harmonics)
        let speech_like: Vec<f32> = (0..SILERO_CHUNK_SAMPLES)
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                0.25 * (2.0 * std::f32::consts::PI * 150.0 * t).sin()
                    + 0.15 * (2.0 * std::f32::consts::PI * 300.0 * t).sin()
                    + 0.10 * (2.0 * std::f32::consts::PI * 450.0 * t).sin()
            })
            .collect();
        let mut max_speech_prob = 0.0f32;
        for _ in 0..8 {
            let p = silero.process_chunk(&speech_like).expect("silero speech");
            if p > max_speech_prob {
                max_speech_prob = p;
            }
        }
        assert!(
            max_speech_prob > silence_prob,
            "expected speech-like prob ({max_speech_prob}) > silence prob ({silence_prob})"
        );
    }

    #[test]
    fn extract_features_dimensions_and_mask() {
        let samples = vec![0.01f32; 16000];
        let window = vec![1.0f32; 400];
        let mel = vec![1.0f32; 128 * 257];
        let (feats, mask, total_frames) = extract_features(&samples, &window, &mel).unwrap();
        assert_eq!(total_frames, 101);
        assert_eq!(feats.len(), 101 * 128);
        assert_eq!(mask.len(), 101);
        assert!(mask[0]);
        assert!(mask[99]);
        assert!(!mask[100]);
        assert_eq!(feats[100 * 128], 0.0);
    }
}
