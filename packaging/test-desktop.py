"""Smoke test the installed preview on an isolated desktop without hardware."""

import os
import subprocess
import time

import pyatspi


def wait_for(label):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        for app in pyatspi.Registry.getDesktop(0):
            if app.name == "ns2pro-ui":
                item = pyatspi.findDescendant(app, lambda node: node.name == label)
                if item:
                    print("Found", label, flush=True)
                    return item
        time.sleep(0.1)

    raise AssertionError(f"Missing {label!r} in the installed desktop app")


def check_idle():
    wait_for("Disconnected")
    wait_for("Battery unavailable")

    report = subprocess.check_output(["ns2pro-daemon", "--diagnostics"], text=True)
    assert "active=disconnected" in report and "source=Live" in report, report

    # The separate monitor must see the installed daemon and reject stale readings.
    sample = subprocess.run(
        ["./watch-power", "--once"], capture_output=True, text=True, timeout=10
    )
    assert sample.returncode == 1 and not sample.stderr, sample
    assert sample.stdout.strip().partition(" ")[2] == "LIVE disconnected power=unavailable", sample


assert os.getuid() != 0
subprocess.run(
    ["gio", "launch", "/usr/share/applications/io.github.Ilchampo.NS2Pro.desktop"],
    check=True,
)
wait_for("Demo")
check_idle()

for transport in ("USB", "Bluetooth"):
    button = wait_for(f"{transport} replay")
    button.queryAction().doAction(0)

    wait_for(f"SIMULATED  ·  {transport}")
    wait_for("Battery 6/9  ·  On battery  ·  Not charging")

    # A replay contains simulated disconnects. The launch buttons return
    # only once the entire sequence has finished and live mode is restored.
    wait_for(f"{transport} replay")
    check_idle()
