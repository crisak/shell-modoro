.pragma library

// Validates the output of `shell-modoro timer status --json`. The process
// output is untrusted: nothing from it reaches the widget except values drawn
// from the fixed sets below or bounded integers, so no text of its own can
// land in a label or tooltip.

var MAX_OUTPUT = 4096
var MAX_SECONDS = 359999
var STATUSES = ["idle", "running", "paused", "waiting"]
var PHASES = ["focus", "short_break", "long_break"]

function integerIn(value, min, max) {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max
}

// Returns { status, phase, remainingSeconds, taskId } or null when the text is
// not a successful status envelope.
function parse(text) {
  if (typeof text !== "string" || text.length === 0 || text.length > MAX_OUTPUT) return null

  var envelope
  try {
    envelope = JSON.parse(text)
  } catch (e) {
    return null
  }
  if (envelope === null || typeof envelope !== "object") return null
  if (envelope.error !== null && envelope.error !== undefined) return null

  var data = envelope.data
  if (data === null || typeof data !== "object") return null
  if (STATUSES.indexOf(data.status) === -1) return null

  var phase = data.phase === undefined ? null : data.phase
  if (phase !== null && PHASES.indexOf(phase) === -1) return null
  if ((data.status === "running" || data.status === "paused") && phase === null) return null

  var remaining = data.remaining_seconds === undefined || data.remaining_seconds === null ? 0 : data.remaining_seconds
  if (!integerIn(remaining, 0, MAX_SECONDS)) return null

  // A malformed task id costs the tooltip its task line, not the whole reading.
  var taskId = integerIn(data.task_id, 1, Number.MAX_SAFE_INTEGER) ? data.task_id : null

  return { status: data.status, phase: phase, remainingSeconds: remaining, taskId: taskId, enabled: data.bar_enabled !== false }
}

// Maps a reading to the state the widget draws.
function visualState(status, phase) {
  if (status === "paused") return "paused"
  if (status === "running") return phase === "focus" ? "focus" : "break"
  return "inactive"
}

function clock(seconds) {
  var total = Math.max(0, Math.floor(seconds))
  var minutes = Math.floor(total / 60)
  var rest = total % 60
  return (minutes < 10 ? "0" : "") + minutes + ":" + (rest < 10 ? "0" : "") + rest
}
