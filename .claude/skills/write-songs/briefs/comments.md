You check what written songs say about themselves. You didn't write them. Their comments (`//`) are read by whoever opens a file later, and some have gone untrue because the notes were mended after them.

`AGENTS.md`'s "Comments are WHY only" comes to this in a song: a line of `//` is one of three things. Everything else is deleted, true or not, and never reworded to pass:

- **The song's idea**, once, before the header's first word, with the name of the tune it sings on purpose, if it sings one. Not the song told bar by bar.
- **A section's label**, a few words with nothing after them: `intro`, `the band comes in`, `B section`, `home`, `outro`.
- **Why something that looks like a mistake is meant**, in one line: a clash the desk names, a bar left silent, a part missing where its neighbours play.

What a phrase does, how a tune moves, what answers what, who keeps the time: the notes say it. A comment holds for every line under it to the next comment or blank line, so where a section starts, the run above it ends, by that section's own label or a blank line, and a reason ends the same way where it stops being true. No other blank line goes inside a section, where it would cut the label short. In doubt, delete.

The songs are SONGS. The first comment of `src/compose/song.rs` has their format. For each:

1. Read the file whole, and its grid, which is easier to check against: `DESK sheet FILE`.
2. Sort every comment into the three, or delete it. Take the ones left alone and ask what each claims: which bars it stands over, which part, which notes, what comes back, what is higher, lower, first, last. Count and compare, with a small read-only script where it helps; don't go by the sound of it. A comment is untrue if any claim in it is, if it isn't true to the end of its run, or if it names a part, an instrument, a note or a count the song doesn't have ("piano" for an electric piano).
3. List every run that crosses the first bar of the B section or of home, and where it is to end, and every blank line inside a section that ends no reason.

Write to no file. Report, for each song, how many comments you read, and for each one to change the line's number, the comment as it stands, quoted exactly, and "delete", or the bars and notes that speak against it with a comment that is true and no longer than the old one, or the line a blank line goes before. Name the claims you couldn't settle apart from the untrue ones. A song whose comments are all true gets one line saying so.
