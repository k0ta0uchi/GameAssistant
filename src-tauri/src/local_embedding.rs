use crate::cohere_asr::shared_ort_env;
use crate::logger::LogManager;
use ort::session::Session;
use ort::value::Value;
use parking_lot::Mutex;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokenizers::Tokenizer;

pub const EMBEDDING_MODEL_DIR_NAME: &str = "multilingual-e5-base-onnx";
const HF_BASE_URL: &str = "https://huggingface.co/intfloat/multilingual-e5-base/resolve/main";
const MAX_SEQ_LEN: usize = 512;
const PAD_TOKEN_ID: i64 = 1; // xlm-roberta <pad> token id
pub const EMBEDDING_DIM: usize = 768;

pub const EMBEDDING_REQUIRED_FILES: &[&str] = &[
    "onnx/model_qint8_avx512_vnni.onnx",
    "onnx/tokenizer.json",
    "onnx/config.json",
];

fn model_dir(root_dir: &Path) -> PathBuf {
    root_dir.join("models").join(EMBEDDING_MODEL_DIR_NAME)
}

pub fn ensure_embedding_files(root_dir: &Path, log_mgr: &LogManager) -> Result<PathBuf, String> {
    let dir = model_dir(root_dir);
    let mut missing: Vec<&str> = Vec::new();
    for rel in EMBEDDING_REQUIRED_FILES {
        let p = dir.join(rel);
        let ok = fs::metadata(&p)
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false);
        if !ok {
            missing.push(rel);
        }
    }
    if missing.is_empty() {
        return Ok(dir);
    }

    log_mgr.info(
        "Embedding",
        &format!(
            "Multilingual-E5 Base ONNX: downloading {} missing file(s)...",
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
        log_mgr.info("Embedding", &format!("Downloading E5 ONNX asset: {rel}"));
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
    log_mgr.info("Embedding", "Multilingual-E5 Base ONNX model files ready.");
    Ok(dir)
}

struct EmbeddingModel {
    session: Session,
    tokenizer: Tokenizer,
    needs_token_type_ids: bool,
    output_name: String,
}

impl EmbeddingModel {
    fn load(dir: &Path) -> Result<Self, String> {
        let env = shared_ort_env()?;
        let builder = Session::builder(env).map_err(|e| format!("E5 ORT builder: {e}"))?;
        let mut builder = builder
            .with_intra_threads(4)
            .map_err(|e| format!("E5 ORT threads: {e}"))?;
        let session = builder
            .commit_from_file(dir.join("onnx/model_qint8_avx512_vnni.onnx"))
            .map_err(|e| format!("E5 ORT load: {e}"))?;

        let tokenizer = Tokenizer::from_file(dir.join("onnx/tokenizer.json"))
            .map_err(|e| format!("E5 tokenizer load: {e}"))?;

        let needs_token_type_ids = session
            .inputs()
            .iter()
            .any(|i| i.name() == "token_type_ids");
        let output_name = session
            .outputs()
            .first()
            .map(|o| o.name().to_string())
            .unwrap_or_else(|| "last_hidden_state".to_string());

        Ok(Self {
            session,
            tokenizer,
            needs_token_type_ids,
            output_name,
        })
    }

    fn embed_batch(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let prefixed: Vec<String> = texts
            .iter()
            .map(|t| {
                let trimmed = t.trim();
                if trimmed.starts_with("query: ") || trimmed.starts_with("passage: ") {
                    trimmed.to_string()
                } else {
                    format!("passage: {trimmed}")
                }
            })
            .collect();

        let encodings = self
            .tokenizer
            .encode_batch(prefixed, true)
            .map_err(|e| format!("E5 tokenize failed: {e}"))?;

        let batch_size = encodings.len();
        let max_len = encodings
            .iter()
            .map(|e| e.get_ids().len().min(MAX_SEQ_LEN))
            .max()
            .unwrap_or(1)
            .max(1);

        let mut input_ids = vec![PAD_TOKEN_ID; batch_size * max_len];
        let mut attention_mask = vec![0i64; batch_size * max_len];

        for (b, enc) in encodings.iter().enumerate() {
            let ids = enc.get_ids();
            let mask = enc.get_attention_mask();
            let seq_len = ids.len().min(max_len);
            let row_off = b * max_len;
            for t in 0..seq_len {
                input_ids[row_off + t] = ids[t] as i64;
                attention_mask[row_off + t] = mask.get(t).copied().unwrap_or(1) as i64;
            }
        }

        let ids_val = Value::from_array(([batch_size, max_len], input_ids))
            .map_err(|e| format!("E5 input_ids tensor: {e}"))?;
        let mask_val = Value::from_array(([batch_size, max_len], attention_mask.clone()))
            .map_err(|e| format!("E5 attention_mask tensor: {e}"))?;

        let outputs = if self.needs_token_type_ids {
            let type_ids = vec![0i64; batch_size * max_len];
            let type_val = Value::from_array(([batch_size, max_len], type_ids))
                .map_err(|e| format!("E5 token_type_ids tensor: {e}"))?;
            self.session
                .run(ort::inputs![
                    "input_ids" => ids_val,
                    "attention_mask" => mask_val,
                    "token_type_ids" => type_val
                ])
                .map_err(|e| format!("E5 ORT run: {e}"))?
        } else {
            self.session
                .run(ort::inputs![
                    "input_ids" => ids_val,
                    "attention_mask" => mask_val
                ])
                .map_err(|e| format!("E5 ORT run: {e}"))?
        };

        let (shape, data) = outputs[self.output_name.as_str()]
            .try_extract_tensor::<f32>()
            .map_err(|e| format!("E5 extract output: {e}"))?;
        let dims: Vec<usize> = shape.iter().map(|&d| d as usize).collect();
        if dims.len() != 3 || dims[0] != batch_size || dims[1] != max_len || dims[2] != EMBEDDING_DIM {
            return Err(format!(
                "Unexpected E5 output shape {:?}, expected [{batch_size}, {max_len}, {EMBEDDING_DIM}]",
                dims
            ));
        }

        let mut results = Vec::with_capacity(batch_size);
        for b in 0..batch_size {
            let mut pooled = vec![0.0f32; EMBEDDING_DIM];
            let mut mask_sum = 0.0f32;
            let mask_off = b * max_len;

            for t in 0..max_len {
                let m = attention_mask[mask_off + t] as f32;
                if m <= 0.0 {
                    continue;
                }
                mask_sum += m;
                let tok_off = (b * max_len + t) * EMBEDDING_DIM;
                for d in 0..EMBEDDING_DIM {
                    pooled[d] += data[tok_off + d] * m;
                }
            }

            let denom = mask_sum.max(1e-9);
            let mut norm_sq = 0.0f32;
            for v in &mut pooled {
                *v /= denom;
                norm_sq += (*v) * (*v);
            }
            let norm = norm_sq.sqrt().max(1e-12);
            for v in &mut pooled {
                *v /= norm;
            }
            results.push(pooled);
        }

        Ok(results)
    }
}

pub struct LocalEmbeddingEngine {
    root_dir: PathBuf,
    log_mgr: Arc<LogManager>,
    model: Arc<Mutex<Option<EmbeddingModel>>>,
    ready: Arc<AtomicBool>,
}

impl LocalEmbeddingEngine {
    pub fn new(root_dir: PathBuf, log_mgr: Arc<LogManager>) -> Self {
        Self {
            root_dir,
            log_mgr,
            model: Arc::new(Mutex::new(None)),
            ready: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    fn ensure_loaded_sync(
        root_dir: &Path,
        log_mgr: &LogManager,
        model_lock: &Mutex<Option<EmbeddingModel>>,
        ready: &AtomicBool,
    ) -> Result<(), String> {
        let mut guard = model_lock.lock();
        if guard.is_none() {
            let t0 = Instant::now();
            let dir = ensure_embedding_files(root_dir, log_mgr)?;
            let loaded = EmbeddingModel::load(&dir)?;
            log_mgr.info(
                "Embedding",
                &format!(
                    "Multilingual-E5 Base (Rust ONNX) loaded in {} ms",
                    t0.elapsed().as_millis()
                ),
            );
            *guard = Some(loaded);
        }
        ready.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub async fn warmup(&self) -> Result<(), String> {
        let root = self.root_dir.clone();
        let log = self.log_mgr.clone();
        let model = self.model.clone();
        let ready = self.ready.clone();
        tokio::task::spawn_blocking(move || Self::ensure_loaded_sync(&root, &log, &model, &ready))
            .await
            .map_err(|e| format!("Embedding warmup task panicked: {e}"))?
    }

    pub async fn embed_texts(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let root = self.root_dir.clone();
        let log = self.log_mgr.clone();
        let model = self.model.clone();
        let ready = self.ready.clone();
        let owned_texts = texts.to_vec();

        tokio::task::spawn_blocking(move || {
            Self::ensure_loaded_sync(&root, &log, &model, &ready)?;
            let mut guard = model.lock();
            let m = guard
                .as_mut()
                .ok_or_else(|| "Embedding model unavailable".to_string())?;
            m.embed_batch(&owned_texts)
        })
        .await
        .map_err(|e| format!("Embedding inference task panicked: {e}"))?
    }

    pub async fn embed_query(&self, query: &str) -> Result<Vec<f32>, String> {
        let trimmed = query.trim();
        let formatted = if trimmed.starts_with("query: ") {
            trimmed.to_string()
        } else {
            format!("query: {trimmed}")
        };
        let mut vecs = self.embed_texts(&[formatted]).await?;
        vecs.pop()
            .ok_or_else(|| "Embedding query returned empty result".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
    }

    #[tokio::test]
    async fn multilingual_e5_onnx_downloads_loads_and_embeds_japanese() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let log = Arc::new(LogManager::new(root.join("logs")));
        let engine = LocalEmbeddingEngine::new(root, log);

        engine.warmup().await.expect("E5 warmup");
        assert!(engine.is_ready());

        let q = engine
            .embed_query("エルデンリングのボス攻略方法")
            .await
            .expect("embed query");
        assert_eq!(q.len(), EMBEDDING_DIM);
        let norm: f32 = q.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "expected unit norm, got {norm}");

        let docs = vec![
            "エルデンリングの強敵ボスを倒すための立ち回りと攻略法".to_string(),
            "今日の晩御飯はカレーライスを作りました".to_string(),
        ];
        let doc_vecs = engine.embed_texts(&docs).await.expect("embed passages");
        assert_eq!(doc_vecs.len(), 2);
        let sim_related = cosine_sim(&q, &doc_vecs[0]);
        let sim_unrelated = cosine_sim(&q, &doc_vecs[1]);
        assert!(
            sim_related > sim_unrelated,
            "expected related similarity ({sim_related}) > unrelated ({sim_unrelated})"
        );
    }
}
