# Benchmarks

What common operations cost with the `Ets` data layer. It keeps everything in memory, so this is mostly
the time that the framework itself needs. With a database, its time comes on top.

```sh
cargo bench -p ash                              # everything, takes about 4 minutes
cargo bench -p ash -- "table/filter"            # the ones with this in their name
cargo bench -p ash -- --save-baseline before    # and after a change: --baseline before
```

The code is in [crates/ash/benches/core.rs](../crates/ash/benches/core.rs). CI runs every benchmark once,
to see that it works, but does not look at the time.

## Results

Apple M4 (24 GB), macOS 27.2, Rust 1.100.1, 2026-12-30. The machine was in light use, and a second run was
within 10 %, and within 20 % for scans. A ticket has 7 attributes.

| Without a table, or starting with an empty one | |
| --- | --- |
| `changeset/valid`: build and validate the input of a create | 2.7 µs |
| `changeset/invalid`: the same, with an error | 3.1 µs |
| `create/one` | 13.5 µs |
| `create/bulk` of 1,000 | 6.8 ms, 6.8 µs per record |
| `create/bulk` of 10,000 | 71 ms, 7.1 µs per record |

| Tickets in the table | 1,000 | 10,000 | 100,000 |
| --- | --- | --- | --- |
| `get by primary key` | 15.5 µs | 15.4 µs | 15.6 µs |
| `update` | 32 µs | 32 µs | 31 µs |
| `first page by primary key`: sorted by it, 20 records | 33 µs | 33 µs | 33 µs |
| `load belongs_to of 20`: the agents of 20 tickets | 104 µs | 106 µs | 103 µs |
| `filter`: by a number, finds 1 | 0.69 ms | 13.5 ms | 143 ms |
| `filter by agent`: finds 20 | 0.74 ms | 13.3 ms | 140 ms |
| `policy by agent`: the same filter, from a policy | 0.75 ms | 13.5 ms | 140 ms |
| `load has_many of 1`: the 20 tickets of an agent | 0.77 ms | 13.5 ms | 139 ms |
| `filter, sort, limit`: half of the tickets match, 20 are returned | 0.91 ms | 17.2 ms | 185 ms |

The last column is not part of the benchmarks, since it takes long. Add `100_000` to `SIZES` for it.

## What they say

* **What finds its records by primary key does not depend on the size of the table**: get, update, loading a
  `belongs_to`, and pages in the order of the primary key.
* **Everything else is linear, because `Ets` has no indexes.** It reads all rows, also when the filter comes
  from a policy or a `has_many`. That is fine for tests and small tables. With more than some 10,000 rows, use a
  data layer that has indexes.
* **Most of a scan is not the filter.** `Ets` makes a complete record of every row before it looks at the
  filter, which is about three quarters of the time.
* **A row costs 0.7 µs in a small table, and 1.4 µs in a large one.** The work is the same (the number of
  instructions per row does not change), but the records of the whole table, about 1 KB each, no longer fit into
  the cache of the processor.
* **A policy that becomes a filter costs as much as the filter.** What it adds is lost in the noise of a scan.
* **Bulk creates take half as long per record** as single ones.
