# Examples

Each example is a small file with one thing wrong, the repaired file, and the report the tool wrote.

Everything here is produced by `python3 examples/build.py`. Run it again after a change and use `git diff examples` to see what changed in the tool's output.

## Folders

| Folder | Contents |
| --- | --- |
| `input/` | The files with something wrong (and the valid files they were made from). They are written by `make_inputs.py` from the specifications, byte by byte. They are made-up data. |
| `output/NAME.fixed.stdf` or `.fixed.atdf` | The repaired file. |
| `output/NAME.report.txt` | The text report for that example. |
| `output/NAME.fixed.stdf.as.atdf.txt` | The repaired STDF file shown as ATDF text, so you can read it. |

The audit trail record that the tool normally adds to a changed file (`--no-atr` leaves it out) is left out here, so the outputs are the same every time.

## How to run one

```bash
cd ~/projects/wafertools/stdf-tools && cargo build --release && ~/.cache/cargo-target/release/stdf-tools examples/input/drop_MIR.stdf -o /tmp/fixed.stdf
```

The exit code is 0 for a clean file, 1 for a repaired file and 2 when nothing could be recovered.

## Reading a report

Each line of the table is one defect: where it is (byte offset in an STDF file, line number in an ATDF file), the record and field, the section of the specification that defines the rule, what was wrong, and what the tool did.

| Action | Meaning |
| --- | --- |
| `left as it is` | A defect that was reported. The value is not changed, because the spec does not say what it should be. |
| `rewritten` | The input is legal but is written in the standard form (for example line ends or the field separator). No value changes. |
| `noted` | Something worth knowing, not a defect. Nothing is changed. |
| `defaulted` | The spec has an encoding for "missing" and it was written. |
| `placeholder` | The spec has no encoding for "missing" and a stand-in value was written. It is **not a measurement**. |
| `synthesised` | A record the spec requires was added. |
| `corrected` | A value was changed to what the rest of the file shows. |
| `truncated`, `dropped` | Bytes or records that could not be used were cut or removed. |

## Valid files

### valid

**What is wrong:** A valid file. Nothing is changed.

**What the tool does:** Exit code 0, no issues; the output is the same bytes as the input.

Command: `stdf-tools input/valid.stdf`  
Exit code: 0  
Result: `clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

[repaired file](output/valid.fixed.stdf) · [as ATDF text](output/valid.fixed.stdf.as.atdf.txt) · [report](output/valid.report.txt)

## Missing records

### drop_FAR

**What is wrong:** The FAR (file attributes record) is missing.

**What the tool does:** The byte order is worked out from how the record headers line up, then a FAR is added.

Command: `stdf-tools input/drop_FAR.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 1 warning`

```
severity  position   record field      spec                   problem -> action
warning   0          FAR    -          STDF V4 p.10           no FAR to give the byte order; it was inferred from how many record headers line up -> noted (Le)
error     -          FAR    -          STDF V4 p.14, p.16     the file has no FAR (the first record must be a FAR) -> synthesised (CPU_TYPE 2 from the byte order, STDF_VER 4)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_FAR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_FAR.fixed.stdf) · [as ATDF text](output/drop_FAR.fixed.stdf.as.atdf.txt) · [report](output/drop_FAR.report.txt)

### drop_MIR

**What is wrong:** The MIR (master information record) is missing.

**What the tool does:** A MIR is added. Its required fields hold placeholders: they are not data from the lot.

Command: `stdf-tools input/drop_MIR.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          MIR    -          STDF V4 p.14, p.18     the file has no MIR -> synthesised (required fields hold placeholders; they are not data from the lot)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-MIR:LOT1|CHIP|prog|node|TST|22:13:20 14-NOV-2023|22:15:00 14-NOV-2023||P|1
+MIR:|||||0:00:00 1-JAN-1970|0:00:00 1-JAN-1970|||0
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_MIR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_MIR.fixed.stdf) · [as ATDF text](output/drop_MIR.fixed.stdf.as.atdf.txt) · [report](output/drop_MIR.report.txt)

### drop_WIR

**What is wrong:** The WIR (wafer information record) is missing but the wafer has a WRR.

**What the tool does:** A WIR is added before the first record of the wafer, START_T 0 (missing).

Command: `stdf-tools input/drop_WIR.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          WIR    -          STDF V4 p.35           WRR for head 1 has no WIR -> synthesised (WIR added in front of the wafer's parts, START_T 0 (missing))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-WIR:1|22:15:00 14-NOV-2023||W01
+WIR:1|0:00:00 1-JAN-1970
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_WIR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_WIR.fixed.stdf) · [as ATDF text](output/drop_WIR.fixed.stdf.as.atdf.txt) · [report](output/drop_WIR.report.txt)

### drop_PIR1

**What is wrong:** The PIR that starts the first part is missing.

**What the tool does:** A PIR is added in front of the part's first test record, not just before its PRR.

Command: `stdf-tools input/drop_PIR1.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          PIR    -          STDF V4 p.40           PRR for head 1 site 1 has no PIR -> synthesised (PIR added in front of the part's first record)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_PIR1.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_PIR1.fixed.stdf) · [as ATDF text](output/drop_PIR1.fixed.stdf.as.atdf.txt) · [report](output/drop_PIR1.report.txt)

### drop_PRR1

**What is wrong:** The PRR that ends the first part is missing.

**What the tool does:** A PRR is added with the 'abnormal end' and 'no pass/fail' flags. Its HARD_BIN 0 is a placeholder, not a bin result.

Command: `stdf-tools input/drop_PRR1.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          PRR    -          STDF V4 p.40-42        head 1 site 1: the PIR is never closed by a PRR before the wafer or the summary records -> synthesised (PRR added with 'abnormal end' and 'no pass/fail' flags; HARD_BIN 0 is a pl
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-PRR:1|1||1|P|1|1|3|4|||10
+PRR:1|1||0||0|||||Y
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_PRR1.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_PRR1.fixed.stdf) · [as ATDF text](output/drop_PRR1.fixed.stdf.as.atdf.txt) · [report](output/drop_PRR1.report.txt)

### drop_PRR1__drop_unclosed

**What is wrong:** The same file as drop_PRR1, repaired with --drop-unclosed-parts.

**What the tool does:** The part is removed instead, so no placeholder bin is written. The WRR and PCR part counts are lowered by one to match.

Command: `stdf-tools input/drop_PRR1.stdf --drop-unclosed-parts`  
Exit code: 1  
Result: `repaired - 13 records read, 2 repaired, 0 dropped, 0 synthesised; 1 error, 2 warning`

```
severity  position   record field      spec                   problem -> action
error     -          PIR    -          STDF V4 p.40-42        head 1 site 1: the PIR is never closed by a PRR before the wafer or the summary records -> dropped (the part's 2 record(s) were removed because it has no PRR and so no bin result
warning   141        WRR    PART_CNT   STDF V4 p.36           PART_CNT 2 counted parts that were dropped; the wafer has 1 PRR(s) -> corrected (set to 1)
warning   175        PCR    PART_CNT   STDF V4 p.22           PART_CNT 2 counted parts that were dropped; the file has 1 PRR(s) for this head and site -> corrected (set to 1)
```

[repaired file](output/drop_PRR1__drop_unclosed.fixed.stdf) · [as ATDF text](output/drop_PRR1__drop_unclosed.fixed.stdf.as.atdf.txt) · [report](output/drop_PRR1__drop_unclosed.report.txt)

### drop_PTR1

**What is wrong:** A test result (PTR) is missing.

**What the tool does:** Nothing: a test record is optional, so the file is valid and is left alone.

Command: `stdf-tools input/drop_PTR1.stdf`  
Exit code: 0  
Result: `clean - 13 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-PTR:1001|1|1|1.5|P||leak
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_PTR1.fixed.stdf: clean - 13 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_PTR1.fixed.stdf) · [as ATDF text](output/drop_PTR1.fixed.stdf.as.atdf.txt) · [report](output/drop_PTR1.report.txt)

### drop_WRR

**What is wrong:** The WRR that ends the wafer is missing.

**What the tool does:** A WRR is added; PART_CNT is counted from the PRRs and the other counts are marked missing.

Command: `stdf-tools input/drop_WRR.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          WRR    -          STDF V4 p.35-37        head 1: the WIR is never closed by a WRR -> synthesised (WRR added; PART_CNT 2 counted from the PRRs, other counts missing, FINISH_T 0 (missing))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-WRR:1|22:16:40 14-NOV-2023|2|W01||0|0|2
+WRR:1|0:00:00 1-JAN-1970|2
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_WRR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_WRR.fixed.stdf) · [as ATDF text](output/drop_WRR.fixed.stdf.as.atdf.txt) · [report](output/drop_WRR.report.txt)

### drop_PCR

**What is wrong:** The file has no PCR (part count record).

**What the tool does:** A summary PCR is added (head 255, site 255) with PART_CNT counted from the PRRs.

Command: `stdf-tools input/drop_PCR.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          PCR    -          STDF V4 p.22           the file has no PCR (at least one is required) -> synthesised (summary PCR (head 255); PART_CNT 2 counted from the PRRs, the other counts marked missing)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-PCR:1||2|0|0|2
+PCR:||2
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/drop_PCR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_PCR.fixed.stdf) · [as ATDF text](output/drop_PCR.fixed.stdf.as.atdf.txt) · [report](output/drop_PCR.report.txt)

### drop_MRR

**What is wrong:** The MRR (master results record) is missing.

**What the tool does:** An MRR is added at the end with FINISH_T 0 (missing).

Command: `stdf-tools input/drop_MRR.stdf`  
Exit code: 1  
Result: `repaired - 13 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          MRR    -          STDF V4 p.21           the file has no MRR -> synthesised (FINISH_T 0 (the spec's missing time))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-MRR:22:18:20 14-NOV-2023
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+MRR:0:00:00 1-JAN-1970
+output/drop_MRR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/drop_MRR.fixed.stdf) · [as ATDF text](output/drop_MRR.fixed.stdf.as.atdf.txt) · [report](output/drop_MRR.report.txt)

## Invalid or short values

### bad_MODE_COD

**What is wrong:** MIR MODE_COD is 'X', which the spec does not define.

**What the tool does:** A warning. The value is kept: the tool does not guess what it should be.

Command: `stdf-tools input/bad_MODE_COD.stdf`  
Exit code: 1  
Result: `not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 1 warning; 1 could not be repaired`

```
severity  position   record field      spec                   problem -> action
warning   6          MIR    MODE_COD   STDF V4 p.18-20        MODE_COD 'X' is not a defined code (A C D E M P Q, 0-9 for customers) -> left as it is (the spec does not say what the right value is)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-MIR:LOT1|CHIP|prog|node|TST|22:13:20 14-NOV-2023|22:15:00 14-NOV-2023||P|1
+MIR:LOT1|CHIP|prog|node|TST|22:13:20 14-NOV-2023|22:15:00 14-NOV-2023||X|1
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/bad_MODE_COD.fixed.stdf: not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 1 warning; 1 could not be repaired
```

[repaired file](output/bad_MODE_COD.fixed.stdf) · [as ATDF text](output/bad_MODE_COD.fixed.stdf.as.atdf.txt) · [report](output/bad_MODE_COD.report.txt)

### bad_FAR_cpu

**What is wrong:** FAR CPU_TYPE is 9, a reserved value.

**What the tool does:** A warning; the byte order is taken from the record header instead.

Command: `stdf-tools input/bad_FAR_cpu.stdf`  
Exit code: 1  
Result: `not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 1 warning; 1 could not be repaired`

```
severity  position   record field      spec                   problem -> action
warning   4          FAR    CPU_TYPE   STDF V4 p.16           CPU_TYPE 9 is reserved; byte order taken from the record header -> left as it is (the byte order comes from the record header, so the value is not needed to read the file)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/bad_FAR_cpu.fixed.stdf: not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 1 warning; 1 could not be repaired
```

[repaired file](output/bad_FAR_cpu.fixed.stdf) · [as ATDF text](output/bad_FAR_cpu.fixed.stdf.as.atdf.txt) · [report](output/bad_FAR_cpu.report.txt)

### bad_FAR_ver

**What is wrong:** FAR STDF_VER is 3.

**What the tool does:** An error: this tool reads STDF version 4 only. The file is otherwise processed.

Command: `stdf-tools input/bad_FAR_ver.stdf`  
Exit code: 1  
Result: `not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning; 1 could not be repaired`

```
severity  position   record field      spec                   problem -> action
error     0          FAR    STDF_VER   STDF V4 p.16           STDF_VER 3: this tool reads STDF version 4 only -> left as it is (the spec does not say what the right value is)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/bad_FAR_ver.fixed.stdf: not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning; 1 could not be repaired
```

[repaired file](output/bad_FAR_ver.fixed.stdf) · [as ATDF text](output/bad_FAR_ver.fixed.stdf.as.atdf.txt) · [report](output/bad_FAR_ver.report.txt)

### short_MIR

**What is wrong:** The MIR is cut short: its required text fields are missing.

**What the tool does:** Each missing required field is reported and filled with a placeholder.

Command: `stdf-tools input/short_MIR.stdf`  
Exit code: 1  
Result: `repaired - 14 records read, 1 repaired, 0 dropped, 0 synthesised; 5 error, 1 warning`

```
severity  position   record field      spec                   problem -> action
error     6          MIR    LOT_ID     STDF V4 p.18-20        required field is missing -> placeholder (the spec defines no missing value for this field)
error     6          MIR    PART_TYP   STDF V4 p.18-20        required field is missing -> placeholder (the spec defines no missing value for this field)
error     6          MIR    NODE_NAM   STDF V4 p.18-20        required field is missing -> placeholder (the spec defines no missing value for this field)
error     6          MIR    TSTR_TYP   STDF V4 p.18-20        required field is missing -> placeholder (the spec defines no missing value for this field)
error     6          MIR    JOB_NAM    STDF V4 p.18-20        required field is missing -> placeholder (the spec defines no missing value for this field)
warning   6          MIR    -          STDF V4 p.18-20        1 optional field(s) sit before a field that had to be written -> defaulted (the spec's missing/invalid encoding was written for each (STDF V4 p.11))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-MIR:LOT1|CHIP|prog|node|TST|22:13:20 14-NOV-2023|22:15:00 14-NOV-2023||P|1
+MIR:|||||22:13:20 14-NOV-2023|22:15:00 14-NOV-2023||P|1
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/short_MIR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/short_MIR.fixed.stdf) · [as ATDF text](output/short_MIR.fixed.stdf.as.atdf.txt) · [report](output/short_MIR.report.txt)

### short_WIR

**What is wrong:** The WIR has only its HEAD_NUM.

**What the tool does:** START_T is set to the spec's missing time (binary 0); the optional SITE_GRP before it gets its missing value.

Command: `stdf-tools input/short_WIR.stdf`  
Exit code: 1  
Result: `repaired - 14 records read, 1 repaired, 0 dropped, 0 synthesised; 0 error, 2 warning`

```
severity  position   record field      spec                   problem -> action
warning   49         WIR    START_T    STDF V4 p.35           required field is missing -> defaulted (binary 0 is the spec's missing date/time (STDF V4 p.11))
warning   49         WIR    -          STDF V4 p.35           1 optional field(s) sit before a field that had to be written -> defaulted (the spec's missing/invalid encoding was written for each (STDF V4 p.11))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-WIR:1|22:15:00 14-NOV-2023||W01
+WIR:1|0:00:00 1-JAN-1970
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/short_WIR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/short_WIR.fixed.stdf) · [as ATDF text](output/short_WIR.fixed.stdf.as.atdf.txt) · [report](output/short_WIR.report.txt)

### short_PIR

**What is wrong:** The PIR has no SITE_NUM.

**What the tool does:** SITE_NUM gets the value 1, which the spec gives for a tester without parallel testing.

Command: `stdf-tools input/short_PIR.stdf`  
Exit code: 1  
Result: `repaired - 14 records read, 1 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     63         PIR    SITE_NUM   STDF V4 p.40           required field is missing -> placeholder (1 is the value for a tester without parallel testing (STDF V4 p.40))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/short_PIR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/short_PIR.fixed.stdf) · [as ATDF text](output/short_PIR.fixed.stdf.as.atdf.txt) · [report](output/short_PIR.report.txt)

### bad_bin

**What is wrong:** A PRR has HARD_BIN 40000, above the legal 32767.

**What the tool does:** An error. The value is kept and reported: it is not replaced by a guess.

Command: `stdf-tools input/bad_bin.stdf`  
Exit code: 1  
Result: `not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning; 1 could not be repaired`

```
severity  position   record field      spec                   problem -> action
error     90         PRR    HARD_BIN   STDF V4 p.41-42        HARD_BIN 40000 is above the legal maximum 32767 -> left as it is (the spec does not say what the right value is)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-PRR:1|1||1|P|1|1|3|4|||10
+PRR:1|1||1|P|40000|1|3|4|||10
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/bad_bin.fixed.stdf: not fully repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning; 1 could not be repaired
```

[repaired file](output/bad_bin.fixed.stdf) · [as ATDF text](output/bad_bin.fixed.stdf.as.atdf.txt) · [report](output/bad_bin.report.txt)

### nan_result

**What is wrong:** A PTR result is not a number (NaN).

**What the tool does:** The result is set to 0 and the record's 'result invalid' flag is set.

Command: `stdf-tools input/nan_result.stdf`  
Exit code: 1  
Result: `repaired - 14 records read, 1 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     69         PTR    RESULT     STDF V4 p.45-50        value is not a finite number -> defaulted (value set to 0 and its invalid flag set)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-PTR:1001|1|1|1.5|P||leak
+PTR:1001|1|1||P||leak
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/nan_result.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/nan_result.fixed.stdf) · [as ATDF text](output/nan_result.fixed.stdf.as.atdf.txt) · [report](output/nan_result.report.txt)

## Damaged file structure

### two_MIR

**What is wrong:** The file has two MIRs.

**What the tool does:** Only the first is kept.

Command: `stdf-tools input/two_MIR.stdf`  
Exit code: 1  
Result: `repaired - 15 records read, 0 repaired, 1 dropped, 0 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     49         MIR    -          STDF V4 p.18, p.14     more than one MIR in the file -> dropped (only the first is kept)
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/two_MIR.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/two_MIR.fixed.stdf) · [as ATDF text](output/two_MIR.fixed.stdf.as.atdf.txt) · [report](output/two_MIR.report.txt)

### garbage_mid

**What is wrong:** Seven bytes of junk sit between two records.

**What the tool does:** The junk is dropped and the reader carries on at the next record.

Command: `stdf-tools input/garbage_mid.stdf`  
Exit code: 1  
Result: `repaired - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     90         -      -          STDF V4 p.6            7 byte(s) between records are not a record -> dropped
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+output/garbage_mid.fixed.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/garbage_mid.fixed.stdf) · [as ATDF text](output/garbage_mid.fixed.stdf.as.atdf.txt) · [report](output/garbage_mid.report.txt)

### trunc_in_PRR

**What is wrong:** The file ends in the middle of a record.

**What the tool does:** The cut record is kept as far as it goes. Everything the cut removed (closing PRR, WRR, PCR, MRR) is added.

Command: `stdf-tools input/trunc_in_PRR.stdf`  
Exit code: 1  
Result: `repaired - 8 records read, 0 repaired, 0 dropped, 4 synthesised; 5 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     120        PTR    -          STDF V4 p.6            REC_LEN 17 runs past the end of the file; 12 byte(s) are present -> truncated (the bytes that are present are kept)
error     -          PRR    -          STDF V4 p.40-42        head 1 site 2: the PIR is never closed by a PRR -> synthesised (PRR added with 'abnormal end' and 'no pass/fail' flags; HARD_BIN 0 is a placeholder, not a bin result)
error     -          WRR    -          STDF V4 p.35-37        head 1: the WIR is never closed by a WRR -> synthesised (WRR added; PART_CNT 2 counted from the PRRs, other counts missing, FINISH_T 0 (missing))
error     -          PCR    -          STDF V4 p.22           the file has no PCR (at least one is required) -> synthesised (summary PCR (head 255); PART_CNT 2 counted from the PRRs, the other counts marked missing)
error     -          MRR    -          STDF V4 p.21           the file has no MRR -> synthesised (FINISH_T 0 (the spec's missing time))
```

The repaired file compared with the valid file (both shown as ATDF text):

```diff
--- valid file
+++ repaired file
-PTR:1001|1|2|2.5|P||leak
-PRR:1|2||1|P|1|1|4|4|||10
-WRR:1|22:16:40 14-NOV-2023|2|W01||0|0|2
-PCR:1||2|0|0|2
-HBR:||1|2|P
-SBR:||1|2|P
-MRR:22:18:20 14-NOV-2023
-input/valid.stdf: clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
+PTR:1001|1|2|2.5|P
+PRR:1|2||0||0|||||Y
+WRR:1|0:00:00 1-JAN-1970|2
+PCR:||2
+MRR:0:00:00 1-JAN-1970
+output/trunc_in_PRR.fixed.stdf: clean - 12 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning
```

[repaired file](output/trunc_in_PRR.fixed.stdf) · [as ATDF text](output/trunc_in_PRR.fixed.stdf.as.atdf.txt) · [report](output/trunc_in_PRR.report.txt)

## ATDF files

### valid_atdf

**What is wrong:** A valid ATDF file.

**What the tool does:** Exit code 0, no issues.

Command: `stdf-tools input/valid.atdf`  
Exit code: 0  
Result: `clean - 17 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

[repaired file](output/valid_atdf.fixed.atdf) · [report](output/valid_atdf.report.txt)

### atdf_cut_short

**What is wrong:** An ATDF file that ends in the middle of a line.

**What the tool does:** The missing end of the file is added as for STDF.

Command: `stdf-tools input/atdf_cut_short.atdf`  
Exit code: 1  
Result: `repaired - 14 records read, 0 repaired, 0 dropped, 1 synthesised; 2 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     15         -      -          ATDF p.1-4             line has no record header (NAME:) -> dropped
error     -          MRR    -          STDF V4 p.21           the file has no MRR -> synthesised (FINISH_T 0 (the spec's missing time))
```

[repaired file](output/atdf_cut_short.fixed.atdf) · [report](output/atdf_cut_short.report.txt)

### atdf_no_MIR

**What is wrong:** An ATDF file with no MIR line.

**What the tool does:** A MIR is added; its required fields are empty.

Command: `stdf-tools input/atdf_no_MIR.atdf`  
Exit code: 1  
Result: `repaired - 16 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     -          MIR    -          STDF V4 p.14, p.18     the file has no MIR -> synthesised (required fields hold placeholders; they are not data from the lot)
```

[repaired file](output/atdf_no_MIR.fixed.atdf) · [report](output/atdf_no_MIR.report.txt)

### atdf_bad_time

**What is wrong:** A time written with a month that does not exist (1-FOO-2020).

**What the tool does:** An error; the time is treated as missing.

Command: `stdf-tools input/atdf_bad_time.atdf`  
Exit code: 1  
Result: `repaired - 17 records read, 1 repaired, 0 dropped, 0 synthesised; 1 error, 1 warning`

```
severity  position   record field      spec                   problem -> action
error     2          MIR    Setup Time ATDF p.2-6 to 2-9      "8:00:00 1-FOO-2020" is not hh:mm:ss DD-MMM-YYYY -> dropped (treated as missing (STDF time 0))
warning   2          MIR    SETUP_T    STDF V4 p.18-20        required field is missing -> defaulted (binary 0 is the spec's missing date/time (STDF V4 p.11))
```

[repaired file](output/atdf_bad_time.fixed.atdf) · [report](output/atdf_bad_time.report.txt)

### atdf_bad_number

**What is wrong:** A test result written as 'abc'.

**What the tool does:** An error; the result is treated as missing.

Command: `stdf-tools input/atdf_bad_number.atdf`  
Exit code: 1  
Result: `repaired - 17 records read, 1 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     6          PTR    Test Result ATDF p.2-34 to 2-37    "abc" is not a decimal or floating point number -> dropped (treated as missing)
```

[repaired file](output/atdf_bad_number.fixed.atdf) · [report](output/atdf_bad_number.report.txt)

### atdf_bad_pass_fail

**What is wrong:** A PRR pass/fail code of 'Q' (only P and F are legal).

**What the tool does:** An error; the part is written with no pass/fail indication.

Command: `stdf-tools input/atdf_bad_pass_fail.atdf`  
Exit code: 1  
Result: `repaired - 17 records read, 1 repaired, 0 dropped, 0 synthesised; 1 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
error     7          PRR    Pass/Fail Code ATDF p.2-30 to 2-31    "Q" is not P or F -> defaulted (no pass/fail indication (PART_FLG bit 4))
```

[repaired file](output/atdf_bad_pass_fail.fixed.atdf) · [report](output/atdf_bad_pass_fail.report.txt)

### atdf_crlf_and_continuation

**What is wrong:** Windows line ends, and one record continued on a second line that starts with a space.

**What the tool does:** Both are legal ATDF, so nothing is repaired (exit code 0). The output uses LF line ends and one line per record, and the report says so.

Command: `stdf-tools input/atdf_crlf_and_continuation.atdf`  
Exit code: 0  
Result: `clean - 17 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
info      -          -      -          ATDF p.1-4             the file ends its lines with CR LF or CR; this is legal -> rewritten (written with LF)
info      6          -      -          ATDF p.1-5             1 record(s) continue on the following line(s); this is legal -> rewritten (each is written on one line)
```

[repaired file](output/atdf_crlf_and_continuation.fixed.atdf) · [report](output/atdf_crlf_and_continuation.report.txt)

### atdf_other_separator

**What is wrong:** The file uses '^' instead of '|' (the sixth character of the file sets the separator).

**What the tool does:** Legal ATDF, so nothing is repaired (exit code 0). The output uses '|', and the report says so.

Command: `stdf-tools input/atdf_other_separator.atdf`  
Exit code: 0  
Result: `clean - 17 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

```
severity  position   record field      spec                   problem -> action
info      1          FAR    -          ATDF p.1-4             the file uses '^' as field separator; this is legal -> rewritten (written with '|')
```

[repaired file](output/atdf_other_separator.fixed.atdf) · [report](output/atdf_other_separator.report.txt)

## Several files in one

### two_files_in_one

**What is wrong:** Three STDF files joined end to end in one file. The second has lost its MRR.

**What the tool does:** The input is split into three files, each repaired on its own: the second gets its MRR. The pieces are written as NAME_001, NAME_002, NAME_003.

Command: `stdf-tools input/two_files_in_one.stdf`  
Exit code: 1  
Result: `repaired - 41 records read, 0 repaired, 0 dropped, 1 synthesised; 1 error, 0 warning; split into 3 files`

```
severity  position   record field      spec                   problem -> action
info      259        FAR    -          STDF V4 p.14           file 2 starts here; the input holds several files joined end to end -> noted (written as a separate file)
info      510        FAR    -          STDF V4 p.14           file 3 starts here; the input holds several files joined end to end -> noted (written as a separate file)
error     -          MRR    -          STDF V4 p.21           the file has no MRR -> synthesised (FINISH_T 0 (the spec's missing time))
```

[file 1 repaired file](output/two_files_in_one.fixed_001.stdf) · [file 1 as ATDF text](output/two_files_in_one.fixed_001.stdf.as.atdf.txt) · [file 2 repaired file](output/two_files_in_one.fixed_002.stdf) · [file 2 as ATDF text](output/two_files_in_one.fixed_002.stdf.as.atdf.txt) · [file 3 repaired file](output/two_files_in_one.fixed_003.stdf) · [file 3 as ATDF text](output/two_files_in_one.fixed_003.stdf.as.atdf.txt) · [report](output/two_files_in_one.report.txt)

### two_files_in_one_atdf

**What is wrong:** Two ATDF files (lots LOT1 and LOT2) joined end to end.

**What the tool does:** The input is split into two files.

Command: `stdf-tools input/two_files_in_one.atdf`  
Exit code: 0  
Result: `clean - 34 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning; split into 2 files`

```
severity  position   record field      spec                   problem -> action
info      18         FAR    -          STDF V4 p.14           file 2 starts here; the input holds several files joined end to end -> noted (written as a separate file)
```

[file 1 repaired file](output/two_files_in_one_atdf.fixed_001.atdf) · [file 2 repaired file](output/two_files_in_one_atdf.fixed_002.atdf) · [report](output/two_files_in_one_atdf.report.txt)

## Converting between the formats

### convert_stdf_to_atdf

**What is wrong:** A valid STDF file converted to ATDF.

**What the tool does:** No issues; the output is the ATDF text of the same data.

Command: `stdf-tools input/valid.stdf --to atdf`  
Exit code: 0  
Result: `clean - 14 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

[repaired file](output/convert_stdf_to_atdf.fixed.atdf) · [report](output/convert_stdf_to_atdf.report.txt)

### convert_atdf_to_stdf

**What is wrong:** A valid ATDF file converted to STDF.

**What the tool does:** No issues; the output is a binary STDF file.

Command: `stdf-tools input/valid.atdf --to stdf`  
Exit code: 0  
Result: `clean - 17 records read, 0 repaired, 0 dropped, 0 synthesised; 0 error, 0 warning`

[repaired file](output/convert_atdf_to_stdf.fixed.stdf) · [as ATDF text](output/convert_atdf_to_stdf.fixed.stdf.as.atdf.txt) · [report](output/convert_atdf_to_stdf.report.txt)
