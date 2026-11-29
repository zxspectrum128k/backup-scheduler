# Sync algorithms

Synchronization works on relative file paths: the source tree is walked
recursively and every file is identified by its path relative to the endpoint
root (the separator is `/`).

## 1. Clean and copy (`CleanThenCopy`)

1. All files (and directories) in the **destination** are deleted.
2. All source files are copied into the destination.

Result: the destination is an exact copy of the source. Extra destination files
are destroyed, so use it with care.

## 2. Overwrite (`ReplaceAll`)

Every source file is copied over its same-named counterpart in the destination
(or created if it did not exist). Files that are not in the source **stay** in
the destination.

Result: all source files are present in their current form; no “just in case”
history is kept.

## 3. Append with versions (`KeepVersions`)

For each source file of size `S`:

| State in the destination | Action |
|---|---|
| No such file | A new file is copied |
| Present, size = S | Skipped (treated as identical) |
| Present, size ≠ S | The old file is renamed to `name.YYYYMMDD-HHMMSS.ext`, then the new one is copied |

Example: `docs/report.pdf` (size changed) → the destination ends up with
`report.20261128-143005.pdf` (the old version) and `report.pdf` (the new one).

Comparing sizes is a fast heuristic (no content hashing); files of the same size
but different content will not be updated. A speed-versus-accuracy trade-off for
v0.1; optional hashing is planned.

## Run progress

Progress is counted over source files: `total` is the number of files in the
source tree, `done` increases once per processed file:

| Algorithm | What increases `done` |
|---|---|
| 1. `CleanThenCopy` | every copied file (clearing the destination is not counted in `done`) |
| 2. `ReplaceAll` | every copied file |
| 3. `KeepVersions` | every copied, skipped and version-replaced file |

The step event `Progress::Step { done, total, copied }` is sent only when the
job has “Show progress bar” enabled — see `Docs/user-guide.md`, the “Progress and
log” section. Log lines (`Progress::Info`) are always written, regardless of the
setting.

## Stopping a run

The “⏹ Stop” button raises an atomic flag that the engine checks between
directories and between files. Consequences for the algorithms:

- algorithm 1: clearing the destination and copying break at the current file
  boundary — the destination keeps a partially filled tree;
- algorithms 2 and 3: files already processed (including saved old versions)
  stay as they are, unfinished ones are untouched — a rerun continues from the
  same point.

A single file transfer cannot be broken in the middle: a file that has been
started is always finished completely.

## Endpoint type specifics

- **Local / SMB**: operations go through `std::fs`; SMB is a UNC path
  `\\host\share`, and when a user is specified `net use` is executed.
- **FTP**: the endpoint root = the path after login; directories are created as
  needed (`MKD` per segment), deletion is `DELE` for files plus `RMD` for empty
  directories from nested to outer; versioning uses `RNFR/RNTO`.
- An empty source directory is allowed: algorithms 1 and 2 then only clear / do
  nothing, algorithm 3 is a no-op.
