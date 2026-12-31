# The dense form of a pack

**An experiment.** Only `Repository::compact_dense`, `import_dense`, `build_index` and large commits to a repository that has such packs write it, with the feature `dense`. The next version can write something else.

A pack in this form has the same objects as one of the form in [the format of ordered2](ordered2-format.md), under the same digests. Only its bytes on disk are others: several chunks of one map share a block, in which equal things stand together as columns. A reader makes the bytes of each object again as that page describes them, and compares the digest. So nothing in a block has to be believed.

All numbers are little-endian. Only the numbers of a near, distances, shifts and the slots of a run wrap around at 64 bits. A sum of lengths or counts beyond that is refused. So is every place or number of something that is not there, and whatever else this page does not allow.

## In a repository

The table `knotrail_feature` has the row `dense`, version 1, need `read`, while a dense pack is there. A dense pack without it is refused. The row without such a pack is allowed. A program that does not know the feature refuses the repository by that name. Segments in the database are never dense. Dense and usual packs can lie side by side. Row and name of a pack are as for others: `pin` is the pin below, `length` the size of the file, and `objects` the number of its objects.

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

The **directory** is everything from the first digest to the end of the file. The SHA-256 of the directory is the pin of the pack.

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
| 8 and more | With `t` as the byte less 8: `t / 4` is the number of another column, which has to exist, and `s = t % 4`. Then near(n) with the folded distance of each number from the one at the same place of that column shifted left by `s` bits |

A writer may take any form. Readers accept all.

## Blocks

The first byte of a block is 0 or 1. A block ends exactly behind what is described here, and gives exactly as many objects as it has numbers.

### 0: objects as they are

A var with the number of objects, at most 4,096. A var for the length of each. Then their bytes.

### 1: chunks

| | |
|---|---|
| 1 byte | Letter of the map: `N`, `F`, `R` or `E` |
| 1 byte | Level of the chunks |
| var | `c`, how many chunks, at most 256 |
| var | `room`, at least the lengths of all these objects together, at most 18,948,096. A smaller one is refused. The writer here gives the exact sum |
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

## Damage

The pin covers the directory. A changed directory is noticed before anything counts as absent. A changed block gives an object with another digest, or none, and is noticed before anything of that object is used. A change that alters no object, for example in the unused bits at the end of a column, does no harm and is not noticed.

**The most that is lost** with one damaged byte in a block are the objects of that block. The format allows 256 entries in a block of chunks. The writer here ends a block with the chunk that brings it to 128 entries or 64 KiB, or after 128 objects that are no chunks. In a graph of many small declarations that is about five chunks. Objects of the block whose digest still fits are read all the same, and so is every other block. No block depends on the bytes of another. A damaged directory can take the whole pack.

There are no changes against older chunks in this version, so nothing here can take more than that. If a later version has them, a limit for the length of such a chain comes with it.

`Repository::damaged_blocks` names the pack, the block and every object that is lost. Nothing repairs a pack. The way back is a backup, whose objects have the same identities. Only for a pack that holds nothing but an index there is another way: `drop_index` and `build_index`. The foot and the feature row leave room for a later version with parity blocks.
