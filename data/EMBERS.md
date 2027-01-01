# Embers: what was chosen, and from where

Written before the first run with embers on any fire.

| Setting | Value | Reason |
| --- | --- | --- |
| Who throws embers | Forest, in wind above 8 m/s (29 km/h) | Crowning needs trees and wind |
| Distance | Lognormal, median 300 m at 50 km/h, spread 0.95 | So that 2% go beyond 2 km, the distance [Alexander and Cruz](https://www.frames.gov/documents/catalog/alexander_and_cruz_2014b.pdf) call common, and 0.15% beyond 5 km, which they call documented. Lognormal: Sardoy et al. 2008 |
| Effect of wind | Distance in proportion to wind | [Albini, Alexander and Cruz 2012](https://www.researchgate.net/publication/267988468) |
| Largest distance | 5 km at 50 km/h, in proportion to wind | As above |
| Short ones | Under 500 m they are dropped | The front overruns them, and the 10% rule already contains them |
| How many | 0.1 for each hectare of forest burnt, from version to version a factor of exp(1) either way | Our assumption. No good count exists |
| Direction | Downwind, 9° standard deviation | Our assumption, as in the drill since version 0.6 |
| New fire | Starts after the flight and 3 minutes, and needs another 10 to 30 minutes to reach full speed | Point fires take about half an hour to build up |

The Camp, Mati, Varnavas and Marshall fires are used from now on to check the change, so none of them is an independent test any more. The Tubbs Fire of 2017 is kept for that. It is run once, after the code is frozen.

## Learning from the fire's own path

Added after the first run with embers, which raised the chance at the edge of Paradise only from 17% to 24%. The reason lay in the wind as well: the fire ran as if the wind came from 55° and later 75°, not the station's 45°. At Varnavas it ran in the right direction, but at half the speed of the rule.

When a second position of the same fire is reported, the forecast now compares the way between them with the wind and the 10% rule. It corrects its direction and its pace by a Kalman step.

| Setting | Value | Reason |
| --- | --- | --- |
| Direction before any path is known | 15° spread, as since version 0.7 | Unchanged |
| Error of one leg as a sign of direction | 10°, and the uncertainty of both positions | Our assumption: terrain bends a fire |
| Error of one leg as a sign of pace | 0.3 (logarithm), and the same | Our assumption |
| Change from one leg to the next | 8° and 0.15 | Our assumption |
| Limits of the learnt pace | 1 to 1.6 times the rule | The first try allowed 0.6. It halved the early alarms at Varnavas, but missed Penteli on the last morning. A slow fire can run again, so a slow past is ignored |
| Legs that count | At least 500 m and 10 minutes, and less than 60° off the wind | A report far to the side comes from a flank |

## What came of it

Frozen as version 0.8 on 1 January 2027, then run on the Tubbs Fire. It found 4 of 6 places, with no needless alarm in 12 checks. Version 0.7 finds 5 of 6. The learnt direction cost Coffey Park: each forecast on its own, without learning, gives it 53%. Nothing was changed after that run. The neutral places of the protocol came out at 34% (Fountaingrove at 22:05) and 38% (Coffey Park at 23:30).

After the freeze, the only change outside tests and documents was the name of the fire added to the list in `src/replay.rs`, which the protocol did not foresee. The forecast files kept their checksums.

## Version 0.9: the path counts only in part

The Tubbs Fire showed that version 0.8 trusted the path too much. Camp, Varnavas, Marshall and Tubbs were used to choose the change, so none of them is independent for version 0.9.

| Setting | Value | Reason |
| --- | --- | --- |
| Share of versions that ignore the path | Half | No way to know beforehand whether a fire will turn |
| Turn from one stretch to the next | 20° spread, added to what was learnt | Stretches turned by 20° at Camp, 20° at Varnavas and about 50° at Tubbs |
| Change of pace from one stretch to the next | 0.4 (logarithm) | It was 0.2 at Camp, and 0.4 and 1.4 at Varnavas |
| Versions for each forecast | 480 instead of 120 | With 120, chance alone moves a result near the 30% limit by 4 points |

**A correction to the comparison of 0.7 and 0.8.** With 120 versions, luck decided several places near the limit. With 1,500 versions, the four fires give:

| | Version 0.7 | Version 0.8 | Version 0.9 |
| --- | --- | --- | --- |
| Places found, of 21 | 16 | 17 | 18 |
| Needless alarms, in 50 checks | 4 | 4 | 4 |

So the fall from 5 to 3 needless alarms, reported for version 0.8, was luck. Version 0.9 as shipped, with 480 versions, finds 17: Pentz Road from the first call comes out at 26% instead of 32%.

**What came of version 0.9:** 3 of 7 on the Valley Fire, no needless alarm in 12 checks. Versions 0.7 and 0.8 find the same three places there. Nothing was changed after that run.

## Version 0.10: several stations and the hills

No setting was fitted to a fire. Two were considered and left alone. Stations differ far more than the 15 degrees and 15% that the forecast allows for a single one. Allowing 20 degrees and 30 to 40% found no more places on the five fires and raised needless alarms from 4 to 6, so the values stayed.
