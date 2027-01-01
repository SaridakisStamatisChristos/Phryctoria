# Independent test on two fires in the United States

Written before the forecast was run on either fire. The forecast code is version 0.7, the same as in the Varnavas test (`src/fire.rs` d25c9a18…, `src/forecast.rs` 873214b2…). Both fires are reported whatever comes out, and the model is not changed to fit them.

They were chosen for their records: the arrival times come from official reconstructions, and the wind was measured.

## Camp Fire, California, 8 November 2018 (local time)

- **Start:** 06:20, 39.81028 N 121.43722 W, within 300 m.
- **Wind:** 13 m/s from 45°, all along. The Jarbo Gap station, 9 km from the start, had 25 to 30 mph (11 to 13 m/s) from the north-east; another study gives 12 to 14 m/s.
- **Ground:** everything on land burns as natural ground. Paradise is a town under pines, treated as Mati was.

| Forecast | Starts from | Reached within 3 hours | Not reached within 3 hours |
| --- | --- | --- | --- |
| 06:45 | The start, 300 m | Ridge west of Pulga (07:10), Concow (07:25), Pentz Road, Paradise (08:30), centre of Paradise (09:45) | Magalia, Stirling City, Chico, Berry Creek |
| 07:30 | Concow, 1 km | Pentz Road (08:30), centre of Paradise (09:45) | The same four |
| 08:30 | Pentz Road, 500 m | Centre of Paradise (09:45) | The same four |

Concow is the point 5.0 km from the start on the line to Concow Reservoir, where NIST puts the first burning houses; the 07:30 forecast starts 6.4 km out on that line. The ridge is the highest point on the same line before Concow.

## Marshall Fire, Colorado, 30 December 2021 (local time)

- **Start:** 11:08, Marshall Road at Colorado 93, 39.9536 N 105.2311 W, within 300 m.
- **Wind:** 24.6 m/s from 270°, all along. The National Weather Service gives 50 to 60 mph sustained (22 to 27 m/s) from the west.
- **Ground:** dry grass. East of 105.178 W, the towns of Superior and Louisville count as fields and houses, as in the Varnavas test.

| Forecast | Starts from | Reached within 3 hours | Not reached within 3 hours |
| --- | --- | --- | --- |
| 11:12 | The start, 300 m | Superior, Cherokee Avenue (12:15), highway US 36 (12:40), Louisville, Coal Creek (14:00) | Centre of Louisville, south Boulder, Lafayette, Broomfield |
| 12:15 | Superior, 300 m | US 36 (12:40), Louisville, Coal Creek (14:00) | The same four |

## Measures

1. Places reached: how many have a chance of 30% or more.
2. Places not reached within 3 hours: how many have 30% or more.
3. Most likely time against the real time, and whether the fire came before the earliest time given.
4. The same with wind 30% weaker and 30% stronger, and turned 20° either way.

Positions of streets are placed by hand from published coordinates and distances, to about 500 m. The forecast does not model embers that start new fires far ahead, or firefighting. No map of the burnt ground is used.
