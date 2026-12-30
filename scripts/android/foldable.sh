#!/usr/bin/env bash
# A folding phone in the emulator, for the wide layout (SPEC §16.1). It is a virtual device of its own,
# beside the one of emulator.sh, and only this one is ever started, driven or stopped here.
#
#   foldable.sh start | stop | serial
#   foldable.sh open | half | shut         how far it is unfolded
#   foldable.sh size WIDTHxHEIGHT DENSITY  another screen: 1968x2184 420 is a Galaxy Fold; "size reset"
#   foldable.sh picture FILE.png
#   foldable.sh walk [APK]                 walk_wide.py on a fresh install, of the last build if none is named
#
#   AVD=<name>           the virtual device (default ferryfold)
#   EMULATOR_MEMORY=MB   its memory (default 2048)
set -euo pipefail
export AVD="${AVD:-ferryfold}"
here="$(dirname "${BASH_SOURCE[0]}")"
# shellcheck source=scripts/android/env.sh
. "$here/env.sh"
android_sdk
avd_home="${ANDROID_AVD_HOME:-$HOME/.android/avd}"

serial() { "$here/emulator.sh" serial; }

device=""
find_device() {
    device="$(serial)"
    [ -n "$device" ] || die "$AVD is not running. Run make android-foldable."
}

# The screens and the hinge of a Pixel 9 Pro Fold, over what emulator.sh writes.
fold_it() {
    local config="$avd_home/$AVD.avd/config.ini"
    if grep -q '^hw.sensor.hinge=' "$config"; then return 0; fi
    grep -v '^hw.lcd' "$config" >"$config.new"
    cat >>"$config.new" <<EOF
hw.lcd.width=2076
hw.lcd.height=2152
hw.lcd.density=390
hw.sensor.hinge=yes
hw.sensor.hinge.count=1
hw.sensor.hinge.type=1
hw.sensor.hinge.sub_type=1
hw.sensor.hinge.ranges=0-180
hw.sensor.hinge.defaults=180
hw.sensor.hinge.areas=1038-0-1-2152
hw.sensor.posture_list=1,2,3
hw.sensor.hinge_angles_posture_definitions=0-30, 30-150, 150-180
hw.displayRegion.0.1.xOffset=0
hw.displayRegion.0.1.yOffset=0
hw.displayRegion.0.1.width=1080
hw.displayRegion.0.1.height=2424
EOF
    mv "$config.new" "$config"
}

case "${1:-}" in
start)
    "$here/emulator.sh" create
    fold_it
    "$here/emulator.sh" start
    ;;
stop) "$here/emulator.sh" stop ;;
serial) serial ;;
open | half | shut)
    find_device
    case "$1" in open) angle=180 ;; half) angle=90 ;; *) angle=0 ;; esac
    adb -s "$device" emu sensor set hinge-angle0 "$angle" >/dev/null
    ;;
size)
    find_device
    if [ "${2:-}" = "reset" ]; then
        adb -s "$device" shell wm size reset
        adb -s "$device" shell wm density reset
    else
        adb -s "$device" shell wm size "$2"
        adb -s "$device" shell wm density "$3"
    fi
    ;;
picture)
    find_device
    adb -s "$device" exec-out screencap -p >"$2"
    ;;
walk)
    find_device
    apk="${2:-$ANDROID/app/build/outputs/apk/debug/app-debug.apk}"
    [ -f "$apk" ] || die "there is no APK at $apk. Run make android-build."
    package="$("$ANDROID_HOME/build-tools/$ANDROID_BUILD_TOOLS/aapt2" dump packagename "$apk")"
    say "Walking $(basename "$apk") ($package) on $AVD"
    python3 -B "$here/walk_wide.py" "$device" "$apk" "$package" "$ANDROID/build/walk-failed.png" "$ANDROID/build/wide"
    ;;
*) die "usage: foldable.sh start|stop|serial|open|half|shut|size|picture|walk" ;;
esac
