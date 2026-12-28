use harper_collections::HashSet;

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::corpus::{GROUPS, SplitMix};
use crate::ranker::{
    CONTEXT_RADIUS, CONTEXT_SLOTS, ContextRanker, ContextRankerConfig, PAD_IDX, UNK_IDX,
    combined_score, is_known_word,
};

const REJECTED_LOGIT: f32 = -1e4;

/// One typo in one sentence, with every spelling candidate that Harper proposes for it.
#[derive(Clone, Debug, PartialEq)]
pub struct RankerExample {
    pub group: u8,
    pub sentence_hash: u64,
    pub left: [u16; CONTEXT_RADIUS],
    pub right: [u16; CONTEXT_RADIUS],
    /// The position of the right word in `candidates`.
    pub target: u8,
    /// Word id and spelling score, in Harper's current order.
    pub candidates: Vec<(u16, i16)>,
}

impl RankerExample {
    pub fn write_to(&self, writer: &mut impl Write) -> io::Result<()> {
        writer.write_all(&[self.group, self.target, self.candidates.len() as u8])?;
        writer.write_all(&self.sentence_hash.to_le_bytes())?;
        for id in self.left.iter().chain(&self.right) {
            writer.write_all(&id.to_le_bytes())?;
        }
        for (id, score) in &self.candidates {
            writer.write_all(&id.to_le_bytes())?;
            writer.write_all(&score.to_le_bytes())?;
        }
        Ok(())
    }

    pub fn read_from(reader: &mut impl Read) -> io::Result<Option<Self>> {
        let mut head = [0u8; 3];
        match reader.read_exact(&mut head) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(err) => return Err(err),
        }
        let [group, target, count] = head;

        let mut hash = [0u8; 8];
        reader.read_exact(&mut hash)?;

        let mut context = [0u8; CONTEXT_RADIUS * 4];
        reader.read_exact(&mut context)?;
        let ids: Vec<u16> = context
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();

        let mut items = vec![0u8; count as usize * 4];
        reader.read_exact(&mut items)?;
        let candidates = items
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| {
                (
                    u16::from_le_bytes([b[0], b[1]]),
                    i16::from_le_bytes([b[2], b[3]]),
                )
            })
            .collect();

        Ok(Some(Self {
            group,
            sentence_hash: u64::from_le_bytes(hash),
            left: ids[..CONTEXT_RADIUS].try_into().unwrap(),
            right: ids[CONTEXT_RADIUS..].try_into().unwrap(),
            target,
            candidates,
        }))
    }

    /// The word ids by context slot.
    fn context(&self) -> [u16; CONTEXT_SLOTS] {
        std::array::from_fn(|slot| {
            if slot < CONTEXT_RADIUS {
                self.left[slot]
            } else {
                self.right[slot - CONTEXT_RADIUS]
            }
        })
    }

    fn has_known_context(&self) -> bool {
        self.context().iter().any(|id| is_known_word(*id))
    }
}

pub fn read_vocabulary(path: impl AsRef<Path>) -> io::Result<Vec<String>> {
    Ok(harper_json::from_slice(&std::fs::read(path)?)?)
}

/// Read every `.bin` shard in a directory, in file name order.
pub fn read_examples(dir: impl AsRef<Path>) -> io::Result<Vec<RankerExample>> {
    let mut shards: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    shards.retain(|path| path.extension().is_some_and(|ext| ext == "bin"));
    shards.sort();

    let mut examples = Vec::new();
    for shard in shards {
        let mut reader = BufReader::with_capacity(1 << 20, File::open(shard)?);
        while let Some(example) = RankerExample::read_from(&mut reader)? {
            examples.push(example);
        }
    }

    Ok(examples)
}

#[derive(Clone, Debug)]
pub struct TrainingOptions {
    pub epochs: usize,
    pub learning_rate: f64,
    pub batch_size: usize,
    /// The right word and the hardest wrong candidates, per example.
    pub candidates_per_example: usize,
    pub seed: u64,
}

/// Fixed-width training rows: the context, then the right word, then wrong candidates.
struct TrainingRows {
    rows: Vec<u16>,
    width: usize,
}

impl TrainingRows {
    fn new(train: Vec<RankerExample>, held_out: &HashSet<u64>, candidates: usize) -> Self {
        let width = CONTEXT_SLOTS + candidates;
        let mut seen = HashSet::with_capacity_and_hasher(train.len(), Default::default());
        let mut rows = Vec::with_capacity(train.len() * width);

        for example in train {
            if held_out.contains(&example.sentence_hash)
                || !seen.insert(example.sentence_hash)
                || !example.has_known_context()
            {
                continue;
            }

            let target = example.target as usize;
            let start = rows.len();
            rows.extend(example.context());
            rows.push(example.candidates[target].0);
            rows.extend(
                example
                    .candidates
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != target)
                    .map(|(_, (id, _))| *id)
                    .take(candidates - 1),
            );
            rows.resize(start + width, PAD_IDX as u16);
        }

        Self { rows, width }
    }

    fn len(&self) -> usize {
        self.rows.len() / self.width
    }

    /// The context and the candidates of one row.
    fn row(&self, index: u32) -> (&[u16], &[u16]) {
        let row = &self.rows[index as usize * self.width..][..self.width];
        row.split_at(CONTEXT_SLOTS)
    }
}

/// The trained values: a vector per word, a weight per word and a weight per context slot.
///
/// The context of an example is the sum of its words' vectors, each scaled by its word's weight
/// and its slot's weight. A candidate's logit is its vector's dot product with that sum; the
/// loss is the negative log of the right candidate's softmax share.
#[derive(Clone, Debug)]
struct Table {
    dimensions: usize,
    vectors: Vec<f32>,
    word_weights: Vec<f32>,
    slot_weights: Vec<f32>,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Table {
    fn new(vocab_len: usize, dimensions: usize, random: &mut SplitMix) -> Self {
        Self {
            dimensions,
            vectors: (0..vocab_len * dimensions)
                .map(|_| random.normal(0.1))
                .collect(),
            word_weights: vec![1.0; vocab_len],
            slot_weights: vec![1.0; CONTEXT_SLOTS],
        }
    }

    fn zeroed(&self) -> Self {
        Self {
            dimensions: self.dimensions,
            vectors: vec![0.0; self.vectors.len()],
            word_weights: vec![0.0; self.word_weights.len()],
            slot_weights: vec![0.0; self.slot_weights.len()],
        }
    }

    fn parts_mut(&mut self) -> [&mut Vec<f32>; 3] {
        [
            &mut self.vectors,
            &mut self.word_weights,
            &mut self.slot_weights,
        ]
    }

    fn vector(&self, id: u16) -> &[f32] {
        &self.vectors[id as usize * self.dimensions..][..self.dimensions]
    }

    /// Adds `scale` times the gradient of one row's loss to `grads` and returns that loss.
    /// Padding in the context adds nothing; padded candidates get a fixed, very low logit.
    fn accumulate(
        &self,
        grads: &mut Table,
        context: &[u16],
        candidates: &[u16],
        scale: f32,
    ) -> f32 {
        let d = self.dimensions;
        let mut sum = vec![0.0f32; d];
        for (slot, &id) in context.iter().enumerate() {
            if id as usize == PAD_IDX {
                continue;
            }
            let factor = self.word_weights[id as usize] * self.slot_weights[slot];
            for (s, e) in sum.iter_mut().zip(self.vector(id)) {
                *s += e * factor;
            }
        }

        let logits: Vec<f32> = candidates
            .iter()
            .map(|&id| {
                if id as usize == PAD_IDX {
                    REJECTED_LOGIT
                } else {
                    dot(self.vector(id), &sum)
                }
            })
            .collect();
        let max = logits.iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b));
        let log_total = max + logits.iter().map(|z| (z - max).exp()).sum::<f32>().ln();
        let loss = log_total - logits[0];

        let mut d_sum = vec![0.0f32; d];
        for (k, &id) in candidates.iter().enumerate() {
            if id as usize == PAD_IDX {
                continue;
            }
            let share = (logits[k] - log_total).exp();
            let d_logit = (share - if k == 0 { 1.0 } else { 0.0 }) * scale;
            let row = id as usize * d;
            for j in 0..d {
                grads.vectors[row + j] += d_logit * sum[j];
                d_sum[j] += d_logit * self.vectors[row + j];
            }
        }

        for (slot, &id) in context.iter().enumerate() {
            if id as usize == PAD_IDX {
                continue;
            }
            let (word_weight, slot_weight) =
                (self.word_weights[id as usize], self.slot_weights[slot]);
            let along = dot(&d_sum, self.vector(id));
            grads.word_weights[id as usize] += slot_weight * along;
            grads.slot_weights[slot] += word_weight * along;
            let row = id as usize * d;
            for j in 0..d {
                grads.vectors[row + j] += d_sum[j] * word_weight * slot_weight;
            }
        }

        loss
    }

    /// The bytes of `table.bin`, with each value of the table reduced to one `i8`.
    fn encode(&self) -> Vec<u8> {
        let dimensions = self.dimensions;
        let rows = &self.vectors;
        let limit = rows[dimensions * (PAD_IDX + 1)..]
            .iter()
            .fold(0f32, |limit, value| limit.max(value.abs()));

        limit
            .to_le_bytes()
            .into_iter()
            .chain(
                self.slot_weights
                    .iter()
                    .flat_map(|weight| weight.to_le_bytes()),
            )
            .chain(
                self.word_weights
                    .iter()
                    .flat_map(|weight| weight.to_le_bytes()),
            )
            .chain(rows.iter().enumerate().map(|(position, value)| {
                if position / dimensions == PAD_IDX {
                    0
                } else {
                    (value / limit * i8::MAX as f32).round() as i8 as u8
                }
            }))
            .collect()
    }
}

/// Adam, applied to every value of the table at each step.
struct Adam {
    m: Vec<Vec<f32>>,
    v: Vec<Vec<f32>>,
    time: i32,
    epsilon: f32,
}

impl Adam {
    const BETA_1: f32 = 0.9;
    const BETA_2: f32 = 0.999;

    fn new(table: &mut Table, epsilon: f32) -> Self {
        let zeros: Vec<Vec<f32>> = table
            .parts_mut()
            .iter()
            .map(|p| vec![0.0; p.len()])
            .collect();
        Self {
            m: zeros.clone(),
            v: zeros,
            time: 0,
            epsilon,
        }
    }

    /// Moves every value by its gradient's adaptive step, then clears the gradients.
    fn step(&mut self, table: &mut Table, grads: &mut Table, lr: f32) {
        self.time += 1;
        let correction_1 = 1.0 - Self::BETA_1.powi(self.time);
        let correction_2 = 1.0 - Self::BETA_2.powi(self.time);
        for (((param, grad), m), v) in table
            .parts_mut()
            .into_iter()
            .zip(grads.parts_mut())
            .zip(&mut self.m)
            .zip(&mut self.v)
        {
            for k in 0..param.len() {
                let g = grad[k];
                m[k] = Self::BETA_1 * m[k] + (1.0 - Self::BETA_1) * g;
                v[k] = Self::BETA_2 * v[k] + (1.0 - Self::BETA_2) * g * g;
                param[k] -=
                    lr * (m[k] / correction_1) / ((v[k] / correction_2).sqrt() + self.epsilon);
                grad[k] = 0.0;
            }
        }
    }
}

/// Shuffles in place, the same way for the same generator state.
fn shuffle(order: &mut [u32], random: &mut SplitMix) {
    for i in (1..order.len()).rev() {
        order.swap(i, random.below(i + 1));
    }
}

/// Train the table on the examples that [`crate::prepare`] wrote to `data`, save it to `output`,
/// and report its accuracy on the tuning and test splits.
pub fn train(
    data: &Path,
    output: &Path,
    dimensions: usize,
    options: &TrainingOptions,
) -> io::Result<()> {
    let words = read_vocabulary(data.join("vocab.json"))?;
    let train = read_examples(data.join("train"))?;
    let tuning = read_examples(data.join("tuning"))?;
    let test = read_examples(data.join("test"))?;

    train_context_ranker(train, &tuning, &test, &words, dimensions, options, output);

    Ok(())
}

fn train_context_ranker(
    train: Vec<RankerExample>,
    tuning: &[RankerExample],
    test: &[RankerExample],
    words: &[String],
    dimensions: usize,
    options: &TrainingOptions,
    output: &Path,
) -> ContextRanker {
    let held_out: HashSet<u64> = tuning
        .iter()
        .chain(test)
        .map(|example| example.sentence_hash)
        .collect();

    let total = train.len();
    let rows = TrainingRows::new(train, &held_out, options.candidates_per_example);
    println!(
        "{} of {total} train examples remain after filters",
        rows.len()
    );

    let mut random = SplitMix::new(options.seed);
    let mut model = Table::new(words.len(), dimensions, &mut random);
    let mut grads = model.zeroed();
    let mut optimizer = Adam::new(&mut model, 1e-8);
    let mut order: Vec<u32> = (0..rows.len() as u32).collect();

    let mut ranker = None;

    for epoch in 1..=options.epochs {
        shuffle(&mut order, &mut random);

        let started = Instant::now();
        let mut window_loss = 0.0;
        let mut window_batches = 0;

        for (batch_no, indices) in order.chunks(options.batch_size).enumerate() {
            // The loss is the mean over the batch.
            let scale = 1.0 / indices.len() as f32;
            let mut loss = 0.0f32;
            for &index in indices {
                let (context, candidates) = rows.row(index);
                loss += model.accumulate(&mut grads, context, candidates, scale) * scale;
            }

            window_loss += f64::from(loss);
            window_batches += 1;

            optimizer.step(&mut model, &mut grads, options.learning_rate as f32);

            if (batch_no + 1) % 200 == 0 {
                let done = (batch_no + 1) * options.batch_size;
                println!(
                    "epoch {epoch} examples {done}/{} loss {:.4} rate {:.0}/s",
                    rows.len(),
                    window_loss / window_batches as f64,
                    done as f64 / started.elapsed().as_secs_f64(),
                );
                window_loss = 0.0;
                window_batches = 0;
            }
        }

        let mut epoch_ranker = ContextRanker::from_parts(
            words,
            model.encode().into(),
            ContextRankerConfig {
                dimensions,
                spelling_weight: 0.0,
            },
        );

        let report = evaluate_context_ranker(
            &epoch_ranker,
            tuning,
            (epoch == options.epochs).then_some(test),
        );
        epoch_ranker.set_spelling_weight(report.spelling_weight);
        epoch_ranker.save_to(output);

        println!(
            "epoch {epoch} finished in {:.0}s",
            started.elapsed().as_secs_f64()
        );
        println!("{report}");

        ranker = Some(epoch_ranker);
    }

    ranker.expect("training needs at least one epoch")
}

/// A held-out example with the fit of each candidate.
struct ScoredExample<'a> {
    example: &'a RankerExample,
    fits: Option<Vec<f32>>,
}

fn score_examples<'a>(
    ranker: &ContextRanker,
    examples: &'a [RankerExample],
) -> Vec<ScoredExample<'a>> {
    examples
        .iter()
        .map(|example| ScoredExample {
            example,
            fits: example.has_known_context().then(|| {
                ranker.fits(
                    &example.context(),
                    example.candidates.iter().map(|(id, _)| *id),
                )
            }),
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Method {
    Current,
    Frequency,
    Table { spelling: f32 },
}

fn frequency_rank(id: u16) -> u32 {
    if id as usize == UNK_IDX {
        u32::MAX
    } else {
        id as u32
    }
}

fn order_for(scored: &ScoredExample, method: Method) -> Vec<usize> {
    let candidates = &scored.example.candidates;
    let mut order: Vec<usize> = (0..candidates.len()).collect();

    match (method, &scored.fits) {
        (Method::Frequency, _) => {
            order.sort_by_key(|i| (candidates[*i].1, frequency_rank(candidates[*i].0)));
        }
        (Method::Table { spelling }, Some(fits)) => {
            let scores: Vec<f32> = fits
                .iter()
                .zip(candidates)
                .map(|(fit, (_, score))| combined_score(*fit, *score as i32, spelling))
                .collect();
            order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]));
        }
        _ => {}
    }

    order
}

#[derive(Clone, Copy, Debug, Default)]
struct Accuracy {
    total: usize,
    first: usize,
    in_three: usize,
}

impl Accuracy {
    fn add(&mut self, order: &[usize], target: usize) {
        self.total += 1;
        self.first += usize::from(order.first() == Some(&target));
        self.in_three += usize::from(order.iter().take(3).any(|i| *i == target));
    }

    fn first_pct(&self) -> f64 {
        100.0 * self.first as f64 / self.total.max(1) as f64
    }

    fn in_three_pct(&self) -> f64 {
        100.0 * self.in_three as f64 / self.total.max(1) as f64
    }
}

/// Accuracy over all examples, then one entry per group.
fn measure(scored: &[ScoredExample], method: Method) -> Vec<Accuracy> {
    let mut results = vec![Accuracy::default(); GROUPS.len() + 1];

    for item in scored {
        let order = order_for(item, method);
        let target = item.example.target as usize;
        results[0].add(&order, target);
        results[item.example.group as usize + 1].add(&order, target);
    }

    results
}

fn best_spelling_weight(scored: &[ScoredExample]) -> f32 {
    const SPELLING: [f32; 10] = [0.0, 0.05, 0.1, 0.15, 0.2, 0.3, 0.5, 0.75, 1.0, 1.5];

    SPELLING
        .into_iter()
        .map(|spelling| {
            (
                spelling,
                measure(scored, Method::Table { spelling })[0].first,
            )
        })
        .fold(
            (0.0, 0),
            |best, next| if next.1 > best.1 { next } else { best },
        )
        .0
}

fn report_table(title: &str, scored: &[ScoredExample], methods: &[(&str, Method)]) -> String {
    let mut out = format!("{title}\n");
    let results: Vec<_> = methods
        .iter()
        .map(|(name, method)| (*name, measure(scored, *method)))
        .collect();

    for row in 0..=GROUPS.len() {
        let label = if row == 0 {
            "All"
        } else {
            GROUPS[row - 1].name
        };
        out += &format!("  {label} (n={})\n", results[0].1[row].total);
        for (name, accuracy) in &results {
            out += &format!(
                "    {name:<12} first {:6.2}%  in top 3 {:6.2}%\n",
                accuracy[row].first_pct(),
                accuracy[row].in_three_pct(),
            );
        }
    }

    out
}

/// Tune the spelling weight on `tuning`, report it, and also report `test` if it is present.
fn evaluate_context_ranker(
    ranker: &ContextRanker,
    tuning: &[RankerExample],
    test: Option<&[RankerExample]>,
) -> EvaluationReport {
    let tuning_scored = score_examples(ranker, tuning);
    let spelling_weight = best_spelling_weight(&tuning_scored);

    let methods = [
        ("current", Method::Current),
        ("frequency", Method::Frequency),
        (
            "table",
            Method::Table {
                spelling: spelling_weight,
            },
        ),
    ];

    let mut text = format!("best spelling_weight {spelling_weight}\n");
    text += &report_table("Tuning split", &tuning_scored, &methods);

    if let Some(test) = test {
        text += &report_table("Test split", &score_examples(ranker, test), &methods);
    }

    EvaluationReport {
        spelling_weight,
        text,
    }
}

pub struct EvaluationReport {
    pub spelling_weight: f32,
    pub text: String,
}

impl std::fmt::Display for EvaluationReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::{Adam, CONTEXT_RADIUS, CONTEXT_SLOTS, PAD_IDX, RankerExample, SplitMix, Table};

    #[test]
    fn example_round_trips() {
        let example = RankerExample {
            group: 3,
            sentence_hash: 0xDEAD_BEEF,
            left: [7; CONTEXT_RADIUS],
            right: [9; CONTEXT_RADIUS],
            target: 1,
            candidates: vec![(11, -4), (12, 6)],
        };

        let mut bytes = Vec::new();
        example.write_to(&mut bytes).unwrap();

        let mut reader = bytes.as_slice();
        assert_eq!(
            RankerExample::read_from(&mut reader).unwrap(),
            Some(example)
        );
        assert_eq!(RankerExample::read_from(&mut reader).unwrap(), None);
    }

    #[test]
    fn table_gradients_match_finite_differences() {
        let mut random = SplitMix::new(5);
        let table = Table::new(12, 4, &mut random);
        let mut context = [PAD_IDX as u16; CONTEXT_SLOTS];
        context[0] = 4;
        context[3] = 7;
        context[CONTEXT_RADIUS] = 4;
        context[CONTEXT_SLOTS - 1] = 9;
        let candidates = [5u16, 6, 11, PAD_IDX as u16];

        let mut grads = table.zeroed();
        table.accumulate(&mut grads, &context, &candidates, 0.5);

        let loss = |t: &Table| {
            let mut scratch = t.zeroed();
            f64::from(t.accumulate(&mut scratch, &context, &candidates, 0.5)) * 0.5
        };
        let step = 1e-2f32;
        for part in 0..3 {
            let len = table.clone().parts_mut()[part].len();
            for k in 0..len {
                let mut up = table.clone();
                up.parts_mut()[part][k] += step;
                let mut down = table.clone();
                down.parts_mut()[part][k] -= step;
                let numeric = ((loss(&up) - loss(&down)) / (2.0 * f64::from(step))) as f32;
                let analytic = grads.clone().parts_mut()[part][k];
                assert!(
                    (numeric - analytic).abs() <= 1e-3 + 1e-2 * numeric.abs(),
                    "part {part} index {k}: analytic {analytic}, numeric {numeric}"
                );
            }
        }
    }

    #[test]
    fn training_steps_reduce_the_loss() {
        let mut random = SplitMix::new(9);
        let mut table = Table::new(12, 4, &mut random);
        let context = [3u16; CONTEXT_SLOTS];
        let candidates = [5u16, 6, 7];
        let mut grads = table.zeroed();
        let first = table.accumulate(&mut table.zeroed(), &context, &candidates, 1.0);
        let mut adam = Adam::new(&mut table, 1e-8);
        for _ in 0..100 {
            table.accumulate(&mut grads, &context, &candidates, 1.0);
            adam.step(&mut table, &mut grads, 0.05);
        }
        let last = table.accumulate(&mut table.zeroed(), &context, &candidates, 1.0);
        assert!(last < first / 10.0, "loss went from {first} to {last}");
    }

    #[test]
    fn context_keeps_the_left_side_first() {
        let mut left = [0; CONTEXT_RADIUS];
        let mut right = [0; CONTEXT_RADIUS];
        left[CONTEXT_RADIUS - 1] = 5;
        right[0] = 6;

        let example = RankerExample {
            group: 0,
            sentence_hash: 0,
            left,
            right,
            target: 0,
            candidates: vec![],
        };

        let context = example.context();
        assert_eq!(context[CONTEXT_RADIUS - 1], 5);
        assert_eq!(context[CONTEXT_RADIUS], 6);
    }
}
