// OpenCode 2 server plugin. Regenerate with muster mcp add opencode.
import { execFile } from "node:child_process"
import { accessSync, constants, statSync } from "node:fs"
import { homedir } from "node:os"
import { delimiter, isAbsolute, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const name = "muster"
const skill = /* muster skill */ null
const hookTimeout = 5000
const maxReply = 256 * 1024
const maxSessions = 128
// The MCP agent marker belongs to the server PID, even across plugin instances.
const mailbox = Symbol.for("muster.opencode.mailbox")
const patchFile = /^(\*\*\* (?:Add File|Update File|Delete File|Move to): )(.+)$/gm

// Resolve once, before changing directory. A relative PATH entry could run project code.
function executable() {
  for (const dir of (process.env.PATH ?? "").split(delimiter)) {
    if (!isAbsolute(dir)) continue
    const path = resolve(dir, name)
    try {
      accessSync(path, constants.X_OK)
      if (statSync(path).isFile()) return path
    } catch {
      // Try the next PATH entry.
    }
  }
}

const binary = executable()

// No shell interpolation. A missing binary, timeout or broken pipe must leave the session usable.
function run(command, input, cwd) {
  return new Promise((done) => {
    const child = execFile(binary, ["mcp", command], {
      cwd, timeout: hookTimeout, killSignal: "SIGKILL", maxBuffer: maxReply,
    }, (error, stdout) => done(error ? "" : stdout.trimEnd()))
    child.stdin.on("error", () => done(""))
    child.stdin.end(JSON.stringify(input))
  }).catch(() => "")
}

async function reply(command, input, cwd) {
  const text = await run(command, input, cwd)
  try {
    return text ? JSON.parse(text) : undefined
  } catch {
    return undefined
  }
}

function absolute(cwd, path) {
  if (typeof path !== "string") return cwd
  if (path === "~" || path.startsWith("~/")) return resolve(homedir(), "." + path.slice(1))
  return resolve(cwd, path)
}

// The Rust guard owns policy. Translate only OpenCode's tool arguments and local paths.
const calls = new Map([
  ["shell", (input, cwd) => ({
    tool_name: "Bash", tool_input: { command: input.command }, cwd: absolute(cwd, input.workdir),
  })],
  ["edit", (input, cwd) => ({
    tool_name: "Edit", cwd,
    tool_input: {
      file_path: absolute(cwd, input.path), old_string: input.oldString,
      new_string: input.newString, replace_all: input.replaceAll,
    },
  })],
  ["write", (input, cwd) => ({
    tool_name: "Write", cwd,
    tool_input: { file_path: absolute(cwd, input.path), content: input.content },
  })],
  ["patch", (input, cwd) => ({
    tool_name: "apply_patch", cwd,
    tool_input: {
      command: typeof input.patchText === "string" ? input.patchText.replace(
        patchFile, (_, head, path) => head + absolute(cwd, path.trim()),
      ) : undefined,
    },
  })],
])

class MusterHooks {
  // One plugin instance can see many conversations, including child sessions.
  sessions = new Map()
  enabled = false

  constructor(ctx) {
    this.ctx = ctx
  }

  async session(sessionID) {
    const info = await this.ctx.session.get({ sessionID }).catch(() => undefined)
    const directory = info?.location?.directory
    if (!directory || !isAbsolute(directory)) return
    return { cwd: directory, child: Boolean(info.parentID) }
  }

  async guard({ tool, input, sessionID }) {
    const translate = calls.get(tool)
    if (!this.enabled || !translate || !input) return
    const session = await this.session(sessionID)
    const cwd = session?.cwd ?? this.ctx.location.directory
    const call = translate(input, cwd)
    const result = await reply("guard", {
      hook_event_name: "PreToolUse", session_id: sessionID, ...call,
    }, cwd)
    const verdict = result?.hookSpecificOutput
    if (verdict?.permissionDecision === "deny" && typeof verdict.permissionDecisionReason === "string") {
      throw new Error(verdict.permissionDecisionReason)
    }
  }

  // Step messages enter history as user text, including the original untrusted-data fences.
  async step({ sessionID, first, messages }) {
    if (!this.enabled) return
    const session = await this.session(sessionID)
    if (!session || !this.enabled) return
    const { cwd, child } = session
    if (!child) process[mailbox] ??= { sessionID }
    const owner = process[mailbox]
    const previous = this.sessions.get(sessionID)
    const start = !previous || previous.cwd !== cwd
    const state = start ? { cwd } : previous
    this.sessions.delete(sessionID)
    this.sessions.set(sessionID, state)
    if (this.sessions.size > maxSessions) this.sessions.delete(this.sessions.keys().next().value)
    if (first) state.continued = false
    const source = start ? "startup" : "compact"
    const refresh = start || state.compacted
    if (refresh || !state.context) {
      const text = await run("context", { session_id: sessionID, source }, cwd)
      state.context = Boolean(text)
      if (text) messages.push({ text })
      state.compacted = false
    }
    if (child || owner.sessionID !== sessionID || owner.reading) return
    if (owner.pending) {
      messages.push({ text: owner.pending })
      delete owner.pending
    }
    const hook_event_name = refresh ? "SessionStart" : first ? "UserPromptSubmit" : "PostToolUse"
    const result = await this.mail(owner, { session_id: sessionID, hook_event_name, cwd, source })
    const text = result?.hookSpecificOutput?.additionalContext
    if (typeof text === "string" && text) messages.push({ text })
  }

  async mail(owner, input) {
    if (!this.enabled || owner.reading) return
    owner.reading = true
    try {
      return await reply("inbox", input, input.cwd)
    } finally {
      owner.reading = false
    }
  }

  async idle({ sessionID }) {
    const state = this.sessions.get(sessionID)
    const owner = process[mailbox]
    if (!this.enabled || !state || state.continued || owner?.sessionID !== sessionID) return
    const session = await this.session(sessionID)
    if (!session || session.child || session.cwd !== state.cwd || owner.pending) return
    const result = await this.mail(owner, {
      session_id: sessionID, cwd: session.cwd, hook_event_name: "Stop",
    })
    if (result?.decision !== "block" || typeof result.reason !== "string") return
    state.continued = true
    try {
      await this.ctx.session.synthetic({ sessionID, text: result.reason, resume: true })
    } catch {
      // The CLI acknowledged this letter on stdout. Keep it for the next step if admission failed.
      owner.pending = result.reason
    }
  }

  async register() {
    const { session, tool, mcp } = this.ctx
    await mcp.transform((servers) => {
      const config = servers.get(name)
      if (!config) servers.set(name, { type: "local", command: [binary, "mcp"], pool: false })
      this.enabled = !config || (config.type === "local" && !config.disabled &&
        config.command.length === 2 && [name, binary].includes(config.command[0]) && config.command[1] === "mcp" &&
        !config.cwd && !Object.keys(config.environment ?? {}).length)
    })
    await tool.hook("execute.before", (event) => this.guard(event))
    await session.hook("experimental.step", (event) => this.step(event))
    await session.hook("compaction", ({ sessionID }) => {
      const state = this.sessions.get(sessionID)
      if (state) state.compacted = true
    })
    await session.hook("experimental.idle", (event) => this.idle(event))
  }
}

export default {
  id: name,
  async setup(ctx) {
    if (!binary) return
    await ctx.skill.transform((skills) => {
      if (skill && !skills.get(name)) {
        skills.add({
          id: name, name, path: fileURLToPath(import.meta.url),
          description: "Coordinate work and run project processes with muster.",
          content: skill,
        })
      }
    })
    await new MusterHooks(ctx).register()
  },
}
