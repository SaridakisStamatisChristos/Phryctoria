#!/bin/sh
# The 5G side of the unit: one tunnel device for all phones, and a firewall that
# lets them reach the console and nothing else. Run as root before the core.
set -eu
GATEWAY=${1:-10.45.0.1/16}
PORT=${2:-8081}
ip link show ogstun >/dev/null 2>&1 || ip tuntap add name ogstun mode tun
ip addr replace "$GATEWAY" dev ogstun
ip link set ogstun up
nft -f - <<RULES
table inet phryktoria_5g
delete table inet phryktoria_5g
table inet phryktoria_5g {
  chain input {
    type filter hook input priority -10; policy accept;
    iifname "ogstun" ct state established,related accept
    iifname "ogstun" ip daddr ${GATEWAY%/*} tcp dport $PORT accept
    iifname "ogstun" ip daddr ${GATEWAY%/*} icmp type echo-request accept
    iifname "ogstun" drop
  }
  chain forward {
    type filter hook forward priority -10; policy accept;
    iifname "ogstun" drop
    oifname "ogstun" drop
  }
}
RULES
