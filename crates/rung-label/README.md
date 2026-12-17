# rung-label

The deterministic part in front of a tag-role model: what the model reads
about one tag, and the token ids of that text. No model runs here.

## A card

A card is a short plain text about one tag, built from Rung's neutral model:
its name, scope and type, the members of its type, its description, how
often logic reads and writes it and with which instructions, and up to six
places where it is used, each with the rung or the source lines around it.

The first card of `tests/fixtures/handwritten/rockwell_minimal.L5X`:

```
id: 0d8ca2760243/controller/Start_PB
tag: Start_PB
scope: controller
controller: Motor_Demo (1756-L83E)
type: BOOL
description: Start pushbutton, momentary
uses in logic: 1, in 1 rungs or lines
read: XIC 1
never written in logic
shown: 1 of 1 places
[reads] MainProgram / Motor_Control rung 0
    comment: Start/stop seal-in. The guard must be closed, or the bypass key turned, and no fault latched.
    [XIC(Start_PB),XIC(Motor1_Run_Cmd)] XIC(Stop_PB_OK) [XIC(Guard_Closed),XIC(Guard_Bypass_Key)] XIO(Motor1_Faulted) OTE(Motor1_Run_Cmd)
```

```rust
let cards = rung_label::Cards::new(&project, &file_sha256_hex);
for (tag, card) in cards.all() { /* ... */ }
```

`Cards::new` indexes the project once; `rung_label::card` is the same thing
for a single tag. The project id is the SHA-256 of the file in hex; its
first twelve characters go into the `id:` line and nowhere else.

## The text is frozen

A model is trained on this text. A different label, ordering, limit or cut
is a different input. `CARD_VERSION` names the text, and is 3; a model is
trained on one version and is only given that version: given another it
labels nothing, and the views say which two versions met. Any change that
alters a single card or state raises the version, and the expected cards
are regenerated in the same commit.

The text follows the code that prepares a model's training records (the
pipeline, below), which is Python and not in this repository. Where a comment starts "As the
pipeline", the crate keeps something that code does because the text
depends on it.

What a card of version 3 says:

- **Uses.** Where a tag is read and written is the answer of `rung-xref`,
  in every format: rung or line, access, the part after the tag's name. The
  lines that count uses (`read:`, `written:`, `members:`) name each
  instruction as the rung lines below them do, by its canonical mnemonic,
  cleaned. An argument of an Add-On Instruction is read or written as the
  parameter's direction says, and a use in structured text is counted as
  `text` whatever the call around it (`read: text 1`).
- **The scope line** outside Logix says what declares the tag, in the
  cross-reference's words: `scope: function block Valve`, `scope: data
  block Recipe`, `scope: global variable list GVL`. A Logix card says
  `scope: controller` or `scope: program Main`.
- **A parameter of a block** gets a line that counts the calls connecting
  something to it, and up to three of them (`connected at calls: 4`, then
  `Valve_1: Open := Start_PB`). For a block's input that is the only place
  that says what feeds it.

## State and tokens

`state(card)` is the model's input: the card without its `id:` and
`controller:` lines. `fit(state, count, limit)` cuts a state to a token
budget as the training records were cut: whole places from the end, then
lines, then characters. The count is a closure, because the budget belongs
to the model that reads the state.

`Tokenizer` is the small model's WordPiece tokenizer: a vocabulary of 8,000
tokens read from JSON, `encode` for the ids of a text, `pack` for the model
input (`[CLS] [Q_ROLE] [Q_PROT]`, then the ids, cut at the length given:
`MAX_LEN` = 768 is the length the crate offers as a default, and the shipped
model reads 512).

The model's vocabulary is not in this repository. It comes with the weights
(`crates/rung-roles` reads it from the weights file). The tests use a small
hand-written vocabulary, `tests/data/synthetic_vocab.json`.

## Tests

| Test | Compares |
|---|---|
| `tests/card_parity.rs` | Every card of every fixture a reader opens with the committed cards in `tests/fixtures/label_cards/` and `tests/data/projects/*.cards` |
| `tests/state_parity.rs` | `state` and `fit` with `tests/data/fit_expected.jsonl` |
| `tests/tokenizer_parity.rs` | Token ids with `tests/data/synthetic_encodings.jsonl`; and, ignored unless asked for, with a real vocabulary |
| `tests/hostile.rs` | Nothing: only that no project and no text causes a panic |

The expected cards are this crate's own output. After a change that is
meant to alter the text (and a new `CARD_VERSION`):

```
RUNG_LABEL_WRITE_EXPECTED=1 cargo test -p rung-label --test card_parity
git diff -- tests/fixtures/label_cards crates/rung-label/tests/data/projects
```

and the diff is read card by card before it is committed. A change that was
not meant to alter the text and does is a fault.

`tests/data/projects/stress.json` is a made-up project that reaches the
parts of a card the other fixtures do not.

`state`, `fit` and the tokenizer are held to the training code, character
for character: `tests/data/fit_expected.jsonl` holds the states its `fit`
cuts from the cards kept in `tests/data/fit_cards.txt`, and
`tests/data/synthetic_encodings.jsonl` the ids its tokenizer gives.

The ignored test in `tests/tokenizer_parity.rs` does the same with a model's
vocabulary and the encodings made with it, which the variables
`RUNG_LABEL_VOCAB` and `RUNG_LABEL_ENCODINGS` name; neither file is in this
repository.

## Where the tokenizer and the pipeline's differ

Three places, none reached by a fixture. Each needs input that the readers
do not produce from real files.

- **Letters outside the common alphabets.** The pipeline asks Python
  whether a character is a letter or a digit; this crate asks Rust. The two
  disagree on some combining marks, circled letters and letter numbers
  (U+0345, U+093E, U+24B6, U+2167 among them), so a word holding one can be
  split differently.
- **Digits outside ASCII in an array index.** The pipeline kept `[٣]` as
  written; this crate shows `[..]`.
- **A budget nothing fits.** The pipeline's `fit` does not return when the
  count never comes under the limit. This one stops at the empty text.

## One index

This crate has no index of its own: `src/index.rs` asks
`rung-xref` and only finds, for each use, the rung or line a card shows. A
change to what `rung-xref` counts as a use of a tag is therefore a change
to the card text: the expected cards will differ, and it needs a new
`CARD_VERSION` and a model trained on it.
