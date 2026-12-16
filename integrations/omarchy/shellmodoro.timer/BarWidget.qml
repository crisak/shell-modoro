import QtQuick
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Status.js" as Status

// Shows the Shell Modoro timer in the bar: a glyph and color per state, and the
// time left while an interval is active. Left click opens the TUI.
BarWidget {
  id: root
  moduleName: "shellmodoro.timer"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight
  visible: enabledByProfile

  // The last reading. `omarchy agent look plugin --set` can set these, with
  // pollEnabled false, to look at each state without a running timer.
  property bool pollEnabled: true
  property bool available: false
  property bool enabledByProfile: true
  property string timerStatus: "idle"
  property string timerPhase: ""
  property int remainingSeconds: 0
  property int taskId: 0

  readonly property string visualState: available ? Status.visualState(timerStatus, timerPhase) : "inactive"
  readonly property bool counting: pollEnabled && available && timerStatus === "running"

  // Time since the last reading, so the clock moves between polls without
  // spawning a process every second.
  property double sampledAt: Date.now()
  property int elapsedSeconds: 0
  readonly property int shownSeconds: Math.max(0, remainingSeconds - elapsedSeconds)
  onRemainingSecondsChanged: { sampledAt = Date.now(); elapsedSeconds = 0 }

  // Set when a poll starts and cleared by the first valid reading.
  property bool awaitingReply: false

  Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  function accept(text) {
    if (!root.pollEnabled) return
    var reading = Status.parse(text)
    if (reading === null) {
      root.fail()
      return
    }
    root.awaitingReply = false
    root.available = true
    root.enabledByProfile = reading.enabled
    root.timerStatus = reading.status
    root.timerPhase = reading.phase === null ? "" : reading.phase
    root.taskId = reading.taskId === null ? 0 : reading.taskId
    root.sampledAt = Date.now()
    root.elapsedSeconds = 0
    root.remainingSeconds = reading.remainingSeconds
  }

  function fail() {
    if (!root.pollEnabled) return
    root.awaitingReply = false
    root.available = false
  }

  function refresh() {
    if (!root.pollEnabled || poll.running) return
    root.awaitingReply = true
    poll.running = true
    stallTimer.restart()
  }

  readonly property string glyph: {
    if (!available) return "\u{F051E}"
    switch (visualState) {
    case "focus": return "\u{F051F}"
    case "break": return "\u{F0176}"
    case "paused": return "\u{F03E4}"
    default: return "\u{F051E}"
    }
  }

  readonly property color stateColor: {
    switch (visualState) {
    case "focus": return Commons.Color.urgent
    case "break": return Commons.Color.accent
    case "paused": return Commons.Color.warning
    default: return Commons.Color.muted
    }
  }

  readonly property string tooltip: {
    if (!available) return strings.t("tooltip.unavailable")
    var left = Status.clock(shownSeconds)
    var line
    switch (visualState) {
    case "focus":
    case "break":
      line = strings.t("tooltip." + timerPhase).arg(left)
      break
    case "paused":
      line = strings.t("tooltip.paused." + timerPhase).arg(left)
      break
    default:
      return strings.t(timerStatus === "waiting" ? "tooltip.waiting" : "tooltip.inactive")
    }
    return taskId > 0 ? strings.t("tooltip.withTask").arg(line).arg(taskId) : line
  }

  // Timer status is polled, never watched: the CLI is the only reader of the
  // database, and a poll that overstays is killed so the next one can run.
  Process {
    id: poll
    command: ["shell-modoro", "timer", "status", "--json"]
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: root.accept(text)
    }
    onExited: function(exitCode) {
      stallTimer.stop()
      if (exitCode !== 0) root.fail()
    }
    onRunningChanged: {
      // A command that never started has no exit code; give a reply still in
      // flight one turn of the event loop to arrive before giving up.
      if (!running) Qt.callLater(function() { if (root.awaitingReply) root.fail() })
    }
  }

  Timer {
    interval: 5000
    running: root.pollEnabled
    repeat: true
    triggeredOnStart: true
    onTriggered: root.refresh()
  }

  Timer {
    id: stallTimer
    interval: 3000
    onTriggered: poll.running = false
  }

  Timer {
    interval: 1000
    running: root.counting
    repeat: true
    onTriggered: root.elapsedSeconds = Math.floor((Date.now() - root.sampledAt) / 1000)
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    visible: root.enabledByProfile
    bar: root.bar
    // Inactive shows the glyph alone; an active interval adds its time left.
    text: root.visualState === "inactive" ? root.glyph : root.glyph + " " + Status.clock(root.shownSeconds)
    foreground: root.stateColor
    useActiveColor: false
    dimmed: root.visualState === "inactive"
    tooltipText: root.tooltip
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.LeftButton) Util.execArgv(["omarchy-launch-tui", "shell-modoro", "tui"])
    }
  }
}
