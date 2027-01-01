# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.0](https://github.com/pixtuoid/lofi/compare/v0.3.0...v0.4.0) - 2027-01-01

### Added

- lofi house plays by day, 21 written songs ([#394](https://github.com/pixtuoid/lofi/pull/394))
- jazz lofi plays by day, 21 written songs ([#384](https://github.com/pixtuoid/lofi/pull/384))
- bossa nova, a style that plays 21 written songs ([#383](https://github.com/pixtuoid/lofi/pull/383))
- a written song's filter goes through the points its file writes ([#375](https://github.com/pixtuoid/lofi/pull/375))
- sleep plays ten songs on a hollow-bodied electric guitar ([#371](https://github.com/pixtuoid/lofi/pull/371))
- a written song can strike a cross-stick ([#367](https://github.com/pixtuoid/lofi/pull/367))
- a written song can strike a shaker and a clap ([#361](https://github.com/pixtuoid/lofi/pull/361))
- a song keeps its style's sound whatever the hour ([#350](https://github.com/pixtuoid/lofi/pull/350))
- sleep plays songs written note by note ([#346](https://github.com/pixtuoid/lofi/pull/346))
- a written song marks how hard a drum is struck ([#341](https://github.com/pixtuoid/lofi/pull/341))
- a written song names sixths, ninths, thirteenths and diminished sevenths ([#327](https://github.com/pixtuoid/lofi/pull/327))
- hiphop plays songs written note by note ([#296](https://github.com/pixtuoid/lofi/pull/296))
- a written song can play its chords on a nylon-string guitar ([#299](https://github.com/pixtuoid/lofi/pull/299))
- the vinyl's crackle ticks as the playlists' does ([#263](https://github.com/pixtuoid/lofi/pull/263))
- hiphop's songs mix triads and seventh chords, and some songs in both styles change chord inside a bar ([#238](https://github.com/pixtuoid/lofi/pull/238))
- in an empty room the chords play their rhythm too, softly ([#261](https://github.com/pixtuoid/lofi/pull/261))
- the tape's wow drifts, differently in each song, instead of repeating every 1.4 s ([#249](https://github.com/pixtuoid/lofi/pull/249))
- a song opens on its keys and rests its band at most once, and hiphop draws its playlist's tempos ([#241](https://github.com/pixtuoid/lofi/pull/241))
- the kit plays as wide as the playlists' kits do, wider the higher it sounds ([#248](https://github.com/pixtuoid/lofi/pull/248))
- the tape's hiss is gone, and the texture is the vinyl's crackle alone ([#239](https://github.com/pixtuoid/lofi/pull/239))
- the bass plays a part of its own, a line that follows the kick ([#229](https://github.com/pixtuoid/lofi/pull/229))
- the drums play a part of their own, as each playlist's drummers do ([#223](https://github.com/pixtuoid/lofi/pull/223))
- a hiphop song's comp can sound on a piano, playing a part of its own ([#217](https://github.com/pixtuoid/lofi/pull/217))
- a line bass's harmonics are fitted to the hiphop playlist's lines ([#194](https://github.com/pixtuoid/lofi/pull/194))
- a hiphop song's guitar plays a part of its own, strummed or picked on six strings ([#202](https://github.com/pixtuoid/lofi/pull/202))
- the kick, the snare and the hats are each fitted to the hiphop playlist's ([#193](https://github.com/pixtuoid/lofi/pull/193))
- each lane plays as wide as its stems, its side turning and cancelling on the fold ([#183](https://github.com/pixtuoid/lofi/pull/183))
- a song brings its lead in and out by section and hands its comp to a second instrument ([#188](https://github.com/pixtuoid/lofi/pull/188))
- a hiphop song's comp sounds on a guitar or the EP ([#172](https://github.com/pixtuoid/lofi/pull/172))
- each hiphop song plays a kit of its own, its spans set from its playlist's quartiles ([#167](https://github.com/pixtuoid/lofi/pull/167))
- sleep's bass is a pedal on its key's tonic ([#157](https://github.com/pixtuoid/lofi/pull/157))
- the bass is a plucked string ([#152](https://github.com/pixtuoid/lofi/pull/152))
- the bass reaches down to E1, where its playlist's bass sits ([#143](https://github.com/pixtuoid/lofi/pull/143))
- the snare rings with a recorded kit's modes and rises as its snares do, over band-passed noise hats ([#131](https://github.com/pixtuoid/lofi/pull/131))
- the lead sings LOFI-BIBLE R9's pentatonic pool, its strong beats over the root ([#77](https://github.com/pixtuoid/lofi/pull/77))
- the bass plays the tracks' rhythm, a bar at a time, each note held toward the next ([#76](https://github.com/pixtuoid/lofi/pull/76))
- the night plays at the slower half of the tracks' tempos ([#72](https://github.com/pixtuoid/lofi/pull/72))
- the lead sings over its comp, the day at R10's density ([#68](https://github.com/pixtuoid/lofi/pull/68))
- songs walk Lofi Girl's short loops in all twelve keys ([#65](https://github.com/pixtuoid/lofi/pull/65))
- most songs and every night keep a backbeat, and the plate dips with its lanes ([#64](https://github.com/pixtuoid/lofi/pull/64))
- the beat comes up out of the pad, and every lane dips under the kick ([#63](https://github.com/pixtuoid/lofi/pull/63))

### Fixed

- a pluck's, a kalimba's and a vibraphone's notes stop by their end, no longer cut off as they ring ([#389](https://github.com/pixtuoid/lofi/pull/389))
- drums that come in after an empty room are at their level from the first hit ([#382](https://github.com/pixtuoid/lofi/pull/382))
- a style's lead sounds as loud on every instrument it can play ([#351](https://github.com/pixtuoid/lofi/pull/351))
- a song comes back only after the rest of its style ([#334](https://github.com/pixtuoid/lofi/pull/334))
- every style plays every room at one loudness ([#336](https://github.com/pixtuoid/lofi/pull/336))
- hiphop's drums play 3 dB louder, to fill as much of the mix as its playlist's ([#308](https://github.com/pixtuoid/lofi/pull/308))
- hiphop's pad sits 6 dB further back in a working room ([#300](https://github.com/pixtuoid/lofi/pull/300))
- *(dsp)* [**breaking**] centroid_hz and band_energy_share weigh both ends of the spectrum like the rest, and shaped_noise_loop's bands end at 22,050 Hz ([#284](https://github.com/pixtuoid/lofi/pull/284))
- the electric piano's notes ring as a Rhodes' do, not dying within half a second ([#273](https://github.com/pixtuoid/lofi/pull/273))
- each song draws its kit from its own playlist's range ([#262](https://github.com/pixtuoid/lofi/pull/262))
- sleep's pad sits further back, and its keys and lead with it ([#252](https://github.com/pixtuoid/lofi/pull/252))
- sleep's keys play as softly as written, each lane's level given and not read off its peak ([#242](https://github.com/pixtuoid/lofi/pull/242))
- the texture bed loses its room hum, a fixed 90 Hz sine off every song's key ([#204](https://github.com/pixtuoid/lofi/pull/204))
- *(compose)* the minor sixth's low limit is Hoffmann's G2, not F2 ([#177](https://github.com/pixtuoid/lofi/pull/177))

## [0.3.0](https://github.com/pixtuoid/lofi/compare/v0.2.0...v0.3.0) - 2026-10-27

### Added

- *(stream)* the plate rings wetter, as deep as the judge took it ([#50](https://github.com/pixtuoid/lofi/pull/50))
- *(tools)* lofi_measure --pins measures every pinned constant again, beside the source's value ([#46](https://github.com/pixtuoid/lofi/pull/46))
- *(tools)* lofi_measure --staging prints each staging gain beside the whole-lane medians it stands in for ([#45](https://github.com/pixtuoid/lofi/pull/45))
- *(synth)* hats sound, a metallic hash under the drums' chain ([#42](https://github.com/pixtuoid/lofi/pull/42))
- the night ducks only under kicks that sound, its tempo sits inside MEASURED, and chords sound clear ([#40](https://github.com/pixtuoid/lofi/pull/40))
- the bass window rises to G1-F#2, an octave under a chord voice it would crowd ([#37](https://github.com/pixtuoid/lofi/pull/37))
- *(compose)* each stage draws from its own stream ([#36](https://github.com/pixtuoid/lofi/pull/36))
- a song opens, breathes and closes, and its lead sings at every tier ([#30](https://github.com/pixtuoid/lofi/pull/30))
- *(tools)* lofi_measure reads the stream's lanes and the corpus's percentiles ([#26](https://github.com/pixtuoid/lofi/pull/26))
- a stereo plate rings under the pad, keys and lead ([#23](https://github.com/pixtuoid/lofi/pull/23))

### Other

- main runs never cancel, every failing test reports, and the examples' and wasm's items are linted and documented ([#53](https://github.com/pixtuoid/lofi/pull/53))
- *(synth)* voices, the lane recipe and the whole-lane chain each get a file ([#48](https://github.com/pixtuoid/lofi/pull/48))
- *(dsp)* [**breaking**] a noise envelope is `Band`s in fractions, smoothed in Hz at any loop length ([#44](https://github.com/pixtuoid/lofi/pull/44))
  - Migrating: `shaped_noise_loop` takes `&[Band]`, so a `(lo_hz, hi_hz, energy_percent)` row becomes `Band::new(lo_hz, hi_hz, energy_percent / 100.0)`.
- *(tools)* loudness reads both channels, the corpus reads again from the repo, and one FFT ([#39](https://github.com/pixtuoid/lofi/pull/39))
- pin actions by commit, declare and check rust-version 1.88, and drop the foley tools ([#35](https://github.com/pixtuoid/lofi/pull/35))
- one style per mood, stages that read only their own, and named events ([#34](https://github.com/pixtuoid/lofi/pull/34))
- typed lane recipes, and frozen takes that play the shipped voices ([#33](https://github.com/pixtuoid/lofi/pull/33))
- a song owns its automation, and the schedule its steps ([#32](https://github.com/pixtuoid/lofi/pull/32))
- one exact newest toolchain from rust-toolchain.toml ([#28](https://github.com/pixtuoid/lofi/pull/28))

## [0.2.0](https://github.com/pixtuoid/lofi/compare/v0.1.0...v0.2.0) - 2026-10-19

### Added

- Performance::MASTER_GAIN names the stage a host's sounds share ([#21](https://github.com/pixtuoid/lofi/pull/21))
- Controls::DUSK names where daylight picks the night song ([#20](https://github.com/pixtuoid/lofi/pull/20))
- rain recolours the playing song ([#19](https://github.com/pixtuoid/lofi/pull/19))
- intensity and daylight latch at bar lines ([#18](https://github.com/pixtuoid/lofi/pull/18))
- *(tools)* the judge batch plays the twilight sweep; one-sided takes are listed, not failed ([#16](https://github.com/pixtuoid/lofi/pull/16))
- *(tools)* lofi_audition renders named control sweeps and --songs N ([#15](https://github.com/pixtuoid/lofi/pull/15))
- *(tools)* the A/B judge runs on Modal and scores only the pairs a change touched ([#13](https://github.com/pixtuoid/lofi/pull/13))
- [**breaking**] lofi plays as an endless stream: Performance, Controls and stereo frames ([#10](https://github.com/pixtuoid/lofi/pull/10))
- *(tools)* measure lanes on gated loudness; tier renders and a blind A/B for every sound change ([#8](https://github.com/pixtuoid/lofi/pull/8))

### Other

- a changed sound is gated by ab_judge.py's verdict; the owner's listen overrides it ([#11](https://github.com/pixtuoid/lofi/pull/11))
- point links at pixtuoid/pixtuoid; CI holds zero dependencies ([#3](https://github.com/pixtuoid/lofi/pull/3))
