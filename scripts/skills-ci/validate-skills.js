#!/usr/bin/env node
/**
 * validate-skills.js — Tier-1 skill validator for ob2h/skills/*
 * Adapted from addyosmani/agent-skills (MIT License).
 * Exit code: 0 = pass, 1 = one or more errors.
 */

'use strict';

const fs = require('fs');
const path = require('path');
const { lintSkill } = require('./lib/skill-lint');

const REPO_ROOT = path.resolve(__dirname, '..', '..');
const SKILLS_DIR = path.join(REPO_ROOT, 'skills');

function main() {
  if (!fs.existsSync(SKILLS_DIR)) {
    console.error(`ERROR: skills directory not found at ${SKILLS_DIR}`);
    process.exit(1);
  }

  const skillDirs = fs
    .readdirSync(SKILLS_DIR)
    .filter((d) => fs.statSync(path.join(SKILLS_DIR, d)).isDirectory())
    .sort();

  let totalErrors = 0;
  let totalWarnings = 0;

  for (const dirName of skillDirs) {
    const { errors, warnings, profile } = lintSkill(dirName, SKILLS_DIR);
    totalErrors += errors.length;
    totalWarnings += warnings.length;

    if (errors.length === 0 && warnings.length === 0) {
      console.log(`  OK  ${dirName} [${profile}]`);
    } else {
      const icon = errors.length > 0 ? '  FAIL' : '  WARN';
      console.log(`${icon} ${dirName} [${profile}]`);
      for (const msg of errors) console.log(`       ERROR: ${msg}`);
      for (const msg of warnings) console.log(`       WARN:  ${msg}`);
    }
  }

  const status = totalErrors > 0 ? 'FAILED' : totalWarnings > 0 ? 'PASSED WITH WARNINGS' : 'PASSED';
  console.log(
    `\n${skillDirs.length} skills checked — ${totalErrors} error(s), ${totalWarnings} warning(s) — ${status}`,
  );
  if (totalErrors > 0) process.exit(1);
}

try {
  main();
} catch (err) {
  console.error(`ERROR: validate-skills failed: ${err.message}`);
  process.exit(1);
}
