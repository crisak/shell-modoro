import QtQml
import "../../integrations/omarchy/shellmodoro.timer/Status.js" as Status

// Headless checks for the widget's status validation, run by tests/desktop.rs.
QtObject {
  property int failures: 0

  function check(name, ok) {
    if (!ok) {
      failures++
      console.log("FAIL " + name)
    }
  }

  function envelope(data) {
    return JSON.stringify({ version: 1, data: data, error: null })
  }

  Component.onCompleted: {
    var running = Status.parse(envelope({ status: "running", phase: "focus", remaining_seconds: 1490, task_id: 3 }))
    check("running reading", running !== null && running.status === "running" && running.phase === "focus"
      && running.remainingSeconds === 1490 && running.taskId === 3)

    var idle = Status.parse(envelope({ status: "idle", phase: null, remaining_seconds: null, task_id: null }))
    check("idle reading", idle !== null && idle.phase === null && idle.remainingSeconds === 0 && idle.taskId === null)
    check("bar preference", idle.enabled &&
      Status.parse(envelope({ status: "idle", bar_enabled: false })).enabled === false)

    var waiting = Status.parse(envelope({ status: "waiting", phase: "short_break" }))
    check("waiting without counters", waiting !== null && waiting.remainingSeconds === 0)

    check("bad task id keeps the reading",
      Status.parse(envelope({ status: "paused", phase: "focus", remaining_seconds: 5, task_id: "<b>x</b>" })).taskId === null)

    // Markup-shaped or oversized values never become a reading.
    check("markup status", Status.parse(envelope({ status: "<img src=\"https://example.invalid/t\">", phase: "focus", remaining_seconds: 1 })) === null)
    check("markup phase", Status.parse(envelope({ status: "running", phase: "<b>focus</b>", remaining_seconds: 1 })) === null)
    check("prototype status", Status.parse(envelope({ status: "constructor", phase: "focus", remaining_seconds: 1 })) === null)
    check("running without phase", Status.parse(envelope({ status: "running", phase: null, remaining_seconds: 1 })) === null)
    check("negative seconds", Status.parse(envelope({ status: "running", phase: "focus", remaining_seconds: -1 })) === null)
    check("fractional seconds", Status.parse(envelope({ status: "running", phase: "focus", remaining_seconds: 1.5 })) === null)
    check("string seconds", Status.parse(envelope({ status: "running", phase: "focus", remaining_seconds: "90" })) === null)
    check("huge seconds", Status.parse(envelope({ status: "running", phase: "focus", remaining_seconds: 360000 })) === null)

    // Failures and junk.
    check("error envelope", Status.parse(JSON.stringify({ version: 1, data: null, error: { code: "x", message: "<b>" } })) === null)
    check("data with error", Status.parse(JSON.stringify({ version: 1, data: { status: "idle" }, error: { code: "x", message: "y" } })) === null)
    check("not json", Status.parse("running 25:00") === null)
    check("empty", Status.parse("") === null)
    check("non-string", Status.parse(null) === null)
    check("array", Status.parse("[]") === null)
    check("oversized", Status.parse(envelope({ status: "idle", pad: new Array(5000).join("x") })) === null)

    check("visual focus", Status.visualState("running", "focus") === "focus")
    check("visual break", Status.visualState("running", "long_break") === "break")
    check("visual paused", Status.visualState("paused", "focus") === "paused")
    check("visual waiting", Status.visualState("waiting", "short_break") === "inactive")
    check("visual idle", Status.visualState("idle", "") === "inactive")

    check("clock", Status.clock(0) === "00:00" && Status.clock(65) === "01:05" && Status.clock(1500) === "25:00"
      && Status.clock(-3) === "00:00" && Status.clock(359999) === "5999:59")

    console.log(failures === 0 ? "STATUS_OK" : "STATUS_FAILED " + failures)
    Qt.exit(failures === 0 ? 0 : 1)
  }
}
