#!/usr/bin/env bash
# Run against a paired device with Handset alerts enabled. Never dump other apps' notifications.
set -euo pipefail
serial=${1:?device serial}
action=${2:-ready}
pkg=${3:-com.gta6.ifruit}
locked() {
    adb -s "$serial" shell dumpsys window policy | grep -E '^[[:space:]]*showing=true' >/dev/null
}
case "$action" in
 ready) adb -s "$serial" shell dumpsys activity services "$pkg" | grep -F 'HandsetService' >/dev/null ;;
 asleep)
    adb -s "$serial" shell dumpsys power | grep -E 'mWakefulness=(Asleep|Dozing)' >/dev/null ;;
 call|locked-call|message|locked-message|drive|clear)
    ids=$(adb -s "$serial" shell cmd notification list | awk -F'|' -v p="$pkg" '$2==p {print $3}')
    case "$action" in
      call) grep -qx 802 <<<"$ids" ;;
      locked-call)
        grep -qx 802 <<<"$ids"
        adb -s "$serial" shell dumpsys power | grep -F 'mWakefulness=Awake' >/dev/null
        locked
        adb -s "$serial" shell dumpsys activity activities |
            grep -F topResumedActivity | grep -F "$pkg/.IncomingCallActivity" >/dev/null ;;
      locked-message) locked; grep -qx 803 <<<"$ids" ;;
      message) grep -qx 803 <<<"$ids" ;;
      drive) grep -qx 804 <<<"$ids" ;;
      clear) ! grep -Eq '^(802|804)$' <<<"$ids" ;;
    esac ;;
 *) exit 2 ;;
esac
echo "$action passed"
