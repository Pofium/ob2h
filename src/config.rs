//! Конфигурация OB2H (переменные окружения с префиксом OB2H_).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::warn;

#[derive(Debug, Clone)]
pub struct Settings {
    // --- Хранилища ---
    pub data_dir: PathBuf,

    // --- LLM (dream / extract / reason / consolidate) ---
    pub llm_base_url: String,
    pub llm_api_key: String,
    /// Ключ задан явно (литерал/имя найденной переменной) — harness-подмена не нужна.
    pub llm_key_explicit: bool,
    pub llm_model: String,
    pub llm_timeout_secs: f64,
    pub llm_max_retries: u32,

    // --- Эмбеддинги ---
    pub embed_provider: String, // "local" | "api"
    pub embed_model: String,
    pub embed_base_url: String,
    pub embed_api_key: String,

    // --- Консолидация / контекст ---
    pub context_window: usize,
    pub max_completion_tokens: usize,
    /// Бюджет символов блока <agent_memory> (Фаза 22): резать по record-границам в Rust.
    pub prefetch_max_chars: usize,
    /// Полураспад recency в днях для скоринга контекста (Фаза 22).
    pub recency_half_life_days: f64,

    // --- Дриминг ---
    pub autodream_enabled: bool,
    pub autodream_interval_min: u64,
    pub autodream_min_interval_h: i64,
    pub autodream_min_events: usize,
    pub dream_batch: usize,
    pub dream_extract_enabled: bool,
    pub dream_memory_revision: bool,
    /// Ф32.3: belief-derivation lite — LLM может ставить рёбра kind=causes между
    /// записями; off (дефолт) — предложения только в дрим-отчёт.
    pub dream_belief: bool,
    /// §22.2/аудит v1.3: вес trust в скоринге build_context. 0 (дефолт) — прежняя
    /// формула; 0.2 — формула плана. Выключен по bench-данным (−27% recall@5
    /// на молодой trust-статистике), включение — после накопления ночных прогонов.
    pub context_trust_weight: f64,
    pub dream_ralph_revision: bool,

    // --- Ф30 / Ф82.2: ночной bench-гейт дрима ---
    /// Ф82.2: включён по умолчанию при наличии `data_dir/bench/golden.jsonl`;
    /// `OB2H_BENCH_GATE=0|false` — явный kill-switch.
    pub bench_gate_enabled: bool,
    /// Бюджет quick-прогона bench; таймаут ≠ rollback (Ф30.2, ретрай 15→8 Ф82.2).
    pub bench_gate_timeout_ms: u64,

    // --- Ф35.4: ретеншн workspace-логов ---
    /// Daily-логи старше N дней упаковываются в archive/YYYY-MM.jsonl.gz (архивация, не удаление).
    pub log_retention_days: u32,

    // --- Ф33 / Ф82.3: Personalized PageRank по памяти и графу ---
    /// Веса рёбер по типу (JSON `{"kind": weight}`); неизвестный kind → 0.5 (33.1).
    pub ppr_weights: crate::graph::pagerank::PprWeights,
    /// Damping PPR (клампится в 0.5–0.85, старт 0.85 — подбирается на bench).
    pub ppr_damping: f64,
    /// Ф82.3: полный конфиг гиперпараметров `U-PPR` / `RRF` / `Elbow` (из `OB2H_PPR_WEIGHTS_FILE`).
    pub ppr_config: crate::graph::pagerank::PprWeightsConfig,
    /// Предел узлов memory-подграфа в `graph_reason(scope=memory)` (33.2).
    pub graph_reason_memory_max_nodes: usize,
    /// Бюджет времени PPR-подграфа в `graph_reason(scope=memory)`, мс (33.2).
    pub graph_reason_memory_timeout_ms: u64,

    // --- Ретеншн ---
    pub retention_days: i64,
    /// Ротация полных бэкапов (Ф24).
    pub backup_keep_full: usize,
    /// Ротация быстрых бэкапов памяти (Ф24).
    pub backup_keep_quick: usize,

    // --- Реактивная автоматизация (Фаза 18) ---
    pub watcher_enabled: bool,
    pub watcher_debounce_ms: u64,
    pub autosync_enabled: bool,
    pub autosync_interval_minutes: u64,

    // --- Автообновление (ADR-15) ---
    /// Включено ли автообновление (проверки + команда apply).
    pub update_enabled: bool,
    /// Проверять ли новую версию при старте `ob2h serve` (daily gate).
    pub update_check_on_start: bool,
    /// Интервал между проверками в часах (по умолчанию 24).
    pub update_interval_hours: u64,
    /// Репозиторий GitHub Releases в формате `owner/repo`.
    pub update_repo: String,
    /// Канал обновлений: `stable` — latest release (без pre-release),
    /// `nightly` — последний release включая pre-release.
    pub update_channel: String,

    // --- Автономный режим (Фаза 61.4) ---
    pub offline: bool,
    pub secrets_ttl_min: u64,

    // --- Служебное ---
    pub log_level: String,
    pub max_tool_output_chars: usize,
}

/// Резолв значения OB2H_LLM_API_KEY: ИМЯ переменной окружения (с фолбэком
/// на `<data_dir>/.env` и `./.env` — cwd процесса serve у Hermes не проектный)
/// либо литеральный ключ. Если значение похоже на имя переменной, но нигде
/// не найдено — громкий warn: иначе имя уедет в API как bearer-ключ и все
/// LLM-вызовы будут падать с 401 молча (симптом: entities=0).
/// Возвращает (ключ, явный ли он). Явный = литерал или имя реально найденной
/// переменной; в этом случае harness-подмена LLM при initialize не производится.
fn resolve_llm_api_key(key_ref: &str, data_dir: &Path) -> (String, bool) {
    if key_ref.is_empty() {
        return (String::new(), false);
    }
    if let Ok(v) = env::var(key_ref) {
        if !v.trim().is_empty() {
            return (v, true);
        }
    }
    if looks_like_env_name(key_ref) {
        for candidate in [data_dir.join(".env"), PathBuf::from(".env")] {
            if let Some(v) = read_env_file_value(&candidate, key_ref) {
                warn!(
                    "OB2H_LLM_API_KEY: переменная {key_ref} не в окружении, взята из {}",
                    candidate.display()
                );
                return (v, true);
            }
        }
        warn!(
            "OB2H_LLM_API_KEY=\"{key_ref}\" похоже на имя переменной, но она не найдена \
             ни в окружении, ни в .env — будет попытка взять LLM от harness-системы \
             или локальная мини-модель."
        );
    }
    (key_ref.to_string(), !looks_like_env_name(key_ref))
}

/// Похоже ли значение на ИМЯ переменной окружения (ВАР_ИМЯ), а не на ключ API.
fn looks_like_env_name(value: &str) -> bool {
    value.len() >= 3
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_')
        && value
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Ф82.2: определение включения ночного bench-гейта.
/// Если `OB2H_BENCH_GATE` не задана — включается автоматически при наличии
/// `data_dir/bench/golden.jsonl`; явные `0`/`false`/`off` служат kill-switch'ем.
pub fn resolve_bench_gate_enabled(env_val: Option<&str>, data_dir: &Path) -> bool {
    match env_val.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("on"),
        None => data_dir.join("bench").join("golden.jsonl").is_file(),
    }
}

/// Достать `ИМЯ=значение` из .env-файла, не трогая окружение процесса.
pub(crate) fn read_env_file_value(path: &Path, name: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    for line in content.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == name {
            let v = v.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

impl Settings {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();

        let data_dir = env::var("OB2H_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("data"));

        let llm_base_url = env::var("OB2H_LLM_BASE_URL")
            .unwrap_or_else(|_| "https://api.deepseek.com/v1".to_string());
        // OB2H_LLM_API_KEY может содержать ИМЯ переменной окружения с ключом
        // (конвенция Hermes: OB2H_LLM_API_KEY="DEEPSEEK_API_KEY"), либо сам ключ.
        let key_ref = env::var("OB2H_LLM_API_KEY").unwrap_or_default();
        let (llm_api_key, llm_key_explicit) = resolve_llm_api_key(&key_ref, &data_dir);
        let llm_model = env::var("OB2H_LLM_MODEL")
            .unwrap_or_else(|_| "deepseek-v4-flash".to_string());
        let llm_timeout_secs = env::var("OB2H_LLM_TIMEOUT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(120.0);
        let llm_max_retries = env::var("OB2H_LLM_MAX_RETRIES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);

        let embed_provider = env::var("OB2H_EMBED_PROVIDER")
            .unwrap_or_else(|_| "local".to_string());
        let embed_model = env::var("OB2H_EMBED_MODEL")
            .unwrap_or_else(|_| "sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2".to_string());
        let embed_base_url = env::var("OB2H_EMBED_BASE_URL").unwrap_or_default();
        let embed_api_key = env::var("OB2H_EMBED_API_KEY").unwrap_or_default();

        let context_window = env::var("OB2H_CONTEXT_WINDOW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(65536);
        let max_completion_tokens = env::var("OB2H_MAX_COMPLETION_TOKENS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8192);
        let prefetch_max_chars = env::var("OB2H_PREFETCH_MAX_CHARS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8000);
        let recency_half_life_days = env::var("OB2H_HALF_LIFE_DAYS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(90.0);

        let autodream_enabled = env::var("OB2H_AUTODREAM_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let autodream_interval_min = env::var("OB2H_AUTODREAM_INTERVAL_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(5);
        let autodream_min_interval_h = env::var("OB2H_AUTODREAM_MIN_INTERVAL_H")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);
        let autodream_min_events = env::var("OB2H_AUTODREAM_MIN_EVENTS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let dream_batch = env::var("OB2H_DREAM_BATCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20);
        let dream_extract_enabled = env::var("OB2H_DREAM_EXTRACT_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        // Ф23.2: dream-ревизия памяти (trust-вердикты); дельты фиксированы, без автоудалений.
        let dream_memory_revision = env::var("OB2H_DREAM_MEMORY_REVISION")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        // Ф32.3: belief-derivation lite (рёбра kind=causes); off — только предложения в отчёте.
        let dream_belief = env::var("OB2H_DREAM_BELIEF")
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);
        // §22.2: вес trust в скоринге prefetch; 0 — прежнее поведение (дефолт).
        let context_trust_weight = env::var("OB2H_CONTEXT_TRUST_WEIGHT")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        // Ф28.1 (FR-K7): dream-ревизия stale-findings Ralph по свежему контексту.
        let dream_ralph_revision = env::var("OB2H_DREAM_RALPH")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);

        // Ф30 / Ф82.2: ночной bench-гейт дрима — on-by-default при наличии golden.jsonl,
        // OB2H_BENCH_GATE=0|false — явный kill-switch.
        let bench_gate_env = env::var("OB2H_BENCH_GATE").ok();
        let bench_gate_enabled = resolve_bench_gate_enabled(bench_gate_env.as_deref(), &data_dir);
        let bench_gate_timeout_ms = env::var("OB2H_BENCH_GATE_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3000);

        // Ф35.4: ретеншн daily-логов (архивация в archive/YYYY-MM.jsonl.gz, не удаление).
        let log_retention_days = env::var("OB2H_LOG_RETENTION_DAYS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(90);

        // Ф33 / Ф82.3: PprWeightsConfig (TOML/JSON через OB2H_PPR_WEIGHTS_FILE) + обратная
        // совместимость с OB2H_PPR_WEIGHTS / OB2H_PPR_DAMPING.
        let mut ppr_config = crate::graph::pagerank::PprWeightsConfig::default();
        if let Ok(path_str) = env::var("OB2H_PPR_WEIGHTS_FILE") {
            let trimmed = path_str.trim();
            if !trimmed.is_empty() {
                match crate::graph::pagerank::PprWeightsConfig::load_from_path(Path::new(trimmed)) {
                    Ok(loaded) => ppr_config = loaded,
                    Err(e) => warn!(
                        "OB2H_PPR_WEIGHTS_FILE={trimmed} не загружен, используются дефолты: {e}"
                    ),
                }
            }
        }
        if let Ok(w_raw) = env::var("OB2H_PPR_WEIGHTS") {
            if !w_raw.trim().is_empty() {
                ppr_config.edge_type_weights = crate::graph::pagerank::parse_ppr_weights(&w_raw);
            }
        }
        if let Ok(d_raw) = env::var("OB2H_PPR_DAMPING") {
            if let Ok(d) = d_raw.parse::<f64>() {
                if d.is_finite() && d > 0.0 {
                    ppr_config.damping = d.clamp(
                        crate::graph::pagerank::DAMPING_MIN,
                        crate::graph::pagerank::DAMPING_MAX,
                    );
                }
            }
        }
        let ppr_weights = ppr_config.edge_type_weights.clone();
        let ppr_damping = ppr_config.damping;
        let graph_reason_memory_max_nodes = env::var("OB2H_GRAPH_REASON_MEMORY_MAX_NODES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(500);
        let graph_reason_memory_timeout_ms = env::var("OB2H_GRAPH_REASON_MEMORY_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1000);

        let retention_days = env::var("OB2H_RETENTION_DAYS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);
        let backup_keep_full = env::var("OB2H_BACKUP_KEEP_FULL")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);
        let backup_keep_quick = env::var("OB2H_BACKUP_KEEP_QUICK")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(14);

        let log_level = env::var("OB2H_LOG_LEVEL")
            .unwrap_or_else(|_| "INFO".to_string());
        let max_tool_output_chars = env::var("OB2H_MAX_TOOL_OUTPUT_CHARS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20000);
        let watcher_enabled = env::var("OB2H_WATCHER_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let watcher_debounce_ms = env::var("OB2H_WATCHER_DEBOUNCE_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2500);
        let autosync_enabled = env::var("OB2H_AUTOSYNC_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let autosync_interval_minutes = env::var("OB2H_SYNC_INTERVAL_MINUTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(120);

        // ADR-15: автообновление из GitHub Releases
        let update_enabled = env::var("OB2H_UPDATE_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let update_check_on_start = env::var("OB2H_UPDATE_CHECK_ON_START")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let update_interval_hours = env::var("OB2H_UPDATE_INTERVAL_HOURS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(24);
        let update_repo = env::var("OB2H_UPDATE_REPO")
            .unwrap_or_else(|_| "Pofium/ob2h".to_string());
        let update_channel = env::var("OB2H_UPDATE_CHANNEL")
            .unwrap_or_else(|_| "stable".to_string());

        let secrets_ttl_min = env::var("OB2H_SECRETS_TTL_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);

        let offline = env::var("OB2H_OFFLINE")
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);

        if offline {
            std::env::set_var("HF_HUB_OFFLINE", "1");
        }

        let update_enabled = if offline { false } else { update_enabled };
        let update_check_on_start = if offline { false } else { update_check_on_start };

        Self {
            data_dir,
            llm_base_url,
            llm_api_key,
            llm_key_explicit,
            llm_model,
            llm_timeout_secs,
            llm_max_retries,
            embed_provider,
            embed_model,
            embed_base_url,
            embed_api_key,
            context_window,
            max_completion_tokens,
            prefetch_max_chars,
            recency_half_life_days,
            autodream_enabled,
            autodream_interval_min,
            autodream_min_interval_h,
            autodream_min_events,
            dream_batch,
            dream_extract_enabled,
            dream_memory_revision,
            dream_belief,
            context_trust_weight,
            dream_ralph_revision,
            bench_gate_enabled,
            bench_gate_timeout_ms,
            log_retention_days,
            ppr_weights,
            ppr_damping,
            ppr_config,
            graph_reason_memory_max_nodes,
            graph_reason_memory_timeout_ms,
            retention_days,
            backup_keep_full,
            backup_keep_quick,
            watcher_enabled,
            watcher_debounce_ms,
            autosync_enabled,
            autosync_interval_minutes,
            update_enabled,
            update_check_on_start,
            update_interval_hours,
            update_repo,
            update_channel,
            offline,
            secrets_ttl_min,
            log_level,
            max_tool_output_chars,
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("ob2h.db")
    }

    pub fn workspace_dir(&self) -> PathBuf {
        self.data_dir.join("workspace")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    pub fn logs_dir(&self) -> PathBuf {
        // Логи под data_dir (README: OB2H_DATA_DIR — «папка БД, файлов памяти и логов»),
        // а не в относительный cwd/logs — иначе файл разъезжается по рабочим каталогам.
        self.data_dir.join("logs")
    }

    /// Временная директория для закачек обновлений (self-replace, zip-распаковка).
    pub fn tmp_dir(&self) -> PathBuf {
        self.data_dir.join("tmp")
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        let dirs = [
            &self.data_dir,
            &self.workspace_dir(),
            &self.workspace_dir().join("memory"),
            &self.workspace_dir().join("daily"),
            &self.backups_dir(),
            &self.logs_dir(),
            &self.tmp_dir(),
        ];
        for d in dirs {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::from_env()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_like_env_name_detects_names() {
        assert!(looks_like_env_name("DEEPSEEK_API_KEY"));
        assert!(looks_like_env_name("_PRIVATE_KEY"));
        assert!(!looks_like_env_name("sk-b38f8542037"));
        assert!(!looks_like_env_name("k2-key"));
        assert!(!looks_like_env_name(""));
        assert!(!looks_like_env_name("ab"));
    }

    #[test]
    fn resolve_key_literal_passthrough() {
        // Литеральный ключ (не похож на имя переменной) — проходит как есть, явный.
        let dir = std::env::temp_dir();
        let (key, explicit) = resolve_llm_api_key("sk-test-literal-key", &dir);
        assert_eq!(key, "sk-test-literal-key");
        assert!(explicit);
        assert_eq!(resolve_llm_api_key("", &dir), (String::new(), false));
    }

    #[test]
    fn resolve_key_env_var_takes_priority() {
        env::set_var("OB2H_TEST_RESOLVE_KEY", "sk-from-env");
        let (key, explicit) = resolve_llm_api_key("OB2H_TEST_RESOLVE_KEY", &std::env::temp_dir());
        env::remove_var("OB2H_TEST_RESOLVE_KEY");
        assert_eq!(key, "sk-from-env");
        assert!(explicit);
    }

    #[test]
    fn resolve_key_falls_back_to_data_dir_env_file() {
        // Имени нет в окружении, но есть в <data_dir>/.env (случай Hermes: cwd ≠ проект).
        let name = "OB2H_TEST_FILE_KEY";
        env::remove_var(name);
        let dir = std::env::temp_dir().join(format!("ob2h_cfg_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".env"),
            "# comment\nOB2H_UNRELATED=1\nOB2H_TEST_FILE_KEY=\"sk-from-file\"\n",
        )
        .unwrap();
        let (key, explicit) = resolve_llm_api_key(name, &dir);
        fs::remove_dir_all(&dir).ok();
        assert_eq!(key, "sk-from-file");
        assert!(explicit);
    }

    #[test]
    fn resolve_key_missing_name_warns_and_returns_literal() {
        // Имя нигде не найдено — фолбэк на литерал, ключ НЕ явный (разрешена harness-подмена).
        let dir = std::env::temp_dir().join("ob2h_cfg_test_no_env_file");
        let name = "OB2H_TEST_MISSING_KEY_XYZ";
        env::remove_var(name);
        assert_eq!(resolve_llm_api_key(name, &dir), (name.to_string(), false));
    }
}
