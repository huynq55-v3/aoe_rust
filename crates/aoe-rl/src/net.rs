//! Policy / value MLP and the masked log-softmax.

use burn::module::Module;
use burn::nn::conv::{Conv2d, Conv2dConfig};
use burn::nn::{Linear, LinearConfig, PaddingConfig2d};
use burn::tensor::activation::{log_softmax, relu, tanh};
use burn::tensor::{Bool, Device, Tensor};

/// Logit given to forbidden actions: exp(-1e9 - lse) is exactly 0 in f32.
pub const MASKED_LOGIT: f32 = -1.0e9;

/// log-softmax over allowed actions only. `invalid` is true for forbidden actions.
pub fn masked_log_softmax(logits: Tensor<2>, invalid: Tensor<2, Bool>) -> Tensor<2> {
    log_softmax(logits.mask_fill(invalid, MASKED_LOGIT), 1)
}

/// Separate 2-layer tanh trunks for policy and value (as in common PPO baselines).
#[derive(Module, Debug)]
pub struct MlpPolicy {
    p1: Linear,
    p2: Linear,
    pi: Linear,
    v1: Linear,
    v2: Linear,
    v: Linear,
}

impl MlpPolicy {
    pub fn new(obs_dim: usize, hidden: usize, n_actions: usize, d: &Device) -> Self {
        Self {
            p1: LinearConfig::new(obs_dim, hidden).init(d),
            p2: LinearConfig::new(hidden, hidden).init(d),
            pi: LinearConfig::new(hidden, n_actions).init(d),
            v1: LinearConfig::new(obs_dim, hidden).init(d),
            v2: LinearConfig::new(hidden, hidden).init(d),
            v: LinearConfig::new(hidden, 1).init(d),
        }
    }

    /// (logits [b, n_actions], value [b]).
    pub fn forward(&self, obs: Tensor<2>) -> (Tensor<2>, Tensor<1>) {
        let [b, _] = obs.dims();
        let h = tanh(self.p2.forward(tanh(self.p1.forward(obs.clone()))));
        let g = tanh(self.v2.forward(tanh(self.v1.forward(obs))));
        (self.pi.forward(h), self.v.forward(g).reshape([b]))
    }
}

/// CNN + global MLP policy with factored heads: high-level verb logits and per-cell
/// spatial logits for building placement (`BuildBS`, `BuildBG`).
#[derive(Module, Debug)]
pub struct SpatialPolicy {
    conv1: Conv2d,
    conv2: Conv2d,
    p1: Linear,
    p2: Linear,
    pi_verb: Linear,
    pi_cond: Linear,
    conv_bs: Conv2d,
    conv_bg: Conv2d,
    v1: Linear,
    v2: Linear,
    v: Linear,
}

impl SpatialPolicy {
    const CONV_CH: usize = 24;

    pub fn new(scalar_dim: usize, grid_c: usize, hidden: usize, n_verbs: usize, d: &Device) -> Self {
        let c = Self::CONV_CH;
        let enc_dim = scalar_dim + 2 * c;
        Self {
            conv1: Conv2dConfig::new([grid_c, c], [3, 3])
                .with_padding(PaddingConfig2d::Same)
                .init(d),
            conv2: Conv2dConfig::new([c, c], [3, 3])
                .with_padding(PaddingConfig2d::Same)
                .init(d),
            p1: LinearConfig::new(enc_dim, hidden).init(d),
            p2: LinearConfig::new(hidden, hidden).init(d),
            pi_verb: LinearConfig::new(hidden, n_verbs).init(d),
            pi_cond: LinearConfig::new(hidden, c).init(d),
            conv_bs: Conv2dConfig::new([c, 1], [1, 1])
                .with_padding(PaddingConfig2d::Valid)
                .init(d),
            conv_bg: Conv2dConfig::new([c, 1], [1, 1])
                .with_padding(PaddingConfig2d::Valid)
                .init(d),
            v1: LinearConfig::new(enc_dim, hidden).init(d),
            v2: LinearConfig::new(hidden, hidden).init(d),
            v: LinearConfig::new(hidden, 1).init(d),
        }
    }

    /// `(verb_logits [B, N_VERBS], bs_logits [B, H*W], bg_logits [B, H*W], value [B])`.
    pub fn forward(&self, scalars: Tensor<2>, grid: Tensor<4>) -> (Tensor<2>, Tensor<2>, Tensor<2>, Tensor<1>) {
        let [b, _, h_dim, w_dim] = grid.dims();
        let cells = h_dim * w_dim;
        let f = relu(self.conv2.forward(relu(self.conv1.forward(grid))));
        let flat = f.clone().flatten::<3>(2, 3);
        let pool_mean = flat.clone().mean_dim(2).reshape([b, Self::CONV_CH]);
        let pool_max = flat.max_dim(2).reshape([b, Self::CONV_CH]);
        let enc = Tensor::cat(vec![scalars, pool_mean, pool_max], 1);

        let ph = tanh(self.p2.forward(tanh(self.p1.forward(enc.clone()))));
        let vh = tanh(self.v2.forward(tanh(self.v1.forward(enc))));

        let verb_lg = self.pi_verb.forward(ph.clone());
        let cond = self.pi_cond.forward(ph).reshape([b, Self::CONV_CH, 1, 1]);
        let sp = relu(f + cond);
        let bs_lg = self.conv_bs.forward(sp.clone()).reshape([b, cells]);
        let bg_lg = self.conv_bg.forward(sp).reshape([b, cells]);
        let val = self.v.forward(vh).reshape([b]);
        (verb_lg, bs_lg, bg_lg, val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use burn::tensor::TensorData;

    #[test]
    fn masked_log_softmax_hand_computed() {
        let d = Device::flex();
        let logits = Tensor::<2>::from_data(TensorData::new(vec![1.0f32, 2.0, 3.0], [1, 3]), &d);
        let inv = Tensor::<2, Bool>::from_data(TensorData::new(vec![false, true, false], [1, 3]), &d);
        let lp = masked_log_softmax(logits, inv).into_data().try_to_vec::<f32>().unwrap();
        // lse over {1, 3} = 3 + ln(1 + e^-2) = 3.126928
        let lse = 3.0f32 + (1.0 + (-2.0f32).exp()).ln();
        assert!((lp[0] - (1.0 - lse)).abs() < 1e-5, "{lp:?}");
        assert!((lp[2] - (3.0 - lse)).abs() < 1e-5, "{lp:?}");
        assert_eq!(lp[1].exp(), 0.0, "masked action must have probability 0");
        assert!((lp[0].exp() + lp[2].exp() - 1.0).abs() < 1e-6);
    }
}
