# Records of seven real disasters

The repository's licence covers the code, not these records. Each keeps the terms of its source, named below. Viewfinder Panoramas heights: © Jonathan de Ferranti.

**Two files are missing from the public repository:** `mati-2018/height.asc` and `mati-2018/fuel.asc`. We took them as prepared by the FIREYE project, which grants no licence. Without them `examples/replay` does not run and the test of the 2018 fire is skipped. They can be made again from the sources in the table.

## mati-2018: fire of eastern Attica, 23 July 2018

| File | Content | Source |
| --- | --- | --- |
| `height.asc` | Heights, 40 m cells | AWS Terrain Tiles (see the [attribution](https://github.com/tilezen/joerd/blob/master/docs/attribution.md)) |
| `fuel.asc` | Fuel codes | CORINE Land Cover 2018, © European Union, Copernicus Land Monitoring Service, EEA |
| `burnt-effis.json` | Burnt area, 1,362 ha | EFFIS feature 15060, © European Union |
| `wind.csv` | Mean wind at Mt. Penteli, 7 km west | [Lagouvardos et al. 2019](https://doi.org/10.1175/BAMS-D-18-0231.1): 15–16 m/s, then about 10, then 18. Direction WNW |
| `observed.json` | Arrival times | [IAWF](https://www.iawfonline.org/article/fire-globe-attica-region-greece-july-2018/); [Xanthopoulos and Mitsopoulos](https://firelinks.eu/wp-content/uploads/2019/11/Xanthopoulos-Mitsopoulos-The-catastrophic-fire-of-July-2018-in-Greece-for-Firelinks-site.pdf) (avenue 18:18); [Springer chapter](https://link.springer.com/chapter/10.1007/978-3-031-98257-6_3) (sea by 18:40); thetoc.gr on the prosecutor's report (Neos Voutzas 18:02) |

The grids, the EFFIS outline and the approximate positions were collected by the [FIREYE](https://github.com/nikolas-sapa/FIREYE) project. Its own modelled arrival times are not used. Choices made before the first run: land cover codes 311–313 and 112 (houses under pines) burn as forest, 322–324, 333 and 334 as shrub, 2xx as farmland, 141, 142 and 321 as grass, and the rest not at all. The call places the fire within 300 m.

## mandra-2017: flash flood of Mandra, 15 November 2017

| Value | Source |
| --- | --- |
| `rain.csv`: basin-average radar rain over the Soures basin, every 10 minutes | Read from figure 12b of [Varlas et al. 2019](https://doi.org/10.3390/rs11010045) and scaled to the published total of 194 mm |
| Basin 17.01 km², slope 0.0094, roughness from flow area and depth, crest 141–170–203 m³/s at 05:10–05:40 UTC | [Andreadakis et al. 2020](https://doi.org/10.3390/rs12244183) |
| Longest way of the water 8.5 km, fall 700 m, channel width 33 m | Our estimates, from the basin's size, its published heights and the surveyed section |

## varnavas-2024: fire of Varnavas, 11 and 12 August 2024

The rules of this test are in [PROTOCOL.md](varnavas-2024/PROTOCOL.md).

| File | Content | Source |
| --- | --- | --- |
| `height.asc` | Heights, 80 m cells | Viewfinder Panoramas 3" by J. de Ferranti, as the 8-bit tiles of [Jaanga](https://github.com/jaanga/terrain-de3-32-63), 20 m per level, smoothed. 6.5 m rms against the Mati terrain |
| `fuel.asc` | Natural (shrub, code 1) or developed ground (code 3) | Our rule on a false-colour picture of 7 August 2024 (modified Copernicus Sentinel data, from [attica-wildfire-eo](https://github.com/IoannisPan11/attica-wildfire-eo)) |
| `burnt.json` | Burnt by 12 August 12:05 | © 2024 European Union, Copernicus EMS, EMSR746, copied by FIREYE, simplified |
| `test.json` | Reported positions and times | [in.gr live log](https://www.in.gr/2024/08/11/greece/fotia-tora-sto-varnava-ixise-112/); start at 15:02 from the Fire Service, position from [Wikipedia](https://en.wikipedia.org/wiki/2024_Attica_wildfires); Varnavas by 17:09 from pelop.gr |
| `region.json` | Places | Village centres, placed by hand on the satellite picture |

The wind is a reported strength (6 to 8 Beaufort, north to north-east), not a station record. Check the terms of each source before publishing these files.

## camp-2018 and marshall-2021: two fires in the United States

The rules are in [PROTOCOL-abroad.md](PROTOCOL-abroad.md).

| Content | Source |
| --- | --- |
| Heights | Viewfinder Panoramas 3" through Jaanga, as for Varnavas. Steps of 20 m, coarse for nearly flat Colorado |
| Camp Fire times | [NIST TN 2252](https://nvlpubs.nist.gov/nistpubs/TechnicalNotes/NIST.TN.2252.pdf) and the [NIST timeline](https://calfire-umb05.azurewebsites.net/media/hi4dil40/full-10-prsentation_camp-fire-progression-timeline_national-institute-of-science-and-technology.pdf); start position from Wikipedia |
| Camp Fire wind, Jarbo Gap station | [CAL FIRE green sheet](https://www.firefighterclosecalls.com/wp-content/uploads/2018/12/18-CA-BTU-016737-Camp-Green-Sheet.pdf) |
| Marshall Fire times | [Fovell et al. 2022](https://doi.org/10.3390/atmos13050765) (Superior 12:15), [NOAA study](https://repository.library.noaa.gov/view/noaa/60225) (US 36 between 12:30 and 12:45), [National Weather Service](https://www.weather.gov/bou/MarshallFire20211230) (Louisville by 14:00, sustained wind) |
| Ground cover and street positions | Our own simple assumptions, in the rules |

NIST also publishes more than 2,200 timed observations of the Camp Fire as a [spreadsheet](https://data.nist.gov/od/id/mds2-2954). They are not used here.

## tubbs-2017: the Tubbs Fire, Santa Rosa, California

The rules are in [PROTOCOL-tubbs.md](PROTOCOL-tubbs.md).

| Content | Source |
| --- | --- |
| Heights | Viewfinder Panoramas 3" through Jaanga, steps of 20 m |
| Start, satellite positions at 23:24 and 03:09, gusts about twice the mean wind | [Coen et al. 2018](https://doi.org/10.3390/atmos9120462); start time from the County |
| Arrival at Fountaingrove, Larkfield-Wikiup, Highway 101 and Coffey Park | [County of Sonoma, after action report](https://sonomacounty.gov/Main%20County%20Site/Administrative%20Support%20&%20Fiscal%20Services/Emergency%20Management/Documents/_Documents/Sonoma-County-2017-Wildfires-EOC-AAR-FINAL-CORRECTED-6JUN2018.pdf) |
| Strongest gust at the Santa Rosa station | [Mass and Ovens 2019](https://doi.org/10.1175/BAMS-D-18-0037.1) |
| Ground cover and positions of districts | Our own simple assumptions, in the rules |

## valley-2015: the Valley Fire, Lake County, California

The rules are in [PROTOCOL-valley.md](PROTOCOL-valley.md).

| Content | Source |
| --- | --- |
| Heights | Viewfinder Panoramas 3" through Jaanga, two tiles joined at 38.823° N |
| Start, and wind at Konocti at 14:00 | [CAL FIRE green sheet](https://lessonslearned-prod-media-bucket.s3.us-gov-west-1.amazonaws.com/s3fs-public/2023-02/Valley%20Fire%20Shelter%20Deployment%20and%20Burn%20Injuries%20Green%20Sheet.pdf); place of the station from the [Iowa Environmental Mesonet](https://mesonet.agron.iastate.edu/sites/site.php?network=CA_DCP&station=KELC1) |
| Hoberg's by 15:00, Hidden Valley Lake by 18:07 | [South Lake County Fire Protection District](https://www.southlakecountyfire.org/the-valley-fire) |
| Helicopter base by 15:26 | [Message log](http://www.socminco.com/VALLEY-FIRE.htm) |
| Harbin Hot Springs 16:41 | [Press Democrat](https://pressdemocrat.com/news/4489089-181/revisiting-the-valley-fires-initial), read as a search extract |
| Anderson Springs about 17:30 | A resident, in an [agency report](https://wjla.com/news/nation-world/some-say-they-werent-warned-about-california-wildfires) |
| Ground cover and positions of places | Our own simple assumptions, in the rules |

## tubbs-2017-measured and valley-2015-measured

The same fires with hourly station records from the [Iowa Environmental Mesonet](https://mesonet.agron.iastate.edu/sites/obhistory.php?station=KELC1&network=CA_DCP): Santa Rosa (RSAC1), Hawkeye (HWKC1) and Atlas Peak (ATLC1) for Tubbs; Konocti (KELC1), Hawkeye and Knoxville (KNXC1) for Valley. Directions come in 16 steps. The stations measure at 6.1 m, so speeds were raised by 15% to 10 m, the usual factor over open ground. The place of Knoxville is right to about a kilometre. These records were read after the tests in the protocols, so they are not independent tests.

## varympompi-2021, penteli-2022, kouvaras-2023, kryoneri-2025: four fires in Attica

The rules are in [PROTOCOL-greece.md](PROTOCOL-greece.md).

| Content | Source |
| --- | --- |
| Heights | NASA SRTM, 3", public domain, through [allenai/srtm-global-void-filled](https://huggingface.co/datasets/allenai/srtm-global-void-filled) |
| Ground cover | Our own rule, in the rules of the test |
| Settlements | [GeoNames](https://www.geonames.org), CC BY 4.0 |
| Wind | Athens airport (LGAV), half-hourly reports, from the [Iowa Environmental Mesonet](https://mesonet.agron.iastate.edu) |
| Varympompi | Start from [a study of the fires of August 2021](https://www.publish.csiro.au/wf/Fulltext/wf22148); Adames from press logs of 3 August 2021 |
| Penteli | Start from [Iliopoulos et al. 2023](https://doi.org/10.3390/environsciproc2023026189); later times from press logs of 19 and 20 July 2022 |
| Kouvaras | Start from the press; 12 km in 2 hours from the [Fire Service](https://www.naftemporiki.gr/society/1495063/fotia-ston-koyvara-prosagogi-enos-ypoptoy-kalypse-12-chlm-se-2-ores-i-pyrkagia/) |
| Kryoneri | Start from the Fire Service; burning houses from [CNN Greece](https://www.cnn.gr/ellada/story/488440/anekselegkti-i-fotia-sti-drosopigi-konta-ston-agio-stefano-megali-kinitopoiisi) |
