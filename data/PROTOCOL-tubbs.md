# Independent test on the Tubbs Fire, California, 8 October 2017

Written before the forecast was run on this fire, and before its terrain file was built. The forecast code is version 0.8 (`src/fire.rs` 24db9968…, `src/forecast.rs` 5b95ae21…), the first with embers and with learning from the fire's own path. The fires of Mati, Varnavas, Camp and Marshall were used to develop it and no longer count as independent. The Tubbs Fire is run once, reported whatever comes out, and the model is not changed to fit it.

- **Start:** 21:43 local time, 38.60895 N 122.62879 W (County of Sonoma for the time, CAL FIRE for the place), within 300 m.
- **Wind:** 15 m/s from 45°, all along. The Santa Rosa station had its strongest gust at 30 m/s from the north-east; a study of this night found gusts of about twice the mean speed. The ridge station at Hawkeye had 22 m/s, which the 30% stronger variation covers in part. The path of the fire is known to us and runs as if the wind came from about 28°. We keep the station's direction, although it is the less favourable choice.
- **Ground:** everything above 70 m burns as natural ground, wooded hills as at Camp. Below 70 m is the plain of Santa Rosa with houses, roads and fields, treated as at Marshall and Varnavas.

| Forecast | Starts from | Reached within 3 hours | Not reached within 3 hours |
| --- | --- | --- | --- |
| 22:05 | The start, 300 m | 6.7 km towards Porter Creek Road (23:24) | Calistoga, Windsor, centre of Santa Rosa, St Helena |
| 23:30 | The point 6.7 km out, seen 23:24, 1 km | Fountaingrove (02:00), Larkfield-Wikiup (02:00) | The same four |
| 02:00 | Fountaingrove, 500 m | Highway 101 at Mendocino Avenue (03:00), Coffey Park (03:00), Fulton (03:09) | The same four |

Sources of the times: satellite (MODIS) at 23:24, which saw fire up to 6.7 km from the start; the report of the County of Sonoma for 02:00 and 03:00; satellite (VIIRS) for Fulton at 03:09.

**Where sources disagree:** newspapers have the fire at the city limits of Santa Rosa at about 01:00 and across Highway 101 at 02:00, an hour before the County's report. The County's times decide, as the official record. Fountaingrove in the 22:05 forecast, and Coffey Park in the 23:30 forecast, fall inside or outside the three hours depending on the source. They count neither way; their chance is reported.

**The point 6.7 km out** lies on the line from the start to the junction of Porter Creek Road and Petrified Forest Road, which were being evacuated at 23:00. So it uses only what was known that night.

## Measures

1. Places reached: how many have a chance of 30% or more.
2. Places not reached: how many have 30% or more.
3. Most likely time against the real time, and whether the fire came before the earliest time given.
4. The same with wind 30% weaker and 30% stronger, and turned 20° either way.
5. The same with the former version 0.7, without embers and without learning.
6. The same with each forecast on its own, so that it cannot learn from earlier reports.

Positions of districts are placed by hand, to about 500 m. Firefighting is not modelled. No map of the burnt ground is used.
