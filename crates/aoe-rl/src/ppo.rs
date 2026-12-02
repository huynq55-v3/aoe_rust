//! PPO (clipped surrogate, GAE, masked categorical actions) on burn.

use crate::gae::{explained_variance, gae};
use crate::net::{MlpPolicy, masked_log_softmax};
use crate::rng::Rng;
use crate::vecenv::{Episode, VecEnv};
use burn::module::Module;
use burn::optim::{AdamConfig, GradientsParams, ModuleOptimizer};
use burn::tensor::{Bool, Device, Int, Tensor, TensorData};

#[derive(Debug, Clone)]
pub struct PpoConfig {
    pub n_steps: usize,
    pub epochs: usize,
    pub minibatch: usize,
    pub lr: f64,
    pub gamma: f32,
    pub lam: f32,
    pub clip: f32,
    pub vf_coef: f32,
    pub ent_coef: f32,
    pub max_grad_norm: f32,
    pub hidden: usize,
    pub seed: u64,
    /// Fixed logit offsets added in both acting and training (same distribution in both,
    /// so PPO stays consistent). E.g. a positive value on "keep going" makes the untrained
    /// policy let the engine finish what it started.
    pub logit_prior: Vec<f32>,
}

impl Default for PpoConfig {
    /// Stable-Baselines3 PPO defaults.
    fn default() -> Self {
        Self {
            n_steps: 256,
            epochs: 10,
            minibatch: 64,
            lr: 3e-4,
            gamma: 0.99,
            lam: 0.95,
            clip: 0.2,
            vf_coef: 0.5,
            ent_coef: 0.0,
            max_grad_norm: 0.5,
            hidden: 64,
            seed: 0,
            logit_prior: Vec::new(),
        }
    }
}

/// -mean(min(r A, clip(r, 1-eps, 1+eps) A)), r = exp(new_logp - old_logp).
pub fn clipped_policy_loss(new_logp: Tensor<1>, old_logp: Tensor<1>, adv: Tensor<1>, clip: f32) -> Tensor<1> {
    let ratio = (new_logp - old_logp).exp();
    let s1 = ratio.clone() * adv.clone();
    let s2 = ratio.clamp(1.0 - clip, 1.0 + clip) * adv;
    s1.min_pair(s2).mean().neg()
}

#[derive(Debug, Clone, Default)]
pub struct UpdateStats {
    pub policy_loss: f32,
    pub value_loss: f32,
    pub entropy: f32,
    pub approx_kl: f32,
    pub clip_frac: f32,
    pub explained_var: f32,
}

pub struct Ppo {
    pub cfg: PpoConfig,
    pub model: MlpPolicy,
    optim: ModuleOptimizer,
    /// Autodiff device (training) and the plain one (rollout inference on `model.valid()`).
    dev: Device,
    plain: Device,
    pub rng: Rng,
    obs_dim: usize,
    n_act: usize,
    /// A fixed reference policy (e.g. the one after behaviour cloning) and the weight of
    /// KL(policy || reference) in the loss: exploration stays near it instead of an
    /// entropy bonus pushing everywhere (0 or None: off).
    pub reference: Option<MlpPolicy>,
    pub kl_coef: f32,
    /// Only the value head learns (a warm-up before the policy moves).
    pub value_only: bool,
}

impl Ppo {
    pub fn new(cfg: PpoConfig, obs_dim: usize, n_act: usize, dev: Device) -> Self {
        let ad = dev.clone().autodiff();
        let model = MlpPolicy::new(obs_dim, cfg.hidden, n_act, &ad);
        let optim = AdamConfig::new()
            .with_epsilon(1e-5)
            .with_grad_clipping(Some(burn::optim::grad_clipping::GradientClippingConfig::Norm(cfg.max_grad_norm)))
            .init();
        let rng = Rng::new(cfg.seed);
        Ppo { cfg, model, optim, dev: ad, plain: dev, rng, obs_dim, n_act, reference: None, kl_coef: 0.0, value_only: false }
    }

    fn with_prior(&self, lg: Tensor<2>, d: &Device) -> Tensor<2> {
        if self.cfg.logit_prior.is_empty() {
            return lg;
        }
        assert_eq!(self.cfg.logit_prior.len(), self.n_act);
        let p = Tensor::<2>::from_data(TensorData::new(self.cfg.logit_prior.clone(), [1, self.n_act]), d);
        lg + p
    }

    fn invalid(&self, mask: &[bool], b: usize, d: &Device) -> Tensor<2, Bool> {
        Tensor::<2, Bool>::from_data(TensorData::new(mask.iter().map(|m| !m).collect::<Vec<_>>(), [b, self.n_act]), d)
    }

    /// Samples (or, `greedy`, takes the argmax of) actions. Returns `(actions, logp, values, probs)`.
    pub fn act_probs(&mut self, obs: &[f32], mask: &[bool], greedy: bool) -> (Vec<usize>, Vec<f32>, Vec<f32>, Vec<f32>) {
        let b = obs.len() / self.obs_dim;
        let m = self.model.valid();
        let x = Tensor::<2>::from_data(TensorData::new(obs.to_vec(), [b, self.obs_dim]), &self.plain);
        let (lg, v) = m.forward(x);
        let lg = self.with_prior(lg, &self.plain);
        let inv = self.invalid(mask, b, &self.plain);
        let lp = masked_log_softmax(lg, inv).into_data().try_to_vec::<f32>().unwrap();
        let v = v.into_data().try_to_vec::<f32>().unwrap();
        let mut acts = Vec::with_capacity(b);
        let mut logp = Vec::with_capacity(b);
        let mut probs = vec![0.0f32; b * self.n_act];
        for i in 0..b {
            let row = &lp[i * self.n_act..(i + 1) * self.n_act];
            for k in 0..self.n_act {
                if mask[i * self.n_act + k] {
                    probs[i * self.n_act + k] = row[k].exp();
                }
            }
            let a = if greedy {
                (0..self.n_act).max_by(|&x, &y| row[x].total_cmp(&row[y])).unwrap()
            } else {
                self.rng.sample_logp(row)
            };
            debug_assert!(mask[i * self.n_act + a], "sampled a masked action");
            acts.push(a);
            logp.push(row[a]);
        }
        (acts, logp, v, probs)
    }

    /// Samples (or, `greedy`, takes the argmax of) actions. Returns (actions, logp, values).
    pub fn act(&mut self, obs: &[f32], mask: &[bool], greedy: bool) -> (Vec<usize>, Vec<f32>, Vec<f32>) {
        let (a, lp, v, _) = self.act_probs(obs, mask, greedy);
        (a, lp, v)
    }

    /// One PPO update over a rollout.
    pub fn update(&mut self, r: &Rollout) -> UpdateStats {
        let (adv, ret) = gae(&r.rew, &r.val, &r.done, &r.last_val, r.n_envs, self.cfg.gamma, self.cfg.lam);
        // Samples with a single allowed action (empty agent slots) carry no policy gradient;
        // they are left out of the update (GAE above still used them as time steps).
        let mut order: Vec<usize> =
            (0..adv.len()).filter(|&i| r.mask[i * self.n_act..(i + 1) * self.n_act].iter().filter(|&&m| m).count() > 1).collect();
        if order.is_empty() {
            return UpdateStats::default();
        }
        let n = order.len();
        let (mean, std) = {
            let m = order.iter().map(|&i| adv[i]).sum::<f32>() / n as f32;
            let v = order.iter().map(|&i| (adv[i] - m).powi(2)).sum::<f32>() / n as f32;
            (m, v.sqrt().max(1e-8))
        };
        // The reference policy's log-probabilities, once per rollout (it does not change).
        let ref_lp: Option<Vec<f32>> = self.reference.as_ref().filter(|_| self.kl_coef > 0.0).map(|m| {
            let b = adv.len();
            let x = Tensor::<2>::from_data(TensorData::new(r.obs.clone(), [b, self.obs_dim]), &self.plain);
            let lg = self.with_prior(m.forward(x).0, &self.plain);
            masked_log_softmax(lg, self.invalid(&r.mask, b, &self.plain)).into_data().try_to_vec::<f32>().unwrap()
        });
        let ord_val: Vec<f32> = order.iter().map(|&i| r.val[i]).collect();
        let ord_ret: Vec<f32> = order.iter().map(|&i| ret[i]).collect();
        let mut st = UpdateStats { explained_var: explained_variance(&ord_val, &ord_ret), ..Default::default() };
        let mut k = 0.0;
        let (od, na) = (self.obs_dim, self.n_act);
        for _ in 0..self.cfg.epochs {
            self.rng.shuffle(&mut order);
            for chunk in order.chunks(self.cfg.minibatch) {
                let b = chunk.len();
                let obs: Vec<f32> = chunk.iter().flat_map(|&i| r.obs[i * od..(i + 1) * od].iter().copied()).collect();
                let mask: Vec<bool> = chunk.iter().flat_map(|&i| r.mask[i * na..(i + 1) * na].iter().copied()).collect();
                let t1 = |v: Vec<f32>| Tensor::<1>::from_data(TensorData::new(v, [b]), &self.dev);
                let act = Tensor::<2, Int>::from_data(TensorData::new(chunk.iter().map(|&i| r.act[i] as i64).collect::<Vec<_>>(), [b, 1]), &self.dev);
                let old_lp = t1(chunk.iter().map(|&i| r.logp[i]).collect());
                let a = t1(chunk.iter().map(|&i| (adv[i] - mean) / std).collect());
                let rt = t1(chunk.iter().map(|&i| ret[i]).collect());
                let x = Tensor::<2>::from_data(TensorData::new(obs, [b, od]), &self.dev);
                let inv = self.invalid(&mask, b, &self.dev);
                let (lg, v) = self.model.forward(x);
                let lg = self.with_prior(lg, &self.dev);
                let lp = masked_log_softmax(lg, inv.clone());
                let new_lp = lp.clone().gather(1, act).reshape([b]);
                let pl = clipped_policy_loss(new_lp.clone(), old_lp.clone(), a, self.cfg.clip);
                let vl = (v - rt).powi_scalar(2).mean();
                // Entropy over allowed actions (masked entries: p = 0, their logp is
                // replaced by 0 so 0 * -1e9 does not appear).
                let lp_safe = lp.clone().mask_fill(inv.clone(), 0.0);
                let ent = (lp.clone().exp() * lp_safe.clone()).sum_dim(1).neg().mean();
                let mut loss = pl.clone() + vl.clone() * self.cfg.vf_coef - ent.clone() * self.cfg.ent_coef;
                if let Some(rl) = &ref_lp {
                    let rv: Vec<f32> = chunk.iter().flat_map(|&i| rl[i * na..(i + 1) * na].iter().copied()).collect();
                    let rt2 = Tensor::<2>::from_data(TensorData::new(rv, [b, na]), &self.dev).mask_fill(inv.clone(), 0.0);
                    // KL(pi || ref) over the allowed actions.
                    let kl = (lp.clone().exp() * (lp_safe.clone() - rt2)).sum_dim(1).mean();
                    loss = loss + kl * self.kl_coef;
                }
                if self.value_only {
                    loss = vl.clone() * self.cfg.vf_coef;
                }
                let ratio = (new_lp.clone() - old_lp.clone()).exp();
                st.clip_frac += (ratio.clone() - 1.0).abs().greater_elem(self.cfg.clip).float().mean().into_scalar::<f32>();
                // KL estimator k3: E[(r - 1) - log r].
                st.approx_kl += ((ratio - 1.0) - (new_lp - old_lp)).mean().into_scalar::<f32>();
                st.policy_loss += pl.clone().into_scalar::<f32>();
                st.value_loss += vl.into_scalar::<f32>();
                st.entropy += ent.into_scalar::<f32>();
                k += 1.0;
                let grads = GradientsParams::from_grads(loss.backward(), &self.model);
                let model = std::mem::replace(&mut self.model, MlpPolicy::new(1, 1, 1, &self.dev));
                self.model = self.optim.step(self.cfg.lr, model, grads);
            }
        }
        st.policy_loss /= k;
        st.value_loss /= k;
        st.entropy /= k;
        st.approx_kl /= k;
        st.clip_frac /= k;
        st
    }
}

impl Ppo {
    /// Behavior cloning: fits the policy to `act` (cross-entropy over the allowed actions,
    /// with the logit prior) and the value head to `ret`, for `epochs` passes over the
    /// samples in minibatches. Samples whose action is not 0 ("keep going", most of them)
    /// weigh `w_act` times more. Returns the last epoch's accuracy on those samples (greedy
    /// action = `act`); overall accuracy says little when 0 is 90% of the data.
    pub fn bc_update(&mut self, obs: &[f32], mask: &[bool], act: &[usize], ret: &[f32], epochs: usize, w_act: f32) -> f32 {
        let (od, na) = (self.obs_dim, self.n_act);
        let mut order: Vec<usize> = (0..act.len()).filter(|&i| mask[i * na..(i + 1) * na].iter().filter(|&&m| m).count() > 1).collect();
        let mut acc = 0.0;
        for _ in 0..epochs {
            self.rng.shuffle(&mut order);
            let (mut hit, mut tot) = (0usize, 0usize);
            for chunk in order.chunks(self.cfg.minibatch) {
                let b = chunk.len();
                let o: Vec<f32> = chunk.iter().flat_map(|&i| obs[i * od..(i + 1) * od].iter().copied()).collect();
                let m: Vec<bool> = chunk.iter().flat_map(|&i| mask[i * na..(i + 1) * na].iter().copied()).collect();
                let a = Tensor::<2, Int>::from_data(TensorData::new(chunk.iter().map(|&i| act[i] as i64).collect::<Vec<_>>(), [b, 1]), &self.dev);
                let rt = Tensor::<1>::from_data(TensorData::new(chunk.iter().map(|&i| ret[i]).collect::<Vec<_>>(), [b]), &self.dev);
                let x = Tensor::<2>::from_data(TensorData::new(o, [b, od]), &self.dev);
                let inv = self.invalid(&m, b, &self.dev);
                let (lg, v) = self.model.forward(x);
                let lg = self.with_prior(lg, &self.dev);
                let lp = masked_log_softmax(lg, inv);
                let pred: Vec<i64> = lp.clone().argmax(1).into_data().iter::<i64>().collect();
                hit += chunk.iter().zip(&pred).filter(|&(&i, &p)| act[i] != 0 && p as usize == act[i]).count();
                tot += chunk.iter().filter(|&&i| act[i] != 0).count();
                let wv: Vec<f32> = chunk.iter().map(|&i| if act[i] == 0 { 1.0 } else { w_act }).collect();
                let wsum: f32 = wv.iter().sum();
                let wt = Tensor::<2>::from_data(TensorData::new(wv, [b, 1]), &self.dev);
                let nll = (lp.gather(1, a) * wt).sum().neg() / wsum;
                let vl = (v - rt).powi_scalar(2).mean();
                let loss = nll + vl * self.cfg.vf_coef;
                let grads = GradientsParams::from_grads(loss.backward(), &self.model);
                let model = std::mem::replace(&mut self.model, MlpPolicy::new(1, 1, 1, &self.dev));
                self.model = self.optim.step(self.cfg.lr, model, grads);
            }
            acc = hit as f32 / tot.max(1) as f32;
        }
        acc
    }
}

/// Time-major rollout buffer (`idx = t * n_envs + e`).
#[derive(Debug, Clone, Default)]
pub struct Rollout {
    pub n_envs: usize,
    pub obs: Vec<f32>,
    pub mask: Vec<bool>,
    pub act: Vec<usize>,
    pub logp: Vec<f32>,
    pub val: Vec<f32>,
    pub rew: Vec<f32>,
    pub done: Vec<bool>,
    pub last_val: Vec<f32>,
}

/// Collects `cfg.n_steps` steps from `env`, calling `on_act` before each `env.step`.
pub fn collect_watched<F>(
    ppo: &mut Ppo,
    env: &mut dyn VecEnv,
    obs: &mut Vec<f32>,
    mask: &mut Vec<bool>,
    episodes: &mut Vec<Episode>,
    mut on_act: F,
) -> Rollout
where
    F: FnMut(&[usize], &[f32], &[f32], &[bool]),
{
    let n = env.n_envs();
    let mut r = Rollout { n_envs: n, ..Default::default() };
    let mut rew = vec![0.0; n];
    let mut done = vec![false; n];
    for _ in 0..ppo.cfg.n_steps {
        let (a, lp, v, probs) = ppo.act_probs(obs, mask, false);
        on_act(&a, &v, &probs, mask);
        r.obs.extend_from_slice(obs);
        r.mask.extend_from_slice(mask);
        episodes.extend(env.step(&a, obs, mask, &mut rew, &mut done));
        r.act.extend(a);
        r.logp.extend(lp);
        r.val.extend(v);
        r.rew.extend_from_slice(&rew);
        r.done.extend_from_slice(&done);
    }
    r.last_val = ppo.act(obs, mask, true).2;
    r
}

/// Collects `cfg.n_steps` steps from `env`, continuing from `obs`/`mask`.
pub fn collect(ppo: &mut Ppo, env: &mut dyn VecEnv, obs: &mut Vec<f32>, mask: &mut Vec<bool>, episodes: &mut Vec<Episode>) -> Rollout {
    collect_watched(ppo, env, obs, mask, episodes, |_, _, _, _| {})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_loss_hand_computed() {
        // ratios 1.5 and 0.5, advantages +1 and -1, clip 0.2:
        // min(1.5, 1.2) = 1.2 ; min(-0.5, -0.8) = -0.8 ; loss = -(1.2 - 0.8)/2 = -0.2
        let d = Device::flex();
        let t = |v: Vec<f32>| Tensor::<1>::from_data(TensorData::new(v.clone(), [v.len()]), &d);
        let old = vec![0.5f32.ln(), 0.5f32.ln()];
        let new = vec![old[0] + 1.5f32.ln(), old[1] + 0.5f32.ln()];
        let l = clipped_policy_loss(t(new), t(old), t(vec![1.0, -1.0]), 0.2).into_scalar::<f32>();
        assert!((l - (-0.2)).abs() < 1e-5, "{l}");
    }

    #[test]
    fn unclipped_region_is_plain_policy_gradient() {
        // ratio 1.1 (inside the clip range), A = 2: loss = -2.2
        let d = Device::flex();
        let t = |v: Vec<f32>| Tensor::<1>::from_data(TensorData::new(v.clone(), [v.len()]), &d);
        let l = clipped_policy_loss(t(vec![1.1f32.ln()]), t(vec![0.0]), t(vec![2.0]), 0.2).into_scalar::<f32>();
        assert!((l + 2.2).abs() < 1e-5, "{l}");
    }
}
