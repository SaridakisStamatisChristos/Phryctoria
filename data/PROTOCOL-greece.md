# Independent test on four Greek fires, 2021 to 2025

Written and committed before the forecast was run on any of these fires. The forecast code is the one of versions 0.10 to 0.13, which had no independent test until now (`src/fire.rs` 0a1013db…, `src/forecast.rs` 04559172…, `src/wind.rs` 027e8318…, `src/sensors.rs` bbbfb9c8…). Each fire is run once, reported whatever comes out, and the model is not changed to fit them.

The fires were chosen for three reasons: they are in Attica, where the system would be shown; their start and some arrivals have published times; and the project had never used them. Nobody looked at what the forecast says about them first.

## What the unit is told

- **Wind:** the half-hourly reports of Athens airport (LGAV, 37.936 N 23.945 E), the mean speed and direction, not the gusts. Only reports up to the moment of each forecast count. The airport is 12 to 28 km from the fires, and that is the main weakness of this test. Other stations were nearer, but we have no record of them.
- **Heights:** SRTM, 90 m, resampled to 100 m. Against the accurate Mati terrain it is off by 4.5 m (rms).
- **Ground:** sea does not burn. Ground gentler than 3%, and a disc around each settlement sized for 3,000 people per square kilometre, burns as fields. All else burns as shrub. In the Mati region this agrees with CORINE on natural or developed ground for 73% of the land. Calling everything natural would agree for 75%, so the rule keeps the middle of towns from burning like shrub and adds no knowledge of plants.
- **Settlements:** GeoNames centres. Adames, the first houses of Lagonisi, and the start at Kryoneri are not in it and were placed by hand.

## Forecasts and what counts as right

| Fire | Forecast | Starts from | Reached within 3 hours | Not reached within 3 hours |
| --- | --- | --- | --- | --- |
| Varympompi, 3 August 2021 | 13:30 | Start 13:22, 38.1317 N 23.8044 E, 300 m | | Adames (19:00), Thrakomakedones, Acharnes, Kifisia, Kryoneri, Nea Erythraia, Ekali |
| | 18:15 | Varympompi square, 500 m | Adames (19:00) | Acharnes, Kifisia, Kryoneri, Nea Erythraia, Ekali, Metamorfosi |
| Penteli, 19 July 2022 | 17:25 | Start 17:19, 38.0633 N 23.9023 E, 300 m | Drafi (20:02) | Penteli (02:30), Nea Penteli, Vrilissia, Gerakas (03:00), Pallini (05:20), Pikermi, Rafina, Nea Makri, Dionysos |
| | 02:35 | Palaia Penteli, 500 m | | Vrilissia, Melissia, Chalandri, Agia Paraskevi, Dionysos |
| | 03:05 | East Gerakas, 500 m | Pallini (05:20) | Vrilissia, Chalandri, Agia Paraskevi, Paiania, Spata, Rafina |
| Kouvaras, 17 July 2023 | 12:35 | Start 12:27, Neos Kouvaras, 1 km | First houses of Lagonisi (15:27) | Keratea, Kalyvia, Koropi, Markopoulo, Agia Marina, Kitsi, Palaia Fokaia, Lavrio |
| Kryoneri, 26 July 2025 | 15:30 | Start 15:25, Drosopigi, 1 km | Kryoneri (17:04) | Afidnes, Kapandriti, Malakasa, Ekali, Nea Erythraia, Kifisia, Thrakomakedones, Dionysos, Stamata |
| | 17:05 | Kryoneri, 500 m | | Ekali, Nea Erythraia, Kifisia, Thrakomakedones, Varympompi, Acharnes |

That is 5 places reached and 56 not reached. Times are latest times: the fire may have arrived earlier.

**The time for Lagonisi is the weakest.** No source gives a clock time for its first houses. The Fire Service said that the fire covered 12 km in 2 hours, which is further than Lagonisi. An hour is added.

**Counted neither way**, because their time is unclear or close to the limit: Varympompi square in the 13:30 forecast, Thrakomakedones and the Olympic Village at 18:15, Anthousa, Dioni and Dasamari, Gerakas and Pallini at 02:35, Saronida and Anavyssos, Agios Stefanos, Anoixi, and Varympompi in the first Kryoneri forecast.

## Measures

1. Places reached: how many have a chance of 30% or more.
2. Places not reached: how many have 30% or more.
3. Most likely time against the real time.
4. The same with wind 30% weaker and 30% stronger, and turned 20° either way.

Five places are few. This test can show that something is wrong, but not that the forecast is good. Firefighting is not modelled, and all four fires were fought from the air until dark.

## Note added after the first run

The Penteli fire did not run the first time: its map, shared with the other two northern fires, ended before Paiania and Rafina, and the program stopped before any forecast. It got a map of its own, made by the same program with the same rule. Rules, wind, places and times are unchanged. The other three ran once, as committed.
