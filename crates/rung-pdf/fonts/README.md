# The fonts inside a PDF

Four font files are compiled into Rung and carried, cut down to the glyphs
a document uses, inside every PDF it writes.

| File | From | Version |
|---|---|---|
| `Roboto-Regular.ttf`, `Roboto-Bold.ttf` | Roboto, Google Inc. | 2.138 |
| `RobotoMono-Regular.ttf`, `RobotoMono-Bold.ttf` | Roboto Mono, Google Inc. | 2.002 |

All four are licensed under the Apache License, Version 2.0 (`LICENSE` in
this folder), the licence Rung itself is under.

**These files are changed from the originals.** Each was cut down with
fontTools 4.69.1 to the characters listed below, without hinting and
without layout tables, which takes the four from 840 kB to 157 kB:

```
pyftsubset <font> --unicodes="<the list>" --no-hinting --layout-features="" \
  --notdef-outline --name-IDs="0,1,2,3,4,5,6,13,14" \
  --drop-tables+=GDEF,GPOS,GSUB,DSIG,gasp,kern,hdmx,LTSH,VDMX
```

The characters: Basic Latin, Latin-1 and Latin Extended-A (U+0020-007E,
U+00A0-017F), Greek (U+0370-03FF), Cyrillic (U+0400-045F, U+0490, U+0491),
general punctuation (U+2010-2027, U+2030-203A, U+2044), superscript and
subscript digits, and U+0192, U+0218-021B, U+02C6, U+02C7, U+02D8-02DD,
U+20AC, U+2116, U+2122, U+2126, U+2202, U+2206, U+220F, U+2211, U+2212,
U+221A, U+221E, U+222B, U+2248, U+2260, U+2264, U+2265, U+25CA, U+FFFD.

A character outside these is printed as the font's empty box. Chinese,
Japanese, Korean, Arabic, Hebrew and the Indic scripts are among them, and
so are arrows and box-drawing characters, which Roboto does not have. A
document with such text says so under its title, and carries the text
beside the boxes for search and copy.

A font for Chinese, Japanese and Korean is not carried: the smallest
published ones are several megabytes each (Noto Sans SC 8.3 MB, JP 4.5 MB,
KR 4.6 MB), and every build of Rung, the one for a browser included, would
grow by that.
