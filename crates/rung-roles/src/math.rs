//! The arithmetic of the model: matrix products, layer normalisation, GELU
//! and softmax, on plain slices of `f32`.

/// A matrix read out of a slice: `rows` by `cols`, the element at
/// `(r, c)` at `offset + r * row_step + c * col_step`.
#[derive(Clone, Copy)]
pub(crate) struct View<'a> {
    pub data: &'a [f32],
    pub offset: usize,
    pub rows: usize,
    pub cols: usize,
    pub row_step: usize,
    pub col_step: usize,
}

impl<'a> View<'a> {
    /// A matrix stored row after row.
    pub(crate) fn rows_of(data: &'a [f32], rows: usize, cols: usize) -> Self {
        Self {
            data,
            offset: 0,
            rows,
            cols,
            row_step: cols,
            col_step: 1,
        }
    }

    /// True when every element lies inside the slice.
    fn fits(&self) -> bool {
        if self.rows == 0 || self.cols == 0 {
            return true;
        }
        let last = (self.rows - 1)
            .checked_mul(self.row_step)
            .and_then(|rows| {
                (self.cols - 1)
                    .checked_mul(self.col_step)
                    .and_then(|cols| rows.checked_add(cols))
            })
            .and_then(|last| last.checked_add(self.offset));
        last.is_some_and(|last| last < self.data.len())
            && fits_isize(self.row_step)
            && fits_isize(self.col_step)
    }
}

/// Where a product is written: `rows` by `cols`, each row contiguous,
/// starting at `offset + r * row_step`.
pub(crate) struct Target<'a> {
    pub data: &'a mut [f32],
    pub offset: usize,
    pub rows: usize,
    pub cols: usize,
    pub row_step: usize,
}

impl<'a> Target<'a> {
    /// A matrix stored row after row.
    pub(crate) fn rows_of(data: &'a mut [f32], rows: usize, cols: usize) -> Self {
        Self {
            data,
            offset: 0,
            rows,
            cols,
            row_step: cols,
        }
    }

    /// True when every element lies inside the slice and no two rows overlap.
    fn fits(&self) -> bool {
        if self.rows == 0 || self.cols == 0 {
            return true;
        }
        let last = (self.rows - 1)
            .checked_mul(self.row_step)
            .and_then(|rows| rows.checked_add(self.cols - 1))
            .and_then(|last| last.checked_add(self.offset));
        last.is_some_and(|last| last < self.data.len())
            && self.row_step >= self.cols
            && fits_isize(self.row_step)
    }
}

fn fits_isize(step: usize) -> bool {
    isize::try_from(step).is_ok()
}

/// `out = scale * a * b + keep * out`.
///
/// Views that do not fit their slices, or whose sizes do not go together,
/// leave `out` as it is. The model's shapes are checked when it is loaded,
/// so that does not happen there.
#[allow(unsafe_code)]
pub(crate) fn multiply(scale: f32, a: View<'_>, b: View<'_>, keep: f32, out: Target<'_>) {
    let agree = a.cols == b.rows && out.rows == a.rows && out.cols == b.cols;
    if !(agree && a.fits() && b.fits() && out.fits()) {
        debug_assert!(false, "matrix sizes do not go together");
        return;
    }
    if a.rows == 0 || a.cols == 0 || b.cols == 0 {
        return;
    }
    // SAFETY: `fits` has checked that every element the three matrices
    // address lies inside its slice, that the steps fit in `isize`, and that
    // the rows of `out` do not overlap. `out` is borrowed mutably, so it
    // cannot alias `a` or `b`.
    unsafe {
        matrixmultiply::sgemm(
            a.rows,
            a.cols,
            b.cols,
            scale,
            a.data.as_ptr().add(a.offset),
            a.row_step as isize,
            a.col_step as isize,
            b.data.as_ptr().add(b.offset),
            b.row_step as isize,
            b.col_step as isize,
            keep,
            out.data.as_mut_ptr().add(out.offset),
            out.row_step as isize,
            1,
        );
    }
}

/// A linear layer, `y = x W' + b`, with `W'` kept the way the product reads
/// it: `inputs` rows of `outputs` numbers.
pub(crate) struct Linear {
    weight: Vec<f32>,
    bias: Vec<f32>,
    inputs: usize,
    outputs: usize,
}

impl Linear {
    /// From the weight as training stores it (`outputs` rows of `inputs`
    /// numbers) and the bias. `None` when the lengths do not go together.
    pub(crate) fn new(
        stored: &[f32],
        bias: Vec<f32>,
        inputs: usize,
        outputs: usize,
    ) -> Option<Self> {
        if inputs == 0
            || outputs == 0
            || bias.len() != outputs
            || Some(stored.len()) != inputs.checked_mul(outputs)
        {
            return None;
        }
        let mut weight = vec![0.0; stored.len()];
        for (o, row) in stored.chunks_exact(inputs).enumerate() {
            for (i, value) in row.iter().enumerate() {
                weight[i * outputs + o] = *value;
            }
        }
        Some(Self {
            weight,
            bias,
            inputs,
            outputs,
        })
    }

    /// Applies the layer to `rows` rows of `inputs` numbers. What `y` held
    /// is replaced; its memory is used again.
    pub(crate) fn apply(&self, x: &[f32], rows: usize, y: &mut Vec<f32>) {
        y.clear();
        y.extend(self.bias.iter().copied().cycle().take(rows * self.outputs));
        multiply(
            1.0,
            View::rows_of(x, rows, self.inputs),
            View::rows_of(&self.weight, self.inputs, self.outputs),
            1.0,
            Target::rows_of(y, rows, self.outputs),
        );
    }
}

/// Layer normalisation over the last axis, as `torch.nn.LayerNorm` with its
/// default epsilon.
pub(crate) struct LayerNorm {
    pub weight: Vec<f32>,
    pub bias: Vec<f32>,
}

impl LayerNorm {
    /// Normalises each row of `weight.len()` numbers. What `y` held is
    /// replaced; its memory is used again.
    pub(crate) fn apply(&self, x: &[f32], y: &mut Vec<f32>) {
        const EPSILON: f32 = 1e-5;
        let width = self.weight.len().max(1);
        y.clear();
        y.reserve(x.len());
        for row in x.chunks_exact(width) {
            let mean = sum(row) / width as f32;
            let variance = sum_of_squares_about(row, mean) / width as f32;
            let scale = 1.0 / (variance + EPSILON).sqrt();
            y.extend(
                row.iter()
                    .zip(&self.weight)
                    .zip(&self.bias)
                    .map(|((v, w), b)| (v - mean) * scale * w + b),
            );
        }
    }
}

/// `e^x`, written so that a loop over a slice compiles to SIMD: no call
/// into the system's maths library, no branch and no cast.
///
/// The argument is split as `x = n ln 2 + r` with `|r| <= ln 2 / 2`, `e^r`
/// comes from the polynomial of the Cephes library's `expf`, and `2^n` is
/// written straight into the exponent bits. The result is within a few
/// parts in ten million of the true value; below `e^-87` it is 0. Of what
/// is not a number the result is not a number either, so that an overflow
/// further up is not turned into a 0 that looks like an answer.
#[inline(always)]
fn exp(x: f32) -> f32 {
    const LOWEST: f32 = -87.0;
    const HIGHEST: f32 = 88.0;
    // Adding and taking away 1.5 * 2^23 rounds to a whole number, and
    // leaves that number in the low bits of the sum.
    const ROUNDER: f32 = 12_582_912.0;
    // ln 2 in two parts, so that `x - n ln 2` loses nothing.
    const LN2_HIGH: f32 = 0.693_359_4;
    const LN2_LOW: f32 = -2.121_944_4e-4;
    #[allow(clippy::excessive_precision)]
    const P: [f32; 6] = [
        1.987_569_150_0e-4,
        1.398_199_950_7e-3,
        8.333_451_907_3e-3,
        4.166_579_589_4e-2,
        1.666_666_545_9e-1,
        5.000_000_120_1e-1,
    ];
    // `max` then `min`, not `clamp`: a value that is not a number becomes the lowest.
    #[allow(clippy::manual_clamp)]
    let clamped = x.max(LOWEST).min(HIGHEST);
    let shifted = clamped * std::f32::consts::LOG2_E + ROUNDER;
    let whole = shifted - ROUNDER;
    let n = shifted.to_bits().wrapping_sub(ROUNDER.to_bits());
    let r = clamped - whole * LN2_HIGH - whole * LN2_LOW;
    let polynomial = ((((P[0] * r + P[1]) * r + P[2]) * r + P[3]) * r + P[4]) * r + P[5];
    let power_of_two = f32::from_bits(n.wrapping_add(127) << 23);
    let value = (polynomial * r * r + r + 1.0) * power_of_two;
    if x >= LOWEST {
        value
    } else if x < LOWEST {
        0.0
    } else {
        // Neither at least the lowest nor below it: not a number.
        x
    }
}

/// GELU, the exact form: `x * Phi(x)`.
///
/// The normal distribution's `Phi` comes from the complementary error
/// function in Abramowitz and Stegun, formula 7.1.26 (absolute error below
/// 1.5e-7), taken on the side where it does not cancel.
#[inline(always)]
pub(crate) fn gelu(x: f32) -> f32 {
    const P: f32 = 0.327_591_1;
    // The constants as the book prints them.
    #[allow(clippy::excessive_precision)]
    const A: [f32; 5] = [
        0.254_829_592,
        -0.284_496_736,
        1.421_413_741,
        -1.453_152_027,
        1.061_405_429,
    ];
    let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + P * z);
    let polynomial = t * (A[0] + t * (A[1] + t * (A[2] + t * (A[3] + t * A[4]))));
    let tail = 0.5 * polynomial * exp(-z * z);
    x * if x >= 0.0 { 1.0 - tail } else { tail }
}

/// How many numbers [`top`] and [`sum`] work on side by side. A plain loop
/// over floats keeps their order and so runs one at a time; lanes let it
/// compile to SIMD.
const LANES: usize = 8;

/// The largest number of a row.
fn top(row: &[f32]) -> f32 {
    let larger = |a: f32, b: f32| if b > a { b } else { a };
    let mut lanes = [f32::NEG_INFINITY; LANES];
    let chunks = row.chunks_exact(LANES);
    let rest = chunks.remainder();
    for chunk in chunks {
        for (lane, value) in lanes.iter_mut().zip(chunk) {
            *lane = larger(*lane, *value);
        }
    }
    lanes
        .iter()
        .chain(rest)
        .copied()
        .fold(f32::NEG_INFINITY, larger)
}

/// The sum of a row.
fn sum(row: &[f32]) -> f32 {
    let mut lanes = [0.0f32; LANES];
    let chunks = row.chunks_exact(LANES);
    let rest = chunks.remainder();
    for chunk in chunks {
        for (lane, value) in lanes.iter_mut().zip(chunk) {
            *lane += *value;
        }
    }
    lanes.iter().chain(rest).sum()
}

/// The sum of `(v - mean)^2` over a row, added up in lanes as [`sum`] is.
fn sum_of_squares_about(row: &[f32], mean: f32) -> f32 {
    let square = |value: f32| (value - mean) * (value - mean);
    let mut lanes = [0.0f32; LANES];
    let chunks = row.chunks_exact(LANES);
    let rest = chunks.remainder();
    for chunk in chunks {
        for (lane, value) in lanes.iter_mut().zip(chunk) {
            *lane += square(*value);
        }
    }
    lanes
        .iter()
        .copied()
        .chain(rest.iter().copied().map(square))
        .sum()
}

/// Softmax of one row, in place.
///
/// The largest number of the row gives `e^0`, so the sum divided by is at
/// least 1. A row that holds something that is not a number, or an
/// infinity that is not below every number, has no softmax: every place of
/// it comes out as not a number, never as a 0 or a share of what is left.
pub(crate) fn softmax(row: &mut [f32]) {
    let top = top(row);
    for value in row.iter_mut() {
        *value = exp(*value - top);
    }
    let scale = 1.0 / sum(row);
    row.iter_mut().for_each(|value| *value *= scale);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_product_reads_and_writes_through_steps() {
        // a = [[1, 2], [3, 4]] stored with a gap after each row.
        let a = [1.0, 2.0, 9.0, 3.0, 4.0, 9.0];
        // b is [[5, 6], [7, 8]] read as its transpose out of [[5, 7], [6, 8]].
        let b = [5.0, 7.0, 6.0, 8.0];
        let mut out = [0.0; 6];
        multiply(
            1.0,
            View {
                data: &a,
                offset: 0,
                rows: 2,
                cols: 2,
                row_step: 3,
                col_step: 1,
            },
            View {
                data: &b,
                offset: 0,
                rows: 2,
                cols: 2,
                row_step: 1,
                col_step: 2,
            },
            0.0,
            Target {
                data: &mut out,
                offset: 1,
                rows: 2,
                cols: 2,
                row_step: 3,
            },
        );
        assert_eq!(out, [0.0, 19.0, 22.0, 0.0, 43.0, 50.0]);
    }

    #[test]
    #[cfg(not(debug_assertions))]
    fn a_view_past_its_slice_changes_nothing() {
        let a = [1.0; 4];
        let mut out = [7.0; 4];
        multiply(
            1.0,
            View::rows_of(&a, 2, 3),
            View::rows_of(&a, 3, 2),
            0.0,
            Target::rows_of(&mut out, 2, 2),
        );
        assert_eq!(out, [7.0; 4]);
    }

    #[test]
    fn a_linear_layer_is_the_stored_weight_times_the_input_plus_the_bias() {
        // Two inputs, three outputs.
        let layer =
            Linear::new(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], vec![0.5, 0.0, -0.5], 2, 3).unwrap();
        // What the place for the answer held before does not matter.
        let mut y = vec![9.0; 11];
        layer.apply(&[1.0, 1.0, 2.0, 0.0], 2, &mut y);
        assert_eq!(y, [3.5, 7.0, 10.5, 2.5, 6.0, 9.5]);
        layer.apply(&[1.0, 1.0], 1, &mut y);
        assert_eq!(y, [3.5, 7.0, 10.5]);
        assert!(Linear::new(&[1.0; 5], vec![0.0; 3], 2, 3).is_none());
    }

    #[test]
    fn gelu_matches_known_values() {
        // torch.nn.functional.gelu of the same inputs, to seven places.
        for (x, y) in [
            (0.0f32, 0.0f32),
            (1.0, 0.841_344_7),
            (-1.0, -0.158_655_25),
            (3.0, 2.995_950_2),
            (-3.0, -0.004_049_695),
            (0.5, 0.345_731_23),
            (-6.0, -5.919_593e-9),
        ] {
            assert!(
                (gelu(x) - y).abs() < 3e-7,
                "gelu({x}) = {} not {y}",
                gelu(x)
            );
        }
    }

    #[test]
    fn exp_is_the_librarys_to_a_few_parts_in_ten_million() {
        let mut x = -87.0f32;
        while x <= 88.0 {
            let (got, true_value) = (exp(x), x.exp());
            assert!(
                ((got - true_value) / true_value).abs() < 5e-7,
                "exp({x}) = {got} not {true_value}"
            );
            x += 0.037;
        }
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(exp(-1e4), 0.0);
        assert_eq!(exp(f32::NEG_INFINITY), 0.0);
        assert!(exp(f32::NAN).is_nan());
        assert!(exp(1e4).is_finite() && exp(1e4) > 1e38);
    }

    /// A row that holds something that is not a number has no softmax: what
    /// comes out says so in every place, and is never a row of zeros or a
    /// distribution over the places that were numbers.
    #[test]
    fn softmax_of_what_is_not_a_number_is_not_a_number() {
        for bad in [f32::NAN, f32::INFINITY] {
            for length in [1, 3, 8, 19] {
                for place in [0, length / 2, length - 1] {
                    let mut row: Vec<f32> = (0..length).map(|n| n as f32).collect();
                    row[place] = bad;
                    softmax(&mut row);
                    assert!(
                        row.iter().all(|value| value.is_nan()),
                        "{bad} at {place} of {length}: {row:?}"
                    );
                }
            }
        }
        let mut none = [f32::NEG_INFINITY; 5];
        softmax(&mut none);
        assert!(none.iter().all(|value| value.is_nan()), "{none:?}");
        // A place that is ruled out is a number, and gets nothing.
        let mut masked = [0.0, f32::NEG_INFINITY, 0.0];
        softmax(&mut masked);
        assert_eq!(masked, [0.5, 0.0, 0.5]);
    }

    #[test]
    fn gelu_and_layer_norm_pass_on_what_is_not_a_number() {
        assert!(gelu(f32::NAN).is_nan());
        let norm = LayerNorm {
            weight: vec![1.0, 1.0],
            bias: vec![0.0, 0.0],
        };
        for bad in [f32::NAN, f32::INFINITY, f32::MAX] {
            let mut y = Vec::new();
            norm.apply(&[bad, bad], &mut y);
            assert!(y.iter().all(|value| !value.is_finite()), "{bad}");
        }
    }

    #[test]
    fn layer_norm_and_softmax() {
        let norm = LayerNorm {
            weight: vec![1.0, 1.0],
            bias: vec![0.0, 1.0],
        };
        let mut y = vec![7.0; 5];
        norm.apply(&[1.0, 3.0], &mut y);
        assert!(
            y.len() == 2 && (y[0] + 1.0).abs() < 1e-4 && (y[1] - 2.0).abs() < 1e-4,
            "{y:?}"
        );
        // Rows longer than the lanes, against the sums taken one by one.
        let width = 19;
        let wide = LayerNorm {
            weight: (0..width).map(|n| 1.0 + n as f32 * 0.01).collect(),
            bias: (0..width).map(|n| n as f32 * 0.1).collect(),
        };
        let x: Vec<f32> = (0..2 * width)
            .map(|n| ((n * 37) % 23) as f32 * 0.3 - 2.0)
            .collect();
        wide.apply(&x, &mut y);
        assert_eq!(y.len(), x.len());
        for (row, out) in x.chunks_exact(width).zip(y.chunks_exact(width)) {
            let mean = row.iter().sum::<f32>() / width as f32;
            let variance = row.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / width as f32;
            for (place, got) in out.iter().enumerate() {
                let want = (row[place] - mean) / (variance + 1e-5).sqrt() * wide.weight[place]
                    + wide.bias[place];
                assert!((got - want).abs() < 1e-5, "{got} not {want}");
            }
        }
        let mut row = [0.0, (3.0f32).ln()];
        softmax(&mut row);
        assert!((row[0] - 0.25).abs() < 1e-6 && (row[1] - 0.75).abs() < 1e-6);
        let mut far = [-1e4, 0.0];
        softmax(&mut far);
        assert_eq!(far, [0.0, 1.0]);
        // A row longer than the lanes, with its largest number in the rest.
        let mut long: Vec<f32> = (0..19).map(|n| n as f32 * 0.1).collect();
        let expected: Vec<f32> = long.iter().map(|v| (v - 1.8).exp()).collect();
        let total: f32 = expected.iter().sum();
        softmax(&mut long);
        for (got, want) in long.iter().zip(&expected) {
            assert!(
                (got - want / total).abs() < 1e-6,
                "{got} not {}",
                want / total
            );
        }
    }
}
