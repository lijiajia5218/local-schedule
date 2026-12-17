#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');

function parseTargetArg(argv) {
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--target' && i + 1 < argv.length) {
      return argv[i + 1].trim();
    }
    if (arg.startsWith('--target=')) {
      return arg.slice('--target='.length).trim();
    }
  }
  return '';
}

function detectHostTriple() {
  const out = execFileSync('rustc', ['-vV'], {
    cwd: repoRoot,
    encoding: 'utf8',
  });
  const match = out.match(/^host:\s*(.+)$/m);
  if (!match) {
    throw new Error('Unable to detect host target triple from `rustc -vV`.');
  }
  return match[1].trim();
}

const explicitTarget =
  parseTargetArg(process.argv.slice(2)) ||
  (process.env.TAURI_ENV_TARGET_TRIPLE || '').trim() ||
  (process.env.CARGO_BUILD_TARGET || '').trim();

const hostTriple = detectHostTriple();
const targetTriple = explicitTarget || hostTriple;
const isWindowsTarget = targetTriple.includes('windows');
const ext = isWindowsTarget ? '.exe' : '';

const cargoArgs = ['build', '--locked', '-p', 'local-schedule-mcp', '--release'];
if (explicitTarget && explicitTarget !== hostTriple) {
  cargoArgs.push('--target', explicitTarget);
}

console.log(`[build-mcp-sidecar] Building local-schedule-mcp for ${targetTriple}...`);
execFileSync('cargo', cargoArgs, {
  cwd: repoRoot,
  stdio: 'inherit',
});

const builtBinary =
  explicitTarget && explicitTarget !== hostTriple
    ? path.join(repoRoot, 'target', explicitTarget, 'release', `local-schedule-mcp${ext}`)
    : path.join(repoRoot, 'target', 'release', `local-schedule-mcp${ext}`);

if (!fs.existsSync(builtBinary)) {
  throw new Error(`[build-mcp-sidecar] Compiled binary not found at: ${builtBinary}`);
}

const binariesDir = path.join(repoRoot, 'src-tauri', 'binaries');
fs.mkdirSync(binariesDir, { recursive: true });

const destBinary = path.join(binariesDir, `local-schedule-mcp-${targetTriple}${ext}`);
fs.copyFileSync(builtBinary, destBinary);
if (!isWindowsTarget) {
  fs.chmodSync(destBinary, 0o755);
}

console.log(`[build-mcp-sidecar] Staged sidecar -> ${path.relative(repoRoot, destBinary)}`);
