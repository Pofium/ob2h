#!/usr/bin/env node
/**
 * run-evals.js — Tier-2 deterministic skill routing collision checker for ob2h/skills/*
 * Adapted from addyosmani/agent-skills (MIT License).
 * Zero external dependencies. Fails CI if pairwise cosine similarity >= 0.75.
 */

'use strict';

const fs = require('fs');
const path = require('path');
const { parseFrontmatter, VARIANT_SKILL_NAMES } = require('./lib/skill-lint');

const REPO_ROOT = path.resolve(__dirname, '..', '..');
const SKILLS_DIR = path.join(REPO_ROOT, 'skills');

const COLLISION_WARN = 0.5;
const COLLISION_ERROR = 0.75;

const STOP = new Set([
  'a', 'an', 'and', 'any', 'are', 'as', 'at', 'be', 'before', 'by', 'for',
  'from', 'in', 'into', 'is', 'it', 'its', 'my', 'need', 'needs', 'of', 'on',
  'or', 'our', 'so', 'that', 'the', 'them', 'this', 'to', 'use', 'want',
  'we', 'when', 'with', 'you', 'your', 'help', 'me', 'i', 'machine', 'via',
  'для', 'или', 'при', 'его', 'как', 'что', 'это', 'все', 'без', 'под',
]);

const TOKEN_ALIASES = new Map(
  Object.entries({
    doc: 'document',
    docs: 'document',
    config: 'configuration',
    configs: 'configuration',
    auth: 'authenticate',
    authentication: 'authenticate',
    repo: 'repository',
    repos: 'repository',
    dep: 'dependency',
    deps: 'dependency',
  }),
);

const SHORT_TERMS = new Set(['ui', 'ux', 'ci', 'cd', 'pr', 'db', 'qa', 'mcp', 'ast']);

function stem(t) {
  if (!/^[a-z0-9]+$/.test(t)) return t;
  if (t.length > 10 && /ifications?$/.test(t)) t = t.replace(/ications?$/, 'i');
  for (const suf of ['ally', 'ing', 'ations', 'ation', 'ed', 'es', 'al']) {
    if (t.length > suf.length + 3 && t.endsWith(suf)) {
      t = t.slice(0, -suf.length);
      break;
    }
  }
  if (t.length > 3 && t.endsWith('s') && !t.endsWith('ss')) t = t.slice(0, -1);
  if (t.length > 4 && t.endsWith('e')) t = t.slice(0, -1);
  if (t.length > 4 && t[t.length - 1] === t[t.length - 2] && !'aeiou'.includes(t[t.length - 1])) {
    t = t.slice(0, -1);
  }
  if (t.length > 3 && t.endsWith('y')) t = t.slice(0, -1) + 'i';
  return t;
}

function tokenize(text) {
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s-]/gu, ' ')
    .split(/[\s-]+/)
    .filter((t) => (t.length > 2 || SHORT_TERMS.has(t)) && !STOP.has(t))
    .map((t) => stem(TOKEN_ALIASES.get(t) || t));
}

function termFreq(tokens) {
  const tf = new Map();
  for (const t of tokens) tf.set(t, (tf.get(t) || 0) + 1);
  return tf;
}

function buildCorpus(skills) {
  const docs = new Map();
  for (const s of skills) {
    const dirTokens = tokenize(s.dir.replace(/-/g, ' '));
    const tokens = [...dirTokens, ...dirTokens, ...tokenize(s.description)];
    docs.set(s.dir, termFreq(tokens));
  }
  const df = new Map();
  for (const tf of docs.values()) {
    for (const term of tf.keys()) df.set(term, (df.get(term) || 0) + 1);
  }
  const n = docs.size;
  const idf = (term) => Math.log(1 + n / (1 + (df.get(term) || 0)));
  return { docs, idf };
}

function vec(tf, idf) {
  const v = new Map();
  for (const [term, f] of tf) v.set(term, f * idf(term));
  return v;
}

function cosine(a, b) {
  let dot = 0;
  let na = 0;
  let nb = 0;
  for (const [t, w] of a) {
    na += w * w;
    const bw = b.get(t);
    if (bw) dot += w * bw;
  }
  for (const w of b.values()) nb += w * w;
  if (!na || !nb) return 0;
  return dot / (Math.sqrt(na) * Math.sqrt(nb));
}

function loadSkills() {
  const skills = [];
  for (const dir of fs.readdirSync(SKILLS_DIR).sort()) {
    const file = path.join(SKILLS_DIR, dir, 'SKILL.md');
    if (!fs.existsSync(file)) continue;
    const fm = parseFrontmatter(fs.readFileSync(file, 'utf8'));
    if (!fm || !fm.name || !fm.description) continue;
    skills.push({ dir, name: fm.name.trim(), description: fm.description.trim() });
  }
  return skills;
}

function sameVariantFamily(a, b) {
  const famA = Object.hasOwn(VARIANT_SKILL_NAMES, a.dir) ? VARIANT_SKILL_NAMES[a.dir] : a.dir;
  const famB = Object.hasOwn(VARIANT_SKILL_NAMES, b.dir) ? VARIANT_SKILL_NAMES[b.dir] : b.dir;
  return famA === famB;
}

function runCollisions() {
  const skills = loadSkills();
  const corpus = buildCorpus(skills);
  const vecs = new Map();
  for (const s of skills) {
    vecs.set(s.dir, vec(corpus.docs.get(s.dir), corpus.idf));
  }

  let errors = 0;
  let warnings = 0;
  let maxSim = 0;
  let maxPair = '';

  for (let i = 0; i < skills.length; i++) {
    for (let j = i + 1; j < skills.length; j++) {
      const a = skills[i];
      const b = skills[j];
      if (sameVariantFamily(a, b)) continue; // deployed platform variants of the same skill
      const sim = cosine(vecs.get(a.dir), vecs.get(b.dir));
      if (sim > maxSim) {
        maxSim = sim;
        maxPair = `${a.dir} <-> ${b.dir}`;
      }
      if (sim >= COLLISION_ERROR) {
        console.log(`  FAIL collision: ${a.dir} <-> ${b.dir} cosine=${sim.toFixed(3)} (>= ${COLLISION_ERROR})`);
        errors++;
      } else if (sim >= COLLISION_WARN) {
        console.log(`  WARN overlap:   ${a.dir} <-> ${b.dir} cosine=${sim.toFixed(3)} (>= ${COLLISION_WARN})`);
        warnings++;
      }
    }
  }

  console.log(
    `Tier-2 collision check across ${skills.length} skills: max cosine=${maxSim.toFixed(3)} (${maxPair || 'n/a'}), ${errors} error(s), ${warnings} warning(s)`,
  );
  if (errors > 0) process.exit(1);
}

runCollisions();
