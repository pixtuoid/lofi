# The rows a tune is dealt

[Hiphop's](#hiphop), [sleep's](#sleep), after what their columns say.

A row is one track of the style's playlist, one we have written no song to, as a transcriber heard it with its usual error taken off (measured 2026-12-24). A song takes a row whole, since what is in it is known to live in one tune, and the pull request that adds the song takes the row out.

**The first four say how the main figure opens**, the figure the song is known by. A note is long when the next one starts a beat or more after it, and a phrase ends where half a bar passes with no new note.

| column | says |
|---|---|
| enters | where in the bar: `1` on steps 0 to 1, `1+` on 2 to 3, `2` on 4 to 7, `3` on 8 to 11, `4` on 12 to 15, leading into the next bar |
| holds | how many notes |
| starts | `ssL` two short notes, then a long one or silence; `sss` short notes that run on; `sL` a short note, then a long one; `L` a long note |
| again | whether one of its first four notes is the one before it struck again |

**The rest are of the whole tune, or of all the comp's strikes**, as shares from 0 to 1 but where it says otherwise. Within a tenth is near enough.

| column | says |
|---|---|
| top at | how far through the tune its highest note comes, the middle one where it is struck more than once |
| high | the note over which the highest tenth of its notes lie; its very highest lies up to a fourth over that, as far as the style's lead goes |
| same | of its moves from one note to the next inside a phrase, those that strike the same note again |
| quick | of the notes struck again, those that come within an eighth of the first; the others wait a beat or more |
| falls | where it moves on from a note struck again, how often it goes down |
| like 1, like 4 | lay each bar it sings over the next one, or the fourth after it: the notes that are the same in the same place |
| gaps | how many times in eight bars a whole bar or more passes with no new note |
| phrase top | how far through a phrase's notes its highest comes |
| on beat | of its notes, those struck on one of the four beats |
| comp on, comp odd | of the comp's strikes, those on a beat, and those on an odd step |
| comp after | those just after a beat, steps 1, 5, 9 and 13. Seven in ten run on from a strike on that beat |

## hiphop

```text
enters  holds  starts  again  top at  same  quick  like 1  like 4  gaps  phrase top  comp on  comp odd  comp after
1       3      L       yes    0.73    0.36  0.38   0.06    0.33    0.4   0.39        0.27     0.48      0.21
1       4-5    L       no     0.64    0.16  0.61   0.08    0.22    1.4   0.32        0.35     0.48      0.30
1       4-5    L       no     0.71    0.08  1.00   0.17    0.59    2.5   0.53        0.28     0.54      0.18
1       4-5    sL      no     0.55    0.24  0.30   0.25    0.25    0.3   0.15        0.50     0.06      0.04
1       4-5    sL      no     0.94    0.26  0.34   0.07    0.25    2.6   0.34        0.34     0.45      0.20
1       4-5    ssL     yes    0.14    0.24  0.57   0.01    0.52    1.9   0.54        0.32     0.44      0.17
1       4-5    ssL     yes    0.72    0.27  0.07   0.22    0.63    2.1   0.25        0.36     0.39      0.15
1       4-5    sss     no     0.48    0.22  0.51   0.04    0.18    1.2   0.40        0.44     0.44      0.25
1       4-5    sss     yes    0.40    0.50  0.90   0.09    0.33    0.8   0.09        0.34     0.44      0.21
1       6-8    sss     yes    0.49    0.68  0.31   0.01    0.28    1.3   0.49        0.47     0.28      0.12
1       9+     sss     no     0.83    0.12  0.54   0.24    0.57    1.6   0.33        0.29     0.52      0.24
1       9+     sss     yes    0.67    0.45  0.85   0.08    0.11    1.1   0.39        0.43     0.17      0.08
1+      3      L       yes    0.70    0.21  0.51   0.13    0.29    0.7   0.35        0.38     0.39      0.18
1+      3      sL      yes    0.64    0.27  0.67   0.10    0.17    2.1   0.15        0.50     0.18      0.07
1+      3      sL      yes    0.70    0.30  0.63   0.18    0.27    0.3   0.34        0.31     0.45      0.22
1+      4-5    L       no     0.47    0.18  0.21   0.13    0.77    1.6   0.00        0.43     0.41      0.35
1+      4-5    L       yes    0.87    0.46  0.68   0.18    0.24    1.8   0.21        0.28     0.37      0.18
1+      6-8    L       yes    0.09    0.12  0.53   0.10    0.53    0.1   0.46        0.39     0.24      0.11
1+      6-8    sL      yes    0.85    0.22  0.35   0.02    0.20    0.4   0.34        0.48     0.20      0.08
1+      9+     ssL     no     0.53    0.28  0.47   0.10    0.22    1.5   0.45        0.34     0.20      0.08
2       3      L       no     0.24    0.23  0.43   0.11    0.31    0.9   0.46        0.38     0.29      0.16
2       3      L       yes    0.36    0.43  0.54   0.03    0.20    1.6   0.27        0.36     0.32      0.11
2       3      sL      no     0.64    0.17  0.01   0.14    0.47    2.2   0.08        0.31     0.44      0.12
2       3      ssL     no     0.68    0.05  0.76   0.06    0.56    1.7   0.42        0.38     0.22      0.03
2       4-5    L       no     0.68    0.12  0.01   0.09    0.12    2.3   0.36        0.54     0.11      0.05
2       4-5    L       yes    0.79    0.31  0.32   0.10    0.29    0.8   0.36        0.27     0.54      0.28
2       4-5    L       yes    0.88    0.17  0.55   0.22    0.39    1.0   0.44        0.34     0.30      0.13
2       4-5    sss     yes    0.63    0.50  0.70   0.49    0.62    0.0   0.17        0.31     0.53      0.26
2       6-8    L       no     0.54    0.31  0.20   0.15    0.36    2.7   0.46        0.36     0.51      0.16
2       9+     L       no     0.71    0.11  0.91   0.03    0.42    1.4   0.07        0.41     0.29      0.17
2       9+     L       no     0.80    0.18  0.49   0.05    0.12    1.1   0.51        0.24     0.53      0.28
2       9+     L       yes    0.20    0.21  0.45   0.05    0.49    1.7   0.43        0.36     0.42      0.22
2       9+     sss     no     0.37    0.22  0.66   0.05    0.39    2.0   0.28        0.43     0.19      0.07
2       9+     sss     no     0.75    0.18  0.73   0.09    0.15    1.4   0.22        0.44     0.41      0.20
3       3      L       no     0.92    0.12  0.59   0.24    0.23    1.1   0.33        0.28     0.50      0.25
3       3      L       yes    0.13    0.09  0.51   0.10    0.18    1.7   0.43        0.28     0.43      0.21
3       3      L       yes    0.50    0.23  0.58   0.16    0.30    2.2   0.53        0.29     0.47      0.20
3       3      sL      no     0.53    0.06  0.43   0.03    0.30    1.5   0.34        0.57     0.12      0.08
3       3      ssL     yes    0.79    0.34  0.84   0.06    0.06    2.1   0.25        0.41     0.43      0.22
3       4-5    sss     no     0.23    0.24  0.62   0.10    0.46    1.9   0.46        0.28     0.50      0.26
3       4-5    sss     yes    0.77    0.48  0.57   0.33    0.55    1.4   0.30        0.44     0.21      0.12
3       6-8    sss     no     0.53    0.13  0.19   0.08    0.63    1.0   0.30        0.48     0.19      0.03
3       6-8    sss     yes    0.16    0.27  0.75   0.17    0.23    1.4   0.23        0.40     0.42      0.21
3       9+     sss     no     0.11    0.29  0.65   0.28    0.36    0.0   0.39        0.27     0.48      0.22
4       3      L       no     0.55    0.13  0.59   0.20    0.52    1.4   0.23        0.37     0.27      0.12
4       3      L       yes    0.59    0.14  0.13   0.01    0.42    2.0   0.20        0.46     0.15      0.02
4       3      ssL     no     0.30    0.13  0.23   0.52    0.32    0.3   0.69        0.28     0.60      0.33
4       3      ssL     no     0.48    0.15  0.26   0.07    0.18    1.7   0.52        0.41     0.45      0.33
4       3      ssL     no     0.50    0.25  0.34   0.20    0.42    1.7   0.45        0.41     0.15      0.12
4       3      ssL     no     0.63    0.14  0.56   0.14    0.26    1.4   0.51        0.41     0.47      0.17
4       3      ssL     yes    0.22    0.39  0.51   0.03    0.53    2.6   0.22        0.27     0.50      0.14
4       3      ssL     yes    0.51    0.26  0.47   0.05    0.30    1.8   0.53        0.40     0.28      0.08
4       3      ssL     yes    0.56    0.65  0.42   0.20    0.30    2.6   0.22        0.24     0.40      0.17
4       4-5    sL      yes    0.87    0.49  0.71   0.04    0.18    2.0   0.24        0.41     0.30      0.15
4       4-5    sss     no     0.40    0.12  0.34   0.04    0.36    1.1   0.43        0.28     0.48      0.26
4       6-8    L       no     0.77    0.25  0.59   0.12    0.23    0.7   0.20        0.39     0.27      0.11
4       9+     L       yes    0.65    0.42  0.52   0.17    0.42    0.0   0.15        0.26     0.45      0.22
4       9+     sL      no     0.51    0.07  0.42   0.05    0.10    0.9   0.33        0.27     0.53      0.25
4       9+     sss     no     0.01    0.23  0.46   0.10    0.42    1.0   0.30        0.30     0.59      0.28
4       9+     sss     no     0.84    0.14  0.29   0.27    0.22    0.4   0.45        0.29     0.46      0.23
4       9+     sss     yes    0.14    0.59  0.80   0.42    0.35    0.5   0.41        0.30     0.53      0.26
4       9+     sss     yes    0.38    0.23  0.48   0.16    0.39    0.6   0.45        0.37     0.52      0.22
```

## sleep

```text
enters  holds  starts  again  high  same  quick  falls  top at  like 4  on beat  comp on  comp odd  comp after
1       4-5    L       no     C#5   0.35  0.49   0.69   0.31    0.28    0.47     0.38     0.23      0.11
1       4-5    L       yes    F5    0.42  0.35   0.29   0.00    0.31    0.27     0.34     0.38      0.13
1+      3      ssL     yes    A5    0.60  0.66   0.71   0.06    0.29    0.18     0.37     0.38      0.22
1+      4-5    sss     yes    F#5   0.33  0.69   0.86   0.47    0.14    0.49     0.37     0.24      0.11
2       3      sL      yes    B4    0.33  0.42   0.50   0.68    0.30    0.16     0.20     0.55      0.29
2       4-5    L       yes    B5    0.26  0.46   0.79   0.79    0.17    0.28     0.26     0.45      0.20
2       6-8    L       no     A5    0.34  0.76   0.47   0.16    0.27    0.39     0.45     0.43      0.21
3       3      L       yes    A5    0.19  0.17   1.00   0.74    0.43    0.85     0.58     0.23      0.13
3       4-5    sss     no     B5    0.02  1.00   -      0.61    0.30    0.71     0.53     0.27      0.13
3       4-5    sss     yes    G5    0.18  0.79   0.61   0.21    0.34    0.44     0.42     0.11      0.06
4       3      sL      no     C#5   0.18  0.53   0.43   0.61    0.23    0.35     0.40     0.22      0.07
4       4-5    L       yes    E5    0.39  0.56   0.44   0.97    0.33    0.25     0.40     0.30      0.15
4       4-5    sss     yes    A5    0.54  0.54   0.82   0.72    0.06    0.38     0.27     0.50      0.25
```
