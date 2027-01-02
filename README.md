# Phryktoria (Φρυκτωρία)

Software for a portable unit that carries official 112 alerts and SOS reports when mobile networks fail, and for the 112 side that receives them. Named after the ancient Greek chain of signal fires.

**Status: demonstrator.** The software runs and is tested. It includes no LTE radio driver, no connection to the real 112 platform and no certification for operational use.

**[Open the pages](https://saridakisstamatischristos.github.io/Phryctoria/):** a wildfire and flood drill, the tests on real disasters, the SOS page with its console, and the coverage simulator.

## Try it

You need Rust 1.94 or later and a C compiler.

```sh
cargo build --release
export PATH="$PWD/target/release:$PATH"
phryktoria init keys --demo          # note the operator token it prints
```

`--demo` leaves private keys unencrypted. Without it, `init` asks for a passphrase.

Start the 112 centre and a unit, each in its own terminal:

```sh
phryktoria centre --keys keys --data centre --tls-cert keys/tls.crt --tls-key keys/tls.key

phryktoria serve --keys keys --key keys/unit-1.key --data unit-1 --name "Unit 1" --at 39.052,22.955 \
  --public 127.0.0.1:8080 --centre https://localhost:8443 --centre-cert keys/tls.crt \
  --probe terrestrial=localhost:8443
```

- SOS page: <http://127.0.0.1:8080>
- Unit console: <http://127.0.0.1:8081>
- 112 desk: <https://127.0.0.1:8444> (your browser warns about the self-made certificate)

File an SOS, watch it reach the desk, answer it there, and see the answer on the SOS page.

Sign an alert and paste the hex it prints into "Signed order" in the console:

```sh
phryktoria sign --key keys/national.key --at 39.05,22.95 --hazard wildfire --severity extreme
phryktoria sign --key keys/officer-a.key --key keys/officer-b.key --at 39.05,22.95   # field alert: two officers
phryktoria cap alert.xml --key keys/national.key                                      # from a CAP 1.2 file
phryktoria revoke --key keys/national.key --target KEY_ID                             # lost or captured key
```

Add a second unit with no link of its own. UDP stands in for the LoRa radio. Restart unit 1 with `--mesh 127.0.0.1:9001 --peer 127.0.0.1:9002` added, then run:

```sh
phryktoria serve --keys keys --key keys/unit-2.key --data unit-2 --name "Unit 2" \
  --public 127.0.0.1:8090 --ops 127.0.0.1:8091 --mesh 127.0.0.1:9002 --peer 127.0.0.1:9001
```

## Starlink and 5G

A unit can hold fibre, a 5G modem and a Starlink terminal at once. Tie each link to its network device, and reports leave through the best one that works:

```sh
phryktoria serve ... --centre https://112.example.gr --centre-addr 203.0.113.10:443 --centre-cert centre.crt \
  --link terrestrial=eth0 --link cellular=wwan0 --link satellite_broadband=eth1
```

- The order is fibre, 5G, Starlink, satellite messaging, LoRa. The console shows each link with its round-trip time, and the operator can switch any link on or off.
- Every three seconds the unit makes a full encrypted round trip to 112 on each link. A router or sign-in page that answers instead does not count.
- If a link fails during a report, the unit sends the same report over the next link. 112 keeps one copy.
- `--centre-addr` is optional. It removes the need for a name server, which often fails first.

Set up the devices with NetworkManager. Each needs its own route, and the lower number is preferred by other programs:

```sh
nmcli connection add type gsm ifname '*' con-name 5g apn YOUR_APN ipv4.route-metric 200
nmcli connection add type ethernet ifname eth1 con-name starlink ipv4.route-metric 300
sysctl -w net.ipv4.conf.wwan0.rp_filter=2 net.ipv4.conf.eth1.rp_filter=2
```

The last line matters. With the strict setting, Linux drops replies on the reserve link and it looks dead. The unit warns about this when it starts.

With ModemManager installed, the console also shows the network type and signal, such as "5G, 72%". Starlink needs no account details in the unit: connect its Ethernet port. Units only open outgoing connections, so they work behind the shared addresses that Starlink and mobile networks use. The 112 centre needs a public address of its own.

## The responders' own 5G network

A unit can also carry a small private 5G network. Only phones with a State SIM can join it. It works with no outside connection, and a responder's phone opens the unit's console through it. The public stays on the LTE cell.

The radio side is made of separate open-source programs: [Open5GS](https://github.com/open5gs/open5gs) as the core and [OCUDU](https://ocudu.org) (formerly srsRAN Project) as the base station. This program writes their settings, issues SIMs and switches the transmitter.

```sh
deploy/cell5g/build.sh                            # Open5GS, with one fix, and the test simulator
phryktoria cell5g init /etc/phryktoria/cell5g --plmn 999-70 --band 78 --arfcn 632628
phryktoria cell5g issue /etc/phryktoria/cell5g --holder "Fire service 12"   # writes a card file
phryktoria cell5g list
phryktoria cell5g stop --imsi 999700000000001     # lost SIM; then switch the cell off and on
phryktoria serve ... --ops 127.0.0.1:8081 --ops 10.45.0.1:8081 --tls-cert ... --tls-key ... \
  --cell5g-switch /opt/phryktoria/deploy/cell5g/switch.sh
```

`999-70` is a test network code. The State assigns the real code, band and channel. Create the keys with `init --host 10.45.0.1`, so that phones can check the console's certificate. [`deploy/README.md`](deploy/README.md) has the installation steps, and `deploy/cell5g/` holds the services, the firewall and an example radio file for a shielded room. The core needs MongoDB on the same machine. Give the unit's computer at least six processor cores: with four or fewer, the base station we tested stalls without an error.

- **Off until someone asks.** The transmitter starts only from the console, and goes off when the battery is low.
- **No unencrypted service.** Open5GS 2.8.0 accepts a phone without encryption even when told not to, and the base station prefers none by default. The patch and the settings here close both.
- **Strangers' phones stay safe.** A phone of another network is told to look elsewhere. With the core's default answer it would give up 5G until restarted.
- **Phones are kept apart.** They reach the console, not each other, the rest of the unit or the internet.

## Fire, flood, quake, weather and gas sensors

```sh
phryktoria serve ... --sensor-list deploy/sensors.example.json
```

The list gives each sensor's id, name, place, hazard and limits. A limit can be a level (`above`, `below`) or a speed (`rise_per_hour`, `fall_per_hour`), so a river that rises fast warns before it reaches the bank. The limits in the example are samples: experts must set the real ones for each place. Keep them inside the sensor's own range: one common forest sensor measures carbon monoxide only up to 10 ppm.

- **LoRaWAN sensors** report to a [ChirpStack](https://www.chirpstack.io) v4 server on the unit. Give each device profile a codec, then add an HTTP integration with JSON encoding and the address `http://127.0.0.1:8082`. This needs a LoRaWAN gateway radio beside the mesh radio.
- **Anything else** can post plain JSON to the same address: `{"id": "a840410000000031", "values": {"wind_gust": 18.4}}`. Other machines post to `/api/readings` on the console, with an operator token.

What happens with a reading:

1. One bad reading raises nothing. Most limits need two in a row.
2. One sensor in alarm shows on the console and reaches 112 as class P2, "check this".
3. A second sensor nearby confirms it. The report goes to 112 again as P1, with the danger-to-life reports.
4. The console suggests an alert: place, radius and instruction. **Nothing goes to the public until people sign it.**

The console also shows sensors that stop answering. Ground sensors here tell the operator that a place has shaken. They are not an earthquake early-warning system, because the radio is too slow for that.

## Cameras

```sh
phryktoria serve ... --cameras deploy/cameras.example.json --smoke-model smoke.onnx
```

A unit can look through its own cameras. It needs [ffmpeg](https://ffmpeg.org), which opens nearly every camera (RTSP, HTTP, USB).

| `look_for` | Camera | How |
| --- | --- | --- |
| `smoke` | Ordinary, by day | A trained network marks smoke. Three of five pictures must show it in the same place |
| `heat` | Thermal, with a fixed temperature scale | Pixels above 150 °C, or 35 degrees hotter than their surroundings and above 60 °C. The same three of five |
| `water` | Ordinary, still, aimed at a wall or pier | Running water moves and the wall does not. Two marks of known height turn the edge into metres, for an entry in the sensor list |

What happens then:

1. The console shows the alarm, the direction and **the picture with the place marked**. 112 gets a P2 report, "check this". The picture stays on the unit.
2. With a region map, the line of sight is followed to the ground. That gives the place of the fire, and the forecast starts from there. With no map, two cameras that see it give the place. One camera alone gives a direction.
3. A second camera, a ground sensor or a phone call confirms it, as with any sensor.
4. "No fire" on the console closes it, and that camera stays quiet about that direction for an hour. For a chimney, set an area to `ignore`.

**The smoke network is a separate file.** We tested with [Pyronear's `yolo11s_sensitive-detector`](https://huggingface.co/pyronear/yolo11s_sensitive-detector) v1.1.0 (`onnx_cpu.tar.gz`), made for French fire services' cameras. Its licence is AGPL-3.0, not ours, and has conditions for whoever distributes it, builds it into a product or offers it over a network. Settle that before use, or train another. Any YOLO export with one class and 1024-pixel input fits.

**Result on real film** ([Pyronear's collection](https://huggingface.co/datasets/pyronear/wildfires2025), test part, one picture a minute):

| | Smoke reported |
| --- | --- |
| 31 fires filmed by the mountain cameras of [HPWREN](https://www.hpwren.ucsd.edu/FIgLib/), California | 30, half of them within 3 pictures of the first visible smoke |
| The same cameras before the fire, 19 hours in all | 1 early alarm in 31 series |
| 61 series that had already fooled an earlier detector: fog, dust, low sun | 7 false alarms |

The 31 fires were run through this program (`examples/camera_check.rs`). The 61 series were counted with the same rule but another runtime, which gave the same picture for 28 of 31 fires and up to 13 pictures' difference for the rest. The early alarm came a single picture before the smoke was marked. The missed fire has only 13 pictures.

This is **not an independent test**. The network may have been trained on some of these films, and we chose the limit of 0.3 on them. Nothing was tested in Greece, at night or on a real thermal camera: heat and water were tested on invented pictures. Limits need field trials.

## LoRa between units

```sh
phryktoria serve ... --lora rui3=/dev/ttyUSB0     # a RAK3172 or another RUI3 module
phryktoria serve ... --lora rnode=/dev/ttyACM0    # a board with the open RNode firmware
```

- **The two kinds do not hear each other**, so give all units of a group the same one. Frequency, spreading and bandwidth must match too.
- **Usual setting:** 869.525 MHz, 14 dBm, spreading 9, 125 kHz. This part of the open band allows 500 mW and 10% of each hour. The program refuses more power or time than the band allows. What counts is the power after the antenna, so a strong antenna needs a lower `--lora-dbm`.
- **A frequency from the State:** `--lora-mhz` with `--lora-licensed-duty PERCENT`.
- A radio that restarts or is unplugged is set up again by itself. The console shows its state and lets an operator silence it.
- RNode firmware is under the GPL and runs on the radio, apart from this program.

These radios are for links between units. LoRaWAN sensors still report through a ChirpStack gateway.

## Energy

```sh
phryktoria serve ... --power deploy/power.example.json
```

The unit reads Victron battery monitors and solar chargers (`vedirect=DEVICE`), or a whole system through a GX device (`gx=HOST:502`). The console then shows:

- charge, sun and use, and **how many hours are left without sun**, down to a reserve of 10%;
- each part that can be switched. It goes off below its own charge, `off_below`, so the least important goes first, and comes back ten points higher. An operator can hold it on or off;
- the generator.

Rules worth knowing:

- **The only way to 112 stays on longer:** a part with a `link`, such as Starlink, holds on until half its usual limit while no other link works.
- **If the meter falls silent, nothing is switched.**
- **The generator starts only by hand** unless the file says `"automatic": true`. Exhaust gas kills, and a machine can start under someone's hands, so set this only for one that stands outside, and choose "Off" before anyone works on it. It stops when the battery is full, when it does not charge within five minutes, or after eight hours.
- A switch is any program, called with `on` or `off`, for example one that works a relay.

## Radiation

A detector is an entry in the sensor list with `"hazard": "radiation"`. It must report the dose rate in µSv/h or nSv/h; a bare count is refused, as are limits that look a thousandfold wrong. The samples are 0.3 µSv/h for "watch" and 1 µSv/h for "warning"; nature gives 0.05 to 0.2, more in rain. **The Greek Atomic Energy Commission must set the real limits**, and the text for the public, which says to go inside and to take no iodine unless told.

A cheap detector can show too little, or zero, in a very strong field. Do not read silence as safety.

## VHF and UHF

LoRa reaches the next hill. A VHF or UHF voice radio reaches much farther, and civil protection already has them. The unit sends the same signed and sealed messages over one, at 1200 bit/s:

```sh
# through a sound adapter and the radio's microphone and speaker sockets
phryktoria serve ... --vhf sound=plughw:1 --vhf-ptt cm108=/dev/hidraw0 --vhf-call UNIT-1
# through an outside modem, or a radio that has one
phryktoria serve ... --vhf kiss=127.0.0.1:8001 --vhf-call UNIT-1
```

- **Standard packets.** AX.25 frames with FX.25 error repair, in Bell 202 tones. [Direwolf](https://github.com/wb2osz/direwolf) and hardware that follows the same standards can relay them. Each block survives 16 damaged bytes.
- **Good manners.** The unit waits for a clear channel, draws lots with the others, sends about four to six seconds at a time, and uses at most 25% of each hour. Alerts go first.
- **The transmit button** is pressed by the sound adapter (`cm108`), by Hamlib (`rigctld`), by a program, or by the radio itself (`vox`). It is released after every error and when the unit stops. Set the radio's own time limit too: nothing in software helps when the computer loses power.
- **Speed.** An SOS takes about five seconds and an alert about four. This is for short messages, not for pictures or voice.
- LoRa and VHF work side by side. A message may hop from one to the other.

Our modem against Direwolf 1.7 on the same noisy sound, 100 frames each (`examples/modem_check.rs`):

| Noise against signal | Ours | Direwolf, as installed | Direwolf, best setting |
| --- | --- | --- | --- |
| 1.3 | 100 | 97 | 100 |
| 1.6 | 99 | 55 | 95 |
| 1.8 | 55 | 6 | 38 |

On Direwolf's own short test frames it is the other way round: 78 against 87 and 95.

**Use a frequency the State assigns.** The messages are encrypted, which amateur bands do not allow.

## Wildfire and flood forecasts

Give a unit a map of its region and it works out which settlements are in danger, and how soon:

```sh
phryktoria serve ... --sensor-list valley/sensors.json --region valley/region.json
```

`phryktoria drill files valley` writes a complete example. For a real place, export two ESRI ASCII grids in WGS 84 degrees over the same cells: heights, and fuel codes (0 nothing burns, 1 shrub, 2 forest, 3 farmland, 4 grass). Cells of 30 to 50 m work well. `region.json` names the settlements, the wind sensor, and for floods the river, its catchments, its level gauges and its rain gauges.

When sensors detect an event, the unit runs many versions of it, weighs each by how well it explains the readings, and repeats this every few minutes.

- **Fire:** 480 versions. The head moves at 10% of the wind speed, a rule measured in forest and shrubland ([Cruz and Alexander 2019](https://doi.org/10.1007/s13595-019-0829-8)). The shape is Alexander's wind-driven ellipse, uphill speed doubles every 10 degrees, and downhill speed follows [kataburn](https://research.csiro.au/pyropage/issue-1-kataburn-downslope-fire-spread-correction-factor). Sensors that smell smoke, and those that do not, point to where it began. A sensor that falls silent in alarm marks the front.
- **Flood:** 400 versions. SCS curve number and unit hydrograph, Muskingum-Cunge routing, and Manning depth with a flood plain. Measured river levels decide which versions count.

For each settlement the console and 112 see a chance, the earliest time (one version in ten) and the most likely time. The suggested alert area covers the next hour's danger and every settlement with at least a 30% chance, because a missed warning costs more than an early one. **Two officers still sign it.**

Most fires are first reported by phone, not by a sensor. An operator can mark a fire on the console's map, or start a forecast from an SOS report of a fire. Other programs post `{"lat": 38.04, "lon": 23.95, "minutes_ago": 5}` to `/api/fires` with an operator token.

### Tested on eleven real disasters

`cargo run --release --example replay` replays the fire of eastern Attica (23 July 2018) and the flood of Mandra (15 November 2017). Each forecast sees only what was known at its time. Two map files of the Attica fire are not in the public repository, so this example needs them made first. [`data/README.md`](data/README.md) lists the sources and every assumption.

| 23 July 2018, forecast made at 16:45 | Chance | Earliest | Most likely | Really arrived |
| --- | --- | --- | --- | --- |
| Neos Voutzas, western edge | 81% | 17:01 | 17:48 | 17:41 |
| Neos Voutzas | 73% | 17:10 | 18:08 | 18:02 |
| Marathonos Avenue | 90% | 17:13 | 17:43 | 18:18 |
| Mati, coast | 53% | 17:38 | 19:28 | about 18:40 |

| 15 November 2017, forecast made at (UTC) | Crest of the Soures torrent | When |
| --- | --- | --- |
| 03:30 | 65 to 224 m³/s | 04:02 to 05:08 |
| 04:30 | 87 to 242 m³/s | 04:52 to 05:52 |
| Surveyed afterwards | 141 to 203 m³/s | 05:10 to 05:40 |

**The first fire test failed.** Version 0.6 gave Mati 14% and left it outside the suggested alert, because it trusted the direction of a wind station 7 km away. Version 0.7 allows for that. Mati is therefore no longer an independent test. The flood model was not changed. The table shows version 0.10.

**The first independent test was the fire of Varnavas** (11 and 12 August 2024): `cargo run --release --example fire_tests varnavas-2024`. The code was frozen and the [rules](data/varnavas-2024/PROTOCOL.md) written down before the first run, and the model was not changed after seeing the result. The figures here are those of version 0.7.

| Forecast made at | Reached within 3 hours | Chance | Forecast | Really |
| --- | --- | --- | --- | --- |
| 15:05 | Varnavas | 83% | 16:09 | by 17:09 |
| 04:45 | Penteli, ridge | 91% | 05:43 | 05:39 |
| 04:45 | Penteli, first houses | 44% | from 06:20 | 06:20 |

No place that the fire reached was missed. In the evening and at night the model was too fast: it expected Dionysos at 21:45 (it came at 01:00) and Penteli at 02:41 (06:20). Of 18 checks on places not reached within three hours, 4 were at 30% or more. Of the ground forecast at 01:00 for three hours, 11% burnt. The model does not know firefighting, humidity or the night. The four wind variations set in the rules show the same pattern. Version 0.9 gives 3 of 18.

**Two fires in the United States**, with arrival times from official reconstructions and measured wind ([rules](data/PROTOCOL-abroad.md), version 0.7):

| Fire | Places reached within 3 hours, chance 30% or more | Places not reached, chance 30% or more |
| --- | --- | --- |
| Marshall, Colorado, 2021: dry grass | 5 of 5 | 1 of 8 |
| Camp, California, 2018: forest and steep valleys | **3 of 7** | 0 of 12 |

**The model missed Paradise.** From the start of the fire it gave the eastern edge of the town 17%, and the front was there at 08:30, 36 minutes before the earliest time forecast. Embers lit new fires in the town from 07:44, far ahead of the front. Version 0.7 had no embers.

**Version 0.8 adds two things:** forest throws embers, and when a second position of the fire is reported, the forecast learns direction and pace from the way between them. [`data/EMBERS.md`](data/EMBERS.md) gives every setting and its reason.

**The independent test of version 0.8 is the Tubbs Fire** (California, 8 October 2017): `cargo run --release --example fire_tests tubbs-2017`. Code frozen, [rules](data/PROTOCOL-tubbs.md) written first, run once, model not changed afterwards.

| Forecast made at | Reached within 3 hours | Chance | Most likely | Really |
| --- | --- | --- | --- | --- |
| 22:05 | 6.7 km towards Porter Creek Road | 70% | 23:36 | 23:24 |
| 23:30 | Fountaingrove | 73% | 01:23 | 02:00 |
| 23:30 | Larkfield-Wikiup | 52% | 02:19 | 02:00 |
| 02:00 | Highway 101 | 73% | 03:41 | 03:00 |
| 02:00 | Coffey Park | **under 10%** | | 03:00 |
| 02:00 | Fulton | **under 10%** | | 03:09 |

Version 0.8 had learnt from the path that the fire was going south, and the fire turned west. Version 0.7 finds 5 of 6.

**Version 0.9 lets the path count only in part.** Half of the versions of a fire keep to the station's wind, and the rest allow for a new turn. Each forecast now runs 480 versions of a fire instead of 120, because chance alone was deciding places near the 30% limit.

**The independent test of version 0.9 is the Valley Fire** (California, 12 September 2015): `cargo run --release --example fire_tests valley-2015`, with its [rules](data/PROTOCOL-valley.md) written first.

| Forecast made at | Reached within 3 hours | Chance | Really |
| --- | --- | --- | --- |
| 13:35 | Hoberg's | 72% | 15:00 |
| 13:35 | Boggs Mountain helicopter base | 45% | 15:26 |
| 15:05 | Boggs Mountain helicopter base | 95% | 15:26 |
| 15:05 | Harbin Hot Springs | **11%** | 16:41 |
| 15:05 | Anderson Springs | **under 10%** | 17:30 |
| 16:45 | Anderson Springs | **under 10%** | 17:30 |
| 16:45 | Hidden Valley Lake | **under 10%** | 18:07 |

**3 of 7, and every version of the model finds the same three.** The station 9 km away had a west wind. The fire ran south-east, with embers, at almost twice the speed of the rule. One distant station cannot show that, so the next step is better wind and more frequent positions, not another setting.

**Version 0.10 adds that better wind** (see below). On the five fires above it finds one place more, Pentz Road from the first call, and no more:

| Found / needless alarms | Version 0.7 | Version 0.10 |
| --- | --- | --- |
| Varnavas | 3 of 3 / 3 of 18 | 3 of 3 / 3 of 18 |
| Camp | 3 of 7 / 0 of 12 | 5 of 7 / 0 of 12 |
| Marshall | 5 of 5 / 1 of 8 | 5 of 5 / 1 of 8 |
| Tubbs | 5 of 6 / 0 of 12 | 5 of 6 / 0 of 12 |
| Valley | 3 of 7 / 0 of 12 | 3 of 7 / 0 of 12 |
| Together | 19 of 28 / 4 of 62 | 21 of 28 / 4 of 62 |

Version 0.7 was computed with 1,500 versions of each fire, to take luck out. All five fires were known when version 0.10 was made, so this table is not an independent test of it. The next one is.

**The independent test of version 0.10 is four Greek fires** it had never seen, with the wind that Athens airport measured: `cargo run --release --example fire_tests penteli-2022` (also `varympompi-2021`, `kouvaras-2023`, `kryoneri-2025`). The [rules](data/PROTOCOL-greece.md) were written and committed first. The model has not changed since 0.10.

| Fire | Forecast made at | Reached within 3 hours | Chance | Really | Needless alarms |
| --- | --- | --- | --- | --- | --- |
| Varympompi 2021 | 13:30 | | | | 2 of 7: Adames 59%, Thrakomakedones 33% |
| | 18:15 | Adames | 30% | 19:00 | 0 of 6 |
| Penteli 2022 | 17:25 | Drafi | 31% | 20:02 | 3 of 9: Penteli 50%, Gerakas 50%, Pallini 44% |
| | 02:35 | | | | 0 of 5 |
| | 03:05 | Pallini | 52% | 05:20 | 0 of 6 |
| Kouvaras 2023 | 12:35 | First houses of Lagonisi | **19%** | 15:27 or before | 0 of 8 |
| Kryoneri 2025 | 15:30 | Kryoneri | 85% | 17:04 | 1 of 9: Ekali 38% |
| | 17:05 | | | | 2 of 6: Ekali 66%, Nea Erythraia 52% |

**4 of 5 found, 8 of 56 needless.** Two of the four are right at the 30% limit, so luck helped. At Penteli the forecast gave more to Penteli and Gerakas, which burnt hours later, than to Drafi, which burnt first. All eight needless alarms are for places within 7 km of the fire, and six of the eight had a chance of 44% or more, so they are not close calls.

| Wind | Found | Needless |
| --- | --- | --- |
| As measured | 4 of 5 | 8 of 56 |
| 30% weaker | 3 of 5 | 8 of 56 |
| 30% stronger | 4 of 5 | 8 of 56 |
| Turned 20° anticlockwise | 4 of 5 | 6 of 56 |
| Turned 20° clockwise | 2 of 5 | 7 of 56 |

The direction matters more than the strength: 20° decides between 4 of 5 and 2 of 5. Kouvaras shows why. The airport had a north wind, reports from the area say north-east, and with the wind turned 20° that way the forecast finds Lagonisi. A wind sensor near the fire is worth more than any setting.

Five places are too few for a percentage. Over all nine fires version 0.10 finds 25 of 33 places, with 12 of 118 needless alarms.

**With the winds that were really measured, Tubbs comes out worse.** Its protocol estimated 15 m/s from gusts. The hourly records of the Santa Rosa station, found later, say 5 to 8 m/s. With three real stations (`tubbs-2017-measured`) the forecast finds 4 of 6, not 5. For Valley (`valley-2015-measured`) it stays at 3 of 7.

Paradise's centre is still missed from the first call (14%). A low chance near a fire in strong wind is not an all-clear, and the forecast is not ready for operational use.

### Several wind stations, and the hills

`wind` in `region.json` takes one station or a list, each with its place. Stations may stand outside the map:

```json
"wind": [
  {"sensor": "KELC1", "speed": "wind_speed", "from": "wind_direction", "at": [38.9136, -122.7094]},
  {"sensor": "HWKC1", "speed": "wind_speed", "from": "wind_direction", "at": [38.7314, -122.8327]}
]
```

- **Hills:** the unit finds the smallest change to an even wind that keeps the air's volume and follows the ground, the principle of the US Forest Service's WindNinja. Wind grows over crests, weakens in shelter and turns along valleys. It is solved once for each map, in a second or two. `"hills": false` switches it off.
- **Stations:** each reading is first freed of the hills around its station. Near stations count more, and one silent for over two hours no longer counts.
- **Doubt:** each station is foretold from the others. The worse that goes, the wider the forecast.

`src/wind.rs` checks itself against flat ground and the textbook speed-up over a low ridge. **Against real stations it helps little.** `cargo run --release --example wind_check` foretells each of six records from its neighbours, 15 to 50 km away: the error is 11 to 25 degrees on flat ground and 8 to 24 with hills, and 2 to 10 m/s either way. Two stations at the same hour differed by 33 degrees and a factor of two in speed. The model has no eddies, no winds made by the sun or the fire, and no downslope storms, which drove the Tubbs Fire.

So the next step is not in this program. It is a wind forecast from a weather service for the area, stations nearer to the fire, and frequent positions of the fire from aircraft, drones or satellites.

### Drills

```sh
phryktoria drill wildfire            # the whole story in text, through two real units and a 112 desk
phryktoria drill flood --seed 2
```

For a live session, set the same training clock for every program. Every warning then goes out as an exercise, in the category phones keep for tests:

```sh
export PHRYKTORIA_TRAINING=$(date +%s),30     # start now, 30 times faster
phryktoria drill files valley
phryktoria serve ... --at 38.5523,24.9540 --sensor-list valley/sensors.json --region valley/region.json
phryktoria drill wildfire --to http://127.0.0.1:8082
```

`web-drill/` compiles the same units, 112 desk and forecasts for a browser, with the officers and the weather in your hands. Build it with `web-drill/build.sh`, then serve `web-drill/dist`.

### How good are the forecasts?

`cargo run --release --example check_forecast 100` plays 100 random fires and 100 random floods and asks for a forecast 5, 30 and 60 minutes after confirmation:

| The forecast gave | Fire really came | Flood really came |
| --- | --- | --- |
| under 10% | 0 of 308 | 25 of 1,236 |
| 10–50% | 21 of 156 | 35 of 121 |
| 50–90% | 160 of 190 | 66 of 93 |
| over 90% | 281 of 281 | 48 of 50 |

The danger came before the earliest time given in 0 of 440 fire arrivals and 0 of 113 flood arrivals. In the first minutes of a flood the forecast is still vague, because nobody knows how long the rain will last.

**These events are invented.** The drill's fire and river use other equations and hidden values, but share the basic physics. The figures show that the method holds together, not that it is right about a real valley. Before anyone relies on it, replay many more recorded fires and floods, and let fire and river experts set the fuel, soil and river values.

`simulator/index.html` and `demo/index.html` open directly in a browser.

## What it promises, and how that is tested

| Property | Test |
| --- | --- |
| An acknowledged report is on disk. The program is killed four times during 1,000 submissions; none is lost and 112 receives each once | `tests/power_loss.rs` |
| Alert, SOS, receipt, answer and revocation cross two units, the mesh and the centre over TLS | `tests/power_loss.rs` |
| Unsigned, altered, expired, replayed or unknown-key alerts never reach the cell | `tests/alerts.rs` |
| A field alert needs two people, not two keys. A field team cannot cancel a national alert | `tests/alerts.rs` |
| The alerts on air do not depend on arrival order | `tests/alerts.rs` |
| A revoked key is shut out at once, across the mesh and after a restart | `tests/alerts.rs`, `tests/mesh.rs` |
| Only 112 can mark a report delivered. Other units cannot read reports or answers | `tests/reports.rs` |
| When 5G goes silent, reports move to Starlink; when both fail they wait, then go out. Byte counters confirm the path | `tests/failover.py` (root, Linux) |
| The private 5G network: SIM check, hidden SIM numbers, console over 5G, refusals, low battery, stopped SIM. Real core, simulated radio and phones | `tests/cell5g/run.py` (root, Linux) |
| The real base station takes the settings written here, and a phone joins it encrypted over the full 5G waveform and opens the console | `tests/cell5g/run.py` with `GNB` and `SRSUE` |
| Single bad readings, repeats, stale data and unlisted devices raise no alarm. Two sensors confirm. A detection never goes on air by itself | `tests/sensors.rs` |
| Wind over flat ground, a ridge, a valley and a crest matches theory; stations that disagree are trusted less | `src/wind.rs` |
| Fire speed, shape and slope, runoff, depth and water balance match known results | `tests/forecast.rs` |
| In both drills every settlement that is reached was warned at least 20 minutes (fire) or 30 minutes (flood) before | `tests/forecast.rs` |
| Four fires in the United States, recorded as they came out, misses included | `tests/forecast.rs` |
| The 2024 fire: no place that was reached is missed | `tests/forecast.rs` |
| The 2018 fire is foreseen from the first phone call, and the 2017 flood before its crest | `tests/forecast.rs` |
| No wind or rain reading, no forecast. A burnt sensor is no all-clear. Forecasts reach 112 but never the air | `tests/forecast.rs` |
| The real programs play a wildfire from first smoke to a signed alert, marked as an exercise | `tests/drill_live.py` |
| A ChirpStack message becomes a report at the 112 desk | `tests/power_loss.rs` |
| Danger to life goes first. Repeat senders rank lower but are kept | `tests/reports.rs` |
| Alerts and cancellations cross five units with 30% frame loss. Forged messages do not spread | `tests/mesh.rs` |
| An SOS, its receipt, its answer and an alert cross two real units by sound with hiss, and a third through Direwolf. The transmit button is down only while sending | `tests/field_live.py` |
| The modem survives noise, radios that bend the tones and sound cards that run fast or slow. Noise alone makes no message | `src/radio/modem.rs` |
| A thermal and a bridge camera over HTTP reach 112 through the radio. One camera never confirms itself | `tests/field_live.py`, `tests/cameras.rs` |
| A point in a picture becomes the right place on a hillside, or none if the place would be a guess | `src/camera/place.rs` |
| An SOS, its receipt and a radiation alert cross two units with RNode radios, then with RUI3 modules. A radio that restarts or is unplugged comes back | `tests/energy_live.py` (stand-ins for the radios) |
| Parts go off in order, the only way to 112 stays on, and a generator that fails is stopped | `src/power.rs`, `tests/energy_live.py` |
| LoRa airtime stays within 10% an hour, with a fifth reserved for alerts | `tests/mesh.rs` |
| A long CAP instruction is never cut inside a sentence | `tests/cap.rs` |
| One phone that holds connections open, or sends without end, cannot stop the console or other phones | `tests/power_loss.rs` |
| A clock that jumps back delays no report and stops no repeated alert | `tests/resilience.rs` |
| A damaged database is set aside, what can be read is carried over, and the unit starts | `tests/resilience.rs`, `tests/power_loss.rs` |
| One unreadable entry does not hold up the reports behind it | `tests/resilience.rs` |
| Every limit holds at its exact edge, in alerts, CAP, keys, links, mesh, storage and sensors | `tests/limits.rs`, `tests/sensors.rs` |
| What version 0.11 signed, sealed or locked still opens | `tests/compat.rs` |
| Broken or random messages never stop the program (3,000 random cases each run) | `tests/limits.rs` |
| A background job that fails starts again. If one hangs, systemd restarts the unit | `src/watch.rs`, `tests/power_loss.rs` |

`cargo test` runs 225 tests. To see whether they notice mistakes, we planted 873 small errors in the core with [`cargo-mutants`](https://mutants.rs) (alerts, CAP, keys, envelopes, links, mesh, storage, sensors and the unit itself): the tests caught 814. Some of the other 59 change nothing that matters, and some were outside the tests of that run, which left out the forecast. Tests for a few more were added afterwards. The fire, flood and wind models, the cameras, the radios and the energy manager were not part of this check.

## When something goes wrong

| What | What the unit does |
| --- | --- |
| Flood from one phone | After 5 new reports in 10 minutes the rest rank lower. After 60 they are refused until the 10 minutes end. Each address may hold 16 connections |
| Clock set back, or lost | Reports and repeated alerts go on. Forecasts start afresh. The console warns that alerts cannot be checked until the clock is set |
| Damaged database | It is renamed and kept. Revoked keys, alerts and reports that can still be read move to a new one |
| Job that fails or hangs | It starts again. If it hangs, the unit goes silent towards systemd, which restarts it after 45 seconds |

If revoked keys cannot be read from a damaged database, revoke them again. The limits count addresses, so they hold only if the access point leaves each phone its own ([details](deploy/README.md)).

## How trust works

| Key | Held by | May |
| --- | --- | --- |
| National | 112 platform | Issue alerts, revoke keys |
| Field | Incident officers | Issue alerts, two people together |
| Unit | One per field unit | Carry reports |
| Centre | 112 intake | Open reports, sign receipts and answers |

A report is encrypted to the centre when it is filed (X25519, HKDF-SHA256, XChaCha20-Poly1305). Units that pass it on see a tag and a priority. The unit where it was filed keeps a readable copy for its operator until the retention period ends, 30 days by default. All other messages are signed with Ed25519.

## Layout

| Path | Role |
| --- | --- |
| `src/alert.rs`, `src/cap.rs` | Compact signed alerts, authorisation policy, CAP 1.2 import |
| `src/keys.rs` | Roles, keyring, revocation, encrypted key files |
| `src/envelope.rs`, `src/sos.rs` | Sealed reports, signed receipts, encrypted answers |
| `src/store.rs` | SQLite storage, outbox and audit record |
| `src/mesh.rs`, `src/links.rs`, `src/health.rs` | Fragments, airtime, link probes, battery, operating modes |
| `src/node.rs` | One unit as a state machine with no sockets |
| `src/uplink.rs` | One connection to 112 for each link, tied to its network device |
| `src/cell5g.rs`, `src/simdb.rs`, `deploy/cell5g/` | The responders' private 5G network |
| `src/sensors.rs` | Sensor limits, confirmation and suggested alerts |
| `src/camera/` | Smoke, heat and water in pictures, and where on the map they are |
| `src/power.rs`, `src/cli/power.rs` | Meters, hours left, switches and the generator |
| `src/radio/lora.rs`, `src/cli/lora.rs` | The LoRa radios, and the limits of the open bands |
| `src/radio/`, `src/cli/radio.rs` | The VHF and UHF modem, packets, error repair, sound card and transmit button |
| `src/region.rs`, `src/wind.rs`, `src/fire.rs`, `src/flood.rs`, `src/forecast.rs` | Map, wind over hills, fire and river models, who is in danger |
| `src/replay.rs`, `data/` | Eleven real disasters and their records |
| `src/drill/`, `web-drill/` | Invented events, and the same drill in a browser |
| `src/centre.rs`, `src/desk.rs` | The 112 side |
| `src/guard.rs`, `src/watch.rs` | Connection limits, supervision of background jobs |
| `site/`, `.github/workflows/pages.yml` | The public pages and how they are published |
| `src/cli/` | Command line, start-up and web servers |
| `src/broadcast.rs` | Hand-off point for an LTE cell |
| `src/api.rs`, `web/` | Separate public and operator interfaces |

## Where hardware connects

- **LTE cell:** implement `CellBroadcast`. Only a `Verified` alert can become a broadcast.
- **Another LoRa radio:** implement `Module` in `src/cli/lora.rs`, or move bytes between the radio and `Node::next_frame` / `Node::on_frame`.
- **Real 112 platform:** speak the two calls in `desk::intake`, or run the centre beside it.

## What code alone cannot settle

- **Power cuts.** The kill test proves crash safety. A power cut also depends on the disk obeying a flush, so repeat the test on the real hardware.
- **Service file.** `deploy/phryktoria.service` passes `systemd-analyze verify`, and a test checks the messages to systemd. The sandbox settings have not yet run on a field computer.
- **Phone position.** Phones share it only with pages whose certificate they trust. Get one for a public name, then use `--public-tls` and `--public-url`. Without it the page asks people to describe where they are.
- **Unit keys.** A unit starts with nobody there, so its own key is a file only its user can read. Production units need a hardware security chip. Until then, revoke the key of any lost unit.
- **Captured units.** Someone holding a running unit can read reports filed on that unit.
- **Real LoRa radios, meters and switches.** The tests use stand-ins that speak the same words. Try each device on the bench, and the switches with a lamp, before the field.
- **Real cameras and VHF radios.** Neither has been connected yet. Sound levels, the delay of the transmit button, range, and the camera's exact direction need work on site: half a degree of error moves a fire 10 km away by 90 m sideways, and much more along the line of sight on flat ground.
- **Camera passwords.** They stand in the camera list and, while a picture is fetched, in the computer's list of running programs. Give the unit an account that can only view.
- **Real links.** The failover test uses two virtual cables. Starlink and 5G hardware still need a field test, including the time a dish takes to start.
- **Real 5G radio.** The tests carry the 5G signal over a cable as numbers, not through the air. They used srsRAN Project 25.10; repeat them with the OCUDU release you install. It needs a certified radio, filters, a frequency from the State and tests in a shielded room. Some phone models refuse private 5G networks, so choose the responders' phones by test.
- **"On air".** The console shows this when the base station has joined the core. That does not prove the transmitter works, so check with a phone.
- **SIM secrets.** They sit in the core's database on the unit. A captured unit exposes them, so issue new SIMs if one is lost.
- **Sensors.** The tests use messages made with ChirpStack's own library, not real devices. Limits, placing and false-alarm rates need field trials. After a restart the unit reports an alarm that still stands once more.
- **Mixed versions.** Update the 112 centre before the units: an older centre refuses sensor reports. Units before 0.13 refuse an alert about radiation, so send those as `industrial` until all are updated.
- **Links without a device.** `--probe` alone sets the operating mode, and the operating system chooses the path. Use `--link` to control it.
- **Wording.** The texts in `src/codes.rs` are samples. Civil Protection must approve the real ones.
- **Independent review.** The cryptography uses established libraries, but its design here has had no outside audit.

## Licence

Copyright (C) 2027 Saridakis Stamatis Christos. **All rights reserved.** The code is here to be read and evaluated. Any use needs written permission: see [`LICENSE`](LICENSE).

The map and weather records keep their own terms: see [`data/README.md`](data/README.md).
