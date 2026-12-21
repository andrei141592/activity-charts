import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
    id: root
    moduleName: "io.github.andrei141592.activity-charts"
    implicitWidth: button.implicitWidth
    implicitHeight: button.implicitHeight
    readonly property string program: Quickshell.env("HOME") + "/.config/omarchy/plugins/" + moduleName + "/activity-charts"
    property bool popupOpen: false
    property var sample: null

    function close() {
        popupOpen = false;
    }
    function dashboard() {
        close();
        Quickshell.execDetached(["omarchy-launch-or-focus-tui", "--app-id=org.omarchy.activity-charts", "/usr/bin/python3", "-B", program]);
    }
    function refresh() {
        if (!probe.running) {
            sample = null;
            probe.running = true;
        }
    }
    function value(n, unit) {
        return typeof n === "number" && Number.isFinite(n) ? Commons.I18n.formatNumber(n, 1) + unit : "—";
    }
    function rate(a, b) {
        return value(a, "") + " / " + value(b, "") + " MB/s";
    }
    onPopupOpenChanged: {
        if (popupOpen)
            refresh();
        else
            release.restart();
    }
    Commons.Translations {
        id: strings
        directory: Qt.resolvedUrl("i18n")
    }
    WidgetButton {
        id: button
        bar: root.bar
        anchors.fill: parent
        text: "󰄧"
        centerFigures: false
        tooltipText: strings.t("tip")
        onPressed: mouseButton => {
            if (mouseButton === Qt.RightButton)
                root.popupOpen = !root.popupOpen;
            else if (mouseButton === Qt.LeftButton)
                root.dashboard();
        }
    }
    Process {
        id: probe
        command: ["/usr/bin/timeout", "8", "/usr/bin/python3", "-B", root.program, "status", "--json", "--interval", "0.5"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    const result = JSON.parse(text);
                    if (result.schema_version === 1 && result.data?.cpu && result.data?.gpu && result.data?.power && result.data?.memory && result.data?.disk && result.data?.network)
                        root.sample = result.data;
                } catch (e) {
                    root.sample = null;
                }
            }
        }
    }
    component LabelText: Text {
        textFormat: Text.PlainText
        color: Commons.Color.popups.text
        font.family: Style.font.family
        font.pixelSize: Style.font.body
    }
    Timer {
        id: release
        interval: 300
    }
    Loader {
        active: root.popupOpen || release.running
        sourceComponent: PopupCard {
            id: card
            anchorItem: root
            bar: root.bar
            owner: root
            open: root.popupOpen
            contentWidth: card.fittedContentWidth(Style.space(338))
            contentHeight: card.fittedContentHeight(stack.implicitHeight)
            Column {
                id: stack
                width: parent.width
                spacing: Style.space(10)
                LabelText {
                    text: "Activity Charts"
                    font.bold: true
                }
                LabelText {
                    width: parent.width
                    wrapMode: Text.WordWrap
                    visible: !root.sample && !probe.running
                    text: strings.t("failed")
                }
                Repeater {
                    model: {
                        const s = root.sample || {cpu:{},gpu:{},memory:{},power:{},disk:{},network:{}};
                        return [["CPU", root.value(s.cpu.usage_percent, "%")], ["GPU", root.value(s.gpu.usage_percent, "%")], [strings.t(s.power.source === "partial" ? "partial" : s.power.source === "cpu_gpu_sum" ? "sum" : "power"), root.value(s.power.total_watts, " W")], [strings.t("memory"), root.value(s.memory.usage_percent, "%")], [strings.t("disk"), root.rate(s.disk.read_mb_s, s.disk.write_mb_s)], [strings.t("network"), root.rate(s.network.download_mb_s, s.network.upload_mb_s)]];
                    }
                    delegate: Item {
                        required property var modelData
                        width: stack.width
                        implicitHeight: metric.implicitHeight
                        LabelText {
                            anchors.left: parent.left
                            anchors.right: metric.left
                            elide: Text.ElideRight
                            text: parent.modelData[0]
                            opacity: 0.8
                        }
                        LabelText {
                            id: metric
                            anchors.right: parent.right
                            text: parent.modelData[1]
                        }
                    }
                }
                Flow {
                    width: stack.width
                    spacing: Style.space(8)
                    Button {
                        bordered: true
                        text: strings.t(probe.running ? "loading" : "refresh")
                        enabled: !probe.running
                        onClicked: root.refresh()
                    }
                    Button {
                        bordered: true
                        text: strings.t("open")
                        onClicked: root.dashboard()
                    }
                }
            }
        }
    }
}
