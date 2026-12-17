# Comparing two files

What `rung diff`, the compare view of the desktop app and the browser build
say about two files before any change is listed.

## Is it the same program

The comparison gives one of five answers, with its reasons in a few words.

| Answer | Sentence | What is shown |
| --- | --- | --- |
| Same | `Two versions of one program: ...` | The changes. |
| Related | `Related programs, not two versions of one: ...` | The changes. Tags renamed by one change of word are one change. |
| Different | `Two different programs: ...` | The sentence. The changes are listed when asked for (`Compare anyway`, `--anyway`). |
| Two kinds of controller | `These files are for two kinds of controller (Rockwell and Siemens). They are not compared.` | The sentence. Nothing is compared. |
| Too little | `Too little in these files to say whether they are one program: ...` | The changes. |

`--json` carries the answer as `diff.verdict` (`kind`, `line`, `evidence`,
`measured`) and the order as `diff.order`. `kind` is `same`, `related`,
`unrelated`, `other_vendor` or `too_little`.

The answer comes from how much of the logic (rungs and text lines) and how
many of the declared names the two files have in common, whether the rungs
are the same once renamed tags are read under their new names, the name the
file gives its controller or project, and a mark of origin where the format
carries one (the creation stamp of a Rockwell project, the `ProjectGuid` of
a TwinCAT project). An equal name alone decides nothing, because every new
project has one (`Untitled1`, `PLC_1`).

## Compare anyway

When the answer is "two different programs" only the sentence is shown.
`Compare anyway` in the app, and `--anyway` on the command line, list the
changes all the same. Files for two kinds of controller are never compared.

## Which is older

The order comes from the files' own stamps, never from the order in which
they were given, their names, or when the file system last wrote them. The
first kind of stamp both files carry and differ in decides. The sentence is
one of:

- `The older file was modified 2026-11-30 15:19, the newer modified 2026-12-01 09:42.`
- `Both files were modified 2026-11-30 15:19.`
- `The files do not say which is the older.` The files stay as given.
- `The file shown as older is the newer: ...` after `Swap old and new`, or
  when the command line was given the newer file first.

| Format | Dates for older and newer |
| --- | --- |
| Rockwell L5X | `LastModifiedDate`, then `ExportDate` |
| Rockwell ACD | last save in the save history |
| PLCopen XML | `modificationDateTime` of the content header |
| CODESYS project | newest object change stamp |
| TwinCAT 3 | none |
| Siemens SimaticML export | the export date |
| Siemens TIA Portal project | modification time of the project data |

These are the dates the app shows beside each file. Two dates are compared
as moments when both state their zone, and as the clock times written
otherwise: most carry no zone, so two files saved in different zones within
hours of each other can be put in the wrong order.

When the two files were saved by different versions of the same software a
second sentence says so.

## How changes read

| Edit | Reads as |
| --- | --- |
| Rung inserted at the top or in the middle | One added rung; the rungs below are unchanged. |
| Rung moved | One moved rung. |
| Rung numbers changed only | No change. |
| Routine or program renamed | One rename. |
| Routine moved to another program | One move. |
| Tag renamed everywhere | One rename, with the rungs and lines that use it. |
| Three or more tags renamed by one change of word | One change: `40 tags were renamed the same way: CV12 became CV13.` |
| Comment or description edited | Documentation; the logic is the same. |
| Text reformatted, or comments in text edited | One documentation change per routine. Never a logic change. |
| Tags or declarations reordered | No change, except where order has meaning (parameters). |
| Preset or other data value changed | A declaration change on the tag, not a logic change. |
| Routine or rung now protected, or not read in one file | `Routine X is now protected; its content cannot be compared.` Never removed. |

Two files in different formats (an ACD and its L5X, a project and its
export) are compared on what both readers read.
