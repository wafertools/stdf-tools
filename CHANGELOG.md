# Changelog

All notable changes to stdf-tools: the command line program, the web page and the desktop app. The page and the desktop
app run the same engine, so a change to repair, conversion, editing or export applies to both.

## 0.4.1 (2026-12-18)

### Added

- **`result_usable` column** in the results table: `true` when the result's flags allow its value to be used (TEST_FLG
  bits 0-5 and PARM_FLG bits 0-2 all clear, STDF V4 p.47), `false` otherwise, and empty for FTR rows, which have no
  value. The `result` value is written as the file stores it either way. The web page and the desktop app have the same
  column in their exported tables.

### Changed

- **Inputs are never replaced** (command line): `repair`, `set`, `split` and `merge` refuse to write a file that is
  one of their inputs, whether `-o` names that file or a folder that holds it. Nothing is written and the exit status
  is 2. Give `-o` a different folder. `--dry-run` is unaffected.

## 0.4.0 (2026-12-17)

### Added

- **`stdf-tools set`** (command line): `stdf-tools set mir.lot_id=ABC132 in.stdf -o out.stdf` changes lot and wafer values
  without repairing the file.
- **Pipes** (command line): `repair`, `set` and `inspect` read stdin when the input is `-`, and `repair` and `set` write
  to stdout with `-o -`, with the report on stderr.

### Removed

- **`--set`, `--wafer` and `--no-repair` on the repair command.** Use `stdf-tools set`, which takes `--wafer`. To set
  values in a damaged file, pipe the repair into it: `stdf-tools repair in.stdf -o - | stdf-tools set ... - -o out.stdf`.

## 0.3.0 (2026-12-17)

### Added

- **Set lot and wafer values** (command line): `--set mir.lot_id=ABC132` changes a field of MIR, MRR, WIR, WRR, WCR or
  SDR while a file is repaired or converted. `--wafer ID` picks the wafer in a file with several, and `--no-repair`
  changes only the named values, copying every other record as it is. A file with no wafer records gets a WIR and a WRR
  when a wafer value is set.

### Changed

- **Problems are grouped by type.** On the Problems tab, one problem found in many records is a single row with a count,
  which opens to list them. The text report lists the first three of a problem found more than five times and counts the
  rest; the JSON report lists every one, each with its problem `type` number.
- **A clearer icon**: a flat drawing at every size, without grid lines or die outlines, with the die grid centred on the
  wafer.

## 0.2.1 (2026-12-16)

### Added

- Command line packages for each release: `.deb`, `.rpm` and `.tar.gz` for Linux on Intel/AMD and ARM, archives for
  Windows and macOS, and a `SHA256SUMS` file. `scripts/install.sh` and `scripts/install.ps1` install the latest release.
- `CHANGELOG.md`.
- **ATDF view** (web page and desktop app): **Show as: ATDF | STDF** on the Records tab. The ATDF view shows each record
  under its ATDF field names, in ATDF order, with letters in place of flag bytes. Values can be searched and edited there
  in ATDF terms, and an edit changes only what that ATDF field stands for. An ATDF file opens in this view. A repair of
  an ATDF field is marked, and linked from its problem, in both views.

### Changed

- **Custom records** (REC_TYP or REC_SUB 200 and up): any number of them in a row is read as records. When the reader
  checks whether a record starts at a position, it steps over custom records that fit, but they never count as
  evidence on their own. Only records the spec defines count, because custom codes match too much random data. A file
  with bytes that are not a record and custom records between its records keeps every part, and the bytes are reported
  once.
- **Results between parts:** test records (PTR, MPR, FTR) that sit after one part's PRR and before the next PIR for the
  same head and site are reported as belonging to no part. They are left where they are.
- **Merge:** files in both byte orders can be merged. Records from a file in the other byte order are converted to the
  first file's order, the typed fields of a GDR included. Records of an undefined type from such a file cannot be
  converted. They are left out, and the merge notes say how many.
- **Field names:** reports name three MPR fields as the ATDF specification does: States Array, Results Array and Index
  Array.
- **ATDF lists:** an entry of an MPR, FTR or PLR list that cannot be read is reported and keeps its place. An unreadable
  result is written as NaN, and an unreadable state, index or mode as 0, so that the entries after it stay on their own
  pins. When a states list and an index list (or a PLR mode or radix list) differ in length, the report says so and
  names what was filled up or cut.
- **Arrays that share a count** (MPR, FTR, PLR, NMR) are repaired together and keep one length. When one of them is left
  out while the others are there, it is written with placeholder elements instead of the count being set to 0, so the
  other arrays keep their values. When their lengths differ, all are cut to the shortest and the report says so.
- **Writing ATDF:** a `|` or a line break inside a text field is written as a space, and the report gives the field and
  its text. In a file that is ATDF, the editor refuses a value that holds `|`.
- **Converting to ATDF:** records that ATDF cannot hold (STDF V4-2007 records and undefined types) are left out before
  the records are numbered. The Records tab shows the records of the file, an edit reaches the record that was chosen,
  and the report counts the left-out records as dropped.
- **Converting to STDF:** a record whose body would be more than 65,535 bytes is left out and reported instead of being
  written cut short. Text over 255 characters in an ATDF TEST_TXT, ALARM_ID, PART_ID and similar fields is cut to 255 and
  reported, as for every other ATDF field.
- **Editing limits:** a LO_LIMIT or HI_LIMIT given to a PTR or MPR that has no OPT_FLAG writes the flag, with that limit
  marked valid and present. Giving a limit also clears its "no low limit" or "no high limit" bit (bit 6 or 7).
- **Text in tables and summaries:** the CSV tables, the summary and the merge check read STDF text one byte per
  character (Latin-1), as the Records tab and ATDF do, so units such as `µA` and `°C` keep their characters.
- **Dates:** every date the tool reads, from ATDF or typed in the editor, must exist: `31-FEB-2020` is refused.
- **ATDF RDR:** an RDR with no retest bins listed (every bin retested) is valid and is read as NUM_BINS 0.
- **Command line, several inputs:**
  - Two inputs with one name (from two folders, say) are written as `NAME.ext` and `NAME_2.ext`, in repair, split and
    export alike.
  - With `--to`, a repaired file takes the extension of its new format.
  - `--report` and `--json` folders are made if they do not exist. A report that cannot be written gives exit code 2.
  - Report files are named after the output file, for example `x.atdf.report.txt` with `--to atdf`.
- **Counts:** records dropped with a part that has no PRR (`--drop-unclosed-parts`) are counted as dropped.
- **Reports:** a record whose REC_LEN ends inside the file, but that does not read cleanly and has no record after it,
  is described as such, and no longer as running past the end of the file.
- **Help:** `--no-synthesise`, the page's repair options and the page's help say that a missing FAR is always added,
  because a file cannot be read without one.

## 0.2.0 - 2026-12-16

The first published release.

- **Command line program** (`stdf-tools`, also run as `stdf-repair`): `repair`, `inspect`, `export` (CSV tables of
  parts, results, bins, wafers and lots), `split` (by wafer or head) and `merge` (files of one lot). It reads STDF V4
  and V4-2007 in either byte order, and ATDF, plain or compressed with gzip or bzip2, and zip archives.
- **Repair** of damaged record lengths, cut-off files, values that break the specification and missing structure, with
  a report of every change and an audit trail record (ATR). Values the specification gives no right value for are left
  as they are and reported. Several files joined end to end are separated.
- **Web page** at <https://wafertools.github.io/stdf-tools/>: the same work in the browser, with an Overview, a list of
  problems, a record viewer and editor, export, split and merge, colour themes and help. Files stay on the computer.
- **Desktop app** for Windows, macOS and Linux: the page in its own window, with the engine run natively.
