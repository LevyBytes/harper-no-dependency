//! Inference for the noun phrase chunker's bidirectional LSTM, read from the model file the
//! training code saves, with no machine learning framework.
//!
//! The network: each word's embedding and its tag's embedding are joined, run through an LSTM
//! in each direction, and the two hidden states of each word go through one linear layer. A
//! word whose output is above 0.5 is part of a noun phrase.

use harper_collections::HashMap;

use crate::{UPOS, chunker::Chunker};

#[cfg(feature = "training")]
mod training;

/// The words the model knows, with their numbers.
type Vocabulary = HashMap<String, usize>;

/// The vocabulary index of words the model has not seen.
const UNK_IDX: usize = 1;
/// The tag index of words without a tag.
const NO_TAG_IDX: usize = 1;

/// A row-major matrix of `rows` by `cols`.
#[derive(Debug, Clone)]
struct Matrix {
    rows: usize,
    cols: usize,
    data: Vec<f32>,
}

impl Matrix {
    fn row(&self, i: usize) -> &[f32] {
        &self.data[i * self.cols..(i + 1) * self.cols]
    }

    /// Adds `x · self` (a row vector times the matrix) to `out`.
    fn add_product(&self, x: &[f32], out: &mut [f32]) {
        debug_assert_eq!(x.len(), self.rows);
        debug_assert_eq!(out.len(), self.cols);
        for (o, column) in out.iter_mut().zip(0..self.cols) {
            let mut sum = 0.0f32;
            for (r, &value) in x.iter().enumerate() {
                sum += value * self.data[r * self.cols + column];
            }
            *o += sum;
        }
    }
}

/// One LSTM gate: a transform of the input plus a transform of the previous hidden state.
#[derive(Debug, Clone)]
struct Gate {
    input: Matrix,
    hidden: Matrix,
}

impl Gate {
    fn product(&self, x: &[f32], h: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.input.cols];
        self.input.add_product(x, &mut out);
        self.hidden.add_product(h, &mut out);
        out
    }
}

#[derive(Debug, Clone)]
struct Lstm {
    input: Gate,
    forget: Gate,
    output: Gate,
    cell: Gate,
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

impl Lstm {
    fn hidden_size(&self) -> usize {
        self.input.input.cols
    }

    /// Runs over `inputs` in the order given, returning the hidden state after each.
    fn run<'a>(&self, inputs: impl Iterator<Item = &'a [f32]>) -> Vec<Vec<f32>> {
        let size = self.hidden_size();
        let mut cell = vec![0.0f32; size];
        let mut hidden = vec![0.0f32; size];
        let mut states = Vec::new();
        for x in inputs {
            let f = self.forget.product(x, &hidden);
            let i = self.input.product(x, &hidden);
            let o = self.output.product(x, &hidden);
            let g = self.cell.product(x, &hidden);
            for k in 0..size {
                cell[k] = sigmoid(f[k]) * cell[k] + sigmoid(i[k]) * g[k].tanh();
                hidden[k] = sigmoid(o[k]) * cell[k].tanh();
            }
            states.push(hidden.clone());
        }
        states
    }
}

/// A [`Chunker`] that runs the trained bidirectional LSTM directly.
#[derive(Debug, Clone)]
pub struct NeuralChunker {
    vocab: Vocabulary,
    words: Matrix,
    tags: Matrix,
    forward: Lstm,
    reverse: Lstm,
    out_weight: Matrix,
    out_bias: Matrix,
}

/// Why a model could not be loaded or trained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError(String);

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "neural chunker: {}", self.0)
    }
}

impl std::error::Error for ModelError {}

fn error<T>(message: impl Into<String>) -> Result<T, ModelError> {
    Err(ModelError(message.into()))
}

impl NeuralChunker {
    /// Loads a model saved by the training code: `model.mpk` and `vocab.json`.
    pub fn load_from_bytes(
        model_bytes: impl AsRef<[u8]>,
        vocab_bytes: impl AsRef<[u8]>,
    ) -> Result<Self, ModelError> {
        let vocab: Vocabulary = harper_json::from_slice(vocab_bytes.as_ref())
            .map_err(|e| ModelError(format!("vocabulary: {e}")))?;
        let (record, _) = mpk::read(model_bytes.as_ref(), 0, 0)?;
        let item = record.get("item")?;

        let gate = |direction: &str, name: &str| -> Result<Gate, ModelError> {
            let g = item.get("lstm")?.get(direction)?.get(name)?;
            Ok(Gate {
                input: g.get("input_transform")?.get("weight")?.matrix()?,
                hidden: g.get("hidden_transform")?.get("weight")?.matrix()?,
            })
        };
        let lstm = |direction: &str| -> Result<Lstm, ModelError> {
            Ok(Lstm {
                input: gate(direction, "input_gate")?,
                forget: gate(direction, "forget_gate")?,
                output: gate(direction, "output_gate")?,
                cell: gate(direction, "cell_gate")?,
            })
        };

        let words = item.get("embedding_words")?.get("weight")?.matrix()?;
        let tags = item.get("embedding_upos")?.get("weight")?.matrix()?;
        let forward = lstm("forward")?;
        let reverse = lstm("reverse")?;
        let linear = item.get("linear_out")?;
        let out_weight = linear.get("weight")?.matrix()?;
        let bias = linear.get("bias")?.matrix()?;

        let input_size = words.cols + tags.cols;
        let hidden = forward.hidden_size();
        let gates_fit = [&forward, &reverse].iter().all(|l| {
            [&l.input, &l.forget, &l.output, &l.cell].iter().all(|g| {
                g.input.rows == input_size
                    && g.input.cols == hidden
                    && g.hidden.rows == hidden
                    && g.hidden.cols == hidden
            })
        });
        if !gates_fit
            || out_weight.rows != hidden * 2
            || out_weight.cols != 1
            || bias.data.len() != 1
            || words.rows <= UNK_IDX
            || tags.rows <= NO_TAG_IDX
            || vocab.values().any(|&i| i >= words.rows)
        {
            return error("layer sizes do not fit together");
        }

        Ok(Self {
            vocab,
            words,
            tags,
            forward,
            reverse,
            out_weight,
            out_bias: bias,
        })
    }

    fn word_index(&self, word: &str) -> usize {
        *self.vocab.get(word).unwrap_or(&UNK_IDX)
    }

    fn tag_index(&self, tag: Option<UPOS>) -> usize {
        match tag.map_or(NO_TAG_IDX, |t| t as usize + 2) {
            index if index < self.tags.rows => index,
            _ => NO_TAG_IDX,
        }
    }

    /// A word's input to the LSTMs: its embedding, then its tag's.
    fn input(&self, word: &str, tag: Option<UPOS>) -> Vec<f32> {
        let mut x = self.words.row(self.word_index(word)).to_vec();
        x.extend_from_slice(self.tags.row(self.tag_index(tag)));
        x
    }

    /// The model's output for each word; above 0.5 means part of a noun phrase.
    pub fn scores(&self, sentence: &[String], tags: &[Option<UPOS>]) -> Vec<f32> {
        let inputs: Vec<Vec<f32>> = sentence
            .iter()
            .enumerate()
            .map(|(i, word)| self.input(word, tags.get(i).copied().flatten()))
            .collect();
        self.scores_of(&inputs)
    }

    /// The model's output for each word of a sentence already turned into inputs.
    fn scores_of(&self, inputs: &[Vec<f32>]) -> Vec<f32> {
        let forward = self.forward.run(inputs.iter().map(Vec::as_slice));
        let mut reverse = self.reverse.run(inputs.iter().rev().map(Vec::as_slice));
        reverse.reverse();

        forward
            .iter()
            .zip(&reverse)
            .map(|(f, r)| {
                let mut joined = f.clone();
                joined.extend_from_slice(r);
                let mut out = [self.out_bias.data[0]];
                self.out_weight.add_product(&joined, &mut out);
                out[0]
            })
            .collect()
    }
}

impl Chunker for NeuralChunker {
    fn chunk_sentence(&self, sentence: &[String], tags: &[Option<UPOS>]) -> Vec<bool> {
        self.scores(sentence, tags)
            .into_iter()
            .map(|p| p > 0.5)
            .collect()
    }
}

/// The part of MessagePack the model file uses.
mod mpk {
    use super::{Matrix, ModelError, error};

    // The file holds values that inference never reads, such as its metadata.
    #[allow(dead_code)]
    #[derive(Debug)]
    pub enum Value<'a> {
        Nil,
        Bool(bool),
        Int(i64),
        Float(f64),
        Str(&'a str),
        Bin(&'a [u8]),
        Array(Vec<Value<'a>>),
        Map(Vec<(Value<'a>, Value<'a>)>),
    }

    /// Nesting deeper than this is not a model file.
    const MAX_DEPTH: usize = 64;

    fn take(data: &[u8], at: usize, n: usize) -> Result<&[u8], ModelError> {
        match at.checked_add(n) {
            Some(end) if end <= data.len() => Ok(&data[at..end]),
            _ => error("unexpected end of model file"),
        }
    }

    fn uint(data: &[u8], at: usize, n: usize) -> Result<u64, ModelError> {
        Ok(take(data, at, n)?
            .iter()
            .fold(0u64, |v, &b| (v << 8) | u64::from(b)))
    }

    /// Reads one value at `at`, returning it and the position after it.
    pub fn read(data: &[u8], at: usize, depth: usize) -> Result<(Value<'_>, usize), ModelError> {
        if depth > MAX_DEPTH {
            return error("nesting too deep");
        }
        let b = *take(data, at, 1)?.first().unwrap_or(&0);
        let at = at + 1;
        let sized = |len_bytes: usize| -> Result<(usize, usize), ModelError> {
            Ok((uint(data, at, len_bytes)? as usize, at + len_bytes))
        };
        Ok(match b {
            0x00..=0x7f => (Value::Int(i64::from(b)), at),
            0xe0..=0xff => (Value::Int(i64::from(b as i8)), at),
            0x80..=0x8f => map(data, at, usize::from(b & 0x0f), depth)?,
            0x90..=0x9f => array(data, at, usize::from(b & 0x0f), depth)?,
            0xa0..=0xbf => string(data, at, usize::from(b & 0x1f))?,
            0xc0 => (Value::Nil, at),
            0xc2 => (Value::Bool(false), at),
            0xc3 => (Value::Bool(true), at),
            0xc4..=0xc6 => {
                let (n, at) = sized(1 << (b - 0xc4))?;
                (Value::Bin(take(data, at, n)?), at + n)
            }
            0xca => (
                Value::Float(f64::from(f32::from_bits(uint(data, at, 4)? as u32))),
                at + 4,
            ),
            0xcb => (Value::Float(f64::from_bits(uint(data, at, 8)?)), at + 8),
            0xcc..=0xcf => {
                let n = 1 << (b - 0xcc);
                let v = uint(data, at, n)?;
                match i64::try_from(v) {
                    Ok(v) => (Value::Int(v), at + n),
                    Err(_) => return error("integer too large"),
                }
            }
            0xd0..=0xd3 => {
                let n = 1 << (b - 0xd0);
                let v = uint(data, at, n)?;
                let shift = 64 - 8 * n as u32;
                (Value::Int(((v << shift) as i64) >> shift), at + n)
            }
            0xd9..=0xdb => {
                let (n, at) = sized(1 << (b - 0xd9))?;
                string(data, at, n)?
            }
            0xdc | 0xdd => {
                let (n, at) = sized(if b == 0xdc { 2 } else { 4 })?;
                array(data, at, n, depth)?
            }
            0xde | 0xdf => {
                let (n, at) = sized(if b == 0xde { 2 } else { 4 })?;
                map(data, at, n, depth)?
            }
            _ => return error(format!("unsupported MessagePack type 0x{b:02x}")),
        })
    }

    fn string(data: &[u8], at: usize, n: usize) -> Result<(Value<'_>, usize), ModelError> {
        match std::str::from_utf8(take(data, at, n)?) {
            Ok(s) => Ok((Value::Str(s), at + n)),
            Err(_) => error("string is not UTF-8"),
        }
    }

    fn array(
        data: &[u8],
        mut at: usize,
        n: usize,
        depth: usize,
    ) -> Result<(Value<'_>, usize), ModelError> {
        // Each element takes at least one byte.
        take(data, at, n)?;
        let mut items = Vec::with_capacity(n);
        for _ in 0..n {
            let (v, next) = read(data, at, depth + 1)?;
            items.push(v);
            at = next;
        }
        Ok((Value::Array(items), at))
    }

    fn map(
        data: &[u8],
        mut at: usize,
        n: usize,
        depth: usize,
    ) -> Result<(Value<'_>, usize), ModelError> {
        take(data, at, n.saturating_mul(2))?;
        let mut entries = Vec::with_capacity(n);
        for _ in 0..n {
            let (k, next) = read(data, at, depth + 1)?;
            let (v, next) = read(data, next, depth + 1)?;
            entries.push((k, v));
            at = next;
        }
        Ok((Value::Map(entries), at))
    }

    impl<'a> Value<'a> {
        pub fn get(&self, key: &str) -> Result<&Value<'a>, ModelError> {
            if let Value::Map(entries) = self {
                for (k, v) in entries {
                    if matches!(k, Value::Str(s) if *s == key) {
                        return Ok(v);
                    }
                }
            }
            error(format!("missing `{key}`"))
        }

        /// A saved parameter: `{ id, param: { bytes, shape, dtype } }`, as 32 bit floats.
        pub fn matrix(&self) -> Result<Matrix, ModelError> {
            let param = self.get("param")?;
            if !matches!(param.get("dtype")?, Value::Str("F32")) {
                return error("parameter is not F32");
            }
            let Value::Bin(bytes) = param.get("bytes")? else {
                return error("parameter bytes missing");
            };
            let Value::Array(shape) = param.get("shape")? else {
                return error("parameter shape missing");
            };
            let dims: Vec<usize> = shape
                .iter()
                .map(|d| match d {
                    Value::Int(n) => usize::try_from(*n).or_else(|_| error("bad parameter shape")),
                    _ => error("bad parameter shape"),
                })
                .collect::<Result<_, _>>()?;
            let (rows, cols) = match dims[..] {
                [n] => (1, n),
                [r, c] => (r, c),
                _ => return error("parameter is not one or two dimensional"),
            };
            if rows.checked_mul(cols).and_then(|n| n.checked_mul(4)) != Some(bytes.len()) {
                return error("parameter size does not match its shape");
            }
            let data = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect();
            Ok(Matrix { rows, cols, data })
        }
    }
}
