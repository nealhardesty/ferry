#!/usr/bin/env bash
# The Android emulator Ferry is tried on: one virtual phone, without a window.
#
#   emulator.sh create   makes the virtual device if it is not there
#   emulator.sh start    starts it and waits until it can take an app
#   emulator.sh stop     shuts it down
#   emulator.sh status
#
#   AVD=<name>           the virtual device (default ferry)
#   EMULATOR_MEMORY=MB   its memory (default 2048)
#   WINDOW=1             shows it on the screen
#
# Only the emulator this script started is stopped by it: it is known by its
# port, and the port by the name of its virtual device.
set -euo pipefail
# shellcheck source=scripts/android/env.sh
. "$(dirname "${BASH_SOURCE[0]}")/env.sh"

AVD="${AVD:-ferry}"
memory="${EMULATOR_MEMORY:-2048}"
avd_home="${ANDROID_AVD_HOME:-$HOME/.android/avd}"
export ANDROID_AVD_HOME="$avd_home"

android_java
android_sdk

# The serial of the running emulator that is our virtual device.
serial() {
    local s
    for s in $(adb devices | awk '$1 ~ /^emulator-/ { print $1 }'); do
        if [ "$(adb -s "$s" emu avd name 2>/dev/null | head -n 1 | tr -d '\r')" = "$AVD" ]; then
            printf '%s\n' "$s"
            return 0
        fi
    done
}

create() {
    if [ -f "$avd_home/$AVD.ini" ]; then
        note "virtual device $AVD: already there"
        return 0
    fi
    local image arch
    image="$(sdk_path "$(android_system_image)")"
    [ -d "$ANDROID_HOME/$image" ] || die "the emulator's system image is not installed. Run make android-setup."
    case "$(emulator_abi)" in arm64-v8a) arch=arm64 ;; *) arch=x86_64 ;; esac
    say "Making the virtual device $AVD"
    # Written here and not by avdmanager, which looks for images only in the
    # SDK it is installed in, and Homebrew installs it in one of its own.
    mkdir -p "$avd_home/$AVD.avd"
    cat >"$avd_home/$AVD.avd/config.ini" <<EOF
AvdId=$AVD
avd.ini.displayname=$AVD
avd.ini.encoding=UTF-8
PlayStore.enabled=no
abi.type=$(emulator_abi)
hw.cpu.arch=$arch
hw.cpu.ncore=4
hw.ramSize=$memory
hw.lcd.width=1080
hw.lcd.height=2400
hw.lcd.density=420
hw.keyboard=yes
hw.mainKeys=no
hw.gpu.enabled=yes
hw.gpu.mode=auto
disk.dataPartition.size=4G
image.sysdir.1=$image/
tag.id=google_apis_ps16k
tag.display=Google APIs, 16 KB pages
EOF
    printf 'avd.ini.encoding=UTF-8\npath=%s\npath.rel=avd/%s.avd\ntarget=%s\n' \
        "$avd_home/$AVD.avd" "$AVD" "${ANDROID_SYSTEM_IMAGE#*;}" | sed 's/;.*//' >"$avd_home/$AVD.ini"
}

start() {
    local s log flags i
    s="$(serial)"
    if [ -n "$s" ]; then
        note "$AVD is running: $s"
        return 0
    fi
    if [ "$(uname -s)" = "Linux" ] && [ ! -w /dev/kvm ]; then
        die "the emulator needs /dev/kvm, and this account cannot use it. If the file exists: sudo gpasswd -a \"\$USER\" kvm, then sign in again. Under WSL, or without the file, see docs/guides/android-on-windows.md."
    fi
    create
    log="${TMPDIR:-/tmp}/ferry-emulator-$AVD.log"
    flags="-no-boot-anim -no-audio -no-snapshot -memory $memory -gpu auto"
    if [ -z "${WINDOW:-}" ]; then flags="$flags -no-window"; fi
    say "Starting $AVD ($memory MB; log: $log)"
    # shellcheck disable=SC2086  # a deliberate word list
    nohup emulator -avd "$AVD" $flags >"$log" 2>&1 </dev/null &
    i=0
    while [ "$i" -lt 180 ]; do
        s="$(serial)"
        if [ -n "$s" ] && [ "$(adb -s "$s" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; then
            # Animations make tests wait for nothing.
            for a in window_animation_scale transition_animation_scale animator_duration_scale; do
                adb -s "$s" shell settings put global "$a" 0
            done
            note "$AVD is ready: $s"
            return 0
        fi
        sleep 2
        i=$((i + 1))
    done
    tail -n 20 "$log" >&2
    die "the emulator did not start within six minutes."
}

stop() {
    local s i
    s="$(serial)"
    if [ -z "$s" ]; then
        note "$AVD is not running"
        return 0
    fi
    adb -s "$s" emu kill >/dev/null
    i=0
    while [ -n "$(serial)" ] && [ "$i" -lt 30 ]; do
        sleep 1
        i=$((i + 1))
    done
    note "$AVD is stopped"
}

case "${1:-status}" in
create) create ;;
start) start ;;
stop) stop ;;
serial) serial ;;
status)
    s="$(serial)"
    if [ -n "$s" ]; then note "$AVD is running: $s"; else note "$AVD is not running"; fi
    ;;
*) die "usage: emulator.sh create|start|stop|status|serial" ;;
esac
