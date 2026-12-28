// Exercise the module printed by the built CLI, with OpenCode's hook API and a recording child.
import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import test from "node:test"
import { pathToFileURL } from "node:url"

const binary = resolve("target/debug/muster")
const root = mkdtempSync(join(tmpdir(), "muster-opencode-"))
const script = join(root, "muster.mjs")
const command = join(root, "muster")
const log = join(root, "calls")
const sessionID = "root-session"

test.after(() => rmSync(root, { recursive: true, force: true }))
writeFileSync(script, execFileSync(binary, ["mcp", "add", "opencode"], { cwd: root }))
writeFileSync(command, `#!/usr/bin/env node
const fs = require("node:fs")
const input = JSON.parse(fs.readFileSync(0, "utf8"))
const [, , group, cmd] = process.argv
fs.appendFileSync("calls", JSON.stringify({group, cmd, ...input}) + "\\n")
if (cmd === "context") console.log("<muster-shared-context-example>")
if (cmd === "guard" && input.tool_input.command !== "git status") {
  console.log(JSON.stringify({hookSpecificOutput:{permissionDecision:"deny",permissionDecisionReason:"claim first"}}))
}
if (cmd === "inbox") console.log(JSON.stringify(input.hook_event_name === "Stop"
  ? {decision:"block",reason:"idle mail"}
  : {hookSpecificOutput:{additionalContext:"mail"}}))
`, { mode: 0o700 })
const shadow = join(root, "earlier")
mkdirSync(join(shadow, "muster"), { recursive: true })
process.env.PATH = [shadow, root, process.env.PATH].join(":")
process.env.HOME = root
const { default: plugin } = await import(pathToFileURL(script))

function calls() {
  return readFileSync(log, "utf8").trim().split("\n").map(line => JSON.parse(line))
}

async function load() {
  const hooks = {}
  const hook = async (name, callback) => { hooks[name] = callback }
  const servers = new Map()
  const skills = new Map()
  const session = {
    hook,
    get: async ({ sessionID }) => ({
      location: { directory: root }, subpath: "nested", parentID: sessionID === "child" ? "root" : undefined,
    }),
    synthetic: async () => { throw new Error("interrupted") },
  }
  await plugin.setup({
    location: { directory: "/" }, session, tool: { hook },
    mcp: { transform: async fn => { hooks.refresh = fn; fn(servers) } },
    skill: { transform: async fn => fn({
      get: id => skills.get(id), add: skill => skills.set(skill.id, skill),
    }) },
  })
  return { hooks, servers, skills, session }
}

test("the exported plugin registers the server and skill and respects disabled servers", async () => {
  assert.equal(plugin.id, "muster")
  const { servers, skills, hooks } = await load()
  assert.deepEqual(servers.get("muster").command, [command, "mcp"])
  assert.match(skills.get("muster").content, /todo_claim/)
  for (const config of [{ ...servers.get("muster"), disabled: true }, { type: "remote" }]) {
    servers.set("muster", config)
    hooks.refresh(servers)
    assert.equal(servers.get("muster"), config)
    const messages = []
    await hooks["experimental.step"]({ sessionID, first: true, messages })
    assert.deepEqual(messages, [])
    await hooks["execute.before"]({ tool: "write", input: { path: "file" }, sessionID })
  }
})

test("the guard sees the actual directory, edit paths, move targets and shell workdir", async () => {
  const { hooks } = await load()
  const guard = hooks["execute.before"]
  const target = join(root, "other")
  const patchText = "*** Update File: file\n*** Move to: ~/other"
  for (const [tool, input, expected, path] of [
    ["write", { path: "nested/../file" }, "Write", join(root, "file")],
    ["edit", { path: "~/other" }, "Edit", target],
    ["patch", { patchText }, "apply_patch"],
    ["shell", { workdir: "~/other", command: "git push" }, "Bash"],
  ]) {
    await assert.rejects(guard({ sessionID, tool, input }), /claim first/)
    const last = calls().at(-1)
    assert.equal(last.tool_name, expected)
    assert.equal(last.cwd, tool === "shell" ? target : root)
    if (path) assert.equal(last.tool_input.file_path, path)
    if (tool === "patch") assert.equal(last.tool_input.command, patchText.replace("file", join(root, "file")).replace("~/other", target))
  }
  await guard({ sessionID, tool: "shell", input: { command: "git status" } })
  const count = calls().length
  await guard({ sessionID, tool: "read", input: {} })
  assert.equal(calls().length, count)
})

test("only the first root receives mail, with context refreshed on compaction", async () => {
  const { hooks, session } = await load()
  const step = hooks["experimental.step"]
  const idle = hooks["experimental.idle"]
  const messages = []
  await step({ sessionID, first: true, messages })
  assert.equal(messages.length, 2)
  assert.match(messages[0].text, /muster-shared-context/)
  await step({ sessionID, first: false, messages })
  assert.equal(messages.length, 3)
  assert.equal(calls().at(-1).hook_event_name, "PostToolUse")
  await hooks.compaction({ sessionID })
  await step({ sessionID, first: false, messages })
  assert.equal(messages.length, 5)
  assert.equal(calls().at(-1).source, "compact")
  assert.equal(calls().at(-1).hook_event_name, "SessionStart")
  await idle({ sessionID })
  for (const id of ["child", "second-root"]) {
    const other = await load()
    const output = []
    await other.hooks["experimental.step"]({ sessionID: id, first: true, messages: output })
    await other.hooks["experimental.idle"]({ sessionID: id })
    assert.equal(output.length, 1)
    assert.equal(calls().at(-1).cmd, "context")
  }
  await step({ sessionID, first: true, messages })
  assert.equal(messages[5].text, "idle mail")
  assert.equal(calls().at(-1).hook_event_name, "UserPromptSubmit")
  const sent = []
  session.synthetic = async input => sent.push(input)
  await idle({ sessionID })
  await idle({ sessionID })
  assert.deepEqual(sent, [{ sessionID, text: "idle mail", resume: true }])
})
