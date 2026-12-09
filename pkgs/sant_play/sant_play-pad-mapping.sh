#!/usr/bin/env bash
# Prints an SDL game-controller mapping line for the handheld's own buttons, so games and
# PortMaster's gptokeyb see them as a gamepad with the Anbernic layout (A is the right-hand button).
# Finds the input device that has the gamepad face buttons and works out SDL's GUID and button
# numbers for it from what the kernel reports, so nothing here is guessed per board.

hex16le() { printf '%02x%02x' $((0x$1 & 0xff)) $(((0x$1 >> 8) & 0xff)); }

for ev in "${SANT_SYSFS:-}"/sys/class/input/event*; do
  dev=$ev/device
  [ -r "$dev/capabilities/key" ] || continue
  read -r -a words < "$dev/capabilities/key"
  n=${#words[@]}
  has() {   # has CODE: is this key/button code in the device's bitmap? (64-bit words, highest first)
    local k=$1 w=$(($1 / 64)) b=$(($1 % 64)) i
    i=$((n - 1 - w)); [ "$i" -ge 0 ] || return 1
    (( ((16#${words[$i]} >> b) & 1) == 1 ))
  }
  has $((0x130)) || continue          # BTN_SOUTH: this is the gamepad

  # SDL numbers buttons in code order from BTN_JOYSTICK (0x120) up to KEY_MAX, then 0 to 0x11f.
  declare -A idx=(); nb=0
  for ((c = 0x120; c < 0x2ff; c++)); do has $c && { idx[$c]=$nb; nb=$((nb + 1)); }; done
  for ((c = 0; c < 0x120; c++));     do has $c && { idx[$c]=$nb; nb=$((nb + 1)); }; done

  bus=$(cat "$dev/id/bustype"); ven=$(cat "$dev/id/vendor"); pro=$(cat "$dev/id/product"); ver=$(cat "$dev/id/version")
  name=$(cat "$dev/name")
  if [ "$((0x$ven))" -ne 0 ] || [ "$((0x$pro))" -ne 0 ]; then
    guid="$(hex16le "$bus")0000$(hex16le "$ven")0000$(hex16le "$pro")0000$(hex16le "$ver")0000"
  else   # no vendor/product: SDL puts the first 12 bytes of the name after the bus
    guid="$(hex16le "$bus")0000$(printf '%s' "$name" | head -c 12 | od -An -tx1 | tr -d ' \n')"
    while [ ${#guid} -lt 32 ]; do guid="${guid}00"; done
  fi

  map=""
  add() { [ -n "${idx[$2]+x}" ] && map="$map$1:b${idx[$2]},"; }
  add a $((0x131)); add b $((0x130)); add x $((0x133)); add y $((0x134))   # Anbernic: A east, B south, X north, Y west
  add leftshoulder $((0x136)); add rightshoulder $((0x137))
  add lefttrigger $((0x138));  add righttrigger $((0x139))
  add back $((0x13a)); add start $((0x13b)); add guide $((0x13c))
  add leftstick $((0x13d)); add rightstick $((0x13e))
  add dpup $((0x220)); add dpdown $((0x221)); add dpleft $((0x222)); add dpright $((0x223))
  if [ -r "$dev/capabilities/abs" ] && [ -z "${idx[$((0x220))]+x}" ]; then
    read -r -a absw < "$dev/capabilities/abs"
    if (( ((16#${absw[$((${#absw[@]} - 1))]} >> 0x10) & 1) == 1 )); then   # ABS_HAT0X: a D-pad hat
      map="${map}dpup:h0.1,dpright:h0.2,dpdown:h0.4,dpleft:h0.8,"
    fi
  fi
  echo "${guid},sant_os pad,${map}platform:Linux,"
  exit 0
done
exit 1
