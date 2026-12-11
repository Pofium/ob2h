# Specs: Bench Gate, Multi-Hop Golden & U-PPR Config (Фаза 82)

## S-82.1 · Расширенный `tests/fixtures/graph_golden.jsonl` (20–25 multi-hop кейсов)

- **GIVEN** детерминированная граф-фикстура в `tests/fixtures/graph_golden.jsonl` + общий seed-билдер,
- **WHEN** запускаются `tests/test_graph_golden.rs` и `ob2h bench all --json`,
- **THEN**:
  1. Набор содержит **24 кейса**: прямые сиды, 1-hop, 2-hop и 3-hop маршруты по всем ключевым типам рёбер (`CALLS`, `IMPLEMENTS`, `CO_CHANGES_WITH`, `QUERIES_TABLE`, `EXPLAINS`/`Rationale`) + шум-хаб и `SUPERSEDED`-ловушка;
  2. `ob2h bench all --json` включает секцию `graph_golden` с полями `cases`, `multi_hop_recall_at_10`, `mrr`, `p95_ms`, `gate_pass`;
  3. На дефолтных весах выполняется гейт `multi_hop_recall@10 >= 0.85`, `superseded_leaked == 0`, `p95_ms <= 50.0`.

## S-82.2 · `OB2H_BENCH_GATE` on-by-default и ретрай на таймауте

- **GIVEN** `Settings::from_env()` и наличие/отсутствие файла `data/bench/golden.jsonl`,
- **WHEN** переменная `OB2H_BENCH_GATE` не задана,
- **THEN** `bench_gate_enabled` автоматически становится `true`, если `data_dir/bench/golden.jsonl` существует, и `false`, если файла нет;
- **WHEN** задано `OB2H_BENCH_GATE=0` (или `false`),
- **THEN** гейт принудительно выключен (kill-switch) даже при наличии `golden.jsonl`.

- **GIVEN** ночной прогон `bench_gate::run_gate` на `QUICK_CASES = 15` превышает `bench_gate_timeout_ms`,
- **WHEN** первый запуск истекает по таймауту,
- **THEN** выполняется ровно **1 автоматический ретрай** на урезанном наборе `QUICK_CASES_RETRY = 8` (с тем же бюджетом `bench_gate_timeout_ms`);
- **AND** если ретрай успевает — выносится обычный вердикт (`pass` / `first_run` / `rollback`) с записью `cases: 8` и пометкой `retried: true`;
- **AND** если ретрай тоже истекает по таймауту — возвращается `outcome: "timeout"` **без** отката и без перезаписи `bench:last` (инвариант `timeout ≠ rollback` сохранён).

## S-82.3 · Внешний конфиг `PprWeightsConfig` (`OB2H_PPR_WEIGHTS_FILE`)

- **GIVEN** структура `PprWeightsConfig` (TOML и JSON через существующие крейты `toml` и `serde_json`) с полями:
  - `damping` (дефолт `0.85`, кламп `[0.5, 0.85]`)
  - `cap_access` (дефолт `3.0`)
  - `lambda_memory` (дефолт `0.015`)
  - `edge_type_weights` (карта `kind -> f64`, дефолт = `DEFAULT_PPR_WEIGHTS`)
  - `elbow_ratio` (дефолт `0.15`)
  - `elbow_drop_ratio` (дефолт `0.50`)
  - `working_set_boost` (дефолт `1.20`)
  - `rrf_k` (дефолт `60.0`)
- **WHEN** `OB2H_PPR_WEIGHTS_FILE` не задан,
- **THEN** все значения побитово совпадают с текущими константами `pagerank.rs` / `repomap.rs` / `rrf.rs` (нулевая регрессия).
- **WHEN** задан `OB2H_PPR_WEIGHTS_FILE=<path.(toml|json)>`,
- **THEN** конфиг парсится, валидируется (отрицательные/NaN/бесконечные значения отклоняются с понятным warning/ошибкой, недостающие поля берутся из дефолтов) и применяется в `U-PPR`, `apply_elbow_cutoff`, `apply_working_set_boost`, `rrf_merge` и `ob2h bench all`.

## S-82.4 · Совместимость с `Ralph Optimize` (`composite_score`)

- **GIVEN** запуск `ob2h bench all --json` (с `OB2H_PPR_WEIGHTS_FILE=ppr_weights.toml` или дефолтами),
- **WHEN** вычислены секции `search` (если есть `golden.jsonl`) и `graph_golden` (всегда),
- **THEN** JSON-отчёт содержит поле `optimize`:
  ```json
  {
    "composite_score": 0.0,
    "formula": "0.5*recall@5 + 0.3*mrr + 0.2*multi_hop_recall@10",
    "p95_ms": 0.0,
    "floor_guard_ok": true
  }
  ```
  (при отсутствии персонального `golden.jsonl` используются `graph_golden.recall@5` и `graph_golden.mrr`, что фиксируется в поле `"source": "graph_golden"` — автономный CI-прогон работает на любой чистой машине).
