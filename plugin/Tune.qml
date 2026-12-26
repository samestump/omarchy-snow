// Sliders for everything in omarchy-snow.conf. Runs on its own: qs -p Tune.qml
// Names, values and ranges come from the program, so a new setting shows up here by itself.
import QtQuick
import QtQuick.Controls.Basic
import Quickshell
import Quickshell.Io

ShellRoot {
  id: root

  readonly property string conf: (Quickshell.env("XDG_CONFIG_HOME") || Quickshell.env("HOME") + "/.config") + "/omarchy-snow.conf"
  readonly property string program: Quickshell.env("SNOW") || Qt.resolvedUrl("omarchy-snow").toString().replace("file://", "")
  readonly property var labels: ({
    spray_amount: "Сколько снега несёт", spray_start: "С какого ветра начинается", spray_hop: "Прыжки крупных зёрен",
    spray_lift: "Сила подъёма пыли", spray_height: "Высота пыли", spray_clumps: "Клубы (0: ровная дымка)",
    spray_gusts: "Неровность ветра", spray_fall: "Скорость оседания", spray_sail: "Перелёт через ложбины",
    spray_mist: "Дымка: плотность", spray_mist_size: "Дымка: размер", spray_grains: "Зёрна: яркость", spray_streak: "Зёрна: длина штриха",
    wind: "Ветер", snowfall: "Сила снегопада", weather_minutes: "Минут между сменами погоды", fall_speed: "Скорость снежинок", max_drift: "Высота сугробов",
    fill_minutes: "Минут до сугробов", flow: "Текучесть снега", pack: "Скорость слёживания", drifts: "Сугробы",
    mouse_wind: "Ветер от мыши", through_windows: "Ветер мыши и над окнами", ball_wind: "Ветер от снежков"
  })
  property var defaults: ({})
  property bool loaded: false
  property string note: ""

  function parse(text) {
    return text.split("\n").map(l => l.match(/^(\w+) = (\S+)\s+# (.*)$/)).filter(m => m).map(m => {
      const range = m[3].split("..")
      return { name: m[1], value: m[2], lo: Number(range[0]) || 0, hi: Number(range[1]) || 0, flag: range.length < 2 }
    })
  }

  function load(text) {
    const all = parse(text)
    const spray = all.filter(s => s.name.startsWith("spray_"))
    const wind = all.filter(s => s.name === "wind")
    const rest = all.filter(s => !spray.includes(s) && !wind.includes(s))
    settings.clear()
    for (const s of [...wind, ...spray, ...rest]) settings.append(s)
    loaded = true
  }

  function text() {
    let out = ""
    for (let i = 0; i < settings.count; i++) {
      const s = settings.get(i)
      out += `${s.name} = ${s.value}  # ${s.flag ? "true/false" : s.lo + ".." + s.hi}\n`
    }
    return out
  }

  function change(i, value) {
    if (settings.get(i).value === value) return
    settings.setProperty(i, "value", value)
    note = ""
    write.restart()
  }

  ListModel { id: settings }

  Timer {
    id: write
    interval: 100
    onTriggered: file.setText(root.text())
  }

  FileView {
    id: file
    path: root.conf
    blockLoading: true
    blockWrites: true
    printErrors: false
  }

  FileView {
    id: saved
    path: root.conf.replace(/conf$/, "saved.conf")
    blockLoading: true
    blockWrites: true
    printErrors: false
  }

  Process {
    id: read
    running: true
    command: [root.program, "settings"]
    stdout: StdioCollector {
      onStreamFinished: {
        root.load(text)
        // What was there before the first touch can always be brought back.
        if (saved.text() === "") saved.setText(root.text())
      }
    }
  }

  Process {
    running: true
    command: [root.program, "defaults"]
    stdout: StdioCollector {
      onStreamFinished: {
        const d = {}
        for (const s of root.parse(text)) d[s.name] = s.value
        root.defaults = d
      }
    }
  }

  component Action: Rectangle {
    property alias text: label.text
    signal clicked()
    width: label.width + 20
    height: 28
    radius: 6
    color: area.containsMouse ? "#3d4f6b" : "#2b3a52"
    Text { id: label; anchors.centerIn: parent; color: "#e8eef8"; font.pixelSize: 12 }
    MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; onClicked: parent.clicked() }
  }

  PanelWindow {
    id: panel
    anchors { top: true; right: true }
    margins { top: 12; right: 12 }
    implicitWidth: 400
    // The snow at the bottom of the screen stays in sight.
    implicitHeight: Math.min(list.contentHeight + 108, screen.height * 0.62)
    exclusionMode: ExclusionMode.Normal
    color: "transparent"

    Rectangle {
      anchors.fill: parent
      radius: 10
      color: "#f0182233"
      border.color: "#3d4f6b"

      Text {
        x: 14; y: 12
        text: "Настройка снега"
        color: "#e8eef8"
        font { pixelSize: 15; bold: true }
      }
      Action { anchors { right: parent.right; top: parent.top; margins: 8 } text: "Закрыть"; onClicked: Qt.quit() }

      ListView {
        id: list
        anchors { fill: parent; margins: 14; topMargin: 44; bottomMargin: 64 }
        clip: true
        model: settings
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ScrollBar { policy: ScrollBar.AsNeeded }

        delegate: Item {
          id: row
          required property int index
          required property string name
          required property string value
          required property real lo
          required property real hi
          required property bool flag
          width: list.width - 12
          height: 30

          Text {
            anchors.verticalCenter: parent.verticalCenter
            width: 170
            elide: Text.ElideRight
            text: root.labels[row.name] || row.name
            color: row.name.startsWith("spray_") ? "#a9d2ff" : "#c4cedd"
            font.pixelSize: 12
          }

          Slider {
            id: slider
            visible: !row.flag
            anchors.verticalCenter: parent.verticalCenter
            x: 174
            width: 118
            from: row.lo
            to: row.hi
            value: Number(row.value)
            wheelEnabled: false
            background: Rectangle {
              y: (slider.height - height) / 2
              width: slider.width
              height: 4
              radius: 2
              color: "#3d4f6b"
            }
            handle: Rectangle {
              x: slider.visualPosition * (slider.width - width)
              y: (slider.height - height) / 2
              width: 14
              height: 14
              radius: 7
              color: slider.pressed ? "#ffffff" : "#a9d2ff"
            }
            onMoved: root.change(row.index, String(Number(value.toPrecision(3))))
          }

          Text {
            visible: !row.flag
            anchors.verticalCenter: parent.verticalCenter
            x: 296
            text: row.value
            color: "#e8eef8"
            font.pixelSize: 12
          }

          Action {
            visible: row.flag
            anchors.verticalCenter: parent.verticalCenter
            x: 178
            height: 22
            text: row.value === "true" ? "вкл" : "выкл"
            onClicked: root.change(row.index, row.value === "true" ? "false" : "true")
          }

          // Back to the default.
          Text {
            visible: root.defaults[row.name] !== undefined && root.defaults[row.name] !== row.value
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            text: "↺"
            color: "#8fa3c0"
            font.pixelSize: 16
            MouseArea { anchors.fill: parent; anchors.margins: -4; onClicked: root.change(row.index, root.defaults[row.name]) }
          }
        }
      }

      Row {
        anchors { left: parent.left; bottom: parent.bottom; margins: 14; bottomMargin: 26 }
        spacing: 8
        Action {
          text: "Сохранить"
          onClicked: { saved.setText(root.text()); root.note = "Сохранено в " + saved.path }
        }
        Action {
          text: "Вернуть сохранённое"
          onClicked: { write.stop(); file.setText(saved.text()); read.running = true; root.note = "Вернул сохранённое" }
        }
        Action {
          text: "Сбросить позёмку"
          onClicked: {
            for (let i = 0; i < settings.count; i++) {
              const name = settings.get(i).name
              if (name.startsWith("spray_") && root.defaults[name] !== undefined) root.change(i, root.defaults[name])
            }
          }
        }
      }

      Text {
        anchors { left: parent.left; bottom: parent.bottom; margins: 14; bottomMargin: 8 }
        text: root.note || (root.loaded ? "Меняется сразу, перезапуск не нужен" : "Не могу запустить omarchy-snow")
        color: "#8fa3c0"
        font.pixelSize: 11
      }
    }
  }
}
