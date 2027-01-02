# The dense form of a pack

**An experiment.** Only `Repository::compact_dense`, `import_dense`, `import_dense_pieces`, `build_index` and large commits to a repository that has such packs write it, with the feature `dense`. The next version can write something else.

A pack in this form has the same objects as one of the form in [the format of ordered2](ordered2-format.md), under the same digests. Only its bytes on disk are others: several chunks of one map share a block, in which equal things stand together as columns. A reader makes the bytes of each object again as that page describes them, and compares the digest. So nothing in a block has to be believed.

All numbers are little-endian. Only the numbers of a near, distances, shifts and the slots of a run wrap around at 64 bits. A sum of lengths or counts beyond that is refused. So is every place or number of something that is not there, and whatever else this page does not allow.

## In a repository

The table `knotrail_feature` has the row `dense`, version 1, need `read`, while a dense pack is there. A dense pack without it is refused. The row without such a pack is allowed. A program that does not know the feature refuses the repository by that name. Segments in the database never have this form, and can have the one [below](#segments-with-changes). Dense and usual packs can lie side by side. Row and name of a pack are as for others: `pin` is the pin below, `length` the size of the file, and `objects` the number of its objects.

A pack of the form `KTSEG007`, which has [a table of places](#places), is allowed only while `knotrail_feature` also has the row `places`, version 1, need `read`. The row without such a pack is allowed. A program that does not know it refuses the repository by that name, and not as damaged.

### Indexes that are left out

The maps `R` and `E` follow from `F`. A repository can leave the chunks of either out, and says so with a feature of version 1, need `read`:

| Feature | What can be absent |
|---|---|
| `no-incoming` | Any chunk of `R`, for any commit |
| `no-owners` | Any chunk of `E`, for any commit |

The state of a commit names the roots of all four maps as always, so no identity depends on this. Whoever builds an index has to get the root that the commit names. Some chunks can be there although the feature says that they need not be. Without the feature a missing chunk is damage.

The writer here gives each index a pack of its own. Then an index goes with the row of its pack, and a damaged one can be dropped and built again. A reader must not rely on this.

A new commit that changes uses needs both indexes, and so does a program that makes an old one again with `commit`. `verify_history` needs neither: it finds what an edit would ask of them by one walk through the uses of the parent, and compares the roots of N and F. The audit of each graph compares the other two. A reader that has the whole graph in memory can also replay every edit and compare all four roots. That is how `scripts/check-repositories.py` checks a repository without them.

## The file

| Bytes | Content |
|---|---|
| 8 | `KTSEG004` |
| | The blocks, one after the other, without gaps |
| 32 for each object | Its digest. Objects are numbered from 0 in the order of the blocks |
| 4 for each object | The numbers of all objects, in ascending order of their digests |
| 16 for each block | `u64` number of its first object, `u64` position of its first byte in the file |
| 8 | `u64` number of objects |
| 8 | `u64` number of blocks |
| 8 | `u64` position of the first digest, which is the end of the blocks |
| 8 | `u64` length of the file |
| 8 | `KTSEG004` |

A pack can also begin and end with `KTSEG007`. Then it has a **table of places** between the 16 bytes for each block and the numbers at the end, and two more numbers there:

| Bytes | Content |
|---|---|
| | As above, up to the 16 bytes for each block |
| | The table, see [places](#places) |
| 8 | `u64` number of objects |
| 8 | `u64` number of blocks |
| 8 | `u64` position of the first digest |
| 8 | `u64` number of places, at least 1 |
| 8 | `u64` position of the table |
| 8 | `u64` length of the file |
| 8 | `KTSEG007` |

The **directory** is everything from the first digest to the end of the file, with the table if there is one. The SHA-256 of the directory is the pin of the pack.

- No digest is there twice.
- The first block begins at position 8 with object 0. Number and position grow strictly from block to block. Every block has at least one object.
- The bytes of a block end where the next one begins, or the digests.
- A pack without objects has no blocks.

## Numbers

**var**: a number of up to 64 bits in groups of seven, the lowest first. A set highest bit of a byte says that another one follows. At most ten bytes. Bits beyond the 64th are refused. Leading groups of zero are allowed.

**bits(n, w)**: `n` numbers of `w` bits each, `w` from 0 to 64, one behind the other. Number `i` begins at bit `i*w`, and bit `b` is bit `b % 8` of byte `b / 8`, counted from the lowest. They take `ceil(n*w/8)` bytes. What is left of the last byte does not matter.

**near(n)**: a var `least`, a byte `w`, then bits(n, w). Number `i` is `least` plus the one in the bits.

**fold**: a distance `d` between two `u64`, wrapped and taken as a signed number, becomes `2*d` if it is not negative, and `-2*d - 1` if it is.

### Columns

A **column** has a length `n` that the reader knows already, and may name other columns of the same length, numbered from 0. In this page `column(n; a, b)` can refer to the columns `a` and `b`. A column with `n = 0` takes no bytes at all. Otherwise its first byte says the form:

| Byte | What follows |
|---|---|
| 0 | near(n) |
| 1 | A var with the first number, then near(n-1) with the folded distance of each further number from the one before it. The near is there also for `n = 1` |
| 2 | `n` vars |
| 3 | A byte `k` from 1 to 16, then `k` vars, the table. Then bits(n, w) with places in the table, where `w` is the fewest bits that hold `k-1`, so 0 for `k = 1`. A place of `k` or more is refused |
| 4 | Only in a pack with a table of places. A column(n) `p` of one of the forms 0 to 3. Number `i` is the value at place `p[i]` of the table. A place that the table does not have is refused |
| 5 | The same with some values that are not in the table. A column(n) `q` of one of the forms 0 to 3. Let `e` be how many of them are 0. Then a column(e) of one of the forms 0 to 3. Number `i` is the value at place `q[i] - 1` of the table if `q[i]` is not 0, and otherwise the next one of the column(e) |
| 8 and more | With `t` as the byte less 8: `t / 4` is the number of another column, which has to exist, and `s = t % 4`. Then near(n) with the folded distance of each number from the one at the same place of that column shifted left by `s` bits |

A writer may take any form. Readers accept all, with one exception: **the forms 4 and 5 are only for the columns of a block of chunks** in a pack with a table of places. In a segment with changes, in a list of edits and in a pack without a table they are refused. A column of the forms 4 and 5 is read only as described there. A column of the forms 8 and more compares with the values of the other column, not with its places.

### Places

A table of places is a list of `u64` values, numbered from 0. It is there so that a column can name a value that many chunks of the pack share by where it stands in the table, which takes fewer bits than the value itself. A reader makes no assumption about the values: they need not be ordered or distinct. A compaction gives every pack that it writes, that of the graphs and that of each index, a table of its own with the keys of every chunk of level 0 of `N` of the commits that it writes, in ascending order and each once. So the places of occurrences stand for their identities, in the keys of `N`, in the owners and targets of `F`, in the owners and targets of `R`, in the owners that are the values of `E`, and wherever else an identity of an occurrence is a value of a column. A writer uses a form of places only where it is shorter. Other writers, such as an import or `build_index`, write packs without a table, and a later compaction gives them one. A table in each pack costs more than one for all, and keeps an index a pack that can be dropped and built again by itself.

The table is in **sections** of 128 places, the last one with the rest. With `t` places there are `s = ceil(t / 128)`.

| Bytes | Content |
|---|---|
| 17 for each section | `u64` a base, `u64` where its bits begin, counted from the end of these 17 bytes of all sections, and a byte `w` from 0 to 64 |
| | The bits of each section, one after the other |

A section with `m` places has bits(m, w), which begin at a whole byte. The value at place `j` of it is its base plus number `j` of the bits. **A table with a sum beyond 64 bits is refused when it is read,** and not when the place is first asked for. The bits of the first section begin at 0, those of each further one where those of the one before end, and those of the last one end where the table ends, at the last 56 bytes of the file. Anything else is refused.

**What it costs.** The writer here gives each section its least value as the base and the fewest bits that hold the distance of the others from it. For identities that are random 64-bit numbers, as those of the engine are, that is about `72 - log2(t)` bits for each, or 52 with a million places, and the 17 bytes of each section add about one. In return the keys of `N` take close to nothing, runs of owners in `F` a few bits, and a target `log2(t)` bits. **Memory.** A reader keeps the table of each pack in memory from the first column that needs it until the pack is closed. That is its bits as on disk, at most 8 bytes for each place, and 24 bytes for each section of 128, **outside the limit that `hold` and `Store::hold_at_most` set**, since every block of the pack needs it. With the identities of the engine it is about 6.5 bytes for each occurrence and pack: 130 MB for each of three packs of a graph with 20 million occurrences. A writer of this crate makes the table once for all packs of a compaction.

## Blocks

The first byte of a block is 0, 1 or 2. A block ends exactly behind what is described here, and gives exactly as many objects as it has numbers.

### 0: objects as they are

A var with the number of objects, at most 4,096. A var for the length of each. Then their bytes.

### 1: chunks

| | |
|---|---|
| 1 byte | Letter of the map: `N`, `F`, `R` or `E` |
| 1 byte | Level of the chunks |
| var | `c`, how many chunks, at most 256 |
| var | `room`, at least the lengths of all these objects together, at most 18,948,096. A smaller one is refused. Every property of a record counts for at least its name and 3 bytes, so a reader can refuse too many before it makes them. The writer here gives the exact sum |
| column(c) | The number of entries of each chunk, from 0 to 128. Their sum is `n`, from 1 to 256 |
| | The keys and values of all `n` entries, see below |

The object of a chunk is made of its entries, its letter and its level as [the format of ordered2](ordered2-format.md) describes the only way to write them, always with the encoding 1. Chunks of anything but the four maps of a graph are kept as they are. All values of the block together may not have more bytes than `room`.

**Level above 0.** One column(n) for each word that a key of this map has: `N` 1, `F` 2, `R` 3, `E` 1. Then column(n) with the counts of the entries. Then column(n) with the children: its number in this pack plus 1, or 0 if its digest follows. A writer gives 0 for one that is not there or not yet written. A reader accepts it for any. Then 32 bytes with the digest of each child for which there was a 0, in the order of the entries. The value of an entry is the digest of the child and its count.

**Level 0 of `R`.** column(n) `owners`, column(n; owners) `targets`, column(n; owners, targets) `edges`. The key is target, owner, edge. Values are empty.

**Level 0 of `E`.** column(n) `owners`, column(n; owners) `edges`. The key is the edge, and the value is the owner as `u64`.

**Level 0 of `N`.** column(n) with the keys, then the records.

**Level 0 of `F`.** A var `r`, at most `n`. Then column(r) `owners`, column(r) `slots` and column(r) `lengths`. Each is a run of keys with one owner and slots that follow each other from the given one. A run can be empty. All runs together have exactly `n` keys. Then the records.

### Records

The values of the leaves of `N` and `F`. The **key of a record** is the occurrence in `N` and the owner in `F`.

1. A var with the number of names, at most `room`. For each a byte with its length and its bytes. A name can be there twice or be unused.
2. column(n) with the place of the label of each record among the names.
3. For each label that occurs, in ascending order of its place, a **group** with all records that have it, in the order of the entries.

A group with `m` records, whose keys are the column `keys`:

1. column(m; keys) with the origins.
2. Only in `F`: column(m; keys) `targets`, column(m; keys, targets) with the identities of the uses, column(m) with the weights as the `u64` of their bits, column(m) with the ports, which have at most 32 bits.
3. A var `p`, how many properties are described, at most `room / 4`. For each a var with the place of its name among the names, and a byte: the type of the value as in a declaration (0 to 6), plus 128 if every record of the group has it. Those are **common**, the others are **rare**.
4. For each common property, in this order, its values, see below.
5. Only if there is a rare property:
   - column(m) with the number of rare properties that each record has. Their sum `q` is at most `room / 4`.
   - column(q): which they are, for one record after the other, as places among the rare ones.
   - column with all their values of the types 0 to 3, in this order, as numbers.
   - column with the lengths of all their values of the types 4 to 6, in this order. The length of a type 6 is there too, and has to be 40. Then the bytes of these.

| Type | A value as a number, or its bytes |
|---|---|
| 0, a truth value | The number of its byte. A reader takes the lowest byte |
| 1, a signed number | Folded: `2*v`, or `-2*v - 1` if it is negative |
| 2 and 3 | The `u64` of its eight bytes |
| 4 and 5, text and bytes | The bytes without the length before them |
| 6, a resource | Its 40 bytes |

The values of a common property of the types 0 to 3 are one column(m). Those of the types 4 and 5 are a column(m) with the lengths and then the bytes. Those of the type 6 are 40 bytes for each record, without lengths.

The value of an entry of `N` is the declaration: origin, label, and the properties of the record in the order in which the group describes them. In `F` the identity, the target, the weight and the port come before it, as in the format of ordered2. The rare properties of a record have to be listed in the same order in which the group describes them, each at most once. Whether names and values are allowed is judged when the object is used, as for any other.

### 2: changes

Chunks as what differs from older ones in the same pack.

| | |
|---|---|
| 1 byte | Letter of the map of all of them, or 0 if they are of several. Only a hint |
| var | `c`, how many, at most 64 |
| 2 vars for each | `back`, at least 1, and the length of its steps |
| | The steps of each, one after the other |

The **base** of an object is the one whose number is less by `back`. It can be in the same block, and it can be a change itself. To make an object takes at most 8 others one below the other, and a reader refuses a longer chain. So the last base is in a block of the kind 0 or 1.

## Steps

They make the entries of a chunk out of those of its base, which has the same map and level. A reader goes through the entries of the base once, in order. Each step is a var: `5 * n + kind`, with `n` from 1 to 128. What is below follows `n` times.

| Kind | For each of the `n` | What it gives |
|---|---|---|
| 0 | | The next entry of the base |
| 1 | | Nothing. The next entry of the base is passed over |
| 2 | vars `a`, `b` and `m`, then `m` bytes | The key of the next entry of the base. The value is the first `a` bytes of its value, the `m` bytes, and the last `b` bytes of its value. `a + b` is at most the length of its value |
| 3 | a var for each word of the key, a var `m`, then `m` bytes | A new entry. Each word is the one of the entry before plus a folded distance, which wraps around at 64 bits. Before the first entry all words are 0. The value is the `m` bytes |
| 4 | a var `child`, perhaps 32 bytes, a var | Only above level 0. The key of the next entry of the base. The child is the object with the number `child - 1`, or if `child` is 0, its digest follows. The count is that of the entry of the base plus a folded distance, which wraps around |

Folded is `2*d`, or `-2*d - 1` if `d` is negative. An entry that was passed over is not the entry before. What the base still has at the end is not in the chunk. A chunk has at most 128 entries, and their values at most 9,437,184 bytes together. Its bytes are made of them as in a block of chunks.

## Segments with changes

While such a segment is there, `knotrail_feature` has the row `changes`, version 1, need `read`. Without the row it is refused. Commits to a repository with the row `dense` can write them. They lie in the database like other segments, and are a pack file if they have more than 16 MiB. A commit that is that large from the beginning becomes two packs: a pack of this form with the chunks for which a change takes less than a quarter of their bytes, and a dense pack with everything else.

| Bytes | Content |
|---|---|
| 8 | `KTSEG005`, or `KTSEG006` if an object is a list of edits |
| 4 | `u32` number of objects |
| 4 | `u32` length of the segment |
| 37 for each object | Its digest, `u32` position of its body, and a byte `kind`. In ascending order of the digests, numbered from 0 |
| 32 | Only with `KTSEG006`: the SHA-256 of all bodies together |
| | The bodies in the same order, without gaps or padding |

The pin is the SHA-256 of everything before the bodies. With `KTSEG006` it covers the bodies too, by their digest. What a list rests on is only in its body, and two commits with the same edits on two graphs have one list. So without that digest, two segments with different bodies could have one pin, and one could take the place of the other.

A `kind` of 0 is an object as it is, and 64 is [a list of edits](#lists-of-edits), which only `KTSEG006` can have. Both have the depth 0. Otherwise the lower four bits are the **depth**, from 1 to 8, and the upper four the place of its map among `N`, `F`, `R`, `E`, from 0. The base has to be a chunk of that map. Its body is then the first 16 bytes of the digest of its base, and the steps to the end. The numbers of children are those of this segment.

**The base lies anywhere in the repository.** An object can be there more than once. Only one with a lower depth counts as a base, where everything outside these segments has the depth 0. So every chain ends. If there is none, the object is lost. Nobody is known to be able to make two objects that agree in 16 bytes. If two did, either could be taken, and the digest of the object that is made decides.

The writer here makes each object again from what the repository has before it writes it in this form. If the base has the depth 8 already, it takes the whole chunk at the end of that chain instead, as long as the change has less than a quarter of the bytes of the chunk. When segments are joined, of an object that several have the one with the least depth stays. A list is taken as it is, after the bodies of its segment were compared with their digest. So damage to the graph behind it does not stop that.

`drop_index` takes the chunks of that map out of these segments. A compaction writes every chunk into other packs. It writes one pack of this form if lists of edits save at least 4 KiB in it, and that pack has nothing but such lists. Then the rows `changes` and `lists` stay. Otherwise it removes both.

### Lists of edits

A commit names the list of its edits, which has every new record in full. The graph of that commit has nearly all of these records too. A body of the kind 64 is such a list without them. While there is one, `knotrail_feature` has the row `lists`, version 1, need `read`, beside the row `changes`. Without either it is refused. The row `lists` without such a list is allowed.

The body begins with the first 16 bytes of the digest of a **state**. Its graph is the one that the list asks for records, by the roots of `N` and `F`. The state and the chunks lie anywhere in the repository. If nothing there begins like this, or it is no state, the list is lost. Then follow a var with the number of edits, and the steps to the end of the body. Each group of steps begins with a var: `10 * n + kind`, with `n` at least 1. What is below follows `n` times, and gives one edit each time. All groups together give exactly as many edits as the first var says. That can be 0, and then there is no group.

| Kind | For each of the `n` | The edit |
|---|---|---|
| 0 | `id`, a record | Set an occurrence |
| 1 | `id` | Remove an occurrence |
| 2 | `id` of the owner, a var with the slot, a record | Insert a use |
| 3 | a record | Replace a use |
| 4 | `use` | Remove a use |
| 5 | `id` of the owner, a var `m`, which can be 0, then `m` records | Set a row |
| 6 | `id` | As 0. The record is the one of this occurrence in the graph |
| 7 | `id` of the owner, a var with the slot, a var | As 2. The record is the one that the graph has for this owner, at the slot of the edit plus the folded distance in the last var |
| 8 | `id` of the owner, a var with a slot | As 3. The record is the one that the graph has there |
| 9 | `id` of the owner, a var `m`, at least 1 | As 5. The records are those that the graph has for this owner at the slots from 0 to `m - 1` |

- **`id`** is a var with the folded distance from the `id` before it, whatever its kind. **`use`** is the same with the `use` before it. Before the first one each is 0. Both wrap around at 64 bits.
- **A record** is a var with its length, then its bytes. They are the declaration as in the list of edits, and the value of an entry of `N` or `F`. Whether one is allowed is judged when the list is used, as for any other.
- **Only the chunks on the way to a record that is asked for are needed.** Whether others are there does not matter.
- The kinds 0 to 5 are the numbers of the edits in [the format of ordered2](ordered2-format.md), whose bytes are made of all this.
- **A list that asks for a record which the graph does not have is refused. So is one that asks for the same record twice.** So no list is longer than the graph and its own bytes together allow. **Nothing limits all lists together.** Many short ones can each name the same long row, and a program that keeps all of them in memory, as a load with `Verify::Now` does, needs the sum of their full lengths.

The digest of the list that is made decides, as for every object. The writer here makes each list again and compares it with the one of the commit before it writes this form, and takes it only if it has less than three quarters of the bytes. Otherwise the list is an object as it is. [A check in Python](../scripts/check-lists.py) tries every single changed bit and every cut of some lists.

## Damage

The pin covers the directory. A changed directory is noticed before anything counts as absent. A changed block gives an object with another digest, or none, and is noticed before anything of that object is used. A change that alters no object, for example in the unused bits at the end of a column, does no harm and is not noticed.

**The most that is lost** with one damaged byte:

| Where | What is lost |
|---|---|
| Directory of a pack or segment, the table of places included | Everything in it, and every change that rests on it. Never silently |
| Block of objects or chunks | At most the objects of that block, and every change that rests on one of them |
| Block of changes | At most the objects of that block, which are 64, and every change that rests on one of them |
| Body in a segment with changes | That object, and every change that rests on it |
| Anything that takes a chunk of `N` or `F`, or a state | Also every list of edits that asks that chunk for a record. The graph of no other commit is touched by that |

A block of chunks has at most 256 entries. The writer here ends one with the chunk that brings it to 128 entries or 64 KiB, or after 128 objects that are no chunks. In a graph of many small declarations that is about five chunks.

**In a pack at most 64 changes rest on one whole chunk,** directly or through others. They are later versions of that chunk. So a damaged block of five chunks can take 5 chunks and up to 320 later versions of them. All other chunks of these commits can still be read. This is a promise of the writer, not of the format.

**In segments with changes there is no such limit until the next compaction.** All versions of a chunk that were written since the last one can rest on one chunk. A compaction makes every object again and writes a whole chunk after at most 64 changes.

**Damage in a pack can stop later commits.** Every sixteenth segment of a level is joined with the others, which makes their objects again and so reads the chunks that they rest on. If one of those is damaged, the commit that began the join is refused, and so are those after it. Nothing that was committed before is touched. Go back to a backup, or call `compact_dense` with a store that still has everything in memory.

Objects whose digest still fits are read all the same, and so is everything that rests on nothing damaged. **A block of a pack with a table of places needs the table.** Since the table is part of the directory, that takes no more than a damaged directory does.

`Repository::damaged_blocks` names the pack, the block and every object that is lost. For a segment with changes it names the segment and these objects. Nothing repairs a pack. The way back is a backup, whose objects have the same identities. Only for a pack that holds nothing but an index there is another way: `drop_index` and `build_index`. That works if the damage is inside a block or in the directory. With a damaged foot it is refused, and with damaged first bytes of the pack or a block it can drop nothing, which the empty list says. The foot and the feature row leave room for a later version with parity blocks.
