import test from 'node:test'
import assert from 'node:assert/strict'
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import http from 'node:http'
import os from 'node:os'
import path from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { RpcProcess } from '../rpc.mjs'
import { toolGate } from '../tools.mjs'
import { inspectWorkspace } from '../harness/workspace.mjs'

const server = new URL('../../mcp/server.mjs', import.meta.url).pathname

/** The real MCP server in a scratch workspace; `cli` is the body of a stand-in simrep executable. */
async function start(t, cli = '', env = {}) {
  const root = await mkdtemp(path.join(os.tmpdir(), 'simrep-mcp-'))
  t.after(() => rm(root, { recursive: true, force: true }))
  const bin = path.join(root, 'simrep.mjs')
  await writeFile(bin, `#!${process.execPath}\n${cli}\n`)
  await chmod(bin, 0o755)
  await writeFile(path.join(root, 'lens.pa'), 'x')
  const mcp = new RpcProcess(process.execPath, [server], { env: { PATH: process.env.PATH, SIMREP_WORKSPACE: root, SIMREP_BIN: bin, ...env } })
  t.after(() => mcp.close())
  return { root, mcp, call: (name, args) => mcp.request('tools/call', { name, arguments: args }) }
}
const alive = pid => { try { process.kill(pid, 0); return true } catch { return false } }

test('a client that closes stdin leaves no simulator running', { skip: process.platform === 'win32' }, async t => {
  const { root, mcp, call } = await start(t, `import { writeFileSync } from 'node:fs'
writeFileSync('pid', String(process.pid)); setTimeout(() => {}, 60_000)`)
  call('pa_info', { file: 'lens.pa' }).catch(() => {})
  let pid = 0
  for (let i = 0; i < 200 && !pid; i++) { await delay(50); pid = Number(await readFile(path.join(root, 'pid'), 'utf8').catch(() => 0)) }
  assert.ok(pid && alive(pid))
  t.after(() => { if (alive(pid)) process.kill(pid, 'SIGKILL') })
  mcp.child.stdin.end()
  for (let i = 0; i < 100 && alive(pid); i++) await delay(50)
  assert.equal(alive(pid), false)
})

test('CSV standard deviation keeps its digits for a narrow distribution far from zero', async t => {
  const { root, call } = await start(t)
  // 40 us arrivals 2e-7 us apart: std = 1e-7 us.
  const rows = Array.from({ length: 1000 }, (_, i) => `${i},${i % 2 ? '40.0000002' : '40.0000000'}`)
  await writeFile(path.join(root, 'fly.csv'), ['ion,tof_us', ...rows].join('\n'))
  const { numeric } = JSON.parse((await call('read_csv_summary', { path: 'fly.csv' })).content[0].text)
  assert.ok(Math.abs(numeric.tof_us.std / 1e-7 - 1) < 1e-3, `std ${numeric.tof_us.std}`)
  assert.ok(Math.abs(numeric.tof_us.mean - 40.0000001) < 1e-12)
})

test('a character split between two output chunks survives', async t => {
  const { call } = await start(t, `const b = Buffer.from(JSON.stringify({ output_paths: ['렌즈.pa'] })), at = b.indexOf(Buffer.from('렌')) + 1
process.stdout.write(b.subarray(0, at)); setTimeout(() => process.stdout.write(b.subarray(at)), 100)`)
  const result = await call('pa_info', { file: 'lens.pa' })
  assert.deepEqual(JSON.parse(result.content[0].text).output_paths, ['렌즈.pa'])
})

test('the approval shows tool arguments intact when they arrive in pieces', async t => {
  const seen = []
  const gate = await toolGate('/w', async (_name, args) => { seen.push(args); return false }, () => {})
  t.after(() => gate.close())
  const body = Buffer.from(JSON.stringify({ type: 'call', callId: 'c', name: 'gem2pa', arguments: { input: '렌즈.gem' } }))
  const at = body.indexOf(Buffer.from('렌')) + 1
  await new Promise((resolve, reject) => {
    const req = http.request(gate.config.env.SIMREP_AI_GATE, { method: 'POST', headers: { authorization: `Bearer ${gate.config.env.SIMREP_AI_GATE_KEY}` } }, res => { res.resume(); res.on('end', resolve) })
    req.on('error', reject)
    req.write(body.subarray(0, at)); setTimeout(() => req.end(body.subarray(at)), 100)
  })
  assert.deepEqual(seen, [{ input: '렌즈.gem' }])
})

test('an unreadable folder does not hide the rest of the workspace', { skip: process.platform === 'win32' || process.getuid?.() === 0 }, async t => {
  const root = await mkdtemp(path.join(os.tmpdir(), 'simrep-inventory-'))
  await mkdir(path.join(root, 'a-locked'))
  await writeFile(path.join(root, 'lens.gem'), '')
  await chmod(path.join(root, 'a-locked'), 0)
  t.after(async () => { await chmod(path.join(root, 'a-locked'), 0o700); await rm(root, { recursive: true, force: true }) })
  assert.deepEqual((await inspectWorkspace(root)).files.map(file => file.path), ['lens.gem'])
})

// objective: (x - 2)^2, read back from the model the search wrote; every solve waits while `slow` exists.
const SOLVER = `import fs from 'node:fs'
const a = process.argv.slice(2), at = k => a[a.indexOf(k) + 1]
if (a.includes('refine-geometry')) {
  while (fs.existsSync('slow')) await new Promise(r => setTimeout(r, 20))
  const out = at('--out')
  fs.writeFileSync(out + '.pa0', fs.readFileSync(at('refine-geometry')))
  console.log(JSON.stringify({ converged: true, compute_ms: 1 }))
} else {
  const x = Number(fs.readFileSync(a.find(v => v.endsWith('.pa0')), 'utf8'))
  fs.writeFileSync(at('--output'), 'ion,tof_us\\n1,1\\n')
  console.log(JSON.stringify({ arrivals: 1, arrival_tof_us: { mean: (x - 2) ** 2 }, compute_ms: 1 }))
}`
const search = { template: 'template.gem', electrodes: ['1=1:0'], out: 'search', method: 'grid',
  objective: { kind: 'flight_scalar', key: 'arrival_tof_us.mean', fly: { particles: 'ions.ion', plane: [1, 0, 0, 1], duration_us: 1 } } }
async function searchable(t, env) {
  const mcp = await start(t, SOLVER, env)
  await writeFile(path.join(mcp.root, 'template.gem'), '{{x}}')
  await writeFile(path.join(mcp.root, 'ions.ion'), 'fixture')
  const run = async args => { const r = await mcp.call('optimize_design', args); assert.equal(r.isError, false, r.content[0].text); return JSON.parse(r.content[0].text) }
  return { root: mcp.root, run }
}

test('a design whose evaluation ran out of time is evaluated on resume, not kept as infeasible', async t => {
  const { root, run } = await searchable(t, { SIMREP_MCP_TIMEOUT_S: '3' })
  await writeFile(path.join(root, 'slow'), '')
  const args = { ...search, parameters: [{ name: 'x', min: 2, max: 3, initial: 2, step: 1 }] }
  const first = await run(args)
  assert.equal(first.timeout, true)
  assert.equal(first.best_parameters, null)
  await rm(path.join(root, 'slow'))
  const resumed = await run(args)
  assert.deepEqual(resumed.best_parameters, { x: 2 })
  assert.deepEqual(resumed.history.map(e => e.objective), [0, 1])
})

test('a grid search reaches the end of a range its step divides', async t => {
  const { run } = await searchable(t, {})
  const { history } = await run({ ...search, parameters: [{ name: 'x', min: 0, max: 0.3, initial: 0, step: 0.1 }] })
  assert.deepEqual(history.map(e => Number(e.parameters.x.toFixed(6))), [0, 0.1, 0.2, 0.3])
})

test('a grid search that evaluated every point is complete, not out of budget', async t => {
  const { run } = await searchable(t, {})
  const args = { ...search, parameters: [{ name: 'x', min: 0, max: 0.3, initial: 0, step: 0.1 }] }
  const cut = await run({ ...args, budget: 3 })
  assert.deepEqual([cut.verdict, cut.converged, cut.history.length], ['budget_exhausted', false, 3])
  const all = await run({ ...args, budget: 4 })
  assert.deepEqual([all.verdict, all.converged, all.history.length], ['grid_complete', false, 4])
  assert.match(all.recommendation_note, /best grid point/)
})

test('a grid search that ran out of time or was cut at 101 points per axis is not complete', async t => {
  const { root, run } = await searchable(t, { SIMREP_MCP_TIMEOUT_S: '3' })
  const long = await run({ ...search, out: 'long', budget: 100, parameters: [{ name: 'x', min: 0, max: 200, initial: 0, step: 1 }] })
  assert.equal(long.verdict, 'budget_exhausted')
  await writeFile(path.join(root, 'slow'), '')
  const late = await run({ ...search, out: 'late', parameters: [{ name: 'x', min: 2, max: 2.5, initial: 2, step: 1 }] })
  assert.deepEqual([late.verdict, late.timeout], ['budget_exhausted', true])
})
