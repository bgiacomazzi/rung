//! The model: a small pre-norm transformer encoder, run one card at a time.
//! The tables a pass fills are kept from one card to the next ([`Scratch`]).
//!
//! The input is `[CLS] [Q_ROLE] [Q_PROT]` and then the card's tokens. The
//! class answer is read at `[Q_ROLE]`. A second answer, one yes-or-no logit,
//! is read at `[Q_PROT]`; nothing is shown from it. This is the forward
//! pass of the training code's model, written out.

use crate::math::{gelu, multiply, softmax, LayerNorm, Linear, Target, View};
use crate::weights::{Weights, WeightsError};
use rung_label::{PAD, QUESTION_TOKENS, Q_PROT, Q_ROLE, UNK};

const MAX_WIDTH: usize = 2_048;
const MAX_HEADS: usize = 64;
const MAX_LAYERS: usize = 48;
const MAX_POSITIONS: usize = 8_192;
const MAX_VOCABULARY: usize = 200_000;
const MAX_ROLES: usize = 256;
/// What the attention adds to the score of a padding token, as in training.
const PAD_BIAS: f32 = -1e4;

struct Block {
    ln1: LayerNorm,
    ln2: LayerNorm,
    qkv: Linear,
    o: Linear,
    ff_in: Linear,
    ff_out: Linear,
}

/// The loaded model.
pub struct Model {
    width: usize,
    heads: usize,
    positions: usize,
    vocabulary: usize,
    emb: Vec<f32>,
    pos: Vec<f32>,
    blocks: Vec<Block>,
    norm: LayerNorm,
    role: Linear,
    protective: Linear,
}

/// The working memory of forward passes: every table a pass fills on its
/// way. A pass leaves nothing in it that the next one reads; it is handed
/// from one card to the next so that the memory is asked for once and not
/// for every layer of every card. One thread works with one of these.
#[derive(Debug, Default)]
pub struct Scratch {
    /// One row a token: what goes into a block, and what comes out of it.
    x: Vec<f32>,
    y: Vec<f32>,
    /// A table after layer normalisation.
    normed: Vec<f32>,
    /// Queries, keys and values, side by side in each row.
    qkv: Vec<f32>,
    /// The attention of one head: a row a query, a number a key.
    scores: Vec<f32>,
    /// What every head read, side by side in each row.
    mixed: Vec<f32>,
    /// The result of a linear layer that is added to something else.
    projected: Vec<f32>,
    /// The wide middle of the feed-forward part.
    inner: Vec<f32>,
}

/// What the model says about one card, before any softmax.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// One logit per class, in the order of the file's class list.
    pub role: Vec<f32>,
    /// The second answer: a logit of "this tag is protective". No view
    /// reads it.
    pub protective: f32,
}

impl Answer {
    /// One probability per class, in the order of the file's class list.
    /// From logits that are not all numbers, none of these is a number.
    pub fn probabilities(&self) -> Vec<f32> {
        let mut probabilities = self.role.clone();
        softmax(&mut probabilities);
        probabilities
    }
}

fn two(shape: &[usize], name: &str) -> Result<(usize, usize), WeightsError> {
    match shape {
        [rows, cols] => Ok((*rows, *cols)),
        _ => Err(WeightsError::Malformed(format!("`{name}` is not a table"))),
    }
}

fn within(what: &str, value: usize, most: usize) -> Result<usize, WeightsError> {
    if (1..=most).contains(&value) {
        Ok(value)
    } else {
        Err(WeightsError::Unsupported(format!(
            "{what} is {value}; this version runs 1 to {most}"
        )))
    }
}

fn linear(
    weights: &mut Weights<'_>,
    name: &str,
    inputs: usize,
    outputs: usize,
) -> Result<Linear, WeightsError> {
    let stored = weights.tensor(&format!("{name}.weight"), &[outputs, inputs])?;
    let bias = weights.tensor(&format!("{name}.bias"), &[outputs])?;
    Linear::new(&stored, bias, inputs, outputs)
        .ok_or_else(|| WeightsError::Malformed(format!("`{name}` has no size")))
}

fn layer_norm(
    weights: &mut Weights<'_>,
    name: &str,
    width: usize,
) -> Result<LayerNorm, WeightsError> {
    Ok(LayerNorm {
        weight: weights.tensor(&format!("{name}.weight"), &[width])?,
        bias: weights.tensor(&format!("{name}.bias"), &[width])?,
    })
}

impl Model {
    /// Builds the model from an opened weights file, checking every shape
    /// against the others. `roles` is the length of the file's class list.
    pub fn load(weights: &mut Weights<'_>, roles: usize) -> Result<Self, WeightsError> {
        let (vocabulary, width) = two(&weights.shape("emb.weight")?, "emb.weight")?;
        let (positions, _) = two(&weights.shape("pos.weight")?, "pos.weight")?;
        let width = within("the model's width", width, MAX_WIDTH)?;
        let vocabulary = within("the vocabulary", vocabulary, MAX_VOCABULARY)?;
        let positions = within("the longest input", positions, MAX_POSITIONS)?;
        let roles = within("the number of classes", roles, MAX_ROLES)?;
        let heads = within(
            "the number of attention heads",
            weights.number("heads", MAX_HEADS)?,
            MAX_HEADS,
        )?;
        if width % heads != 0 {
            return Err(WeightsError::Malformed(format!(
                "a width of {width} does not divide into {heads} heads"
            )));
        }
        if positions < QUESTION_TOKENS.len() {
            return Err(WeightsError::Malformed(
                "the longest input is shorter than the question".to_string(),
            ));
        }
        let layers = (0..=MAX_LAYERS)
            .find(|layer| !weights.has(&format!("blocks.{layer}.qkv.weight")))
            .unwrap_or(0);
        within("the number of layers", layers, MAX_LAYERS)?;

        let emb = weights.tensor("emb.weight", &[vocabulary, width])?;
        let pos = weights.tensor("pos.weight", &[positions, width])?;
        let mut blocks = Vec::with_capacity(layers);
        for layer in 0..layers {
            let name = |part: &str| format!("blocks.{layer}.{part}");
            blocks.push(Block {
                ln1: layer_norm(weights, &name("ln1"), width)?,
                ln2: layer_norm(weights, &name("ln2"), width)?,
                qkv: linear(weights, &name("qkv"), width, 3 * width)?,
                o: linear(weights, &name("o"), width, width)?,
                ff_in: linear(weights, &name("ff.0"), width, 4 * width)?,
                ff_out: linear(weights, &name("ff.2"), 4 * width, width)?,
            });
        }
        Ok(Self {
            width,
            heads,
            positions,
            vocabulary,
            emb,
            pos,
            blocks,
            norm: layer_norm(weights, "norm", width)?,
            role: linear(weights, "role", width, roles)?,
            protective: linear(weights, "protective", width, 1)?,
        })
    }

    /// The longest input the model reads; longer ones are cut from the end.
    pub fn max_len(&self) -> usize {
        self.positions
    }

    /// The number of tokens the model knows.
    pub fn vocabulary(&self) -> usize {
        self.vocabulary
    }

    /// Token embeddings plus position embeddings: one row a token, into `x`.
    fn embed(&self, ids: &[u32], x: &mut Vec<f32>) {
        let width = self.width;
        x.clear();
        x.reserve(ids.len() * width);
        for (id, position) in ids.iter().zip(self.pos.chunks_exact(width)) {
            // An id outside the vocabulary cannot come from the tokenizer;
            // if one does, it is read as the unknown token.
            let id = if (*id as usize) < self.vocabulary {
                *id
            } else {
                UNK
            } as usize;
            let token = self
                .emb
                .get(id * width..(id + 1) * width)
                .unwrap_or(&self.emb[..width]);
            x.extend(token.iter().zip(position).map(|(a, b)| a + b));
        }
    }

    /// One encoder block. `scratch.x` holds one row a token; the first
    /// `keep` rows come out, in `scratch.x` again. Every row is needed as a
    /// key and a value, but a row nobody reads afterwards need not be
    /// computed as a query.
    fn block(&self, block: &Block, ids: &[u32], keep: usize, scratch: &mut Scratch) {
        let (width, heads, length) = (self.width, self.heads, ids.len());
        let head_width = width / heads;
        let Scratch {
            x,
            y,
            normed,
            qkv,
            scores,
            mixed,
            projected,
            inner,
        } = scratch;
        block.ln1.apply(x, normed);
        block.qkv.apply(normed, length, qkv);
        let qkv: &[f32] = qkv;
        let part =
            |offset: usize, rows: usize, cols: usize, row_step: usize, col_step: usize| View {
                data: qkv,
                offset,
                rows,
                cols,
                row_step,
                col_step,
            };
        // One card at a time has no padding; a card that spells the token has.
        let padded = ids.contains(&PAD);
        // Both are written whole by the products below, head after head.
        scores.clear();
        scores.resize(keep * length, 0.0);
        mixed.clear();
        mixed.resize(keep * width, 0.0);
        for head in 0..heads {
            let at = head * head_width;
            let queries = part(at, keep, head_width, 3 * width, 1);
            let keys_turned = part(width + at, head_width, length, 1, 3 * width);
            let values = part(2 * width + at, length, head_width, 3 * width, 1);
            multiply(
                1.0 / (head_width as f32).sqrt(),
                queries,
                keys_turned,
                0.0,
                Target::rows_of(scores, keep, length),
            );
            for row in scores.chunks_exact_mut(length) {
                if padded {
                    for (score, id) in row.iter_mut().zip(ids) {
                        if *id == PAD {
                            *score += PAD_BIAS;
                        }
                    }
                }
                softmax(row);
            }
            let out = Target {
                data: mixed,
                offset: at,
                rows: keep,
                cols: head_width,
                row_step: width,
            };
            multiply(1.0, View::rows_of(scores, keep, length), values, 0.0, out);
        }
        // y = x + o(mixed), on the rows that are kept.
        block.o.apply(mixed, keep, projected);
        y.clear();
        y.extend(x.iter().zip(projected.iter()).map(|(a, b)| a + b));
        // y += ff(ln2(y)).
        block.ln2.apply(y, normed);
        block.ff_in.apply(normed, keep, inner);
        inner.iter_mut().for_each(|value| *value = gelu(*value));
        block.ff_out.apply(inner, keep, projected);
        for (a, b) in y.iter_mut().zip(projected.iter()) {
            *a += b;
        }
        std::mem::swap(x, y);
    }

    /// Runs the model on one packed input: the question tokens, then the
    /// card's tokens. `None` when the input does not start with the
    /// question, and when the arithmetic overflowed on the way: what comes
    /// out is then not a number, and that is no answer.
    ///
    /// `scratch` is memory to work in ([`Scratch`]). The answer does not
    /// depend on what it held.
    pub fn answer(&self, ids: &[u32], scratch: &mut Scratch) -> Option<Answer> {
        if !ids.starts_with(&QUESTION_TOKENS) {
            return None;
        }
        let ids = &ids[..ids.len().min(self.positions)];
        let width = self.width;
        // After the last block only the two answer rows are read.
        let read = QUESTION_TOKENS.len();
        self.embed(ids, &mut scratch.x);
        let last = self.blocks.len().saturating_sub(1);
        for (number, block) in self.blocks.iter().enumerate() {
            self.block(
                block,
                ids,
                if number == last { read } else { ids.len() },
                scratch,
            );
        }
        let Scratch {
            x,
            normed: hidden,
            projected,
            ..
        } = scratch;
        self.norm.apply(x.get(..read * width)?, hidden);
        let row = |token: u32| {
            let at = QUESTION_TOKENS
                .iter()
                .position(|question| *question == token)?;
            hidden.get(at * width..(at + 1) * width)
        };
        self.role.apply(row(Q_ROLE)?, 1, projected);
        let role = projected.clone();
        self.protective.apply(row(Q_PROT)?, 1, projected);
        let answer = Answer {
            role,
            protective: projected.first().copied()?,
        };
        let numbers =
            answer.protective.is_finite() && answer.role.iter().all(|logit| logit.is_finite());
        numbers.then_some(answer)
    }
}
