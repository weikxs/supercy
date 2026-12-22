#!/usr/bin/env bash
# Headless smoke test of the Linux shell, run by CI's `linux` job (never on a developer's machine:
# it starts an X server and a keyring of its own). Everything lives in a throwaway home under
# /tmp/supercy-smoke.*; no real clipboard, keyring or history is touched.
#
# 1. Without a Secret Service the history does not open: the app says so and writes no key.
# 2. With an unlocked GNOME Keyring under Xvfb, text and an image copied with xclip reach the
#    history, the shortcut opens it, the image row gets its thumbnail and the larger picture
#    beside the list, Enter puts the chosen item back on the clipboard (which is not recorded
#    again), and the store opens again later with the key from the keyring.
# 3. Without a desktop, a stand-in StatusNotifierWatcher (`--test-watcher`) takes the tray item's
#    registration; gdbus reads the item and its DBusMenu, clicks Pause and the icon, and the item
#    registers again when the watcher restarts.
# 4. Snippets: Alt+D adds two texts to a snippet group (made on the first one), Ctrl+] lists the
#    group, typing searches it, and Ctrl+Enter puts the found snippet on the clipboard.
#
# Usage: apps/linux/scripts/smoke.sh <supercy-linux built with --features test-hooks>
set -euo pipefail

readonly DISPLAY_NUMBER=99
# Seconds to wait for each step (the loops below are bounded by it).
readonly STEP_SECONDS=30
readonly PASSWORD="smoke-test-only"

root=$(cd "$(dirname "$0")/../../.." && pwd)

fail() {
  echo "smoke: $*" >&2
  for file in "$work"/*.log "$work"/*.err; do
    [[ -f "$file" ]] && { echo "--- $file" >&2; cat "$file" >&2; }
  done
  exit 1
}

# Waits until `$1` holds a line equal to `$2` (or matching it with -E when `$3` is "regex").
wait_for_line() {
  local file=$1 line=$2 mode=${3:-exact} i
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    if [[ -f "$file" ]]; then
      if [[ "$mode" == regex ]] && grep -Eq -- "$line" "$file"; then return 0; fi
      if [[ "$mode" == exact ]] && grep -Fxq -- "$line" "$file"; then return 0; fi
    fi
    sleep 0.1
  done
  fail "timed out waiting for '$line' in $(basename "$file")"
}

# Waits until `$1` holds at least `$3` lines equal to `$2`.
wait_for_count() {
  local file=$1 line=$2 count=$3 i
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    if [[ -f "$file" ]] && (($(grep -Fxc -- "$line" "$file" || true) >= count)); then return 0; fi
    sleep 0.1
  done
  fail "timed out waiting for $count x '$line' in $(basename "$file")"
}

if [[ "${1:-}" != --inner ]]; then
  bin=$(realpath "${1:?usage: $0 <supercy-linux>}")
  work=$(mktemp -d /tmp/supercy-smoke.XXXXXX)
  export SMOKE_WORK="$work"
  export HOME="$work/home"
  export XDG_RUNTIME_DIR="$work/run"
  export XDG_DATA_HOME="$HOME/.local/share"
  export XDG_CONFIG_HOME="$HOME/.config"
  mkdir -p "$HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME"
  mkdir -m 700 "$XDG_RUNTIME_DIR"
  unset WAYLAND_DISPLAY XDG_SESSION_TYPE DBUS_SESSION_BUS_ADDRESS
  export DISPLAY=":$DISPLAY_NUMBER" GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none NO_AT_BRIDGE=1
  Xvfb ":$DISPLAY_NUMBER" -screen 0 1280x800x24 -nolisten tcp >"$work/xvfb.log" 2>&1 &
  xvfb=$!
  trap 'kill "$xvfb" 2>/dev/null || true' EXIT
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    [[ -S "/tmp/.X11-unix/X$DISPLAY_NUMBER" ]] && break
    sleep 0.1
  done
  [[ -S "/tmp/.X11-unix/X$DISPLAY_NUMBER" ]] || fail "Xvfb did not start"

  # 1. A session bus without any Secret Service (and without activating one).
  cat >"$work/bare-bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=$work/run</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
  bus=$(dbus-daemon --config-file="$work/bare-bus.conf" --fork --print-address=1 --print-pid=1)
  bus_address=$(sed -n 1p <<<"$bus")
  bus_pid=$(sed -n 2p <<<"$bus")
  if DBUS_SESSION_BUS_ADDRESS="$bus_address" "$bin" --dump-history >"$work/no-keyring.out" 2>"$work/no-keyring.err"; then
    fail "the history opened without a Secret Service"
  fi
  grep -q "the history did not open" "$work/no-keyring.err" || fail "no clear message without a Secret Service"
  DBUS_SESSION_BUS_ADDRESS="$bus_address" SUPERCY_TEST_LOG="$work/no-keyring.log" \
    "$bin" >"$work/no-keyring-app.err" 2>&1 &
  app=$!
  wait_for_line "$work/no-keyring.log" "failed"
  kill "$app" 2>/dev/null || true
  wait "$app" 2>/dev/null || true
  grep -q "Secret Service" "$work/no-keyring-app.err" || fail "the app did not name the Secret Service"
  kill "$bus_pid" 2>/dev/null || true
  echo "smoke: without a Secret Service the app refuses to start, as it should"

  # 2. A normal session bus with an unlocked keyring.
  dbus-run-session -- "$0" --inner "$bin"
  exit 0
fi

bin=$2
work=$SMOKE_WORK
log="$work/events.log"

# The login keyring, created with a password and unlocked, as at a desktop login.
mkdir -p "$XDG_DATA_HOME/keyrings"
printf 'login' >"$XDG_DATA_HOME/keyrings/default"
printf '%s' "$PASSWORD" | gnome-keyring-daemon --unlock --daemonize --components=secrets >"$work/keyring.out"
has_secrets() {
  dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
    org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2>/dev/null | grep -q "boolean true"
}
for ((i = 0; i < STEP_SECONDS * 10; i++)); do
  has_secrets && break
  sleep 0.1
done
has_secrets || fail "the keyring did not start"

# A stand-in for a panel's StatusNotifierWatcher (test hooks only), for the tray checks below.
start_watcher() {
  "$bin" --test-watcher "$1" >>"$work/watcher.err" 2>&1 &
  watcher=$!
  wait_for_line "$1" "watching"
}
start_watcher "$work/watcher.log"

SUPERCY_TEST_LOG="$log" "$bin" >"$work/app.err" 2>&1 &
app=$!
trap 'kill "$app" "$watcher" 2>/dev/null || true' EXIT
wait_for_line "$log" "ready"
wait_for_line "$log" "^shortcut " regex
echo "smoke: started ($(grep '^shortcut ' "$log"))"

text="smoke text $RANDOM"
printf '%s' "$text" | xclip -selection clipboard -i
wait_for_count "$log" "recorded stored" 1
xclip -selection clipboard -t image/png -i "$root/apps/linux/assets/supercy.png"
wait_for_count "$log" "recorded stored" 2
echo "smoke: text and image recorded"

# The default shortcut, Super+Shift+V (Ctrl+Alt+V if the server refused it).
if grep -Fxq "shortcut Shift+Super+V" "$log"; then keys=super+shift+v; else keys=ctrl+alt+v; fi
xdotool key "$keys"
wait_for_line "$log" "opened"
window=$(xdotool search --sync --onlyvisible --name '^Supercy$' | head -n 1)
[[ -n "$window" ]] || fail "the history window is not on screen"
xdotool windowfocus --sync "$window"
# The image is the newest row, selected: its thumbnail and its larger picture are decoded off
# the main thread and shown.
wait_for_line "$log" "thumbnail"
wait_for_line "$log" "preview image"
echo "smoke: the image row shows its thumbnail and the larger picture beside the list"
# The text is the second row.
xdotool key Down Return
wait_for_line "$log" "used"
wait_for_line "$log" "recorded own"
pasted=$(xclip -selection clipboard -o)
[[ "$pasted" == "$text" ]] || fail "the clipboard holds '$pasted', not the chosen text"
echo "smoke: the history opened and put the chosen text back on the clipboard"

# 3. The tray icon, read and clicked with gdbus as a panel would: the item registered with the
#    watcher, its StatusNotifierItem properties, its menu over com.canonical.dbusmenu, a click on
#    Pause (and back), a click on the icon, and registering again when the watcher restarts.
wait_for_line "$work/watcher.log" "^registered org\.kde\.StatusNotifierItem-[0-9]+-1$" regex
item=$(sed -n 's/^registered //p' "$work/watcher.log" | head -n 1)
tray_call() {
  local path=$1 method=$2
  shift 2
  gdbus call --session --dest "$item" --object-path "$path" --method "$method" "$@"
}
tray_call /StatusNotifierItem org.freedesktop.DBus.Properties.GetAll org.kde.StatusNotifierItem \
  >"$work/item.out" || fail "the item's properties could not be read"
for expected in "'Id': <'supercy'>" "'Title': <'Supercy'>" "'Status': <'Active'>" \
  "'Category': <'ApplicationStatus'>" "'Menu': <objectpath '/MenuBar'>" \
  "'IconName': <'io.github.weikxs.Supercy'>" "'ItemIsMenu': <false>" \
  "'ToolTip': <('', @a(iiay) [], 'Supercy', "; do
  grep -Fq -- "$expected" "$work/item.out" || fail "the item lacks $expected"
done
grep -Eq "'IconPixmap': <\[\([0-9]+, [0-9]+, " "$work/item.out" || fail "the item has no icon pixmap"

read_menu() {
  tray_call /MenuBar com.canonical.dbusmenu.GetLayout 0 10 '[]' >"$work/menu.out" ||
    fail "the menu could not be read"
}
menu_id() {
  grep -oE "\(([0-9]+), \{'label': <'$1'>" "$work/menu.out" | grep -oE '[0-9]+' | head -n 1 || true
}
menu_revision() {
  grep -oE '^\(uint32 [0-9]+' "$work/menu.out" | grep -oE '[0-9]+$' || true
}
# Waits until the menu shows the entry labelled `$1`.
wait_for_entry() {
  local i
  for ((i = 0; i < STEP_SECONDS * 10; i++)); do
    read_menu
    grep -Fq "'label': <'$1'>" "$work/menu.out" && return 0
    sleep 0.1
  done
  fail "the menu never showed '$1'"
}
read_menu
for label in "Open History" "Pause Recording" "Preferences" "Language" "System Language" \
  "Search" "Shortcut" "Paste Automatically" "Start at Login" "Sync" "Quit Supercy"; do
  grep -Fq "'label': <'$label'>" "$work/menu.out" || fail "the menu lacks '$label'"
done
for property in "'type': <'separator'>" "'children-display': <'submenu'>" \
  "'toggle-type': <'radio'>" "'toggle-type': <'checkmark'>" "'toggle-state': <1>" \
  "'enabled': <false>"; do
  grep -Fq -- "$property" "$work/menu.out" || fail "no menu item has $property"
done
echo "smoke: the tray item registered ($item); its properties and menu read as expected"

pause=$(menu_id "Pause Recording")
before=$(menu_revision)
[[ -n "$pause" && -n "$before" ]] || fail "no Pause entry or revision in the menu"
tray_call /MenuBar com.canonical.dbusmenu.Event "$pause" clicked '<0>' 0 >/dev/null ||
  fail "the click on Pause was refused"
wait_for_entry "Resume Recording"
[[ "$(menu_id "Resume Recording")" == "$pause" ]] || fail "the Pause entry changed its id"
(($(menu_revision) > before)) || fail "the menu revision did not go up"
printf 'copied while paused %s' "$RANDOM" | xclip -selection clipboard -i
wait_for_line "$log" "recorded paused"
tray_call /MenuBar com.canonical.dbusmenu.Event "$pause" clicked '<0>' 0 >/dev/null ||
  fail "the click on Resume was refused"
wait_for_entry "Pause Recording"
echo "smoke: clicking Pause in the tray menu paused recording, and Resume resumed it"

kill "$watcher"
wait "$watcher" 2>/dev/null || true
start_watcher "$work/watcher-again.log"
wait_for_line "$work/watcher-again.log" "registered $item"
tray_call /StatusNotifierItem org.kde.StatusNotifierItem.Activate 0 0 >/dev/null ||
  fail "the click on the icon was refused"
wait_for_count "$log" "opened" 2
echo "smoke: the item registered again with a new watcher; a click on the icon opens the history"

# 4. Snippets. The click on the icon left the history open: close it first.
window=$(xdotool search --onlyvisible --name '^Supercy$' | head -n 1 || true)
if [[ -n "$window" ]]; then
  xdotool windowfocus --sync "$window"
  xdotool key Escape
fi
wait_for_count "$log" "closed" 2
snippet="kumquat snippet $RANDOM"
printf '%s' "$snippet" | xclip -selection clipboard -i
wait_for_count "$log" "recorded stored" 3
xdotool key "$keys"
wait_for_count "$log" "opened" 3
window=$(xdotool search --sync --onlyvisible --name '^Supercy$' | head -n 1)
xdotool windowfocus --sync "$window"
# The new text is the first row; the text chosen before is the second (used, so above the image).
xdotool key alt+d
wait_for_line "$log" "^added " regex
group=$(sed -n 's/^added //p' "$log" | head -n 1)
xdotool key Down alt+d
wait_for_count "$log" "added $group" 2
xdotool key ctrl+bracketright
wait_for_line "$log" "listed $group 2"
xdotool type --delay 50 kumquat
wait_for_line "$log" "rows 1"
xdotool key ctrl+Return
wait_for_count "$log" "used" 2
pasted=$(xclip -selection clipboard -o)
[[ "$pasted" == "$snippet" ]] || fail "the clipboard holds '$pasted', not the snippet"
echo "smoke: two texts went to the snippet group '$group'; it was listed, searched and used"

kill "$app" "$watcher"
wait "$app" 2>/dev/null || true
wait "$watcher" 2>/dev/null || true
trap - EXIT
"$bin" --dump-history >"$work/history.out" 2>"$work/dump.err" || fail "the history did not open again"
grep -Fq "$text" "$work/history.out" || fail "the text is not in the history"
grep -q "^Image" "$work/history.out" || fail "the image is not in the history"
items=$(grep -vc '^Snippet' "$work/history.out" || true)
[[ "$items" -eq 3 ]] || fail "the history holds $items items, not 3"
[[ $(grep -c '^Snippet' "$work/history.out" || true) -eq 2 ]] || fail "the group does not hold 2 snippets"
grep -Fxq "$(printf 'Snippet\t%s\t%s' "$group" "$snippet")" "$work/history.out" ||
  fail "the snippet is not kept"
echo "smoke: the history opens again with the key from the keyring; all passed"
