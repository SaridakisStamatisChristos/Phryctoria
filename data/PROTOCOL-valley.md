# Independent test on the Valley Fire, California, 12 September 2015

Written before the forecast was run on this fire, and before its terrain file was built. The code is version 0.9 (`src/fire.rs` 24db9968…, `src/forecast.rs` 2d5279da…), where the fire's own path counts only in part. The fire is run once, reported whatever comes out, and the model is not changed to fit it.

It was chosen because it is a forest fire near a wind station, with four dated positions, and because it did not simply follow the station's wind: that came from the west, and the fire ran south-east.

- **Start:** 13:24 local time, High Valley Road, 38.857 N 122.782 W, within 1 km. CAL FIRE's report puts the Konocti station 5.5 miles north-east of the place where four firefighters were hurt close to the start; we measured that back from the station.
- **Wind:** 8.05 m/s from 270°, all along: 18 mph from the west at Konocti at 14:00, the one reading with an official time. An untimed message gives 24 mph later, which the 30% stronger variation covers.
- **Ground:** everything above 370 m burns as wooded natural ground. Below is the valley floor with houses and fields, treated as at Tubbs. Clear Lake does not burn.

| Forecast | Starts from | Reached within 3 hours | Not reached within 3 hours |
| --- | --- | --- | --- |
| 13:35 | The start, 1 km | Hoberg's (15:00), Boggs Mountain helicopter base (15:26) | Kelseyville, Lower Lake, Clearlake, Calistoga |
| 15:05 | Hoberg's, 500 m | Boggs Mountain helicopter base (15:26), Harbin Hot Springs (16:41), Anderson Springs (17:30) | The same four |
| 16:45 | Harbin Hot Springs, 500 m | Anderson Springs (17:30), Hidden Valley Lake (18:07) | The same four |

Sources of the times: South Lake County Fire Protection District for 15:00 and 18:07; a message log for the helicopter base; the Press Democrat for Harbin Hot Springs; a resident's account in an agency report for Anderson Springs. They are latest times: the fire may have arrived earlier.

**Counted neither way**, because they fall close to the three-hour limit or have no clear time: Harbin Hot Springs in the 13:35 forecast, Hidden Valley Lake in the 15:05 forecast, and Middletown (houses burnt from about 21:00).

## Measures

1. Places reached: how many have a chance of 30% or more.
2. Places not reached: how many have 30% or more.
3. Most likely time against the real time, and whether the fire came before the earliest time given.
4. The same with wind 30% weaker and 30% stronger, and turned 20° either way.
5. The same with versions 0.7 and 0.8, each also with 1,500 versions of the fire, so that luck plays no part.

Positions are placed by hand, to about 500 m. Firefighting is not modelled.

## Note added after the first run

The first run used a faulty terrain file. Where two height tiles meet, at 38.823° N, one row of cells was about 700 m too low, which put a false trench across the fire's path. The check of that seam, printed while building the file, showed it. Only the reading of heights at a tile's edge was corrected, and the test was run again. The code, rules, wind, places and times are unchanged. The result of the faulty run was 3 of 7, with no needless alarm.
