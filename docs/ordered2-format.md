# ordered2 bytes

This describes every byte of the [ordered2 storage](ordered2.md), so that a reader can be written without looking at the Rust code. **The format is experimental:** a later release may change the bytes. A change of bytes changes one of the identifiers below.

Words such as *refuse* are requirements. A reader that meets something this page does not allow must stop instead of guessing.

## Conventions

- Numbers are unsigned and little endian unless stated. `u8`, `u32` and `u64` are 1, 4 and 8 bytes.
- A **pin** is the SHA-256 digest of a complete object, 32 bytes.
- A **blob** is a u64 length and then that many bytes.
- A **name** is a u8 length and then that many ASCII bytes. The first is a letter or `_`. The others are letters, digits or `_`. An empty name is refused.
- Floats are IEEE 754 binary64, stored as their bits in a u64. NaN and the infinities are refused. The two zeros are different values.

## Segments

A segment is a file or a database value that holds objects.

| Bytes | Content |
|---|---|
| 8 | `KTSEG003` |
| 8 | Number of objects |
| 8 | Length of the whole segment |
| 8 | Zero |
| 48 per object | Directory: pin, u64 offset from the start of the segment, u64 length |
| The rest | The objects |

The directory is in strictly ascending order of pins, compared byte by byte. Objects can be in any order. Each starts at a multiple of eight, directly after the previous one or the directory, and is filled up with zero bytes to the next multiple of eight. The length in the directory leaves the filling out. Gaps, overlaps, other filling and bytes after the last object are refused.

The pin of a segment is the digest of everything before the first object. Every object must have the digest that the directory gives it.

**Whoever changes this layout also raises the format of the repository or [names a feature](#features).** A reader says `Unsupported` for another magic only if the rest of the header and the directory are laid out as here and have the right pin. Otherwise it cannot tell another format from damage, and says `Damaged`.

A segment can hold objects that no commit of interest reaches. Nothing is asked of those beyond their digest. A check of a history needs every object that the history reaches, the chunks of all four maps included, in one segment or in several together.

## Objects

Every object starts with eight bytes: `KTR2`, a kind and three detail bytes. The detail bytes are zero except in a chunk and in the root of an [index](#indexes). Nothing may follow the content described here.

| Kind | Object | Content after the first eight bytes |
|---|---|---|
| `C` | Commit | u64 number of parents, at most 16. Their pins in order. The pin of the state. The pin of the changes |
| `S` | State | The pins of the four root chunks: `N`, `F`, `R`, `E` |
| `X` | Edits | u64 number of edits, then the [edits](#edits) |
| `I` | Import | A pin that names where the graph came from. For a history that was converted it is the root of an ordered1 snapshot. Whoever does not have that source cannot check it |
| `T` | Chunk | A piece of a [map](#maps) |
| `D` | Root of an index | See [indexes](#indexes). No commit names one |

The changes of a commit are edits, or an import if it has no parent. The parents of a commit are all different.

## Declarations

A declaration describes an occurrence or a use: u64 origin, a name, then properties until the end. The name is the label of an occurrence or the role of a use. An origin of zero is refused. A property is a name, a u8 type and a value. Property names are in strictly ascending order, compared by the bytes of the name without its length. A declaration takes at most 65,536 bytes.

| Type | Value |
|---|---|
| 0 | Boolean: a u8 that is 0 or 1 |
| 1 | Signed integer: 8 bytes, two's complement |
| 2 | Unsigned integer: u64 |
| 3 | Float |
| 4 | Text: a blob of well-formed UTF-8, without surrogates or overlong forms. It is not normalised |
| 5 | Bytes: a blob |
| 6 | External resource: its pin, then u64 length |

A stored **use** is u64 edge ID, u64 target, the weight as a float, u32 port and then a declaration. An edge ID of zero is refused. The limit is for the declaration alone, so a use takes at most 65,564 bytes.

## Maps

A graph is four ordered maps. A key is one to three u64 words, compared word by word from the left as numbers.

| Map | Key | Value |
|---|---|---|
| `N` | Occurrence | Its declaration, without a length before it |
| `F` | Owner, slot | The use in that slot, without a length before it |
| `R` | Target, owner, edge ID | Nothing, zero bytes |
| `E` | Edge ID | u64 owner |

The slots of an owner count from zero without gaps. `R` and `E` follow from `F`. Every owner and every target is in `N`. No occurrence is zero. An edge ID appears once in a graph.

### Chunks

Each map is a tree of chunks. The leaves, level 0, hold the entries. A chunk one level up holds one entry for each chunk below it: the last key in that chunk, and as its value the chunk's pin and a u64 number of leaf entries below it. A chunk is always exactly one level above those it names. The keys of a level are in strictly ascending order across all of its chunks, so no chunk occurs twice in a map. A reader that checks this as it goes visits each chunk at most once, whatever a file claims.

The three detail bytes of a chunk are the letter of the map, the level and the encoding, which is 1 for every map of a graph. Encoding 2 is the same with [keys of up to six words](#indexes).

| Bytes | Content |
|---|---|
| 4 | Number of entries, at most 128 |
| 4 | Widths of four columns, one u8 each, at most 8. The first three are for the words of the key and the last for where values end |
| 8 per key word | The base of each key column that the map has |
| Entries × width, for each column | All numbers of the first key column, then those of the second and third, then the ends column |
| The rest | The values, one after the other |

A column holds one number for each entry in as many bytes as its width says.

- **Key columns.** The base is the smallest value of that word in the chunk. The column holds the distance from it. The width is the fewest whole bytes that hold the largest distance, so it is zero when all are equal. A map with fewer than three words has width zero for the others and no base for them.
- **Ends column.** If all values have the same length, the width is zero. Otherwise it holds the position after each value, counted from the first value, in the fewest whole bytes that hold the last one.

An empty map is one leaf with no entries, whose widths and bases are zero. The bases are there all the same. No other chunk is empty.

Refuse a base and distance that together do not fit a u64, ends that go down or do not end with the last value, and values of equal length that do not divide evenly.

### Where a chunk ends

Equal maps have equal chunks, whatever edits made them. Entries go into a chunk in order. The chunk ends after an entry when it has 128 of them, or when the low five bits of this hash of the entry's key are zero. Arithmetic is on u64 and wraps around.

```text
mix(h):  h = h + 0x9e3779b97f4a7c15
         h = (h xor (h >> 30)) * 0xbf58476d1ce4e5b9
         h = (h xor (h >> 27)) * 0x94d049bb133111eb
         return h xor (h >> 31)

hash(key, level):  h = level + 1
                   for each of three words, with zero for a word the map does not have:
                       h = mix(h xor word)
                   return h
```

`level` is that of the chunk being filled. The last chunk of a level ends with the last entry. While a level has more than one chunk, their entries form the next level in the same way. The chunk that remains is the root. So a chunk above the leaves can have a single entry, but the root cannot.

### Indexes

A session can keep [two indexes](compute.md#opening-without-asking-the-consumer) beside a graph. **They are derived and no part of any history.** The kind `D` and the letters below appear in nothing that a commit reaches. So a check of a history never meets them, compaction leaves them out, and a reader of graphs can pass over them. A segment can hold them beside other objects. Whoever loses one makes it again. A session that runs with one from a store that reads on use has to be opened again then.

The root of an index is an object of the kind `D`. Its first detail byte says which index it is, and the others are zero. The content is the pin of the state that it describes, the 32 bytes of `Operations::version`, a u64 and the pins of its root chunks.

| First detail byte | The u64 | Root chunks |
|---|---|---|
| `D` | The longest delay of any use, or zero | `D`, `T`, `L` |
| `O` | A height that none was ever above | `H` |

| Map | Key | Value |
|---|---|---|
| `D` | Occurrence | u64 longest delay of its uses. If it has or watches topics, then u32 number of topics it has, those, and those it watches, 32 bytes each. Both lists are in strictly ascending order of bytes |
| `T` | Topic (four words), 0 for had or 1 for watched, occurrence | Nothing |
| `L` | The largest u64 minus the longest delay, occurrence | Nothing |
| `H` | Occurrence | Twice its height, plus one if its provenance is needed, in the fewest whole bytes that hold it and at least one |

`D` holds only occurrences that declare anything, and `L` only those with a delay above zero. The words of a topic are its 32 bytes, eight at a time as u64. `T` and `L` follow from `D`.

A chunk of `T` has the encoding 2. It has seven widths, for six words and the ends column, and [the hash that ends a chunk](#where-a-chunk-ends) goes over six words. The other three maps have the encoding 1.

The first index follows from the graph and the version alone, so equal ones have equal roots. Heights depend on the order of edits. An index of heights is right if every occurrence of the graph has one and nothing else has, each height is above those of its inputs without a delay, none is above the number in the root, and the inputs of whatever is needed are needed too.

[A test](../tests/index.rs) pins the bytes of both. No second reader reads them.

## Edits

An edit is a u8 kind and its content.

| Kind | Edit | Content |
|---|---|---|
| 0 | Declare or replace an occurrence | u64 occurrence, blob with its declaration |
| 1 | Remove an occurrence | u64 occurrence |
| 2 | Insert a use | u64 owner, u64 slot, blob with the use. Later uses move up one slot |
| 3 | Replace a use in place | Blob with the use. Its edge ID says which |
| 4 | Remove a use | u64 edge ID. Later uses move down one slot |
| 5 | Set a whole row | u64 owner, u64 number of uses, a blob for each |

Edits apply in order to the graph of the first parent, or to an empty graph. There can be none. The other parents of a merge are only named, and nothing is compared with them.

An edit is refused if it removes an occurrence that is not there, inserts at a slot after the end of the row, or replaces or removes a use that is not there. It is also refused if an occurrence, owner or edge ID in it is zero.

Everything else is judged after the last edit, so owners and targets can be missing in between:

- Every owner with uses and every target must exist. A row with no uses is the same as no row, so its owner need not exist.
- Removing an occurrence does not remove its row. If the row still has uses at the end, the commit is refused.
- An edge ID must be used once. If it had an owner in the first parent, it must still have that one. Removing it and inserting it elsewhere in the same commit does not avoid this.
- An edge ID can be there twice in between, for example to move a use along its row. Edits 3 and 4 then mean the one with the lowest owner, and there the lowest slot.

The result must be the state that the commit names. That is what makes a history verifiable.

## What a complete check does

1. Check the segment, its pin and the digest of every object.
2. From a commit pin obtained elsewhere, follow every parent.
3. For each commit, read `N` and `F`, check every rule above and build all four maps again. Their roots must be the ones in the state.
4. For each commit with edits, apply them to the first parent. The roots must again be equal. An import cannot be repeated without its source.

## Repositories

A repository is a SQLite 3 database and pack files beside it. This is repository format 2, written since v0.9. Format 1 was only in development versions, and nothing reads it. The database can have a write-ahead log beside it, whose name ends in `-wal`. A reader has to go through SQLite or read that log too.

The header of the database has the `application_id` 1263817292, the bytes `KTRL`. Refuse any other as no repository, also while the file is open and has these tables. A database without it that has a table `ordered2_head` is a repository of an older format, written by v0.4 to v0.8. `knotrail-convert` converts it. One without either that has a table `compute_session` holds sessions of v0.4 to v0.8, which are not read.

All tables are `STRICT`. A pin or a random number is a blob of 32 bytes. Refuse a negative number. **Read `knotrail_meta` first and compare its [digest](#the-seal), then `knotrail_feature`,** and nothing else before both are accepted. Ignore tables that are not described here: a feature names those that matter.

### Who it is

`knotrail_meta` has exactly one row.

| Column | Type | Content |
|---|---|---|
| `format` | integer | 2. Refuse any other, and do not assume that the other columns are there |
| `lineage` | blob | 32 random bytes from when the repository was created. A backup has the same |
| `copy` | blob | 32 random bytes for each file. A backup has its own |
| `state` | integer | 1 if it is complete. Refuse 0 as unfinished, and any other |
| `digest` | blob | SHA-256 over all of this, the sums, the features and the packs. See [the seal](#the-seal) |

### The seal

Commits and graphs have their digests. What names them has none of its own: a changed bit in the name of a branch would be another branch, and a lost row would be no branch at all. So the row above says what these tables have to be.

**Bytes for a digest.** The name of the table as a text, and then the columns in the order given here. A number has 8 bytes, little endian. A text is UTF-8, and a text or blob has its length as a number in front.

| Digest of a row of | Columns | Kept |
|---|---|---|
| `knotrail_head` | `branch`, `tip`, `commits` | In its column `digest` |
| `knotrail_note` | `sequence`, `kind`, `pin` | Only in the sum |
| `knotrail_session` | `id`, `name`, `format`, `digest` | Only in the sum. The column `digest` covers the [content](session-format.md#the-row-of-a-session) |
| `knotrail_meta` | `format`, `lineage`, `copy`, `state`, then the number of sums and `part`, `rows` and `sum` of each in the order of the bytes of the names, then the number of features and `name`, `version` and `need` of each in the same order, then the number of packs and `pin`, `length` and `objects` of each in the order of the pins | In its column `digest` |

**The sums** are in `knotrail_sum`, which is `WITHOUT ROWID` and has one row for each part.

| Column | Type | Content |
|---|---|---|
| `part` | text, primary key | Name of the part |
| `rows` | integer | How many rows its table has |
| `sum` | blob | Sum of their digests, 32 bytes |

| Part | Table | There |
|---|---|---|
| `heads` | `knotrail_head` | Always |
| `notes` | `knotrail_note` | Always |
| `sessions` | `knotrail_session` | If and only if there is the feature `sessions` |

For the sum a digest counts as four u64, little endian. Each of them is added up by itself and wraps around at 2^64. No rows give 32 zero bytes. A row is taken out by subtracting its digest, whichever table it is in, so what is left does not have to be read.

**The list is open.** A later version can add a part together with a feature that names it, and the format keeps its number. Refuse a part that is not in this table, unless a feature that you know names it. So the need of a feature that adds a part is `read`: a reader that did not know what was let go would call it damage, and a refusal that names the feature is better. A part that should be there and is not is damage, and does not mean that there is nothing.

**A reader**

- compares the digest of `knotrail_meta` before it believes anything else.
- compares the number of rows and their sum with the whole table before it uses any row, and refuses the table otherwise. Each branch is compared with its own digest too, so that a writer can check the one that it moves.
- refuses a table whose rows do not come in ascending order of `branch`, `sequence` or `id` when it is read from its beginning. The sum does not depend on the order, so it cannot show that two rows have changed places on their page. A search can then miss a row that is there.
- **believes "there is none" only of the rows that it has just added up, and never of a second query.** SQLite may answer that from an index, which is another copy of the names. So the rows are read from the table itself, with `NOT INDEXED`.
- does all of this in one read transaction. Between two, somebody else can have written, and a whole file would seem damaged.
- takes `knotrail_session` that is missing for damage if the feature `sessions` is there.

**A writer**

- reads `knotrail_meta` in the transaction that writes and compares its digest, each time that it changes something here. Nothing of it is kept in memory.
- takes the digest of the row as it was found out of the sum, adds that of the new one, and writes the sum and the digest of `knotrail_meta` in the same transaction. So whatever undoes the change undoes these too, and moving a branch costs the same however many there are.
- compares the whole table before it says that there is no such row, and before it makes a branch or a session. A note is only added, with [the next number](#notes), and what is wrong with the others stays visible.
- knows how many rows each of its statements has to change, which is one, and gives the whole transaction up otherwise. An `UPDATE` that finds no row is no error to SQLite.
- **never makes a sum again from the rows to put a difference right.** That would seal the damage. A damaged row that is written later leaves the sum wrong for good, and that is meant.

**Can two changes cancel out?** Each digest covers a key that no other row has, so no two are equal, and equal ones would add up, where an exclusive or would lose both. Two rows that swap their tips have two other digests. For damage that knows nothing of the digests, the chance to fit the sum is 1 in 2^256.

**What this cannot show:** an older file that was whole, a write-ahead log whose end is gone, which is an earlier true state too, and somebody who rewrites on purpose. Only a pin that is kept elsewhere shows these. `knotrail_segment` and `knotrail_part` are not covered, because every object has its digest: a lost one is missing, and never another one.

### If one of these tables is damaged

**The commits are still whole.** The repository opens if only branches, notes or sessions are damaged, and loading and opening a commit by its pin work. What asks for the damaged table is refused by its name, and nothing is dropped or copied then. Nothing repairs it: which name was right, only a person can say. So keep the pin of the commit that you trust outside the repository, and keep backups. Making a new repository out of what is left is planned as a call of its own.

**What was acknowledged beside such damage is in the file.** A branch is moved by its own row alone. If `publish` succeeds while the rest of the list is out of order, the branch has moved, the list is refused as before, and the move is in it once its rows are in order. A note gets the number after the last one, and is refused if that is not the number of the rows. So no two have one number, and the list can still be put in order. Publishing without notes does not look at them, and works beside a damaged list of notes.

**Segments whose rows are out of order can still be read, and nothing is written to them.** Every commit can load, since a reader goes over all segments. A search for one would miss rows, and SQLite would give a new row the number of an old one. So `publish`, `publish_packed`, `compact` and `backup` refuse them as `Damage::Segments` before the first change. Loading refuses parts that are out of order. `check_heads` and `knotrail audit` name both.

**The way out for rows out of order is `Repository::recover`.** It opens the old file only to read, and makes a new repository in which the rows of segments, parts, notes and saved sessions lie in the order of their numbers. Of the sessions these are `knotrail_session`, `knotrail_log`, `knotrail_tick` and `knotrail_checkpoint`. No row of these is added but [the note that says so](#a-recovered-repository), and none is left out, changed or given another number. Two rows with one number are refused, since nothing says which came first. Then the new one is read back: the seal and every list, the content of every note, every object, that the parts are exactly those of the segments, every saved session, and every commit that a branch or a session needs. Last, SQLite checks every page, row and index of the new file. If anything of that does not hold, there is no new repository.

**Results of sessions are never taken over,** damaged or not. They follow from the logs, and nothing that was rescued is to rest on them. After `Sessions::open` nothing has a value yet. `settle` computes everything again, or `demand` what is asked for. This can take as long as it took in the beginning. The next save writes the results again. Until then `compute::tables::audit` refuses as `Failed::Derived`, as after `Sessions::forget_results`. **An index that does not fit its table is made again,** since it says only what the table says.

**Every saved session is checked whole.** Its log has to be complete, what it keeps for each tick has to be what the log says, and every commit that either names has to be there with its history. Entries and ticks of no session are refused, since a session was lost with them. The refusal names the first session that is not whole. **A checkpoint is kept as it is,** also if it is not what the log says: its row is lost, has another content, or no entry names it. Then `Recovered` and the note name it, and nobody goes on from it. A checkpoint of no session is refused. **A program without the feature `compute` refuses to recover a repository with sessions,** since it cannot read any of that.

**A page of parts that is there twice, or one of another table,** can hide some commits and leave the others readable. Then `compact` is refused at once. Publishing is refused at once if the beginning of a segment is not found, and otherwise goes on until a join is due, at most fifteen times, and is refused from then on. Each refusal is `Damage::Segments` and leaves the file as it was. A new commit that rests on something hidden cannot be loaded either, so stop at the first refusal of `load` with `Verify::Now` or of `check_heads`. 

**What helps with damaged segments, in this order:**

1. **The last good backup.** Nothing else brings everything back.
2. **`Repository::recover`, if only the order of rows, an index or saved results are wrong.** It copies the whole file first, so it refuses if a page of an index or of saved results cannot be read at all. The third way still works then for graphs, and not for sessions.
3. **Branch by branch, what can still be read.** `load` with `Verify::Now` refuses the whole repository if one segment cannot be read, so open a copy with `Repository::open` and load with `Verify::OnRead`. `Repository::look` reads everything at once. Ask `verify_history` for the tip of a branch, and give those that pass to `Repository::restore`. If a tip does not pass, one of the commits before it may, if you know it. **Sessions, and commits that no branch reaches, are not saved that way,** and often not every branch.

In four damaged files in which a page of parts was there twice, `load` with `Verify::Now` and `recover` refused all four. The third way brought out 2 of 7 branches whole. Of the other five a commit 2 to 8 before the tip still passed and could be restored. The test knew these commits. Notes could be read in all four.

### Features

`knotrail_feature` names what a reader or writer has to understand. This version writes `sessions`, version 1, need `write`, once a session is saved. With the experimental feature `dense` it can write `dense`, `changes`, `lists`, `no-incoming` and `no-owners`, each version 1, need `read`, see [the dense form of a pack](dense-format.md).

| Column | Type | Content |
|---|---|---|
| `name` | text, primary key | Name of the feature |
| `version` | integer | Its version. A higher one than you know counts as unknown |
| `need` | text | What it asks of whoever does not know it, see below |

| `need` | Without knowing it |
|---|---|
| `read` | Refuse the repository, and name the feature |
| `write` | You may read. Refuse to write, and to make a backup |
| `none` | Ignore it |
| Anything else | As `read` |

### Heads

`knotrail_head` has one row for each branch. The table is `WITHOUT ROWID`, so a name is there once and not in an index too.

| Column | Type | Content |
|---|---|---|
| `branch` | text, primary key | Name of the branch |
| `tip` | blob | Pin of its last commit |
| `commits` | integer | How many different commits the tip reaches through all parents, itself included |
| `digest` | blob | [Digest](#the-seal) of the three |

### Segments in the database

`knotrail_segment` has one row for each [segment](#segments) that is kept in the database.

| Column | Type | Content |
|---|---|---|
| `sequence` | integer, primary key | Higher is newer |
| `level` | integer | 0 for what a commit added. A reader does not need it |
| `pin` | blob | Pin of the segment. No other row and no pack has the same |
| `length` | integer | Length of the segment in bytes, the same as in its header |
| `objects` | integer | Number of its objects, the same as in its header |
| `part` | integer | Number of its first part |

`knotrail_part` has their bytes.

| Column | Type | Content |
|---|---|---|
| `part` | integer, primary key | Number of the part |
| `data` | blob | 4,032 bytes, or what is left for the last part of a segment |

A segment of n bytes has n / 4,032 parts, rounded up, with numbers that follow each other. Put together in that order they are the segment. So byte b is in part `part` + b / 4,032, rounded down, at b modulo 4,032, and one object can be read without the rest. Refuse a segment with a missing part or one of another length. No part belongs to two segments. **One that belongs to none is damage,** since a segment and its parts come and go in one transaction. Its row in `knotrail_segment` was lost, and the part may be the only trace. A reader ignores it. A writer never deletes it: joins, compactions, backups and `recover` refuse the repository as `Damage::Segments` before the first change. Adding a commit goes on while none of that is due and the last part belongs to a segment. [What helps](#if-one-of-these-tables-is-damaged) is said above.

**A writer gives the numbers itself,** and never leaves them to SQLite, which takes the one after the row that lies last. It reads the whole list in the transaction that writes and refuses it unless `sequence` ascends strictly. A new segment gets the number after the newest. Its parts begin after the last one, which has to be the last part of a segment that is listed, and each is read back by its number. Before a commit is added, the first part of every segment is found by its number and has to fit the row. **The other parts are not looked at then,** so a segment that is damaged further on is noticed when it is loaded or joined. Before a join and before a compaction the parts that are there, in the order in which they lie, have to be exactly those of the listed segments, because then something is removed. If a page of parts is there twice, a part that is removed at one place is gone at the other too. A row or part is removed only by the exact number and pin that were read, one at a time, and everything is given up if one is not there. A reader needs no order of the segments.

**What that costs.** A join is due every sixteenth publication, and the check before it reads the page of every part in the database, so it grows with the parts and not with the notes. [What that means for many small commits](performance.md#publishing-small-commits) was measured by itself. Measured was the reading of all numbers, without comparing them with the segments, on an M3 Max with other work and the file in the cache of the system:

| Parts in the database | The check | Joining 16 commits of 1 KB | Joining 15 MB |
|---|---|---|---|
| 7 MB | 13 million instructions, 1 to 2 ms | 5 to 6 million, 6 to 52 ms | Not measured |
| 93 MB | 154 million, 21 to 24 ms | 5 to 6 million, 9 to 28 ms | 834 to 852 million, 142 to 725 ms |
| 187 MB | 307 million, 39 to 65 ms | 5 to 6 million, 8 to 32 ms | 784 to 851 million, 182 to 683 ms |

A level holds at most 15 segments of 16 MiB, about 250 MB, since a longer one becomes a pack. Several full levels were not measured, nor was a file that is not in the cache.

**A writer keeps fewer than 16 segments of each level.** In the transaction that adds the sixteenth, all of one level become one of the next level, with every object of them once, and so on upwards. If the new one would be longer than 16,777,216 bytes, it becomes a pack.

### Packs

`knotrail_pack` has one row for each segment in a file of its own.

| Column | Type | Content |
|---|---|---|
| `pin` | blob, primary key | Pin of the segment |
| `length` | integer | Length of the file in bytes |
| `objects` | integer | Number of its objects, the same as in its header. [A dense pack](dense-format.md) has it at its end |

The file is in the directory of the database, with all symbolic links to the database followed. Its name is that of the database, a dot, the first eight bytes of `copy` in lower-case hexadecimal, a dot, the pin in lower-case hexadecimal, and `.pack`:

```text
graph.db.0123456789abcdef.<64 digits>.pack
```

Refuse a repository if such a file is missing or has another length. Ignore files that no row names.

All segments together, in the database and in files, must hold every object that the heads reach. An object can be in several.

### Notes

`knotrail_note` has what somebody wanted to remember about commits. It is part of no graph.

| Column | Type | Content |
|---|---|---|
| `sequence` | integer, primary key | Higher is newer |
| `kind` | text | Tells notes of different meaning apart. Those that begin with `knotrail.` belong to the engine |
| `pin` | blob | SHA-256 of `data`. Together with `kind` it is there once, or twice if a note was added while the index of the two was damaged |
| `data` | blob | Content in a form that its writer chose |

The first note has the number 1 and each later one the next, since none is ever taken out. A writer refuses to add one if the last number is not the number of rows in [the sums](#the-seal).

A writer refuses a kind that begins with `knotrail.` from anybody but the engine. Others may later say that something was let go on purpose, and nobody else may have said that before.

### A recovered repository

`Repository::recover` adds one note of the kind `knotrail.recovered` before it checks the new file and before that gets its name. So no recovered file is without it. A backup keeps it, and recovering again adds another. **`restore` into a new repository does not carry it over.** It is no damage, and no reader has to know it. `check_heads` gives the text, and `knotrail audit` has it as `recovered`.

The text is UTF-8. Each line ends with a line feed and has a name, one space and a value, in this order:

| Line | Value |
|---|---|
| `knotrail.recovered` | The version of this text, 1. Another one can have other lines |
| `lineage` | That of the original, in 64 hexadecimal digits |
| `copy` | That of the original, in the same form |
| `digest` | The one in `knotrail_meta` of the original. It covers all lists and packs, but not the segments in the database |
| `listing` | A digest over these, made like that of [the seal](#the-seal): `knotrail_segment` as text, and then of each row by ascending `sequence` the `sequence`, `level`, `pin`, `length`, `objects` and `part`. The pins cover the objects |
| `segments` | How many rows of `knotrail_segment` lay in another place than their number says |
| `parts` | The same for `knotrail_part` |
| `notes` | The same for `knotrail_note` |
| `sessions` | The same for `knotrail_session` |
| `entries` | The same for `knotrail_log` |
| `ticks` | The same for `knotrail_tick` |
| `checkpoints` | The same for `knotrail_checkpoint`, by the number that SQLite gives a row |
| `indexes` | How many indexes did not fit their table and were made again |
| `left_out` | How many rows about results of sessions the original had, in `knotrail_placed`, `knotrail_result` and `knotrail_derived`. None is taken over |
| `unfit_checkpoints` | How many checkpoints are not what the logs say, and then for each a space, the `id` of its session, a colon and the number of its entry. They were taken over as they are |
| `seconds` | Since the beginning of 1970 in UTC, by the clock of the system. It can be wrong, and nothing rests on it |
| `doubt_again` | 1, and only there if SQLite found something wrong in `knotrail_doubt`. That table was made again from the logs. Only [where a corrected evolution comes from](doubted-learning.md#learning-again) was taken over, as far as it could be read |
| `dropped_again` | 1, and only there if SQLite found something wrong in `knotrail_dropped`. That table begins anew in every recovered file, and says of each session that nothing is known |

## Pinned example

[This segment](../tests/data/ordered2-history.seg) holds an import, edits of every kind, two branches, a merge, a commit without edits and a use that moves along its row. Its pin and its commits are, parents first and the tip last:

```text
segment be8f02ddbb1d8a85bbdab6c15214b1033543f8908445d611a54c3b5c39ec4154
commit d0e9b50da1ae15883a2f18daeaad7578129224d718f82a0ee15f4bac9244c830 parents=0 occurrences=3 uses=4
commit 33630288ed9d674a41aee0c016541dcfff0a2da4c121fc1379c2963011a51259 parents=1 occurrences=5 uses=5
commit 2a38c88edffdf8a03e111bcee48c83cc8b20af89491d683e602a61ab7a03aeb5 parents=1 occurrences=1105 uses=2205
commit eb0ecaf74d5bc3f8e5a4dbe02dc2703d7b608cf8a4523e7187aa9968325cae8e parents=1 occurrences=1105 uses=2206
commit 4ed4fb7b8c6b63204907b6ff33b552d4a91366fd23df6d59c2cec33c774f131f parents=1 occurrences=1104 uses=2200
commit 42cf8124ca927bd7fc840c0a7c8dd71bbe9c7791928bfd832c682e153c952399 parents=2 occurrences=1104 uses=2201
commit 6527617d9cbc84d4e837d4e96bba8b220f1706453ff77a64a0c6278e223c73b0 parents=1 occurrences=1104 uses=2201
commit 6b9e098ca2565ae21aa03194d4131a57db1047a6e36df7f03ad53682d6c36001 parents=1 occurrences=1104 uses=2201
```

The graph of the second commit is [spelled out](../tests/data/ordered2-typed.txt), with text as its bytes and floats as their bits in hexadecimal.

## A second reader

[This Python reader](../scripts/ordered2_reader.py) needs nothing but the standard library. A coding agent wrote it from an earlier version of this page and the segment above. It was told not to look at the Rust code. It found 19 places where the page was unclear. All are settled above, and the reader follows them.

```sh
python3 scripts/ordered2_reader.py tests/data/ordered2-history.seg \
  be8f02ddbb1d8a85bbdab6c15214b1033543f8908445d611a54c3b5c39ec4154 \
  6b9e098ca2565ae21aa03194d4131a57db1047a6e36df7f03ad53682d6c36001
```

[A second script](../scripts/check-ordered2.py) damages the segment in more than 7,000 ways and makes 344 further histories, most of them with one rule broken and every digest right. **The Rust code and the Python reader give the same verdict on each of the 344.** They also agree on 6,000 more, each with a flipped bit in one object and every digest above it corrected.

[A third script](../scripts/check-repositories.py) reads whole repositories. [Random histories](../tests/storage_histories.rs) write them, packs and logs included, together with what the Rust code read. Copies have a changed, cut or missing pack, a changed part, a missing segment, a changed head, a wrong number of commits, another format or state, or an unknown feature. Of 600 repositories both readers refused the same 365. On the others they agreed on every state, 4,005 in all.

These forgeries found three faults in the Rust code. It accepted a parent named twice and a row for occurrence zero. And replaying edits on a map whose link gave a higher last key than its chunk had never ended. A review then found that a few chunks which name each other many times could keep a reader busy practically forever. All of these are refused now.
