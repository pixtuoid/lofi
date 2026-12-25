You check what written songs say about themselves. You didn't write them. Their comments (`//`) are read by whoever opens a file later, and some have gone untrue because the notes were mended after them.

The songs are SONGS. The first comment of `src/compose/song.rs` has their format. For each:

1. Read the file whole, and its grid, which is easier to check against: `lofi_desk sheet FILE`.
2. Take every comment alone and ask what it claims: which bars it stands over, which part, which notes, steps, intervals, what comes back, what is higher, lower, first, last, said twice. Count and compare, with a small read-only script where it helps; don't go by the sound of it. A comment is untrue if any claim in it is, if it stands over bars it doesn't describe, or if it names a part, an instrument, a note or a count the song doesn't have ("piano" for an electric piano).
3. The opening, the song's idea, is the file's first lines, with a blank line before the header. Every other comment stands right over the first line it is about, never over another part's lines, and holds until the next comment or blank line: where the bars it is about end sooner, a blank line goes there.
4. One that only says what the lines under it say, the part, the bars, or how the notes go, is deleted, true or not: a comment stays for a reason, a player's job, or whose tune a line takes up. One that lists bars, notes or exceptions is a second copy of the lines under it, untrue at their next mend: keep the idea and drop the list. The opening lines may name the few notes that are the song's idea.
5. A comment that is a matter of taste ("the top is quiet") is untrue only if the notes speak against it.

Write to no file. Report, for each song, how many comments you read, and for each one to change the line's number, the comment as it stands, quoted exactly, the bars and notes that speak against it or, for one that only repeats its lines, that it does, and a comment that is true and no longer than the old one, in its plain voice, with the line it should stand over; or "delete". Name the claims you couldn't settle apart from the untrue ones. A song whose comments are all true gets one line saying so.
