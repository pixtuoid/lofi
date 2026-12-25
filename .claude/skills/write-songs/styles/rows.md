# The rows a song is dealt

[Hiphop's](#hiphop) and [sleep's](#sleep), after what the columns say. A song takes a row whole.

**The tune's six columns are ours, not the playlist's**: each choice comes as often as its column's others, and no two rows of a style open alike (opinion). The first four say how the main figure opens, the figure the song is known by. It is one phrase, which ends where half a bar passes with no new note. A note is long when the next one starts a beat or more after it.

| column | says |
|---|---|
| enters | where in the bar: `1` on steps 0 to 1, `1+` on 2 to 3, `2` on 4 to 7, `3` on 8 to 11, `4` on 12 to 15, leading into the next bar |
| notes | how many it has |
| starts | `ssL` two short notes, then a long one; `sss` short notes that run on; `sL` a short note, then a long one; `L` a long note |
| again | whether one of its first four notes is the one before it struck again |
| sits | where the middle one of all the tune's notes lies: `low` under C5, `mid` from C5 to E5, `high` over E5. Left alone, 37 of our first 47 tunes, hiphop's 27 and sleep's 20, sat in `mid` |
| peaks | in which third of the song the tune's highest note comes. Where it is struck more than once, its middle strike counts |

**The comp's three are one track's of the style's playlist**, one we have written no song to, measured 2026-12-24 as [basic-pitch](https://github.com/spotify/basic-pitch) hears it, its usual error on takes of ours taken off, as shares of all the comp's strikes. Within a tenth is near enough (opinion).

| column | says |
|---|---|
| comp on, comp odd | those on a beat, and those on an odd step |
| comp after | those just after a beat, steps 1, 5, 9 and 13. Seven in ten run on from a strike on that beat |

## hiphop

```text
enters  notes  starts  again  sits  peaks  comp on  comp odd  comp after
1       3      ssL     no     low   early  0.44     0.21      0.12
1       3      ssL     yes    mid   early  0.46     0.15      0.02
1       3      sL      no     mid   mid    0.41     0.29      0.17
1       3      L       yes    high  early  0.28     0.48      0.26
1       4-5    sss     yes    high  early  0.29     0.52      0.24
1       6-8    ssL     yes    mid   mid    0.41     0.45      0.33
1       6-8    sss     yes    mid   mid    0.26     0.45      0.22
1       6-8    sL      no     low   early  0.28     0.54      0.18
1       6-8    L       yes    high  mid    0.41     0.30      0.15
1       9+     ssL     yes    high  mid    0.38     0.29      0.16
1       9+     sss     no     low   early  0.32     0.44      0.17
1       9+     L       no     mid   late   0.44     0.41      0.20
1       9+     L       yes    high  mid    0.48     0.20      0.08
1+      3      ssL     no     high  mid    0.57     0.12      0.08
1+      3      sL      no     low   late   0.36     0.39      0.15
1+      3      sL      yes    mid   late   0.44     0.44      0.25
1+      4-5    ssL     no     mid   early  0.54     0.11      0.05
1+      4-5    sss     no     high  late   0.37     0.52      0.22
1+      4-5    sss     yes    mid   early  0.37     0.27      0.12
1+      4-5    sL      no     mid   early  0.40     0.28      0.08
1+      4-5    sL      yes    low   mid    0.27     0.54      0.28
1+      4-5    L       no     low   late   0.30     0.59      0.28
1+      4-5    L       yes    high  late   0.28     0.50      0.26
1+      6-8    ssL     no     low   mid    0.24     0.53      0.28
1+      6-8    sL      no     mid   early  0.34     0.45      0.20
1+      9+     sss     no     low   mid    0.29     0.46      0.23
2       3      ssL     yes    high  early  0.30     0.53      0.26
2       3      sL      yes    low   mid    0.27     0.48      0.21
2       3      L       yes    mid   mid    0.38     0.22      0.03
2       4-5    sss     no     low   mid    0.24     0.40      0.17
2       4-5    sss     yes    high  late   0.27     0.53      0.25
2       6-8    ssL     no     high  mid    0.39     0.27      0.11
2       6-8    ssL     yes    mid   late   0.40     0.42      0.21
2       6-8    sss     yes    mid   early  0.27     0.48      0.22
2       6-8    L       no     low   early  0.36     0.42      0.22
2       9+     ssL     yes    low   late   0.31     0.45      0.22
2       9+     sss     yes    high  early  0.36     0.32      0.11
2       9+     L       no     low   early  0.28     0.43      0.21
3       3      sL      yes    low   late   0.38     0.39      0.18
3       3      L       no     mid   early  0.31     0.44      0.12
3       3      L       yes    mid   mid    0.43     0.19      0.07
3       4-5    ssL     no     high  late   0.28     0.50      0.25
3       4-5    sss     no     low   late   0.48     0.19      0.03
3       4-5    sL      yes    low   early  0.34     0.20      0.08
3       6-8    sss     no     mid   mid    0.39     0.24      0.11
3       6-8    sL      no     high  late   0.41     0.47      0.17
3       6-8    sL      yes    mid   mid    0.43     0.41      0.35
3       9+     ssL     no     low   late   0.27     0.50      0.14
3       9+     sL      no     mid   late   0.29     0.47      0.20
3       9+     L       yes    high  late   0.31     0.53      0.26
4       3      ssL     yes    high  late   0.36     0.51      0.16
4       3      L       no     high  late   0.35     0.48      0.30
4       3      L       yes    low   early  0.50     0.18      0.07
4       4-5    ssL     yes    low   mid    0.43     0.17      0.08
4       4-5    sss     no     mid   late   0.34     0.44      0.21
4       4-5    L       yes    mid   early  0.50     0.06      0.04
4       6-8    sss     no     mid   early  0.41     0.43      0.22
4       6-8    sL      no     high  mid    0.47     0.28      0.12
4       9+     ssL     yes    high  late   0.28     0.37      0.18
4       9+     sss     no     high  early  0.28     0.60      0.33
4       9+     sss     yes    low   mid    0.34     0.30      0.13
4       9+     sL      no     low   mid    0.41     0.15      0.12
```

## sleep

```text
enters  notes  starts  again  sits  peaks  comp on  comp odd  comp after
1       4-5    ssL     no     low   late   0.27     0.50      0.25
1       6-8    ssL     yes    low   mid    0.20     0.55      0.29
1       9+     sss     yes    high  early  0.40     0.22      0.07
1+      3      sL      yes    mid   mid    0.40     0.30      0.15
1+      4-5    L       no     high  early  0.38     0.23      0.11
1+      6-8    sss     yes    low   late   0.26     0.45      0.20
2       3      L       no     mid   early  0.37     0.24      0.11
2       4-5    sL      no     high  early  0.42     0.11      0.06
2       9+     sss     no     low   mid    0.53     0.27      0.13
3       3      sL      yes    low   early  0.45     0.43      0.21
3       6-8    L       no     high  late   0.37     0.38      0.22
4       3      ssL     no     mid   late   0.34     0.38      0.13
4       9+     ssL     yes    mid   mid    0.58     0.23      0.13
```
