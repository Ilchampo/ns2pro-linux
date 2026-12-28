# Filter udev input events. Run before attachment with zero gamepads.
# Count only event nodes. The device path stays local and is never printed.
function reset_event() { node = ""; action = ""; joystick = 0 }
function report(  change) {
    if (node == "") return
    if (action == "add" && joystick && !(node in pads)) {
        pads[node] = 1
        count++
        change = "added"
    } else if (action == "remove" && node in pads) {
        delete pads[node]
        count--
        change = "removed"
    } else return
    if (count > peak) peak = count
    printf "Gamepad %s   current=%d   peak=%d\n", change, count, peak
    fflush()
}
BEGIN { print "Watching from an empty baseline. Stop with Ctrl+C."; fflush() }
/^ACTION=/ { action = substr($0, 8) }
/^DEVNAME=\/dev\/input\/event[0-9]+$/ { node = $0 }
/^ID_INPUT_JOYSTICK=1$/ { joystick = 1 }
/^$/ { report(); reset_event() }
