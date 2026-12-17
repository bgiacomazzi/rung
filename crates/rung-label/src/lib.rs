//! What a tag-role model reads: the card of a tag, the state made from it,
//! and the token ids of that state.
//!
//! ```no_run
//! use rung_label::{state, Cards, Tokenizer, MAX_LEN};
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let project = rung_model::Project::default();
//! let tokenizer = Tokenizer::from_reader(std::fs::File::open("vocab.json")?)?;
//! for (tag, card) in Cards::new(&project, "file sha-256 in hex").all() {
//!     let ids = tokenizer.pack(&state(&card), MAX_LEN);
//!     println!("{} {}", tag.name, ids.len());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! [`fit`] cuts a state to a token budget the way the training records were
//! cut. It takes the token count as a closure, because the budget belongs
//! to whichever model reads the state, not to this crate's tokenizer.
//!
//! Nothing here runs a model. This crate is the deterministic part in front
//! of one: the same project always gives the same cards, states and ids, on
//! every machine. Labels that come out of a model go into
//! [`rung_model::Labels`], beside a project and never inside it.
//!
//! The text of a card is frozen: models are trained on it, so a change to a
//! label, to an ordering or to a cut is a change to their input. The
//! committed fixtures under `tests/fixtures` hold the cards of the projects
//! in this repository, and the tests compare character for character. See
//! the crate's `README.md`.
//!
//! No function in this crate panics, whatever the project or the text holds.

mod card;
mod index;
mod state;
mod text;
mod tokenizer;

pub use card::{card, Cards, TagRef};
pub use state::{fit, places_shown, state, Cut};
pub use tokenizer::{
    Tokenizer, VocabularyError, CLS, CONTINUES, MAX_LEN, MAX_WORD, NL, PAD, QUESTION_TOKENS,
    Q_PROT, Q_ROLE, SPECIALS, UNK,
};

/// Version of the card text and of the rules that make a state from it.
///
/// A model is trained on one version and must only be given that version.
/// Raise it with any change that alters the text of any card or state: a
/// label, an ordering, a limit, what counts as a use of a tag.
///
/// 1. The text the first label models were trained on.
/// 2. Use counts name each instruction as the rung text does (its canonical
///    mnemonic, cleaned), where version 1 printed the mnemonic raw from the
///    file. Subroutine parameters in structured text are written by `SBR`
///    and read or written by `JSR`, where version 1 called them read and
///    unknown and could say "never written in logic" of an `SBR` operand.
/// 3. The uses of a tag are the cross-reference's (`rung-xref`), for every
///    format: a Siemens `"Name"`, `#local` and `"DB".Member`, a statement
///    list, an IEC `GVL.Name` and a member of a function block instance are
///    uses, where versions 1 and 2 followed only references written the
///    Logix way. Outside Logix the `scope:` line says what declares the tag
///    (`data block`, `global variable list`, `function block`), and a
///    parameter of a block lists the calls that connect something to it.
pub const CARD_VERSION: u32 = 3;
