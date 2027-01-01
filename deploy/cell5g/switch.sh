#!/bin/sh
# Called by the unit as `switch.sh on` or `switch.sh off`.
# The AMF starts afresh each time, so a stopped SIM cannot stay signed in.
set -eu
case "${1:-}" in
  on)  systemctl restart phryktoria-5g@amf.service; systemctl restart phryktoria-5g-radio.service ;;
  off) systemctl stop phryktoria-5g-radio.service phryktoria-5g@amf.service ;;
  *)   echo "use on or off" >&2; exit 2 ;;
esac
