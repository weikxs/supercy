#!/usr/bin/env bash
# Installs the release's Arch Linux package with pacman in a fresh archlinux container, checks what it
# put in place, and starts /usr/bin/supercy headless (Xvfb, its own D-Bus session and an unlocked
# throwaway GNOME Keyring, as a normal user): it must still run after a few seconds. Then the package
# is removed again. Release and Full workflows only, as root in an archlinux:base-devel container.
#
# usage: scripts/release/verify-arch.sh <folder with supercy_*_linux_amd64.pkg.tar.zst>
set -euo pipefail

dist=${1:?usage: verify-arch.sh <dist>}
readonly RUN_SECONDS=10

fail() {
  echo "verify-arch: FAILED: $*" >&2
  exit 1
}
[[ $(id -u) = 0 && -f /etc/arch-release ]] || fail "runs as root in an Arch Linux container (CI only)"

pkg=("$dist"/supercy_*_linux_amd64.pkg.tar.zst)
[[ ${#pkg[@]} = 1 && -f ${pkg[0]} ]] || fail "expected one package in $dist, found: ${pkg[*]}"

pacman -Syu --noconfirm --needed xorg-server-xvfb gnome-keyring
pacman -U --noconfirm "${pkg[0]}"
pacman -Qi supercy | sed -n '1,3p'
for path in /usr/bin/supercy /usr/share/applications/io.github.weikxs.Supercy.desktop \
  /usr/share/icons/hicolor/scalable/apps/io.github.weikxs.Supercy.svg; do
  [[ -e $path ]] || fail "the package did not install $path"
done

# GNOME Keyring will not run as root: the app runs as a throwaway user, in a throwaway home.
id tester >/dev/null 2>&1 || useradd --create-home tester
cat >/tmp/supercy-start.sh <<EOF
#!/usr/bin/env bash
set -euo pipefail
work=\$(mktemp -d /tmp/supercy-verify.XXXXXX)
export HOME="\$work/home" XDG_RUNTIME_DIR="\$work/run" XDG_DATA_HOME="\$work/home/.local/share" \
  XDG_CONFIG_HOME="\$work/home/.config"
mkdir -p "\$XDG_DATA_HOME/keyrings" "\$XDG_CONFIG_HOME"
mkdir -m 700 "\$XDG_RUNTIME_DIR"
export DISPLAY=:99 GDK_BACKEND=x11 GSK_RENDERER=cairo GTK_A11Y=none NO_AT_BRIDGE=1
Xvfb :99 -screen 0 1280x800x24 -nolisten tcp >"\$work/xvfb.log" 2>&1 &
for _ in \$(seq 1 50); do [[ -S /tmp/.X11-unix/X99 ]] && break; sleep 0.1; done
printf login >"\$XDG_DATA_HOME/keyrings/default"
printf 'verify-only' | gnome-keyring-daemon --unlock --daemonize --components=secrets >/dev/null
/usr/bin/supercy >"\$work/app.log" 2>&1 &
app=\$!
sleep $RUN_SECONDS
if ! kill -0 "\$app" 2>/dev/null; then cat "\$work/app.log" >&2; echo "supercy exited within ${RUN_SECONDS}s" >&2; exit 1; fi
kill "\$app"
echo "supercy started and kept running for ${RUN_SECONDS}s"
EOF
chmod 755 /tmp/supercy-start.sh
su tester -c "dbus-run-session -- /tmp/supercy-start.sh" || fail "the installed supercy did not keep running"

pacman -R --noconfirm supercy
[[ ! -e /usr/bin/supercy ]] || fail "pacman -R left /usr/bin/supercy"
echo "verify-arch: OK (installed, started, removed)"
