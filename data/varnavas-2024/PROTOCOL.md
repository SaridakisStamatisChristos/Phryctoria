# Independent test on the Varnavas fire, 11 and 12 August 2024

Written before the forecast was run on this fire. The forecast code is version 0.7, unchanged (`src/fire.rs` d25c9a18…, `src/forecast.rs` 873214b2…, `src/rng.rs` 1df72c30…, `src/sensors.rs` 3f4e3310…).

## What the unit is told

- **Fire:** the positions reported at the time. Start 15:02, 38.24453 N 23.92875 E, within 300 m. Later forecasts start again from the newest reported position, as an operator would.
- **Wind:** 14 m/s from the north-north-east (22.5°), all along. Sources report 6 to 8 Beaufort from the north and north-east, through the night. This is a reported strength, not a station record.
- **Ground:** heights from a 90 m world model; fuel classified from a satellite picture taken on 7 August 2024, before the fire, with classes learnt from CORINE in the Mati region only.

## Forecasts and what counts as right

Each looks 3 hours ahead. "Reached" means the press log puts the fire at the houses by then.

| Forecast | Starts from | Reached within 3 hours | Not reached within 3 hours |
| --- | --- | --- | --- |
| 15:05 | The start, 300 m | Varnavas (by 17:09) | Grammatiko, Kapandriti, Stamata, Marathon |
| 19:45 | Ravines east of Stamata, 1 km | | Stamata (front there at 23:46), Rodopoli, Dionysos (01:00), Drosia, Agios Stefanos, Marathon, Grammatiko |
| 01:00 | First houses of Dionysos, 500 m | | Penteli (06:20), Drosia, Ekali, Nea Makri |
| 04:45 | Rapentosa, 1 km | Ridge of Penteli (05:39), first houses of Penteli (06:20) | Ekali, Nea Makri, Vrilissia |

Settlements whose time is unclear in the sources (Mikrochori, Kalentzi, Drafi, Anatoli) are left out. Settlements are marked at their centre, Penteli at its northern houses.

## Measures

1. Chance and time range for each place in the table.
2. How much of the ground forecast within 60, 120 and 180 minutes burnt by 12 August 12:05 (Copernicus EMSR746, 8,594 ha).
3. Distance of the forecast head after 3 hours against the mean speed from 15:02 to 19:45.
4. The same with wind of 10 and 18 m/s, and from 0° and 45°.

The model does not know firefighting. Whatever comes out is reported, good or bad. The model is not changed afterwards to fit this fire; a change would need yet another fire.

## Changed before the first run

- **Fuel.** The classifier learnt from CORINE agreed with CORINE only 47% of the time on ground it had not seen, so it was dropped. The rule is now: pixels of the 7 August picture with a short-wave red value under 170 (of 255, smoothed) are natural ground (shrub), brighter ones are fields and houses (farmland), water and quarries do not burn. In the Mati region this separates natural from developed ground correctly 76% of the time. Forest and shrub burn at the same speed in the model. North of the picture (38.245 N) everything on land counts as shrub.
- **Terrain.** Against the accurate Mati terrain, the 90 m model is off by 6.5 m (rms) and its slopes correlate at 0.95.
