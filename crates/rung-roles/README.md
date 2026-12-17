# rung-roles

Runs the tag-role model: a small trained model that reads the card
`rung-label` writes about a tag and says whether the tag protects or stops
equipment, and as what kind. It runs on the processor, in the calling
program, from one weights file and the settings file beside it. No network,
no other program, no Python.

```rust
let model = rung_roles::RoleModel::read(std::path::Path::new("tag-roles.safetensors"))?;
for tag in model.label(&project, 0, &|_done, _of| true) {
    if tag.shown {
        println!("{} {}", tag.tag.name, tag.kind.label());
    }
}
```

## What comes out

The model answers one question about a tag: would an engineer who asks what
protects or stops this equipment want this tag pointed out? For each tag
that logic uses, `label` gives a `TagRole`:

| Field | What |
|---|---|
| `protective` | The model's probability that the tag is protective, 0 to 1 |
| `shown` | True when `protective` is at or above the cut in the model's settings |
| `kind` | The likeliest of three kinds, were the tag protective |

The kinds (`Kind`), with the words a view shows for each:

| Kind | Shown as | What it is |
|---|---|---|
| `Trip` | Trip | Stops equipment and keeps it stopped until someone resets it |
| `Condition` | Interlock | A condition that must hold for equipment to start or keep running, or a protective device's signal: a permissive or an interlock |
| `Bypass` | Bypass | Defeats one of the two above |

How the three fields come from the model: it gives five numbers, one for
each of `permissive`, `interlock`, `trip`, `bypass` and `other` (`CLASSES`),
and a softmax turns them into probabilities. `protective` is one less the
probability of `other`. The kind is the largest of trip, bypass, and
permissive and interlock added together: those two are shown as one kind,
Interlock.

**What comes out is a guess.** It is made from how a tag is named and used.
It is not in the vendor's file and nothing checks it. The app and
`rung roles` keep two rules:

- A view shows a tag only when `shown` is true, marks it as pointed out by
  a model, and calls it by `Kind::label`. Any other tag gets nothing.
- A view does not give the model's probability as how often it is right.

**The model reads the tags logic uses, and a view says how many that is.**
A tag is put to the model when its card shows a use in logic. The uses are
the cross-reference's (`rung-label` asks `rung-xref`), so a tag the
cross-reference finds a use for is read, in every format: a Siemens
`"Name"`, a member of a data block, a name behind a variable list, an
instance of a block. A tag no logic uses, or one used only in a language no
reader follows yet, has a card without uses and is not read. `reading()`
gives the tags that are put to the model together with the count of tags
that have a card, and the app and `rung roles` show the two side by side
(`7 of 100 tags read`), so that a file of which little was read is not
taken for a file with nothing protective in it.

## The model

A pre-norm transformer encoder, read from the file's shapes: the shipped
one is 256 wide with 4 layers and 4 heads, reads up to 512 tokens, knows
8000 tokens and has 5.4 million numbers. The input is
`[CLS] [Q_ROLE] [Q_PROT]` and then the card's tokens; the five classes are
read at `[Q_ROLE]`. A second answer, one yes-or-no number, is read at
`[Q_PROT]`; nothing is shown from it.
`src/model.rs` is the whole forward pass. `src/math.rs` holds the
arithmetic; the matrix product is `matrixmultiply`.

## Speed

Cards are spread over threads: every processor but one. `label_each` hands
each answer over as soon as it is there, so a caller can show what is found
while the rest are worked on; the app does. A card costs by its
length, and a tag that much logic uses has a card at the 512-token limit.

Nearly all the time is the matrix products; the rest is softmax and GELU,
which are written so that they compile to SIMD (`exp`, `top` and `sum` in
`src/math.rs`). A build for size (`opt-level = "s"`) runs this crate's loops
about half as long again as a build for speed; the app's manifest builds
this crate and `matrixmultiply` for speed for that reason. Each thread works
in memory it keeps from one tag to the next (`Scratch`).

`cargo run --release -p rung-roles --example timing -- <weights> <project> [threads]`
times a project.

## The weights file

One file, `tag-roles.safetensors`, in the safetensors layout: 8 bytes of
header length, a JSON header, then the numbers, little-endian, as 32-bit or
16-bit floats. The header's `__metadata__` carries everything else:

| Key | What |
|---|---|
| `format` | `rung-roles 1` |
| `name` | The model's name; shown by `rung roles` |
| `card_version` | The version of the card text the model was trained on |
| `heads` | Attention heads |
| `roles` | The class names, in the model's order (a JSON list, as text). They must be the five of `CLASSES`, in that order; a file with other classes is refused |
| `tokens` | The tokenizer's vocabulary, in id order (a JSON list, as text) |

Every size comes from the tensor shapes and is checked against the others.

## The settings file

`tag-roles.json`, beside the weights file (`settings::beside`). It holds
what belongs to one set of weights and not to this code. It is written
where the weights are made, and `app/weights/trim.py` cuts it down to the
keys below before it ships. Four things are read from it
(`src/settings.rs`); anything else in it is left alone:

| Key | What |
|---|---|
| `name` | The model's name; it must be the name the weights file gives itself |
| `outputs.classes` | The class names again; they must be the five of `CLASSES` |
| `display_cut` | The cut: a tag is shown when `protective` is at least this |
| `strict_cut` | A stricter cut. Read and kept (`Settings::show_from_strict`); nothing uses it yet |

The shipped file also carries `sha256`, the checksum of the weights, which
is checked when the files are fetched and not when they are loaded, and
`protective`, the rule above in words.

Weights without a settings file that reads do not load: there is no cut
built into the code to fall back on.

**Both files are untrusted input.** `src/weights.rs` checks what the
header says of every tensor when the file is opened, whether the model asks
for the tensor or not: its number type, its shape, that its bytes are as
many as the shape needs and lie inside the file, and that no two tensors
share a byte, so that what is read out is never more than the file holds.
It bounds the file (512 MB, refused by its length before it is read), the
header (8 MB) and the count of numbers, refuses numbers that are not
finite, and returns an error for anything else it does not expect. The
settings file is bounded (256 KB) and a cut outside 0 to 1 is an error.
`tests/hostile.rs` cuts a good weights file at some four hundred lengths
spread over it, flips header bytes, and gives headers that lie about sizes
or point two tensors at the same bytes: no case may panic or read out of
bounds.

**Arithmetic that fails gives no answer.** Weights that are finite can
still be large enough for a sum to overflow. What is not a number stays so
through `exp` and softmax (it is never turned into a 0), the model gives no
answer when its output is not made of numbers, and such a tag gets nothing:
"protective" is one less the share of `other`, so a failed sum must never
read as "no `other`". `tests/hostile.rs` fills each tensor of the sample
model with the largest number there is.

**Card versions.** A model answers best on the card text it was trained on.
`RoleModel::fits_cards()` says whether the file's `card_version` is the one
this build writes (`rung_label::CARD_VERSION`, now 3). When it is not, the
model labels nothing: `rung roles` ends with an error that names the two
versions, and the app names them in its Protection view.

Neither file is in the repository. `app/weights/` says which weights a
build ships and fetches both; see the app's README.

## Parity with the training code

The forward pass here must give what the training code's model gives.
`examples/answers.rs` prints, for each card, the token ids and the numbers
the model gave, to set beside what the training code's PyTorch model gives
for the same cards. The training code is not in this repository.

```
cargo run --release -p rung-roles --example answers -- tag-roles.safetensors tests/fixtures/handwritten/rockwell_minimal.L5X > rust.jsonl
```

The shipped file stores its numbers in 16 bits, which halves the file.

## Tests

`cargo test -p rung-roles` runs on a made-up model (`src/sample.rs`, behind
the `sample` feature): a few dozen numbers set by hand so that a tag named
after a protective class is pointed out as its kind, with a settings file
to go with it. It is there so that tests here, in the command line and in
the app need no trained weights. It is never compiled into a release.
