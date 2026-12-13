//! Training for the neural chunker: gradients worked out by hand for its few layers, and Adam.
//!
//! Each sentence is one step. The loss is the mean squared difference between each word's
//! output and 1 for words in a noun phrase or 0 for the others. During training, dropout
//! zeroes some of the joined embeddings and some of the LSTM outputs.

use std::path::Path;

use hashbrown::HashMap;

use super::{Gate, Lstm, Matrix, ModelError, NeuralChunker, UNK_IDX, error, sigmoid};
use crate::UPOS;

/// The width of each tag's embedding.
const TAG_DIMENSIONS: usize = 8;
/// Rows in the tag embedding: room for every tag, shifted by two.
const TAG_ROWS: usize = 20;

/// A seeded source of random numbers, so that training runs are repeatable.
struct Random(u64);

impl Random {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `[0, 1)`.
    fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// A normally distributed number with mean 0.
    fn normal(&mut self, std: f32) -> f32 {
        let u1 = 1.0 - self.uniform();
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos() * std
    }
}

impl Matrix {
    fn filled(rows: usize, cols: usize, mut value: impl FnMut() -> f32) -> Self {
        Self {
            rows,
            cols,
            data: (0..rows * cols).map(|_| value()).collect(),
        }
    }

    fn zeroed(&self) -> Self {
        Self::filled(self.rows, self.cols, || 0.0)
    }
}

impl Gate {
    fn zeroed(&self) -> Self {
        Self {
            input: self.input.zeroed(),
            hidden: self.hidden.zeroed(),
        }
    }

    /// Adds to the gradients of this gate's weights, of its input and of the previous hidden
    /// state, given the gradient of the gate's sum before its activation.
    fn backward(
        &self,
        grads: &mut Gate,
        x: &[f32],
        h_prev: &[f32],
        d_sum: &[f32],
        dx: &mut [f32],
        dh_prev: &mut [f32],
    ) {
        for (weights, weight_grads, input, d_input) in [
            (&self.input, &mut grads.input, x, &mut *dx),
            (&self.hidden, &mut grads.hidden, h_prev, &mut *dh_prev),
        ] {
            let cols = weights.cols;
            for (r, (&value, d_value)) in input.iter().zip(d_input.iter_mut()).enumerate() {
                let row = &weights.data[r * cols..(r + 1) * cols];
                let grad_row = &mut weight_grads.data[r * cols..(r + 1) * cols];
                for c in 0..cols {
                    grad_row[c] += value * d_sum[c];
                    *d_value += row[c] * d_sum[c];
                }
            }
        }
    }
}

/// What one LSTM step keeps for the backward pass.
struct Step {
    h_prev: Vec<f32>,
    c_prev: Vec<f32>,
    i: Vec<f32>,
    f: Vec<f32>,
    o: Vec<f32>,
    g: Vec<f32>,
    c: Vec<f32>,
    h: Vec<f32>,
}

impl Lstm {
    fn zeroed(&self) -> Self {
        Self {
            input: self.input.zeroed(),
            forget: self.forget.zeroed(),
            output: self.output.zeroed(),
            cell: self.cell.zeroed(),
        }
    }

    fn forward_steps(&self, inputs: &[&[f32]]) -> Vec<Step> {
        let size = self.hidden_size();
        let mut h = vec![0.0f32; size];
        let mut c = vec![0.0f32; size];
        let mut steps = Vec::with_capacity(inputs.len());
        for x in inputs {
            let i: Vec<f32> = self.input.product(x, &h).into_iter().map(sigmoid).collect();
            let f: Vec<f32> = self
                .forget
                .product(x, &h)
                .into_iter()
                .map(sigmoid)
                .collect();
            let o: Vec<f32> = self
                .output
                .product(x, &h)
                .into_iter()
                .map(sigmoid)
                .collect();
            let g: Vec<f32> = self
                .cell
                .product(x, &h)
                .into_iter()
                .map(f32::tanh)
                .collect();
            let c_new: Vec<f32> = (0..size).map(|k| f[k] * c[k] + i[k] * g[k]).collect();
            let h_new: Vec<f32> = (0..size).map(|k| o[k] * c_new[k].tanh()).collect();
            steps.push(Step {
                h_prev: std::mem::replace(&mut h, h_new.clone()),
                c_prev: std::mem::replace(&mut c, c_new.clone()),
                i,
                f,
                o,
                g,
                c: c_new,
                h: h_new,
            });
        }
        steps
    }

    /// Backpropagation through time. `dh_out` and `dx` are in the order the inputs were run.
    fn backward(
        &self,
        grads: &mut Lstm,
        inputs: &[&[f32]],
        steps: &[Step],
        dh_out: &[Vec<f32>],
        dx: &mut [Vec<f32>],
    ) {
        let size = self.hidden_size();
        let mut dh_next = vec![0.0f32; size];
        let mut dc_next = vec![0.0f32; size];
        for t in (0..steps.len()).rev() {
            let s = &steps[t];
            let mut d_i = vec![0.0f32; size];
            let mut d_f = vec![0.0f32; size];
            let mut d_o = vec![0.0f32; size];
            let mut d_g = vec![0.0f32; size];
            for k in 0..size {
                let dh = dh_out[t][k] + dh_next[k];
                let tanh_c = s.c[k].tanh();
                let dc = dh * s.o[k] * (1.0 - tanh_c * tanh_c) + dc_next[k];
                d_o[k] = dh * tanh_c * s.o[k] * (1.0 - s.o[k]);
                d_i[k] = dc * s.g[k] * s.i[k] * (1.0 - s.i[k]);
                d_f[k] = dc * s.c_prev[k] * s.f[k] * (1.0 - s.f[k]);
                d_g[k] = dc * s.i[k] * (1.0 - s.g[k] * s.g[k]);
                dc_next[k] = dc * s.f[k];
            }
            let mut dh_prev = vec![0.0f32; size];
            let x = inputs[t];
            self.input.backward(
                &mut grads.input,
                x,
                &s.h_prev,
                &d_i,
                &mut dx[t],
                &mut dh_prev,
            );
            self.forget.backward(
                &mut grads.forget,
                x,
                &s.h_prev,
                &d_f,
                &mut dx[t],
                &mut dh_prev,
            );
            self.output.backward(
                &mut grads.output,
                x,
                &s.h_prev,
                &d_o,
                &mut dx[t],
                &mut dh_prev,
            );
            self.cell.backward(
                &mut grads.cell,
                x,
                &s.h_prev,
                &d_g,
                &mut dx[t],
                &mut dh_prev,
            );
            dh_next = dh_prev;
        }
    }
}

/// One training sentence, as vocabulary and tag indices.
struct Sentence {
    words: Vec<usize>,
    tags: Vec<usize>,
    labels: Vec<bool>,
}

/// Dropout masks: each value kept with probability `keep` and scaled by `1 / keep`.
fn mask(len: usize, keep: f32, random: &mut Random) -> Vec<f32> {
    (0..len)
        .map(|_| {
            if random.uniform() < keep {
                1.0 / keep
            } else {
                0.0
            }
        })
        .collect()
}

impl NeuralChunker {
    fn matrices(&self) -> Vec<&Matrix> {
        let mut out = vec![&self.words, &self.tags];
        for lstm in [&self.forward, &self.reverse] {
            for gate in [&lstm.input, &lstm.forget, &lstm.output, &lstm.cell] {
                out.push(&gate.input);
                out.push(&gate.hidden);
            }
        }
        out.push(&self.out_weight);
        out.push(&self.out_bias);
        out
    }

    fn matrices_mut(&mut self) -> Vec<&mut Matrix> {
        let mut out = vec![&mut self.words, &mut self.tags];
        for lstm in [&mut self.forward, &mut self.reverse] {
            for gate in [
                &mut lstm.input,
                &mut lstm.forget,
                &mut lstm.output,
                &mut lstm.cell,
            ] {
                out.push(&mut gate.input);
                out.push(&mut gate.hidden);
            }
        }
        out.push(&mut self.out_weight);
        out.push(&mut self.out_bias);
        out
    }

    fn zeroed(&self) -> Self {
        Self {
            vocab: HashMap::new(),
            words: self.words.zeroed(),
            tags: self.tags.zeroed(),
            forward: self.forward.zeroed(),
            reverse: self.reverse.zeroed(),
            out_weight: self.out_weight.zeroed(),
            out_bias: self.out_bias.zeroed(),
        }
    }

    /// A model with the starting weights: normal embeddings, Xavier normal LSTM weights and
    /// a uniform output layer bounded by one over the square root of its inputs.
    fn initial(vocab: HashMap<String, usize>, embed_dim: usize, random: &mut Random) -> Self {
        let input_size = embed_dim + TAG_DIMENSIONS;
        let gate_std = (2.0 / (input_size + input_size) as f32).sqrt();
        let gate = |random: &mut Random| Gate {
            input: Matrix::filled(input_size, input_size, || random.normal(gate_std)),
            hidden: Matrix::filled(input_size, input_size, || random.normal(gate_std)),
        };
        let lstm = |random: &mut Random| Lstm {
            input: gate(random),
            forget: gate(random),
            output: gate(random),
            cell: gate(random),
        };
        let out_bound = 1.0 / ((input_size * 2) as f32).sqrt();
        let rows = vocab.len();
        Self {
            words: Matrix::filled(rows, embed_dim, || random.normal(1.0)),
            tags: Matrix::filled(TAG_ROWS, TAG_DIMENSIONS, || random.normal(1.0)),
            forward: lstm(random),
            reverse: lstm(random),
            out_weight: Matrix::filled(input_size * 2, 1, || {
                (random.uniform() * 2.0 - 1.0) * out_bound
            }),
            out_bias: Matrix::filled(1, 1, || (random.uniform() * 2.0 - 1.0) * out_bound),
            vocab,
        }
    }

    fn indices(&self, words: &[String], tags: &[Option<UPOS>], labels: Vec<bool>) -> Sentence {
        Sentence {
            words: words.iter().map(|w| self.word_index(w)).collect(),
            tags: (0..words.len())
                .map(|i| self.tag_index(tags.get(i).copied().flatten()))
                .collect(),
            labels,
        }
    }

    /// Runs one sentence forward and back, adding to `grads`. Returns the loss and how many
    /// words the outputs put on the right side of 0.5.
    fn accumulate(
        &self,
        grads: &mut NeuralChunker,
        sentence: &Sentence,
        dropout: Option<(f32, &mut Random)>,
    ) -> (f32, usize) {
        let n = sentence.words.len();
        let hidden = self.forward.hidden_size();
        let embed = self.words.cols;
        let (keep, mut random) = match dropout {
            Some((p, random)) => (1.0 - p, Some(random)),
            None => (1.0, None),
        };
        let mut new_mask = |len: usize| match random.as_deref_mut() {
            Some(random) if keep < 1.0 => mask(len, keep, random),
            _ => vec![1.0; len],
        };

        let mut in_masks = Vec::with_capacity(n);
        let inputs: Vec<Vec<f32>> = (0..n)
            .map(|t| {
                let mut x = self.words.row(sentence.words[t]).to_vec();
                x.extend_from_slice(self.tags.row(sentence.tags[t]));
                let m = new_mask(x.len());
                x.iter_mut().zip(&m).for_each(|(v, k)| *v *= k);
                in_masks.push(m);
                x
            })
            .collect();
        let forward_inputs: Vec<&[f32]> = inputs.iter().map(Vec::as_slice).collect();
        let reverse_inputs: Vec<&[f32]> = inputs.iter().rev().map(Vec::as_slice).collect();
        let forward = self.forward.forward_steps(&forward_inputs);
        let reverse = self.reverse.forward_steps(&reverse_inputs);

        let mut loss = 0.0f32;
        let mut correct = 0;
        let mut dh_forward = vec![vec![0.0f32; hidden]; n];
        let mut dh_reverse = vec![vec![0.0f32; hidden]; n];
        for t in 0..n {
            let mut y = forward[t].h.clone();
            y.extend_from_slice(&reverse[n - 1 - t].h);
            let m = new_mask(y.len());
            y.iter_mut().zip(&m).for_each(|(v, k)| *v *= k);

            let mut z = [self.out_bias.data[0]];
            self.out_weight.add_product(&y, &mut z);
            let label = if sentence.labels[t] { 1.0 } else { 0.0 };
            let diff = z[0] - label;
            loss += diff * diff / n as f32;
            if (z[0] > 0.5) == sentence.labels[t] {
                correct += 1;
            }

            let dz = 2.0 * diff / n as f32;
            grads.out_bias.data[0] += dz;
            for (k, &value) in y.iter().enumerate() {
                grads.out_weight.data[k] += dz * value;
                let dy = dz * self.out_weight.data[k] * m[k];
                if k < hidden {
                    dh_forward[t][k] = dy;
                } else {
                    dh_reverse[n - 1 - t][k - hidden] = dy;
                }
            }
        }

        let mut dx_forward = vec![vec![0.0f32; inputs[0].len()]; n];
        let mut dx_reverse = vec![vec![0.0f32; inputs[0].len()]; n];
        self.forward.backward(
            &mut grads.forward,
            &forward_inputs,
            &forward,
            &dh_forward,
            &mut dx_forward,
        );
        self.reverse.backward(
            &mut grads.reverse,
            &reverse_inputs,
            &reverse,
            &dh_reverse,
            &mut dx_reverse,
        );

        for t in 0..n {
            let word_row = sentence.words[t] * embed;
            let tag_row = sentence.tags[t] * TAG_DIMENSIONS;
            for k in 0..inputs[t].len() {
                let d = (dx_forward[t][k] + dx_reverse[n - 1 - t][k]) * in_masks[t][k];
                if k < embed {
                    grads.words.data[word_row + k] += d;
                } else {
                    grads.tags.data[tag_row + k - embed] += d;
                }
            }
        }

        (loss, correct)
    }

    /// The share of words whose output is on the right side of 0.5, from the forward pass
    /// alone.
    fn score(&self, sentences: &[Sentence]) -> f32 {
        let (mut correct, mut total) = (0, 0);
        for sentence in sentences.iter().filter(|s| !s.words.is_empty()) {
            let inputs: Vec<Vec<f32>> = sentence
                .words
                .iter()
                .zip(&sentence.tags)
                .map(|(&word, &tag)| {
                    let mut x = self.words.row(word).to_vec();
                    x.extend_from_slice(self.tags.row(tag));
                    x
                })
                .collect();
            correct += self
                .scores_of(&inputs)
                .iter()
                .zip(&sentence.labels)
                .filter(|&(&z, &label)| (z > 0.5) == label)
                .count();
            total += sentence.words.len();
        }
        correct as f32 / total as f32
    }

    /// Trains a chunker on the noun phrases of CoNLL-U treebanks, stopping early when the
    /// score on `test_file` falls. `dropout` is the share of values dropped, at least 0 and
    /// below 1.
    pub fn train(
        training_files: &[impl AsRef<Path>],
        test_file: &impl AsRef<Path>,
        embed_dim: usize,
        dropout: f32,
        epochs: usize,
        lr: f64,
    ) -> Result<Self, ModelError> {
        if !(0.0..1.0).contains(&dropout) {
            return error(format!(
                "dropout must be at least 0 and below 1, not {dropout}"
            ));
        }
        println!("Preparing datasets...");
        let extracted = extract_sentences(training_files);

        println!("Preparing model and training config...");
        let mut random = Random(0x6861_7270_6572);
        let mut model = Self::initial(extracted.vocab, embed_dim, &mut random);
        let train: Vec<Sentence> = extracted
            .sentences
            .into_iter()
            .map(|(words, tags, labels)| model.indices(&words, &tags, labels))
            .collect();
        let test: Vec<Sentence> = extract_sentences(&[test_file])
            .sentences
            .into_iter()
            .map(|(words, tags, labels)| model.indices(&words, &tags, labels))
            .collect();

        let mut adam = Adam::new(&model, 1e-5);
        let mut grads = model.zeroed();
        let mut last_score = 0.0;

        println!("Training...");
        for _ in 0..epochs {
            let (mut total_loss, mut total_tokens, mut total_correct) = (0.0f64, 0, 0);
            for (i, sentence) in train.iter().enumerate() {
                if sentence.words.is_empty() {
                    continue;
                }
                let (loss, correct) =
                    model.accumulate(&mut grads, sentence, Some((dropout, &mut random)));
                adam.step(&mut model, &mut grads, lr as f32);
                total_loss += f64::from(loss);
                total_tokens += sentence.words.len();
                total_correct += correct;
                if i % 1000 == 0 {
                    println!("{i}/{}", train.len());
                }
            }

            println!(
                "Average loss for epoch: {}",
                total_loss / train.len() as f64 * 100.
            );
            println!(
                "{}% correct in training dataset",
                total_correct as f32 / total_tokens as f32 * 100.
            );

            let score = model.score(&test);
            println!("{}% correct in test dataset", score * 100.);
            if score < last_score {
                println!("Overfitting detected. Stopping...");
                break;
            }
            last_score = score;
        }

        Ok(model)
    }

    /// The model file: the same record layout the loader reads.
    pub fn model_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let w = &mut out;
        write_map(w, 2);
        write_str(w, "metadata");
        write_map(w, 3);
        for (key, value) in [
            ("float", "f32"),
            ("int", "i32"),
            ("format", "harper neural chunker"),
        ] {
            write_str(w, key);
            write_str(w, value);
        }
        write_str(w, "item");
        write_map(w, 4);
        write_str(w, "embedding_words");
        write_weight(w, &self.words, "embedding_words");
        write_str(w, "embedding_upos");
        write_weight(w, &self.tags, "embedding_upos");
        write_str(w, "lstm");
        write_map(w, 2);
        for (direction, lstm) in [("forward", &self.forward), ("reverse", &self.reverse)] {
            write_str(w, direction);
            write_map(w, 4);
            for (name, gate) in [
                ("input_gate", &lstm.input),
                ("forget_gate", &lstm.forget),
                ("output_gate", &lstm.output),
                ("cell_gate", &lstm.cell),
            ] {
                write_str(w, name);
                write_map(w, 2);
                for (transform, matrix) in [
                    ("input_transform", &gate.input),
                    ("hidden_transform", &gate.hidden),
                ] {
                    write_str(w, transform);
                    write_map(w, 2);
                    write_str(w, "weight");
                    write_param(w, matrix, &format!("{direction}.{name}.{transform}"), true);
                    write_str(w, "bias");
                    w.push(0xc0);
                }
            }
        }
        write_str(w, "linear_out");
        write_map(w, 2);
        write_str(w, "weight");
        write_param(w, &self.out_weight, "linear_out.weight", true);
        write_str(w, "bias");
        write_param(w, &self.out_bias, "linear_out.bias", false);
        out
    }

    /// Writes `model.mpk` and `vocab.json` to `dir`.
    pub fn save_to(&self, dir: impl AsRef<Path>) {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("model.mpk"), self.model_bytes()).unwrap();
        let vocab_bytes = harper_json::to_vec(&self.vocab).unwrap();
        std::fs::write(dir.join("vocab.json"), vocab_bytes).unwrap();
    }
}

/// Adam, as each step applies it to every weight.
struct Adam {
    m: Vec<Vec<f32>>,
    v: Vec<Vec<f32>>,
    time: i32,
    epsilon: f32,
}

impl Adam {
    const BETA_1: f32 = 0.9;
    const BETA_2: f32 = 0.999;

    fn new(model: &NeuralChunker, epsilon: f32) -> Self {
        let zeros: Vec<Vec<f32>> = model
            .matrices()
            .iter()
            .map(|m| vec![0.0; m.data.len()])
            .collect();
        Self {
            m: zeros.clone(),
            v: zeros,
            time: 0,
            epsilon,
        }
    }

    /// Moves every weight by its gradient's adaptive step, then clears the gradients.
    fn step(&mut self, model: &mut NeuralChunker, grads: &mut NeuralChunker, lr: f32) {
        self.time += 1;
        let correction_1 = 1.0 - Self::BETA_1.powi(self.time);
        let correction_2 = 1.0 - Self::BETA_2.powi(self.time);
        for (((param, grad), m), v) in model
            .matrices_mut()
            .into_iter()
            .zip(grads.matrices_mut())
            .zip(&mut self.m)
            .zip(&mut self.v)
        {
            for k in 0..param.data.len() {
                let g = grad.data[k];
                m[k] = Self::BETA_1 * m[k] + (1.0 - Self::BETA_1) * g;
                v[k] = Self::BETA_2 * v[k] + (1.0 - Self::BETA_2) * g * g;
                let m_hat = m[k] / correction_1;
                let v_hat = v[k] / correction_2;
                param.data[k] -= lr * m_hat / (v_hat.sqrt() + self.epsilon);
                grad.data[k] = 0.0;
            }
        }
    }
}

fn write_len(out: &mut Vec<u8>, len: usize, small: u8, small_max: usize, codes: [u8; 3]) {
    if len <= small_max {
        out.push(small | len as u8);
    } else if len <= 0xff && codes[0] != 0 {
        out.extend([codes[0], len as u8]);
    } else if len <= 0xffff {
        out.push(codes[1]);
        out.extend((len as u16).to_be_bytes());
    } else {
        out.push(codes[2]);
        out.extend((len as u32).to_be_bytes());
    }
}

fn write_map(out: &mut Vec<u8>, len: usize) {
    write_len(out, len, 0x80, 15, [0, 0xde, 0xdf]);
}

fn write_str(out: &mut Vec<u8>, text: &str) {
    write_len(out, text.len(), 0xa0, 31, [0xd9, 0xda, 0xdb]);
    out.extend(text.as_bytes());
}

fn write_uint(out: &mut Vec<u8>, value: usize) {
    if value <= 0x7f {
        out.push(value as u8);
    } else if value <= 0xffff {
        out.push(0xcd);
        out.extend((value as u16).to_be_bytes());
    } else {
        out.push(0xce);
        out.extend((value as u32).to_be_bytes());
    }
}

/// `{ weight: param }`, as an embedding stores its table.
fn write_weight(out: &mut Vec<u8>, matrix: &Matrix, id: &str) {
    write_map(out, 1);
    write_str(out, "weight");
    write_param(out, matrix, id, true);
}

/// `{ id, param: { bytes, shape, dtype } }`, with one dimension when `two_dimensional` is not set.
fn write_param(out: &mut Vec<u8>, matrix: &Matrix, id: &str, two_dimensional: bool) {
    write_map(out, 2);
    write_str(out, "id");
    write_str(out, id);
    write_str(out, "param");
    write_map(out, 3);
    write_str(out, "bytes");
    let len = matrix.data.len() * 4;
    if len <= 0xff {
        out.extend([0xc4, len as u8]);
    } else if len <= 0xffff {
        out.push(0xc5);
        out.extend((len as u16).to_be_bytes());
    } else {
        out.push(0xc6);
        out.extend((len as u32).to_be_bytes());
    }
    for value in &matrix.data {
        out.extend(value.to_le_bytes());
    }
    write_str(out, "shape");
    if two_dimensional {
        out.push(0x92);
        write_uint(out, matrix.rows);
        write_uint(out, matrix.cols);
    } else {
        out.push(0x91);
        write_uint(out, matrix.data.len());
    }
    write_str(out, "dtype");
    write_str(out, "F32");
}

/// A sentence's words, their tags and whether each is part of a noun phrase.
type LabeledWords = (Vec<String>, Vec<Option<UPOS>>, Vec<bool>);

struct Extracted {
    sentences: Vec<LabeledWords>,
    vocab: HashMap<String, usize>,
}

/// The sentences of CoNLL-U files, with contractions joined to the word before them, and each
/// word marked by whether it is part of a noun phrase.
fn extract_sentences(files: &[impl AsRef<Path>]) -> Extracted {
    use crate::chunker::np_extraction::locate_noun_phrases_in_sent;
    use crate::conllu_utils::iter_sentences_in_conllu;

    let mut vocab: HashMap<String, usize> = HashMap::new();
    vocab.insert("<UNK>".into(), UNK_IDX);
    let mut sentences = Vec::new();

    const CONTRACTIONS: &[&str] = &["sn't", "n't", "'ll", "'ve", "'re", "'d", "'m", "'s"];

    for file in files {
        for sent in iter_sentences_in_conllu(file) {
            let spans = locate_noun_phrases_in_sent(&sent);

            let mut original_mask = vec![false; sent.tokens.len()];
            for span in spans {
                for i in span {
                    original_mask[i] = true;
                }
            }

            let mut toks: Vec<String> = Vec::new();
            let mut tags: Vec<Option<UPOS>> = Vec::new();
            let mut mask: Vec<bool> = Vec::new();

            for (idx, tok) in sent.tokens.iter().enumerate() {
                let is_contraction = CONTRACTIONS.contains(&&tok.form[..]);
                if is_contraction && !toks.is_empty() {
                    let prev_tok = toks.pop().unwrap();
                    let prev_mask = mask.pop().unwrap();
                    toks.push(format!("{prev_tok}{}", tok.form));
                    mask.push(prev_mask || original_mask[idx]);
                } else {
                    toks.push(tok.form.clone());
                    tags.push(tok.upos.and_then(UPOS::from_conllu));
                    mask.push(original_mask[idx]);
                }
            }

            for t in &toks {
                if !vocab.contains_key(t) {
                    let next = vocab.len();
                    vocab.insert(t.clone(), next);
                }
            }

            sentences.push((toks, tags, mask));
        }
    }

    Extracted { sentences, vocab }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropout_outside_its_range_is_refused() {
        let none: [&str; 0] = [];
        for dropout in [1.0, -0.1, f32::NAN] {
            assert!(NeuralChunker::train(&none, &"missing.conllu", 8, dropout, 1, 0.01).is_err());
        }
    }

    fn small_model() -> NeuralChunker {
        let vocab: HashMap<String, usize> = ["<UNK>", "a", "cat", "sat", "down"]
            .iter()
            .enumerate()
            .map(|(i, w)| (w.to_string(), i))
            .collect();
        let mut random = Random(7);
        NeuralChunker::initial(vocab, 3, &mut random)
    }

    fn sentence(model: &NeuralChunker) -> Sentence {
        let words: Vec<String> = ["a", "cat", "sat", "down"]
            .iter()
            .map(|w| w.to_string())
            .collect();
        let tags = [Some(UPOS::DET), Some(UPOS::NOUN), Some(UPOS::VERB), None];
        model.indices(&words, &tags, vec![true, true, false, false])
    }

    /// Every weight's gradient agrees with the change in loss from nudging that weight.
    #[test]
    fn gradients_match_finite_differences() {
        let model = small_model();
        let sentence = sentence(&model);
        let mut grads = model.zeroed();
        model.accumulate(&mut grads, &sentence, None);

        let analytic: Vec<f32> = grads
            .matrices()
            .iter()
            .flat_map(|m| m.data.clone())
            .collect();
        let step = 1e-2f32;
        let mut checked = 0;
        let mut position = 0;
        let count = model.matrices().len();
        for matrix in 0..count {
            let len = model.matrices()[matrix].data.len();
            for k in 0..len {
                let expected = analytic[position + k];
                let loss_at = |delta: f32| {
                    let mut nudged = model.clone();
                    nudged.matrices_mut()[matrix].data[k] += delta;
                    let mut scratch = nudged.zeroed();
                    f64::from(nudged.accumulate(&mut scratch, &sentence, None).0)
                };
                let numeric = ((loss_at(step) - loss_at(-step)) / (2.0 * f64::from(step))) as f32;
                // Rows of words not in the sentence have no gradient at all.
                assert!(
                    (numeric - expected).abs() <= 2e-3 + 2e-2 * numeric.abs(),
                    "matrix {matrix} index {k}: analytic {expected}, numeric {numeric}"
                );
                checked += 1;
            }
            position += len;
        }
        assert!(checked > 1000);
    }

    /// Training steps on one sentence bring its loss down.
    #[test]
    fn steps_reduce_the_loss() {
        let mut model = small_model();
        let sentence = sentence(&model);
        let mut grads = model.zeroed();
        let first = model.accumulate(&mut grads.clone(), &sentence, None).0;
        let mut adam = Adam::new(&model, 1e-5);
        for _ in 0..200 {
            model.accumulate(&mut grads, &sentence, None);
            adam.step(&mut model, &mut grads, 0.01);
        }
        let last = model.accumulate(&mut model.zeroed(), &sentence, None).0;
        assert!(last < first / 10.0, "loss went from {first} to {last}");
        let words: Vec<String> = ["a", "cat", "sat", "down"]
            .iter()
            .map(|w| w.to_string())
            .collect();
        let tags = [Some(UPOS::DET), Some(UPOS::NOUN), Some(UPOS::VERB), None];
        use crate::chunker::Chunker;
        assert_eq!(
            model.chunk_sentence(&words, &tags),
            vec![true, true, false, false]
        );
    }

    /// A saved model loads back with the same outputs.
    #[test]
    fn saved_model_loads_back() {
        let model = small_model();
        let vocab = harper_json::to_vec(&model.vocab).unwrap();
        let loaded = NeuralChunker::load_from_bytes(model.model_bytes(), vocab).unwrap();
        let words: Vec<String> = ["a", "cat", "unknown"]
            .iter()
            .map(|w| w.to_string())
            .collect();
        let tags = [Some(UPOS::DET), None, Some(UPOS::ADJ)];
        assert_eq!(model.scores(&words, &tags), loaded.scores(&words, &tags));
    }
}
