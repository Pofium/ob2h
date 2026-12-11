'use strict';
/**
 * skill-lint.js — Tier-1 skill linter for ob2h/skills/*
 * Adapted from addyosmani/agent-skills (MIT License) for ob2h two-profile catalog:
 *   - engineering profile: strict frontmatter + 6 required sections (ob2h-mcp-v2-guard, etc.)
 *   - harness profile: strict frontmatter + trigger + layout for the 20 compact IDE/harness adapters
 * Zero external dependencies (Node stdlib only).
 */

const fs = require('fs');
const path = require('path');

const MAX_DESCRIPTION_LENGTH = 1024;
const MAX_SKILL_LINES = 500;

const SPEC_FRONTMATTER_KEYS = new Set([
  'name',
  'description',
  'license',
  'compatibility',
  'metadata',
  'allowed-tools',
]);

const KEBAB_CASE = /^[a-z0-9]+(-[a-z0-9]+)*$/;

// Positive trigger regexes (EN + RU with Unicode boundaries — JS `\b` is ASCII-only)
const DESCRIPTION_TRIGGER = /\buse (this )?(when|for|before|after|during)\b|(?:^|[^\p{L}])(?:используй|загружай)(?:$|[^\p{L}])/iu;
const DESCRIPTION_TRIGGER_NEGATE = /\b(do not|don't|never) use (this )?(when|for|before|after|during)\b/i;
const DESCRIPTION_TRIGGER_NEGATE_ALL = new RegExp(DESCRIPTION_TRIGGER_NEGATE.source, 'gi');

const REQUIRED_SECTIONS = [
  ['## Overview'],
  ['## When to Use'],
  ['## Process'],
  ['## Common Rationalizations'],
  ['## Red Flags'],
  ['## Verification'],
];

// Platform-deployed variants of the canonical `ob2h` skill whose frontmatter `name`
// intentionally stays `ob2h` because hosts install them under `skills/ob2h/SKILL.md`.
const VARIANT_SKILL_NAMES = {
  dsh: 'ob2h',
  'ob2h-zcode': 'ob2h',
};

// Compact IDE/harness adapter skills in ob2h (Tier-1 frontmatter + trigger + layout;
// exempt from the 6 English engineering-skill headings).
const HARNESS_PROFILE_SKILLS = {
  'claude-code': 'Compact harness adapter for Claude Code CLI',
  codegraph: 'Compact harness adapter for CodeGraph CLI',
  codex: 'Compact harness adapter for Codex CLI',
  cursor: 'Compact harness adapter for Cursor IDE',
  deepx: 'Compact harness adapter for DeepX CLI',
  dsh: 'Deployed DSH variant of ob2h skill',
  'gemini-cli': 'Compact harness adapter for Gemini CLI / Antigravity',
  'hermes-agent': 'Compact harness adapter for Hermes Agent',
  'kilo-code': 'Compact harness adapter for Kilo Code',
  'kimi-code': 'Compact harness adapter for Kimi Code CLI',
  'mimo-code': 'Compact harness adapter for MiMo Code CLI',
  ob2h: 'Primary Hermes ob2h skill template ({{...}})',
  'ob2h-zcode': 'Deployed ZCode variant of ob2h skill',
  opencode: 'Compact harness adapter for OpenCode CLI',
  qoder: 'Compact harness adapter for Qoder IDE',
  'qwen-code': 'Compact harness adapter for Qwen Code CLI',
  'ralph-loop': 'Compact Russian Ralph Loop operational skill',
  trae: 'Compact harness adapter for Trae IDE',
  windsurf: 'Compact harness adapter for Windsurf IDE',
  zcode: 'Compact harness adapter for ZCode IDE',
};

function stripFencedCodeBlocks(content) {
  const out = [];
  let open = null;
  for (const line of content.split(/\r?\n/)) {
    if (open) {
      const close = line.match(/^[ \t]*(`{3,}|~{3,})[ \t]*$/);
      if (close && close[1][0] === open.marker && close[1].length >= open.length) {
        open = null;
      }
      out.push('');
      continue;
    }
    const start = line.match(/^[ \t]*(`{3,}|~{3,})(.*)$/);
    if (start && !(start[1][0] === '`' && start[2].includes('`'))) {
      open = { marker: start[1][0], length: start[1].length };
      out.push('');
      continue;
    }
    out.push(line);
  }
  return out.join('\n');
}

function topLevelFrontmatterKeys(content) {
  const match = content.match(/^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/);
  if (!match) return [];
  const keys = [];
  for (const line of match[1].split(/\r?\n/)) {
    const m = line.match(/^([A-Za-z0-9_-]+)\s*:/);
    if (m) keys.push(m[1]);
  }
  return keys;
}

/**
 * Parse YAML frontmatter supporting single-line and indented multiline folded scalars
 * (used by skills/ralph-loop/SKILL.md).
 */
function parseFrontmatter(content) {
  const match = content.match(/^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/);
  if (!match) return null;

  const result = {};
  let currentKey = null;
  for (const line of match[1].split(/\r?\n/)) {
    if (/^\s*#/.test(line)) continue;
    const m = line.match(/^([A-Za-z0-9_-]+)\s*:\s*(.*)$/);
    if (m) {
      currentKey = m[1];
      const raw = m[2].trim();
      result[currentKey] = raw.replace(/^['"]|['"]$/g, '');
    } else if (currentKey && /^[ \t]+\S/.test(line)) {
      result[currentKey] = `${result[currentKey]} ${line.trim()}`.trim();
    }
  }
  return result;
}

function closingQuoteIndex(value) {
  const quote = value[0];
  for (let i = 1; i < value.length; i++) {
    if (quote === '"' && value[i] === '\\') {
      i++;
    } else if (value[i] === quote) {
      if (quote === "'" && value[i + 1] === "'") {
        i++;
      } else {
        return i;
      }
    }
  }
  return -1;
}

function frontmatterYamlErrors(content) {
  const match = content.match(/^---[ \t]*\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/);
  if (!match) return [];

  const errors = [];
  const lines = match[1].split(/\r?\n/);
  lines.forEach((line, i) => {
    const lineNo = i + 2;
    if (!line.trim() || /^\s*#/.test(line)) return;
    if (/^[ ]*\t/.test(line)) {
      errors.push(`Frontmatter line ${lineNo} indents with a tab (invalid YAML)`);
      return;
    }
    if (/^[ ]+/.test(line)) return; // continuation line of folded scalar

    const colonIdx = line.indexOf(':');
    if (colonIdx === -1) return;
    const value = line.slice(colonIdx + 1).trim();
    if (!value) return;

    const quote = value[0] === '"' || value[0] === "'" ? value[0] : null;
    if (quote) {
      const close = closingQuoteIndex(value);
      if (close === -1) {
        errors.push(`Frontmatter line ${lineNo} has an unclosed quote`);
      } else if (close !== value.length - 1) {
        errors.push(`Frontmatter line ${lineNo} closes quote before end of value`);
      }
      return;
    }

    if (/^[`@%*,]/.test(value)) {
      errors.push(`Frontmatter line ${lineNo} starts unquoted value with reserved YAML char '${value[0]}'`);
      return;
    }
    if (/^[|>]\S/.test(value)) {
      errors.push(`Frontmatter line ${lineNo} has malformed block scalar header '${value[0]}'`);
      return;
    }
    if (/:(\s|$)/.test(value)) {
      errors.push(`Frontmatter line ${lineNo} has unquoted ': ' (wrap value in quotes)`);
    }
  });
  return errors;
}

function isEffectivelyEmpty(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!isEffectivelyEmpty(path.join(dir, entry.name))) return false;
    } else {
      return false;
    }
  }
  return true;
}

function lintSkillLayout(skillDir) {
  const errors = [];
  const walk = (dir, relBase) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const rel = relBase ? `${relBase}/${entry.name}` : entry.name;
      const abs = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (isEffectivelyEmpty(abs)) {
          errors.push(`Empty directory '${rel}/'`);
        } else {
          walk(abs, rel);
        }
        continue;
      }
      if (rel === 'SKILL.md' || !entry.name.endsWith('.md')) continue;
      if (!KEBAB_CASE.test(entry.name.slice(0, -'.md'.length))) {
        errors.push(`Supporting file '${rel}' is not lowercase-hyphen-separated`);
      }
    }
  };
  walk(skillDir, '');
  return errors;
}

function lintSkillContent(dirName, content) {
  const errors = [];
  const warnings = [];
  const isHarness = Object.hasOwn(HARNESS_PROFILE_SKILLS, dirName);
  const profile = isHarness ? 'harness' : 'engineering';

  const fm = parseFrontmatter(content);
  if (!fm) {
    errors.push('Missing or malformed YAML frontmatter');
    return { errors, warnings, profile };
  }

  errors.push(...frontmatterYamlErrors(content));

  for (const key of topLevelFrontmatterKeys(content)) {
    if (!SPEC_FRONTMATTER_KEYS.has(key)) {
      errors.push(`Unknown top-level frontmatter key '${key}'`);
    }
  }

  const expectedName = Object.hasOwn(VARIANT_SKILL_NAMES, dirName)
    ? VARIANT_SKILL_NAMES[dirName]
    : dirName;

  if (!fm.name) {
    errors.push("Frontmatter missing required field: 'name'");
  } else if (fm.name !== expectedName) {
    errors.push(`Frontmatter name '${fm.name}' does not match expected '${expectedName}'`);
  }

  if (!KEBAB_CASE.test(dirName)) {
    errors.push(`Directory name '${dirName}' is not kebab-case`);
  }

  if (!fm.description) {
    errors.push("Frontmatter missing required field: 'description'");
  } else {
    if (fm.description.length > MAX_DESCRIPTION_LENGTH) {
      errors.push(`Description is ${fm.description.length} chars (limit ${MAX_DESCRIPTION_LENGTH})`);
    }
    const hasTrigger = DESCRIPTION_TRIGGER.test(fm.description);
    const onlyNegated =
      hasTrigger &&
      DESCRIPTION_TRIGGER_NEGATE.test(fm.description) &&
      !fm.description.replace(DESCRIPTION_TRIGGER_NEGATE_ALL, '').match(DESCRIPTION_TRIGGER);
    if (!hasTrigger || onlyNegated) {
      errors.push("Description missing positive trigger ('Use when/for …' or RU equivalent)");
    }
  }

  if (profile === 'engineering') {
    const prose = stripFencedCodeBlocks(content);
    for (const aliases of REQUIRED_SECTIONS) {
      const found = aliases.some((h) => {
        const escaped = h.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        return new RegExp(`^${escaped}\\s*$`, 'm').test(prose);
      });
      if (!found) {
        errors.push(`Missing required engineering section: ${aliases[0]}`);
      }
    }
  }

  const lineCount = (content.match(/\n/g) || []).length;
  if (lineCount > MAX_SKILL_LINES) {
    warnings.push(`SKILL.md is ${lineCount} lines (> ${MAX_SKILL_LINES}-line context budget)`);
  }

  return { errors, warnings, profile };
}

function lintSkill(dirName, skillsDir) {
  const skillDir = path.join(skillsDir, dirName);
  const skillPath = path.join(skillDir, 'SKILL.md');
  if (!fs.existsSync(skillPath)) {
    return { errors: ['Missing SKILL.md'], warnings: [], profile: 'unknown' };
  }
  const content = fs.readFileSync(skillPath, 'utf8');
  const result = lintSkillContent(dirName, content);
  result.errors.push(...lintSkillLayout(skillDir));
  return result;
}

module.exports = {
  stripFencedCodeBlocks,
  parseFrontmatter,
  topLevelFrontmatterKeys,
  frontmatterYamlErrors,
  lintSkillContent,
  lintSkillLayout,
  lintSkill,
  VARIANT_SKILL_NAMES,
  HARNESS_PROFILE_SKILLS,
};
