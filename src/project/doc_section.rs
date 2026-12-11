//! Ф81.1 (omnes-improvements, S5): живое чтение секции Markdown с диска (`doc_section`).
//!
//! Читает секцию от совпавшего ATX-заголовка до следующего заголовка того же или
//! более высокого уровня, уважая YAML frontmatter и CommonMark fenced code blocks
//! (`` ``` `` / `~~~`). Не хранит тело в SQLite (нулевое устаревание), проверяет
//! path confinement внутри корня проекта и прогоняет результат через `redact_for_capture`.

use std::path::Path;

use crate::db::Database;
use crate::lifecycle::redact::redact_for_capture;

/// Нормализовать заголовок для сравнения (снять ведущие `#` и крайние пробелы).
fn normalize_heading(h: &str) -> String {
    h.trim().trim_start_matches('#').trim().trim_end_matches('#').trim().to_string()
}

/// Проверить, открывает ли строка CommonMark fenced code block; возвращает `(marker, len)`.
fn parse_fence_open(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|&c| c == first).count();
    if len < 3 {
        return None;
    }
    // CommonMark: info string после backtick-fence не может содержать backtick
    let info = &trimmed[len..];
    if first == '`' && info.contains('`') {
        return None;
    }
    Some((first, len))
}

/// Проверить, закрывает ли строка открытый fence `(marker, min_len)`.
fn is_fence_close(line: &str, marker: char, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return false;
    }
    let len = trimmed.chars().take_while(|&c| c == marker).count();
    len >= min_len && trimmed[len..].trim().is_empty()
}

/// Разобрать ATX-заголовок (`^#{1,6}\s+title`); возвращает `(level, clean_title)`.
fn parse_atx_heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 || !trimmed.starts_with('#') {
        return None;
    }
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let title = rest.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        return None;
    }
    Some((level, title.to_string()))
}

/// Извлечь секцию Markdown по заголовку.
/// Возвращает `Ok(section_text)` либо `Err(available_headings)` при отсутствии совпадения.
pub fn extract_markdown_section(content: &str, heading: &str) -> Result<String, Vec<String>> {
    let want = normalize_heading(heading);
    let want_lower = want.to_lowercase();
    let lines: Vec<&str> = content.lines().collect();

    // Пропуск YAML frontmatter (`---` на первой строке до закрывающего `---` или `...`)
    let mut start_idx = 0usize;
    if lines.first().map(|l| l.trim()) == Some("---") {
        for (i, line) in lines.iter().enumerate().skip(1) {
            let t = line.trim();
            if t == "---" || t == "..." {
                start_idx = i + 1;
                break;
            }
        }
    }

    // Проход 1: собрать все ATX-заголовки вне code fences (line_idx, level, title)
    let mut headings: Vec<(usize, usize, String)> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for (i, line) in lines.iter().enumerate().skip(start_idx) {
        if let Some((m, len)) = fence {
            if is_fence_close(line, m, len) {
                fence = None;
            }
            continue;
        }
        if let Some(open) = parse_fence_open(line) {
            fence = Some(open);
            continue;
        }
        if let Some((level, title)) = parse_atx_heading(line) {
            headings.push((i, level, title));
        }
    }

    if want.is_empty() {
        return Err(headings.into_iter().map(|(_, _, t)| t).collect());
    }

    // Приоритет совпадения: точное → case-insensitive точное → case-insensitive подстрока
    let matched_pos = headings
        .iter()
        .position(|(_, _, t)| t == &want)
        .or_else(|| headings.iter().position(|(_, _, t)| t.to_lowercase() == want_lower))
        .or_else(|| {
            headings
                .iter()
                .position(|(_, _, t)| t.to_lowercase().contains(&want_lower))
        });

    let Some(pos) = matched_pos else {
        return Err(headings.into_iter().map(|(_, _, t)| t).collect());
    };

    let (sec_start, sec_level, _) = &headings[pos];
    let sec_end = headings
        .iter()
        .skip(pos + 1)
        .find(|(_, lvl, _)| *lvl <= *sec_level)
        .map(|(idx, _, _)| *idx)
        .unwrap_or(lines.len());

    Ok(lines[*sec_start..sec_end].join("\n").trim_end().to_string())
}

/// Убрать Windows verbatim-префикс `\\?\` / `//?/` перед canonicalize/сравнением.
fn strip_verbatim(p: &Path) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\").or_else(|| s.strip_prefix("//?/")) {
        std::path::PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

/// Прочитать секцию Markdown-документа внутри `project_root` с confinement и редактированием секретов.
pub fn read_doc_section(
    project_root: &Path,
    rel_path: &str,
    heading: &str,
    db: &Database,
) -> anyhow::Result<String> {
    let trimmed_path = rel_path.trim();
    if trimmed_path.is_empty() || trimmed_path.contains('\0') {
        anyhow::bail!("path обязателен и не должен содержать NUL");
    }
    let req_path = Path::new(trimmed_path);
    if req_path.is_absolute()
        || req_path
            .components()
            .any(|c| matches!(c, std::path::Component::Prefix(_) | std::path::Component::RootDir))
    {
        anyhow::bail!("path должен быть относительным внутри корня проекта: {trimmed_path}");
    }

    let root_clean = strip_verbatim(project_root);
    let canon_root = std::fs::canonicalize(&root_clean)
        .map_err(|e| anyhow::anyhow!("корень проекта недоступен ({}): {e}", root_clean.display()))?;
    let target = canon_root.join(req_path);
    let canon_target = std::fs::canonicalize(&target)
        .map_err(|_| anyhow::anyhow!("файл не найден: {trimmed_path}"))?;

    if !canon_target.starts_with(&canon_root) {
        anyhow::bail!(
            "путь выходит за пределы корня проекта (path traversal запрещён): {trimmed_path}"
        );
    }
    if !canon_target.is_file() {
        anyhow::bail!("путь не является файлом: {trimmed_path}");
    }

    let content = std::fs::read_to_string(&canon_target)
        .map_err(|e| anyhow::anyhow!("не удалось прочитать {trimmed_path}: {e}"))?;

    match extract_markdown_section(&content, heading) {
        Ok(section) => Ok(redact_for_capture(db, &section)),
        Err(available) => {
            let hint = if available.is_empty() {
                "в файле нет ATX-заголовков".to_string()
            } else {
                let preview: Vec<&str> = available.iter().take(12).map(|s| s.as_str()).collect();
                format!("доступные заголовки: {}", preview.join(" | "))
            };
            anyhow::bail!("заголовок «{heading}» не найден в {trimmed_path} [{hint}]")
        }
    }
}
