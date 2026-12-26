import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons

Item {
  id: root

  property var shell: null
  property bool melting: false

  Process {
    id: snow
    running: true
    // setpriv stops the snow even if the shell crashes, so a restart never doubles it.
    command: ["setpriv", "--pdeathsig", "TERM", Qt.resolvedUrl("omarchy-snow").toString().replace("file://", "")]
    onExited: function(exitCode) {
      if (root.melting) {
        root.melting = false
        snow.running = true
      } else {
        console.warn("omarchy-snow exited with code", exitCode)
      }
    }
  }

  ShellIpc {
    target: "user.snow"

    // Opens the window with sliders.
    function tune(): void {
      Quickshell.execDetached(["qs", "-n", "-p", Qt.resolvedUrl("Tune.qml").toString().replace("file://", "")])
    }

    // A fresh start has no drifts, balls or snowmen.
    function melt(): void {
      if (snow.running) root.melting = true
      snow.running = !snow.running
    }
  }
}
