# stdf-tools

Tools for STDF and ATDF test data files, as a command-line program, a web page and a desktop app:

- **Inspect:** whether a file is valid, what is wrong with it, and what it holds: lot, wafers, bins and tests.
- **Repair:** fix incomplete or invalid files, with a report of every problem and what was done.
- **Convert:** STDF to ATDF and back.
- **Set values:** change lot and wafer fields such as the lot ID by name (command line).
- **Export:** parts, test results, bins, wafers and lots as CSV tables.
- **Split and merge:** one complete file for each wafer or test head, or the files of one lot as one file.
- **Records:** read, search and edit records one by one (web page and desktop app).

Use it in your browser at <https://wafertools.github.io/stdf-tools/>: files are read on your computer and are never
uploaded. See [In the browser](#in-the-browser) and [Desktop app](#desktop-app).

On the command line (see [Installing the command line program](#installing-the-command-line-program)):

```
stdf-tools inspect in.stdf
stdf-tools set mir.lot_id=ABC132 in.stdf -o out.stdf
stdf-tools repair in.stdf -o out.stdf --report report.txt
stdf-tools lot1.stdf lot2.atdf.gz -o fixed/ -j 8          # no command means repair
stdf-tools in.atdf --to stdf -o out.stdf
stdf-tools export lot.stdf -o tables/
stdf-tools split lot.stdf -o wafers/
stdf-tools merge wafers/*.stdf -o lot.stdf
```

The program was first released as `stdf-repair`; that command still works and is the same program.

Every check, default and repair follows a section of the specifications. The report names that section for each defect,
so nothing in the tool is a guess about what a file "should" contain.

## Installing the command line program

Linux and macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/wafertools/stdf-tools/main/scripts/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/wafertools/stdf-tools/main/scripts/install.ps1 | iex
```

The scripts take the latest release, check it against the release's `SHA256SUMS`, and need no administrator rights.
Linux and macOS get it in `~/.local/bin`, Windows in `%LOCALAPPDATA%\Programs\stdf-tools`; set `INSTALL_DIR` for
another folder.

The [releases page](https://github.com/wafertools/stdf-tools/releases) also has `stdf-tools-cli` files to download:
`.deb`, `.rpm` and `.tar.gz` for Linux (Intel/AMD and ARM), `.zip` for Windows and `.tar.gz` for macOS. The Linux
program is statically linked, so it needs no system libraries.

```bash
sudo apt install ./stdf-tools-cli-VERSION-linux-x86_64.deb
```

To build it from source instead: `cargo install --git https://github.com/wafertools/stdf-tools`.

## Specifications

| Specification         | Used for                                                    |
| --------------------- | ----------------------------------------------------------- |
| STDF V4               | STDF V4 record layouts, rules and data types                |
| STDF V4-2007          | STDF V4-2007 additions (VUR, PSR, NMR, CNR, SSR, CDR, STR)  |
| ATDF V5.00.00         | ATDF (version 2) record layouts and rules                   |

Page references in the report look like `STDF V4 p.18-20` or `ATDF p.2-34 to 2-37`.

## What it checks and repairs

STDF (V4 and V4-2007, both byte orders):

- Record framing: wrong or damaged REC_LEN, bytes between records, a truncated last record, unknown record types.
  After damage the reader looks for the next place where several valid records follow each other.
- Field values: truncated or over-long fields, array counts, reserved flag bits, codes outside the legal set, bins
  and coordinates outside their range, non-finite numbers, GDR typed lists.
- Optional fields: a trailing optional field may be left out. An optional field that sits before a field that is
  present gets the spec's own missing value.
- File structure: one FAR first, one MIR, one MRR last, at least one PCR, an ATR after the FAR when the file is
  changed, PIR/PRR and WIR/WRR pairs for each head and site. The ATR's command line names what was added, removed, set
  or edited (records and fields, not values), for example `stdf-tools 0.2.0: added MRR`.

ATDF (version 2): record and field order, separator (from the sixth character), CR/LF line ends, continuation lines,
times, numbers, hexadecimal fields, pass/fail and alarm letters, units prefixes in unscaled files, GDR typed values.
The same file-structure checks as STDF apply because both formats are read into one record model.

## Placeholders are not measurements

Where the spec defines a way to say "missing" (a zero-length string, a flag bit, a reserved value), that is used and the
report says `defaulted`. Where it does not (for example a required HARD_BIN), a placeholder is written and the report
says `placeholder`. A placeholder is not a measurement. The summary at the top of the text report counts them, and the
JSON report (`--json`) lists each one with its byte offset or line number.

Parts that this tool had to close (a missing PRR) are written with PART_FLG bit 4 set (no pass/fail indication) and bit 2
set (abnormal end of testing). Their bins are placeholders: do not read them as bin 0.

## Reports and exit codes

The text report has a summary, a count per record type and a table of the defects: position, record, field, spec
section, problem and the action taken. Severity is `error`, `warning` or `info`. Where one problem occurs more than five
times in the same record type and field, the first three are listed and the rest are counted. The JSON report lists
every one.

| Exit code | Meaning                                   |
| --------- | ----------------------------------------- |
| 0         | The file was clean                        |
| 1         | Something was repaired or flagged         |
| 2         | The file could not be recovered           |

A wrong value is left as it is when the specification does not say what the right value is (for example a HARD_BIN above
32767). The summary line then reads `not fully repaired` and says how many problems could not be repaired.

With several inputs the exit code is the highest of them. `--dry-run` reports without writing.

## Options

```
-o, --output PATH     output file, or a directory when there are several inputs
    --report PATH     text report (a directory when there are several inputs)
    --json PATH       report as JSON
    --format FMT      stdf | atdf | auto (default: decided from content)
    --to FMT          convert to stdf | atdf
    --dry-run         report only
    --no-atr          do not add an audit trail record
    --no-synthesise   do not create missing records (a missing FAR is always added: the file cannot be read without it)
    --drop-unknown    drop record types the spec does not define
    --drop-unclosed-parts  drop a part that has no PRR, instead of closing it with a placeholder PRR
    --add-summaries   add HBR, SBR and TSR records, counted from the parts and results, when the file has none
-j, --jobs N          files repaired at the same time
-q, --quiet           one line per file
```

With several inputs, each repaired file goes into the `-o` folder under its input's name; `--report` and `--json` folders
are made if they do not exist. Two inputs with the same name (from two folders, say) are written as `NAME.ext` and
`NAME_2.ext`, and their reports, split files and tables are named the same way. With `--to`, the file takes the extension
of its new format.

ATDF holds only the STDF V4 records, and its text cannot hold `|` or a line break inside a field. Converting to ATDF
leaves out the other records, writes such a character as a space, and the report lists each case. An STDF record holds at
most 65,535 bytes: a longer record from ATDF is left out and reported, never written cut short.

Input may be gzip or bzip2 compressed (recognised from content), or a zip archive. Each STDF or ATDF file inside an archive
(`.stdf`, `.std`, `.atdf`, `.atd`, also ending in `.gz` or `.bz2`) is its own input to every command, as tsmap opens a zip as a batch.
Folders in the archive are ignored and the output is named from the file name alone. Other files in the archive are left out, and
the number is reported.

## Setting lot and wafer values

`stdf-tools set` changes lot and wafer values in STDF and ATDF files. Each value is given as `RECORD.FIELD=VALUE`, and
only the named values change: the file is not repaired.

```
stdf-tools set mir.lot_id=ABC132 mir.job_nam=TP763 in.stdf -o out.stdf
```

### Examples

Give a single-wafer file its wafer ID, adding the wafer records if it has none:

```
stdf-tools set wir.wafer_id=ABC132-06 in.stdf -o out.stdf
```

Rename one wafer of a file that holds several (`inspect` lists the IDs):

```
stdf-tools inspect lot.stdf
stdf-tools set --wafer W05 wir.wafer_id=ABC132-05 lot.stdf -o out.stdf
```

Set values that hold spaces, and a time:

```
stdf-tools set "mir.oper_nam=J Smith" "mir.start_t=2020-01-31 08:30:00" in.atdf -o out.atdf
```

Set the lot ID in every file of a folder, writing the results to another folder:

```
stdf-tools set mir.lot_id=ABC132 lot/*.stdf -o fixed/
```

Set the orientation in the wafer configuration (the file must already have a WCR):

```
stdf-tools set wcr.wf_flat=D wcr.pos_x=R wcr.pos_y=U in.stdf -o out.stdf
```

Repair a damaged file and then set a value, without writing a file in between:

```
stdf-tools repair in.stdf -o - | stdf-tools set mir.lot_id=ABC132 - -o out.stdf
```

### Records and common fields

Any field of these records can be set, under its STDF name, in ATDF files too.

| Record | Holds                        | Common fields                                                                      |
| ------ | ---------------------------- | ---------------------------------------------------------------------------------- |
| `mir`  | the lot and its test setup   | `lot_id`, `sblot_id`, `part_typ`, `job_nam`, `job_rev`, `node_nam`, `tstr_typ`, `oper_nam`, `test_cod`, `flow_id`, `setup_t`, `start_t` |
| `mrr`  | the end of the lot           | `finish_t`, `disp_cod`, `usr_desc`                                                 |
| `wir`  | the start of a wafer         | `wafer_id`, `start_t`                                                              |
| `wrr`  | the end of a wafer           | `wafer_id`, `finish_t`, `part_cnt`, `good_cnt`, `fabwf_id`, `frame_id`, `mask_id`  |
| `wcr`  | the wafer configuration      | `wafr_siz`, `die_ht`, `die_wid`, `wf_units`, `wf_flat`, `pos_x`, `pos_y`           |
| `sdr`  | the test site's equipment    | `hand_id`, `card_id`, `load_id`, `dib_id`                                          |

### Rules

- Record and field names may be in either case. A value is stored as typed; quote one that holds spaces.
- A value is checked against its field, as in the web page's record editor, but not against the rest of the file: a
  `wrr.part_cnt` that disagrees with the parts is accepted, and `inspect` marks the difference.
- If a value cannot be set, or the file has no such record, no file is written and the exit code is 2.
- **Missing wafer records:** a file with none gets a WIR and a WRR around its parts when a `wir` or `wrr` value is set.
  The WIR takes the MIR's start time, the WRR takes the MRR's finish time and the number of parts, and its other counts
  are marked missing until set. The parts must be on one head. No other record is created.
- **Several wafers:** `--wafer ID` says which one the `wir` and `wrr` values are for. The ID must match exactly,
  including case.
- **Wafer ID:** it is held in both WIR and WRR, so setting it in one sets both. It cannot be set in several input files
  at once.
- A file with more than one of another record (two SDRs, say) cannot have that record's values set by name.
- The report lists each value changed, and an audit trail record names the fields, unless `--no-atr` is given.

### What is changed

`set` copies every record it does not change byte for byte, and checks nothing else. Wafer records are added if needed,
as above. The exit code is 0, or 2 when no file was written. A compressed input is written decompressed. The file must
be in a state to be edited, or `set` says to repair it first: every STDF record readable by its length, every ATDF line a
record with `|` as separator, and the changed records free of errors.

## Pipes

`repair`, `set` and `inspect` read a file from stdin when the input is `-`, and `repair` and `set` write it to stdout
with `-o -`. The report and summary then go to stderr, so that stdout holds only the file. Compressed input is read as
usual; a zip archive needs its path. Each command in a pipe adds its own audit trail record when it changes the file.

```
stdf-tools repair in.stdf -o - | stdf-tools set mir.lot_id=ABC132 - -o - | stdf-tools inspect -
```

`repair` exits 1 when it repaired something, which a shell with `set -o pipefail` reports as the pipe's status. Windows
PowerShell before 7.4 alters binary data in a pipe: use Command Prompt or a newer PowerShell.

## Inspecting a file

`stdf-tools inspect` reads a file and prints a summary. It writes nothing.

```
stdf-tools inspect lot1.stdf
stdf-tools inspect lot1.stdf lot2.atdf.gz --json
```

The summary gives the format, byte order and size; whether the file is clean, repairable, not fully repairable (a wrong value that the
specification gives no replacement for) or unrecoverable, with the most common defects and their spec sections; the lot, part type, job, tester and times; counts of each record type; parts,
good and failed, on how many heads and sites; a table of wafers; the hard and soft bins with their names; and how many
tests have limits and units.

Counts are measured from the records in the file. Where the file also states a count (the PCR for the lot, the WRR for a
wafer), both are shown and a difference is marked. The health line comes from the same checks as the repair, so the two
always agree. An input that holds several files joined end to end gets one summary for each file.

The exit code is the repair's: 0 clean, 1 repairable, 2 not readable. `--json` prints one object per input.

The summary also lists what most files hold but this one does not, even when the file is valid: no hard or soft bin
summary (HBR, SBR), no test summary (TSR), no site description (SDR), no wafer configuration (WCR) on a wafer file, an
empty lot ID or part type, wafers with no wafer ID, and parts on a wafer with no X and Y position. The specification
requires none of these, so they do not change the health or the exit code.

HBR, SBR and TSR can be added with `stdf-tools repair --add-summaries`. They are counted from the file's own records:

- **HBR and SBR:** one all-sites record (head 255) for each bin the PRRs use, with its number of parts. The pass/fail
  flag is P when every part in the bin passed, F when every part failed, and blank (unknown) when the bin holds both. Bin
  names are left empty.
- **TSR:** one all-sites record for each test, named from its first test text, with the number of executions, failures
  and alarms. For a parametric test, the lowest and highest result and their sums come from the valid results. Test time
  is marked not stated.

A record type the file already has, even for only some bins or tests, is left as it is. The other items cannot be added,
because the file holds no data to fill them in. On the web page, Overview shows the same list with a button that adds
what it can; the Problems tab has the same option under Repair options.

## Exporting tables

`stdf-tools export` writes the contents of a file as CSV tables for a spreadsheet, a database or a script.

```
stdf-tools export lot1.stdf -o tables/
stdf-tools export lot1.stdf lot2.atdf.gz -o tables/ --tables parts,wafers
```

Each input writes one file for each table, named `NAME.parts.csv`, `NAME.results.csv` and so on.

| Table     | One row for each | Main columns                                                                                 |
| --------- | ---------------- | -------------------------------------------------------------------------------------------- |
| `parts`   | part             | lot, wafer, head, site, part number in the file, part ID, x, y, hard and soft bin, pass or fail, test time |
| `results` | test result      | part number, head, site, test number, type, name, text, result, units, limits, pass or fail, flags, whether the result is usable |
| `bins`    | bin              | hard or soft, head, site, number, name, pass or fail, the count the file states and the count measured |
| `wafers`  | wafer            | lot, wafer, head, start and finish, parts and good parts counted and as the file states them |
| `lots`    | lot              | the lot, part type, job, tester and operator fields, start and finish times, disposition         |

Every table starts with a `file` column (the number of the file when one input holds several files end to end), and `part_seq`
joins `results` to `parts`. A multi-result record (MPR) gives one row for each value, numbered in `result_index`.

The tables come from the file as repaired with the default options, so they are always valid, and the input is not changed.
A row that holds a value the repair wrote (a placeholder, a default, a count it worked out) has `written_by_tool` set to
`true`, so a placeholder is never mistaken for a measurement. Nothing else is converted: results are as the file stores them,
a value the spec marks as missing is an empty cell, and times are the tester's local time with no time zone. When a test's
later results leave out limits or units, the ones its first result stated are used (STDF V4 p.45). Test names come from the
TSR; `test_text` is the PTR's own text. `result_usable` is `true` when the result's flags allow its value to be used
(TEST_FLG bits 0-5 and PARM_FLG bits 0-2 clear, STDF V4 p.47); filter on it to leave out results flagged as alarmed,
unreliable, timed out, aborted or not executed. It is empty for FTR rows.

Results are written as they are read, so a very large file does not need its whole results table in memory.

## Splitting and merging

```
stdf-tools split lot.stdf -o wafers/              # one complete file for each wafer: LOT_W01.stdf, LOT_W02.stdf, ...
stdf-tools split lot.stdf -o heads/ --by head     # one file for each test head
stdf-tools merge wafers/*.stdf -o lot.stdf        # the files of one lot as one file
stdf-tools merge a.stdf b.stdf --check            # what would be merged, and what blocks it; writes nothing
```

Both work on the repaired file, so every output is a complete valid file: one FAR, one MIR, one MRR, and summary records built
for the parts it holds.

- **Rebuilt:** PCR, HBR and SBR counts are counted from the parts. WRRs stay as the tester wrote them. The MIR is the first
  input's with the earliest start time, and the MRR carries the latest finish time. An ATR records what was done (`--no-atr` leaves it out).
- **TSR:** merged files add their counts, minimum, maximum and sums; test time is not stated. A split file keeps each test's
  name and number but states no statistics, because a wafer's share cannot be read from the lot's totals.
- **Merge checks:** the files must be of one lot (lot, part type and job agree), have the same wafer configuration and pin
  maps, and no wafer may be in two of them. Otherwise nothing is written and each reason is printed. A different sublot, node
  or tester is reported and the first file's is used. Wafers are kept in the order the inputs are given.
- **Inputs:** zip archives and compressed files work as for the other commands. Several STDF and ATDF files may be mixed;
  the output is in the first file's format and byte order unless `--to` says otherwise. Records from a file in the other
  byte order are converted.

On the web page, Split is on each file's **Export** tab, and **Merge…** is above the file list.

## Themes

The web page and the desktop app offer the same fifteen colour themes as tsmap, and Auto, which follows the system. The choice is kept in the browser. The colours are all in `web/themes.css`, and `tests/web/themes.test.mjs` measures every theme's text, accent, status and border colours against WCAG 2.1 AA.

## Several files in one

An input that holds several files joined end to end (STDF or ATDF) is split. A new file starts at a second FAR that
follows the first file's MRR (or is followed by a MIR), or at a second MIR after an MRR. Each file is repaired on its own,
with its own audit trail record, and written as `NAME_001.ext`, `NAME_002.ext` and so on. The report is one report for the
input, with an info line where each file starts.

## In the browser

The `web/` folder is a page that runs the same engine in your browser through WebAssembly. Files are read on your
computer and are never uploaded. Open or drop one or more files. A damaged file is repaired as it opens, the file you
gave is not changed, and files that were joined end to end are separated. Each file has these tabs:

| Tab      | What it shows                                                                                        |
| -------- | ---------------------------------------------------------------------------------------------------- |
| Overview | The health of the file, part and good counts, the lot, wafers and bins                               |
| Problems | Every problem with what was done, a link to its record, and the repair options that apply to the file |
| Records  | The records, with repaired values marked; search them, compare with the original, and edit values    |
| Export   | Download the file as STDF or ATDF, CSV tables, and split by wafer or test head                       |
| Report   | The summary or the repair report, as text or JSON, to copy or save                                   |

On the Records tab, **Show as: ATDF | STDF** chooses between the two formats' fields. The ATDF view shows and edits each
record under its ATDF field names, with letters in place of flag bytes; the STDF view shows the STDF fields. A file opens
in the view of the format it is written in.

To run the page on your own computer:

```
wasm-pack build -t web --release --out-dir web/pkg --no-default-features --features wasm
cd web && python3 -m http.server 8000
```

Then open `http://localhost:8000`. A browser tab can use at most 4 GB of memory, so files over 3 GB are refused and
the page asks for confirmation above 1 GB. The icons are the wafertools icons.

The [user guide](https://wafertools.github.io/stdf-tools/help.html) explains the page: inspecting, repairing, searching
and editing records, exporting, splitting and merging. The same guide is under **Help** in the page and the desktop app.
**Help** also copies diagnostic information (the version, the system and the recent operations, without file names) for a
problem report.

The file is edited byte by byte: records that are not edited are copied as they are.

## Desktop app

`src-tauri/` puts the same page in its own window with [Tauri](https://tauri.app/), with the engine compiled for the
machine rather than to WebAssembly. It is faster than the browser, needs less memory and has no 3 GB limit on opening a
file. It works without a network, and saving a file asks where to put it. A folder dropped on the window adds the STDF,
ATDF and zip files in it (up to 500, from folders up to three deep). Ctrl (Cmd on macOS) with + and − zooms, and the
window opens at the size you left it.

```
npm ci
npm run dev      # run it
npm run build    # installers for this system, in src-tauri/target/release/bundle/
```

Building needs Rust, Node and the [Tauri system libraries](https://tauri.app/start/prerequisites/).

Installers for Windows, macOS and Linux are on the [releases page](https://github.com/wafertools/stdf-tools/releases).
The "Release" workflow builds and publishes them when a version tag such as `v0.2.0` is pushed; run by
hand, it only builds them.

### Installing past security warnings

The installers are not code signed, so your system may say the publisher is unknown.

- **Windows:** in the "Windows protected your PC" box, click **More info**, then **Run anyway**.
- **macOS:** right-click (or Control-click) the app, choose **Open**, then **Open** again. You only need to do this once.
  If macOS says the app is damaged and cannot be opened, clear the download flag:

  ```bash
  xattr -dr com.apple.quarantine /Applications/stdf-tools.app
  ```

- **Linux:** the `.deb`, `.rpm` and `.AppImage` run as they are. Make an AppImage executable first with `chmod +x`.

## Examples

`examples/` holds small damaged files, the repaired files and their reports, with a README that explains each one.
`python3 examples/build.py` rebuilds all of it.

## What is not covered

- PSR and STR records are framed and passed through; their contents are not checked.
- STDF files with CPU_TYPE 0 (DEC floating point) are refused.
- Files joined end to end must use one byte order; the order is taken from the first FAR.
- V4-2007 records have no ATDF form, so they are dropped, with a report line, when converting to ATDF.
- Where the specifications disagree or contain a typing mistake, the tool follows the clearer text and the report names
  the section. Two known cases: the V4-2007 WRR sub-type is printed as 10 and is 20; the STR table lists CYC_CNT twice.

## Tests

```
cargo test
```

The STDF test files are written byte by byte from the spec, not from the tool's own layout tables, so a mistake in a
table cannot hide itself. They are cut at every byte, have each record removed, have lengths damaged and bytes flipped.
Each test checks that nothing crashes, that defects are reported, and that repairing the repaired file changes nothing.

The web page has its own test, which drives it in a real Chrome: it loads every example file, visits every tab, fails on any
console error, and checks that the repaired file the page offers is byte for byte the file the command-line program writes.
It needs the browser module and the release binary first:

```
wasm-pack build -t web --release --out-dir web/pkg --no-default-features --features wasm
cargo build --release
cd tests/web && npm install && npm test
```

Set `CHROME_PATH` if Chrome is not in one of the usual places.
