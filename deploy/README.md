# Installing on a unit

These steps are for a unit with the responders' 5G network. The services pass `systemd-analyze verify`; they have not yet run on field hardware.

```sh
useradd --system phryktoria; useradd --system phryktoria-5g
cp -r . /opt/phryktoria/deploy                     # from this folder
cp phryktoria.service cell5g/*.service /etc/systemd/system/
cp 50-phryktoria-5g.rules /etc/polkit-1/rules.d/
install -m 755 ../target/release/phryktoria /usr/local/bin/
```

Create the network with `phryktoria cell5g init /etc/phryktoria/cell5g ...`, then let the core read its key:

```sh
chgrp phryktoria-5g /etc/phryktoria/cell5g/hide.pem && chmod 640 /etc/phryktoria/cell5g/hide.pem
```

## The open Wi-Fi

The unit limits connections and reports for each address. Connect the access point as a bridge, so that every phone keeps its own address. Behind address translation the whole shelter would count as one phone. Switch on client isolation, and give the console a separate network.

`phryktoria.service` restarts the unit if it fails, or if it stays silent for 45 seconds.

## The 5G network

Put the base station in `/opt/ocudu/bin/gnb` and its radio's settings in `/etc/phryktoria/cell5g/radio.yaml`. Write the unit's arguments to `/etc/phryktoria/unit.env` as `OPTIONS=--keys /etc/phryktoria/keys --data /var/lib/phryktoria ...`. Then:

```sh
systemctl enable --now phryktoria-5g-net phryktoria-5g@{nrf,scp,udr,udm,ausf,pcf,bsf,nssf,upf,smf} phryktoria
```

Do not enable `phryktoria-5g@amf` or `phryktoria-5g-radio`. The operator starts them from the console.
