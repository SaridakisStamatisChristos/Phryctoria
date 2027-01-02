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

## Cameras and a VHF radio

```sh
apt install ffmpeg alsa-utils
install -d /etc/systemd/system/phryktoria.service.d
printf '[Service]\nSupplementaryGroups=audio plugdev video dialout\n' > /etc/systemd/system/phryktoria.service.d/devices.conf
echo 'KERNEL=="hidraw*", ATTRS{idVendor}=="0d8c", GROUP="plugdev", MODE="0660"' > /etc/udev/rules.d/60-cm108.rules
chmod 640 /etc/phryktoria/cameras.json; chgrp phryktoria /etc/phryktoria/cameras.json   # it holds passwords
```

- **Cameras:** write down each one's place, height, compass direction (true north, not magnetic) and tilt. Check the direction against a landmark you can find on the map.
- **Radio:** find the sound adapter with `arecord -l`. Set the radio's transmit time limit to 30 seconds. Set the sound so that the deviation is about 3 kHz on a 25 kHz channel, or 2.5 kHz on a 12.5 kHz one; ask the radio's technician. Too loud is worse than too quiet.
- With a receiver whose squelch stays open, add `--vhf-open-squelch`. The unit then waits only for other units' packets and will not hear people talking, so give it a channel of its own.

## LoRa radio and energy meters

```sh
usermod -aG dialout phryktoria      # serial ports
ls -l /dev/serial/by-id/            # names that stay the same after a restart
```

Use the names in `/dev/serial/by-id/`, as `ttyUSB0` may be another device next time. Victron devices need the VE.Direct to USB cable. Never send from a LoRa radio without its antenna: that can destroy it.
