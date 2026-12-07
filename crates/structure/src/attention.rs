//! Evaluate one attention row at a time without materializing gathered key
//! and value tensors of shape [batch, head, position, neighbor, channel].

use std::sync::atomic::{AtomicPtr, Ordering};

use ort::operator::{ComputeContext, Kernel, KernelContext, Operator, OperatorDomain, OperatorInput, OperatorOutput};
use ort::value::TensorElementType::{Float32, Int64};
use ort::{Error, Result};

// The Harmonix models have 12 channels per head and 5 or 5×5 neighbors.
const HEAD_WIDTH: usize = 12;
const MAX_NEIGHBORS: usize = 25;
const ROWS_PER_JOB: usize = 256;

pub fn domain() -> Result<OperatorDomain> {
    OperatorDomain::new("studio.synkopa")?.add(Attention)
}

struct Attention;

impl Operator for Attention {
    type Kernel<'attr> = Self;

    fn name(&self) -> &str {
        "NeighborhoodAttention"
    }

    fn inputs(&self) -> impl IntoIterator<Item = OperatorInput> {
        [Float32, Float32, Float32, Float32, Int64, Int64].map(OperatorInput::required)
    }

    fn outputs(&self) -> impl IntoIterator<Item = OperatorOutput> {
        [OperatorOutput::required(Float32)]
    }

    fn create_kernel<'attr>(&self, _: &KernelContext<'attr>) -> Result<Self::Kernel<'attr>> {
        Ok(Self)
    }
}

impl Kernel for Attention {
    fn compute(&mut self, ctx: &ComputeContext) -> Result<()> {
        let input = |index| ctx.input(index)?.ok_or_else(|| Error::new("missing neighborhood attention input"));
        let (query, key, value, bias, keys, offsets) = (input(0)?, input(1)?, input(2)?, input(3)?, input(4)?, input(5)?);
        let (shape, query) = query.try_extract_tensor::<f32>()?;
        let (key_shape, key) = key.try_extract_tensor::<f32>()?;
        let (value_shape, value) = value.try_extract_tensor::<f32>()?;
        let (bias_shape, bias) = bias.try_extract_tensor::<f32>()?;
        let (keys_shape, keys) = keys.try_extract_tensor::<i64>()?;
        let (offsets_shape, offsets) = offsets.try_extract_tensor::<i64>()?;
        let [rows, neighbors] = **keys_shape else {
            return Err(Error::new("invalid neighborhood attention index shape"));
        };
        let [heads, bias_width] = **bias_shape else {
            return Err(Error::new("invalid neighborhood attention bias shape"));
        };
        if !matches!(shape.len(), 4 | 5)
            || shape[0] < 1
            || shape[1] != heads
            || shape[shape.len() - 1] != HEAD_WIDTH as i64
            || **shape != **key_shape
            || **shape != **value_shape
            || **keys_shape != **offsets_shape
            || rows < 1
            || !(1..=MAX_NEIGHBORS as i64).contains(&neighbors)
            || heads < 1
            || bias_width < 1
            || shape[2..shape.len() - 1].iter().product::<i64>() != rows
            || keys.iter().any(|&i| i < 0 || i >= rows)
            || offsets.iter().any(|&i| i < 0 || i >= bias_width)
        {
            return Err(Error::new("invalid neighborhood attention dimensions or indices"));
        }
        let (rows, neighbors, heads, bias_width) = (rows as usize, neighbors as usize, heads as usize, bias_width as usize);
        let query = query.as_chunks::<HEAD_WIDTH>().0;
        let key = key.as_chunks::<HEAD_WIDTH>().0;
        let value = value.as_chunks::<HEAD_WIDTH>().0;
        let mut output = ctx.output(0, shape.to_vec())?.ok_or_else(|| Error::new("missing neighborhood attention output"))?;
        let (output_shape, output) = output.try_extract_tensor_mut::<f32>()?;
        if **output_shape != **shape {
            return Err(Error::new("invalid neighborhood attention output shape"));
        }
        let output = output.as_chunks_mut::<HEAD_WIDTH>().0;
        let output_start = AtomicPtr::new(output.as_mut_ptr());
        let jobs_per_head = rows.div_ceil(ROWS_PER_JOB);
        ctx.par_for(output.len() / rows * jobs_per_head, 0, |job| {
            let head_index = job / jobs_per_head;
            let base = head_index * rows;
            let head = head_index % heads;
            let first = (job % jobs_per_head) * ROWS_PER_JOB;
            let end = (first + ROWS_PER_JOB).min(rows);
            // ORT joins the workers before returning. Each job writes its own
            // nonoverlapping output range, within the allocation above.
            let output = unsafe { std::slice::from_raw_parts_mut(output_start.load(Ordering::Relaxed).add(base + first), end - first) };
            let key = &key[base..base + rows];
            let value = &value[base..base + rows];
            let bias = &bias[head * bias_width..][..bias_width];
            for (position, result) in (first..end).zip(output) {
                let first_neighbor = position * neighbors;
                let range = first_neighbor..first_neighbor + neighbors;
                *result = attention_row(&query[base + position], key, value, bias, &keys[range.clone()], &offsets[range]);
            }
        })
    }
}

#[inline]
fn attention_row(
    query: &[f32; HEAD_WIDTH],
    key: &[[f32; HEAD_WIDTH]],
    value: &[[f32; HEAD_WIDTH]],
    bias: &[f32],
    keys: &[i64],
    offsets: &[i64],
) -> [f32; HEAD_WIDTH] {
    let mut weights = [0.0; MAX_NEIGHBORS];
    let weights = &mut weights[..keys.len()];
    let mut peak = f32::NEG_INFINITY;
    for ((weight, &key_index), &offset) in weights.iter_mut().zip(keys).zip(offsets) {
        let k = &key[key_index as usize];
        let dot = (0..HEAD_WIDTH).map(|channel| query[channel] * k[channel]).sum::<f32>();
        *weight = dot + bias[offset as usize];
        peak = peak.max(*weight);
    }
    let mut total = 0.0;
    for weight in &mut *weights {
        *weight = (*weight - peak).exp();
        total += *weight;
    }
    let inverse = total.recip();
    let mut row = [0.0; HEAD_WIDTH];
    for (&weight, &key_index) in weights.iter().zip(keys) {
        let weighted = weight * inverse;
        let v = &value[key_index as usize];
        for channel in 0..HEAD_WIDTH {
            row[channel] += weighted * v[channel];
        }
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_supplied_window_and_bias_with_stable_softmax() {
        let mut query = [0.0; HEAD_WIDTH];
        query[0] = 100.0;
        let keys = [[1.0; HEAD_WIDTH], [90.0; HEAD_WIDTH], [1.0; HEAD_WIDTH]];
        let values = [[1.0; HEAD_WIDTH], [90.0; HEAD_WIDTH], [4.0; HEAD_WIDTH]];
        let result = attention_row(&query, &keys, &values, &[2.0_f32.ln(), 0.0], &[2, 0], &[0, 1]);
        for channel in result {
            assert!((channel - 3.0).abs() < 1e-5, "{channel}");
        }
    }
}
