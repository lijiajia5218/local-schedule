import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';

const host = execFileSync('rustc', ['-vV'], { encoding: 'utf8' }).match(/^host: (.+)$/m)[1].trim();
const binary = resolve('src-tauri/binaries/local-schedule-mcp-' + host + (process.platform === 'win32' ? '.exe' : ''));
const version = JSON.parse(readFileSync('package.json', 'utf8')).version;
mkdirSync('temp', { recursive: true });
const dir = mkdtempSync(resolve('temp', 'mcp-ci-'));
const date = '2026-12-18';
const task = { taskDate: date, startTime: '09:00', endTime: '10:00', title: 'CI check' };
const call = (name, args) => ({ method: 'tools/call', params: { name, arguments: args } });
function request(messages) {
  const input = messages.map((msg, id) => JSON.stringify({ jsonrpc: '2.0', id, ...msg })).join('\n') + '\n';
  const output = execFileSync(binary, ['--data-dir', dir], { input, encoding: 'utf8', timeout: 15000 });
  const replies = output.trim().split(/\r?\n/).map(line => JSON.parse(line));
  assert.equal(replies.length, messages.length);
  return replies.map(({ id, error, result }, index) => {
    assert.equal(id, index);
    assert.equal(error, undefined);
    return result;
  });
}
try {
  const init = { method: 'initialize', params: { protocolVersion: '2025-03-26' } };
  const [hello, list, saved, rejected] = request([
    init, { method: 'tools/list' }, call('upsert_daily_task', task), call('upsert_daily_task', task),
  ]);
  assert.equal(hello.serverInfo.version, version);
  assert.equal(new Set(list.tools.map(tool => tool.name)).size, 12);
  assert.ok(!saved.isError);
  assert.equal(rejected.isError, true);
  const id = JSON.parse(saved.content[0].text).id;
  assert.ok(id);
  assert.equal(JSON.parse(rejected.content[0].text).conflicts[0].id, id);
  const [, result] = request([init, call('get_schedule_range', { startDate: date, endDate: date })]);
  assert.ok(!result.isError);
  assert.ok(result.content[0].text.includes(id));
  console.log('MCP stdio and SQLite persistence passed');
} finally {
  rmSync(dir, { recursive: true, force: true });
}
