# VPX Optimizer

<img src="assets/logo.png" alt="Logo" width="160">

[Deutsch](README.de.md)

Fixes the sound and image findings of the table audit of Visual Pinball X (10.8.1 / 10.9) by re-encoding the
assets of a `.vpx` table, following the same rules as the "Fix" functions of VPX's own audit
(`src/core/TableAudit.cpp`):

| VPX message | Fix |
|---|---|
| `Error: sound 'x' is used for playfield physical sound but has multiple channels (not mono)` | Downmix to mono (volume is preserved), stored as Ogg Opus |
| `sound 'x' is not stored in the 'Ogg Opus' format ...` | Re-encoding as Ogg Opus (only lossless or high bitrate sources, only if smaller) |
| `Image 'x' is stored in the '.png' format instead of 'WebP' ...` | Lossless WebP (verified pixel by pixel); JPEG → lossy WebP at the estimated JPEG quality |
| `HDR image 'x' is stored in the '.hdr' format instead of 'EXR' ...` | EXR (PIZ, half float where possible) |

Images that the script loads with FlexDMD straight from the table file (`"VPX.<name>"`) keep their format, as
FlexDMD cannot read WebP/EXR. If the script puts the name together at run time (`"VPX." & name`), every image whose
name appears as a string in the script is kept (also when `"VPX."` is first stored in a variable, e.g.
`FlexPath = "VPX."`). If such a FlexDMD image is already stored as WebP (by the author or by an older version of
the optimizer), it is converted back to PNG without loss – otherwise the DMD fails at start with "Type mismatch:
'AddActor'".

In addition, the fixes that VPX's own audit offers:

| VPX message | Fix (as in VPX) |
|---|---|
| `Primitive 'x' uses translucency (lighting from below) while it is fully opaque` | Translucency off (`Disable Lighting Below` = 1); VPX discards it anyway, the rendering does not change |
| `Light 'x' has a negative intensity` | Intensity 0 |
| `... had an invalid friction (...), it was set to 0` | Save friction 0 (playfield, parts, materials) |
| `Glass height seems invalid ...` | Glass height top and bottom set to 210 (default of a new table) |
| `... backdrop image 'x' is not present in the table` | Clear the backdrop image reference |
| `VPM controller is used but table is missing a Timer object named 'PinMAMETimer'` (and `PulseTimer`) | Create a timer with that name (enabled, 100 ms) |
| `Duplicate declaration of 'x' in script at line n` | Comment out the earlier declarations (VBScript uses the last one anyway); line numbers stay the same, marked with `'DUPLICATE ... (VPX Optimizer)` |
| `Ball uses legacy 'spherical mapping' ...` | Only with `--ball-mapping`: turn it off (the ball looks different afterwards) |

In addition (own check, not part of the VPX audit): if the script creates a new FlexDMD image at every DMD update
only for its bitmap (`FlexDMD.NewImage("", id).Bitmap`, as in JP's DMD code), the table gets slower and slower over
time. These places then call an appended function `VPXOptFlexBitmap(id)` that creates every bitmap only once and
reuses it; if the script sets bitmaps nowhere else, a DMD image also only gets a new bitmap when its character
changed (`VPXOptFlexSet`). And an `ExecuteGlobal "Sub " & name & "..."` that always produces the same code (JP's
`FlashForMs`) only compiles the Sub the first time (otherwise it stutters). A registry read without error handling
(`WshShell.RegRead(...)`, e.g. the nvram directory of Visual PinMAME) stops the table with "Invalid root in registry key"
when the key is missing (VPinMAME not installed or set up); these calls go through `VPXOptRegRead`, which returns "" for a
missing key. Calls after `On Error Resume Next` stay as they are. A call of `NVOffset (n)`, which VPX 10.9 no longer supports, is
commented out (marked with `' NVOffset is not supported by VPX 10.9 (VPX Optimizer)`), unless the script defines
`NVOffset` itself. The line numbers stay the same. A timer
below 17 ms (`uses a timer with a very short period`) whose `_Timer` Sub only moves, rotates or shows/hides objects
(e.g. ball shadows, flipper shadows, spinner rods) then runs once per frame (interval -1) instead of up to 1000 times
per second. Timers that call Subs of the script, play sounds, count up or whose interval the script sets itself stay
unchanged. A timer that only hands the FlexDMD picture to VPX's DMD (`DMDColoredPixels = FlexDMD.DmdColoredPixels`)
runs every 17 ms (just under 60 times per second, as often as FlexDMD renders) instead of at every frame – at
120 fps that saves half of this work.

A part named like a VBScript function (e.g. a wall `InstR` for the right instruction card) hides this function
(`InStr`) in all scripts, also in `core.vbs`: the table then stops with "Type mismatch", often only at the first coin.
Such a part is renamed (`InstRObj`), including the references of other parts and collections. If the script uses the
part, if a `.vbs` file next to the table replaces the script, or if it is a collection, it is only reported.

No automatic fix (VPX offers none either): timers that are too short, static primitives referenced by the
script, textbox DMDs, `Execute`, VideoCap, missing `vpmInit`.

Replaced are the streams `GameStg/SoundN` and `GameStg/ImageN` and, for the fixes, the affected
`GameStg/GameItemN`, `GameStg/CollectionN`, `GameStg/GameData` (for script fixes also the script) and the checksum
`GameStg/MAC` (MD2 as in VPX). The fixes are only applied if the table's stored checksum can be reproduced
exactly; otherwise the table and its parts stay unchanged. All other streams stay bit-identical. The input file
is never modified (with `-b` it is renamed).

## Usage

```
vpx_optimizer "Table.vpx"        # show the findings, write "Table (optimized).vpx"
vpx_optimizer "Table.vpx" -a     # analysis only, write nothing
vpx_optimizer "Table.vpx" -a -v  # plus all notes (info) and every conversion
vpx_optimizer "Table.vpx" -g     # German output (default: English), also the help: -g --help
vpx_optimizer "Table.vpx" -f     # French output, also the help: -f --help
vpx_optimizer "Table.vpx" -b     # the original becomes "Table (old).vpx", the optimized table is "Table.vpx"
```

The output is in English; with `-g` (`--german`) in German, with `-f` (`--french`) in French. The audit
messages themselves keep VPX's English wording in all languages, so they can be compared with the VPX log.

Output:
1. all errors and warnings of the table, in the wording and order of the VPX audit
   (script, table settings, parts, materials, sounds, images, backdrops; checked against the log of
   VPX 10.9). The notes (info) are counted, and listed one by one with `-v`.
2. total size of the sounds before -> after
3. total size of the images before -> after
4. size of the VPX file before -> after (computed with `-a`, without writing)

Then: how many findings get fixed and which remain; with `-v` also the list of fixes.

With `-b` (`--backup`) the optimized table is first written next to the table; only then the original is renamed
to `<name> (old).vpx` and the optimized table gets the original name (so `.ini`, `.directb2s` and PuP pack still
match). If `<name> (old).vpx` already exists, the program stops without changing anything. Not together with `-a`
or `-o`.

More options: `-o <file>`, `--no-sounds`, `--no-images`, `--mono-only` (only fix the mono error),
`--force-images` (convert even if not smaller), `--no-table-fixes` (only sounds and images),
`--ball-mapping` (also change the ball rendering).

The output is colored (errors red, warnings yellow, notes gray, fixes green). Without colors: `--no-color`
or the environment variable `NO_COLOR`; when the output is redirected to a file, colors are left out
automatically.

Note: Opus is lossy. A sound that is already lossy (MP3/Vorbis) gets a second compression generation – just
like with the fix in VPX.

## Further optimizations (all off by default)

```
vpx_optimizer "Table.vpx" --remove-unused        # remove sounds and images that are not used
vpx_optimizer "Table.vpx" --merge-duplicates     # store duplicate sounds and images only once
vpx_optimizer "Table.vpx" --max-texture 4096     # scale down images with a longer side
vpx_optimizer "Table.vpx" --directb2s            # also compress "Table.directb2s"
vpx_optimizer "D:\Tables" -r -b                  # every table of the folder (-r: also subfolders)
vpx_optimizer "Table.vpx" -a --json              # machine readable output
```

**Test a table after `--remove-unused` or `--merge-duplicates`.** A name counts as used if any record of the table,
its parts or collections holds it, or if the script (or the `.vbs` file next to the table) contains it or may put it
together at run time (`"fx_ball" & n`). A name the script gets from somewhere else (e.g. a text file or a shared
script) cannot be seen. Duplicates (same data and settings) are only merged if the script does not use the name of
the removed one and all references to it can be redirected, so names that the script plays stay. Nothing is removed
from a table whose script is protected or whose checksum cannot be reproduced.

`--max-texture` changes the look: large images are scaled down (HDR stays EXR, the others become WebP). Images
loaded by FlexDMD are left alone.

`--directb2s` compresses the PNG images inside the backglass again without loss (same pixels, still PNG). With `-b`
the original becomes `Table (old).directb2s`; without `-b` the new file is `Table (optimized).directb2s`.

In the GUI the analysis includes the chosen options (with the backglass, sizes are table plus backglass); the columns *Assets* (size of the unused and duplicate
assets) and *Backglass* show their share; after a
change of options or of the program version the tables are analysed again.

**Folder:** `(old)` and `(optimized)` files are skipped, a failing table does not stop the others, and the exit code
is 1 if any table failed. `-o` needs a single table.

**JSON** (`--json`, instead of the text): `{ "schema": 1, "version", "analyse", "tables": [ ... ] }`. Each table has
`table`, `status` (`ok` or `error`, then with `error`), `format_version`, `written` (path or null), `findings`
(`severity`, `text`, `fixable`), `counts`, `sizes` (`sounds`, `images`, `file`: `before`/`after` in bytes), `removed`
(`kind`, `name`, `bytes`, `merged_into`), `resized` (`name`, `from`, `to`), `directb2s` (null, or `before`, `after`,
`images`, `smaller`, `written`, or `error`) and `table_fix_problem`. `schema` changes when a field is renamed or
removed.

## Building

```
cargo build --release
```

libopus is built along and needs cmake; `.cargo/config.toml` points to the cmake of the Visual Studio Build Tools.

Comparing two tables stream by stream: `cargo run --release --example compare -- a.vpx b.vpx`

## Graphical front end

`vpx_optimizer_gui` (build with `cargo build --release --features gui`, or take it from the release) picks tables
(button or drag and drop), the options and the language, runs `vpx_optimizer` for every table and shows its output.
It looks for `vpx_optimizer` next to itself, then in PATH.
With *Do not check the path of the tables*, an `analyze.csv` made on another computer (other drive, Windows or Linux) stays
valid: tables are recognized by their name below the chosen folder. Of two entries of the same table the next run keeps
the one with the later time stamp.
The Linux programs of the release need glibc 2.39 or newer (they run on Debian 13).

The button **NVOffset remove** on the analysis tab comments out the `NVOffset` calls in the script of all tables of the
folder (`vpx_optimizer --nvoffset-only`, nothing else is changed), keeps the originals as `(old).vpx` and marks the
tables as cleaned in `analyze.csv`.

The button **VBS embed** next to it writes every `<name>.vbs` of the folder into its table `<name>.vpx` and then deletes
the `.vbs` (`vpx_optimizer --embed-vbs`, nothing else is changed). The written table is checked before anything is
replaced or deleted; the originals are kept as `(old).vpx`.

The GUI has three tabs, the first two replace the PowerShell scripts `VPX-Ersparnis.ps1` and `VPX-Optimieren.ps1`:

- **Analysis:** analyses all tables of a folder (optionally with subfolders) and keeps the result in `analyze.csv` in
  that folder (same format as the script, saved after every table; unchanged tables are skipped on the next run). The
  results are shown in a scrollable list, sorted by the bytes saved, largest first. Tables an optimization run has optimized
  are noted in `analyze.csv` and left out of the list until they change.
- **Optimization:** optimizes the tables of a folder whose saving is above a threshold (MB), with optional backup
  (`(old).vpx`). It analyses new and changed tables itself and keeps `analyze.csv` up to date, so a separate
  analysis run is not needed. With *Optimize the script also below the threshold*, the tables under the threshold get only
  their script optimized (`vpx_optimizer --script-only`).
- **Single tables:** the options of the command line program for chosen files.

The folder (chosen once at the top, for analysis and optimization), the threshold, the options, the language and the look are remembered (`gui.ini` in the user's configuration folder).

The look is chosen at the top right: dark or light brushed aluminium, or blue or green anodized aluminium, with a screw in each corner of the window (the same look as the VPX Migrator).
