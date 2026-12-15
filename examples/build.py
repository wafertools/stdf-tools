#!/usr/bin/env python3
"""Rebuilds everything in this folder: the input files, the repaired files, the reports and README.md.

    python3 examples/build.py

It builds the tool, writes the input files with make_inputs.py, runs the tool on each one and writes the results.
Run it again after a change to see what changed (`git diff examples`). The audit trail record is left out so the
output is the same every time.
"""
import difflib
import glob
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
os.chdir(HERE)

# (name, input file, extra options, what is wrong, what to look for)
CASES = [
    ("valid", "valid.stdf", [], "A valid file. Nothing is changed.", "Exit code 0, no issues; the output is the same bytes as the input."),
    # Missing records
    ("drop_FAR", "drop_FAR.stdf", [], "The FAR (file attributes record) is missing.", "The byte order is worked out from how the record headers line up, then a FAR is added."),
    ("drop_MIR", "drop_MIR.stdf", [], "The MIR (master information record) is missing.", "A MIR is added. Its required fields hold placeholders: they are not data from the lot."),
    ("drop_WIR", "drop_WIR.stdf", [], "The WIR (wafer information record) is missing but the wafer has a WRR.", "A WIR is added before the first record of the wafer, START_T 0 (missing)."),
    ("drop_PIR1", "drop_PIR1.stdf", [], "The PIR that starts the first part is missing.", "A PIR is added in front of the part's first test record, not just before its PRR."),
    ("drop_PRR1", "drop_PRR1.stdf", [], "The PRR that ends the first part is missing.", "A PRR is added with the 'abnormal end' and 'no pass/fail' flags. Its HARD_BIN 0 is a placeholder, not a bin result."),
    ("drop_PRR1__drop_unclosed", "drop_PRR1.stdf", ["--drop-unclosed-parts"], "The same file as drop_PRR1, repaired with --drop-unclosed-parts.", "The part is removed instead, so no placeholder bin is written. The WRR and PCR part counts are lowered by one to match."),
    ("drop_PTR1", "drop_PTR1.stdf", [], "A test result (PTR) is missing.", "Nothing: a test record is optional, so the file is valid and is left alone."),
    ("drop_WRR", "drop_WRR.stdf", [], "The WRR that ends the wafer is missing.", "A WRR is added; PART_CNT is counted from the PRRs and the other counts are marked missing."),
    ("drop_PCR", "drop_PCR.stdf", [], "The file has no PCR (part count record).", "A summary PCR is added (head 255, site 255) with PART_CNT counted from the PRRs."),
    ("drop_MRR", "drop_MRR.stdf", [], "The MRR (master results record) is missing.", "An MRR is added at the end with FINISH_T 0 (missing)."),
    # Invalid values
    ("bad_MODE_COD", "bad_MODE_COD.stdf", [], "MIR MODE_COD is 'X', which the spec does not define.", "A warning. The value is kept: the tool does not guess what it should be."),
    ("bad_FAR_cpu", "bad_FAR_cpu.stdf", [], "FAR CPU_TYPE is 9, a reserved value.", "A warning; the byte order is taken from the record header instead."),
    ("bad_FAR_ver", "bad_FAR_ver.stdf", [], "FAR STDF_VER is 3.", "An error: this tool reads STDF version 4 only. The file is otherwise processed."),
    ("short_MIR", "short_MIR.stdf", [], "The MIR is cut short: its required text fields are missing.", "Each missing required field is reported and filled with a placeholder."),
    ("short_WIR", "short_WIR.stdf", [], "The WIR has only its HEAD_NUM.", "START_T is set to the spec's missing time (binary 0); the optional SITE_GRP before it gets its missing value."),
    ("short_PIR", "short_PIR.stdf", [], "The PIR has no SITE_NUM.", "SITE_NUM gets the value 1, which the spec gives for a tester without parallel testing."),
    ("bad_bin", "bad_bin.stdf", [], "A PRR has HARD_BIN 40000, above the legal 32767.", "An error. The value is kept and reported: it is not replaced by a guess."),
    ("nan_result", "nan_result.stdf", [], "A PTR result is not a number (NaN).", "The result is set to 0 and the record's 'result invalid' flag is set."),
    # Framing damage
    ("two_MIR", "two_MIR.stdf", [], "The file has two MIRs.", "Only the first is kept."),
    ("garbage_mid", "garbage_mid.stdf", [], "Seven bytes of junk sit between two records.", "The junk is dropped and the reader carries on at the next record."),
    ("trunc_in_PRR", "trunc_in_PRR.stdf", [], "The file ends in the middle of a record.", "The cut record is kept as far as it goes. Everything the cut removed (closing PRR, WRR, PCR, MRR) is added."),
    # ATDF
    ("valid_atdf", "valid.atdf", [], "A valid ATDF file.", "Exit code 0, no issues."),
    ("atdf_cut_short", "atdf_cut_short.atdf", [], "An ATDF file that ends in the middle of a line.", "The missing end of the file is added as for STDF."),
    ("atdf_no_MIR", "atdf_no_MIR.atdf", [], "An ATDF file with no MIR line.", "A MIR is added; its required fields are empty."),
    ("atdf_bad_time", "atdf_bad_time.atdf", [], "A time written with a month that does not exist (1-FOO-2020).", "An error; the time is treated as missing."),
    ("atdf_bad_number", "atdf_bad_number.atdf", [], "A test result written as 'abc'.", "An error; the result is treated as missing."),
    ("atdf_bad_pass_fail", "atdf_bad_pass_fail.atdf", [], "A PRR pass/fail code of 'Q' (only P and F are legal).", "An error; the part is written with no pass/fail indication."),
    ("atdf_crlf_and_continuation", "atdf_crlf_and_continuation.atdf", [], "Windows line ends, and one record continued on a second line that starts with a space.", "Both are legal ATDF, so nothing is repaired (exit code 0). The output uses LF line ends and one line per record, and the report says so."),
    ("atdf_other_separator", "atdf_other_separator.atdf", [], "The file uses '^' instead of '|' (the sixth character of the file sets the separator).", "Legal ATDF, so nothing is repaired (exit code 0). The output uses '|', and the report says so."),
    # Several files in one
    ("two_files_in_one", "two_files_in_one.stdf", [], "Three STDF files joined end to end in one file. The second has lost its MRR.", "The input is split into three files, each repaired on its own: the second gets its MRR. The pieces are written as NAME_001, NAME_002, NAME_003."),
    ("two_files_in_one_atdf", "two_files_in_one.atdf", [], "Two ATDF files (lots LOT1 and LOT2) joined end to end.", "The input is split into two files."),
    # Conversion
    ("convert_stdf_to_atdf", "valid.stdf", ["--to", "atdf"], "A valid STDF file converted to ATDF.", "No issues; the output is the ATDF text of the same data."),
    ("convert_atdf_to_stdf", "valid.atdf", ["--to", "stdf"], "A valid ATDF file converted to STDF.", "No issues; the output is a binary STDF file."),
]

GROUPS = {
    "valid": "Valid files",
    "drop_FAR": "Missing records",
    "bad_MODE_COD": "Invalid or short values",
    "two_MIR": "Damaged file structure",
    "valid_atdf": "ATDF files",
    "two_files_in_one": "Several files in one",
    "convert_stdf_to_atdf": "Converting between the formats",
}


def run(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def main():
    b = run(["cargo", "build", "--release", "-q"], cwd=ROOT)
    if b.returncode:
        sys.exit(b.stderr)
    target = run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=ROOT)
    import json
    exe = os.path.join(json.loads(target.stdout)["target_directory"], "release", "stdf-repair")

    import shutil
    shutil.rmtree("output", ignore_errors=True)
    shutil.rmtree("input", ignore_errors=True)
    run([sys.executable, os.path.join(HERE, "make_inputs.py"), "input"], check=True)
    os.makedirs("output", exist_ok=True)

    def to_atdf(path):
        r = run([exe, path, "--to", "atdf", "-o", "/dev/stdout", "-q", "--no-atr"])
        return r.stdout.splitlines()

    valid_view = to_atdf("input/valid.stdf")
    out = []
    for name, inp, opts, wrong, expect in CASES:
        is_atdf = inp.endswith(".atdf")
        to_atdf_out = "--to" in opts and opts[opts.index("--to") + 1] == "atdf"
        ext = "atdf" if (is_atdf and "--to" not in opts) or to_atdf_out else "stdf"
        fixed = f"output/{name}.fixed.{ext}"
        report = f"output/{name}.report.txt"
        r = run([exe, f"input/{inp}", "-o", fixed, "--report", report, "--no-atr", "-q", *opts])
        summary = r.stdout.strip()
        code = r.returncode
        text = open(report).read()
        table = text[text.index("severity"):].rstrip().splitlines() if "severity" in text else []
        out.append((name, inp, opts, wrong, expect, code, summary, table, fixed, ext))
        # A readable copy of each repaired STDF file.
        if ext == "stdf":
            for piece in sorted(glob.glob(f"output/{name}.fixed*.stdf")):
                view = to_atdf(piece)
                open(piece[:-len(".stdf")] + ".stdf.as.atdf.txt", "w").write("\n".join(view) + "\n")

    # README
    L = []
    L.append("# Examples\n")
    L.append("Each example is a small file with one thing wrong, the repaired file, and the report the tool wrote.\n")
    L.append("Everything here is produced by `python3 examples/build.py`. Run it again after a change and use `git diff examples` to see what changed in the tool's output.\n")
    L.append("## Folders\n")
    L.append("| Folder | Contents |\n| --- | --- |")
    L.append("| `input/` | The files with something wrong (and the valid files they were made from). They are written by `make_inputs.py` from the specifications, byte by byte. They are made-up data. |")
    L.append("| `output/NAME.fixed.stdf` or `.fixed.atdf` | The repaired file. |")
    L.append("| `output/NAME.report.txt` | The text report for that example. |")
    L.append("| `output/NAME.fixed.stdf.as.atdf.txt` | The repaired STDF file shown as ATDF text, so you can read it. |\n")
    L.append("The audit trail record that the tool normally adds to a changed file (`--no-atr` leaves it out) is left out here, so the outputs are the same every time.\n")
    L.append("## How to run one\n")
    L.append("```bash\ncd ~/projects/wafertools/stdf-repair && cargo build --release && ~/.cache/cargo-target/release/stdf-repair examples/input/drop_MIR.stdf -o /tmp/fixed.stdf\n```\n")
    L.append("The exit code is 0 for a clean file, 1 for a repaired file and 2 when nothing could be recovered.\n")
    L.append("## Reading a report\n")
    L.append("Each line of the table is one defect: where it is (byte offset in an STDF file, line number in an ATDF file), the record and field, the section of the specification that defines the rule, what was wrong, and what the tool did.\n")
    L.append("| Action | Meaning |\n| --- | --- |")
    L.append("| `left as it is` | A defect that was reported. The value is not changed, because the spec does not say what it should be. |")
    L.append("| `rewritten` | The input is legal but is written in the standard form (for example line ends or the field separator). No value changes. |")
    L.append("| `noted` | Something worth knowing, not a defect. Nothing is changed. |")
    L.append("| `defaulted` | The spec has an encoding for \"missing\" and it was written. |")
    L.append("| `placeholder` | The spec has no encoding for \"missing\" and a stand-in value was written. It is **not a measurement**. |")
    L.append("| `synthesised` | A record the spec requires was added. |")
    L.append("| `corrected` | A value was changed to what the rest of the file shows. |")
    L.append("| `truncated`, `dropped` | Bytes or records that could not be used were cut or removed. |\n")
    group = None
    for name, inp, opts, wrong, expect, code, summary, table, fixed, ext in out:
        if name in GROUPS:
            group = GROUPS[name]
            L.append(f"## {group}\n")
        L.append(f"### {name}\n")
        cmd = f"stdf-repair input/{inp}" + (" " + " ".join(opts) if opts else "")
        L.append(f"**What is wrong:** {wrong}\n")
        L.append(f"**What the tool does:** {expect}\n")
        L.append(f"Command: `{cmd}`  \nExit code: {code}  \nResult: `{summary.split(': ', 1)[-1]}`\n")
        if len(table) > 1:
            L.append("```")
            L.extend(l[:240] for l in table)
            L.append("```\n")
        view = f"output/{name}.fixed.stdf.as.atdf.txt"
        if ext == "stdf" and os.path.exists(view) and name != "valid" and not opts and inp.endswith(".stdf"):
            new = open(view).read().splitlines()
            diff = [l for l in difflib.unified_diff(valid_view, new, "valid file", "repaired file", lineterm="", n=0) if not l.startswith("@@")]
            if diff:
                L.append("The repaired file compared with the valid file (both shown as ATDF text):\n")
                L.append("```diff")
                L.extend(diff)
                L.append("```\n")
        pieces = sorted(glob.glob(f"output/{name}.fixed*.{ext}")) or [fixed]
        links = []
        for k, piece in enumerate(pieces, 1):
            tag = f"file {k} " if len(pieces) > 1 else ""
            links.append(f"[{tag}repaired file]({piece})")
            if ext == "stdf":
                links.append(f"[{tag}as ATDF text]({piece[:-len('.stdf')]}.stdf.as.atdf.txt)")
        links.append(f"[report](output/{name}.report.txt)")
        L.append(" · ".join(links) + "\n")
    open("README.md", "w").write("\n".join(L))
    print(f"{len(out)} examples written")


if __name__ == "__main__":
    main()
