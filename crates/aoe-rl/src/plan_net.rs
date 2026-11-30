//! A net that guesses the push planner's scores (`hunt_group::plan_ways`) from what it sees
//! at a pick (`hunt_group::plan_features`), to stand in for most of the tries on clones.

use burn::module::Module;
use burn::nn::{Linear, LinearConfig};
use burn::tensor::activation::relu;
use burn::tensor::{Device, Tensor};

/// Two ReLU layers; per way a guessed score (less the walk home now) and a logit that the
/// villager can get round for it.
#[derive(Module, Debug)]
pub struct PlanNet {
    l1: Linear,
    l2: Linear,
    score: Linear,
    ok: Linear,
}

impl PlanNet {
    pub fn new(inputs: usize, hidden: usize, ways: usize, d: &Device) -> Self {
        Self {
            l1: LinearConfig::new(inputs, hidden).init(d),
            l2: LinearConfig::new(hidden, hidden).init(d),
            score: LinearConfig::new(hidden, ways).init(d),
            ok: LinearConfig::new(hidden, ways).init(d),
        }
    }

    /// (scores [b, ways], can-get-round logits [b, ways]).
    pub fn forward(&self, x: Tensor<2>) -> (Tensor<2>, Tensor<2>) {
        let h = relu(self.l2.forward(relu(self.l1.forward(x))));
        (self.score.forward(h.clone()), self.ok.forward(h))
    }
}

/// `PlanNet`'s weights as plain arrays, for the env's threads to run it without burn
/// (shared, no device): a few hundred thousand multiply-adds per pick.
#[derive(Clone, Debug)]
pub struct PlanMlp {
    /// Per layer: weights [inputs × outputs] (row-major, as burn's `Linear`), biases, inputs.
    layers: [(Vec<f32>, Vec<f32>, usize); 4],
}

fn plain(l: &Linear) -> (Vec<f32>, Vec<f32>, usize) {
    let w = l.weight.val();
    let [i, _] = w.dims();
    let b = l.bias.as_ref().map(|b| b.val().into_data().try_to_vec::<f32>().unwrap()).unwrap_or_default();
    (w.into_data().try_to_vec::<f32>().unwrap(), b, i)
}

impl PlanMlp {
    pub fn from_net(n: &PlanNet) -> Self {
        Self { layers: [plain(&n.l1), plain(&n.l2), plain(&n.score), plain(&n.ok)] }
    }

    /// Loads a `PlanNet` saved by train_plan.
    pub fn load(path: &str, inputs: usize, hidden: usize, ways: usize) -> Self {
        let d = Device::flex();
        Self::from_net(&PlanNet::new(inputs, hidden, ways, &d).load_file(path))
    }

    fn layer(&self, k: usize, x: &[f32], relu: bool) -> Vec<f32> {
        let (w, b, n_in) = &self.layers[k];
        let n_out = b.len();
        let mut y = b.clone();
        for (i, &xi) in x.iter().enumerate().take(*n_in) {
            if xi == 0.0 {
                continue;
            }
            let row = &w[i * n_out..(i + 1) * n_out];
            for (yo, wo) in y.iter_mut().zip(row) {
                *yo += xi * wo;
            }
        }
        if relu {
            y.iter_mut().for_each(|v| *v = v.max(0.0));
        }
        y
    }

    /// (guessed scores, can-get-round logits), one per way.
    pub fn forward(&self, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let h = self.layer(1, &self.layer(0, x, true), true);
        (self.layer(2, &h, false), self.layer(3, &h, false))
    }
}
