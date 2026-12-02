//! Hierarchical spatial PPO (factored `verb` + coarse-map `cell` heads) on burn.

use crate::gae::{explained_variance, gae, gae_varlen};
use crate::net::{SpatialPolicy, masked_log_softmax};
use crate::ppo::{PpoConfig, UpdateStats, clipped_policy_loss};
use crate::rng::Rng;
use crate::skills::age::SpatialAction;
use burn::module::Module;
use burn::optim::{AdamConfig, GradientsParams, ModuleOptimizer};
use burn::tensor::{Bool, Device, Int, Tensor, TensorData};

/// Rollout buffer for [`SpatialPpo`]: time-major when `env_lens` is empty, or env-major
/// with `env_lens[e]` chronological steps per env when populated.
#[derive(Debug, Clone, Default)]
pub struct SpatialRollout {
    pub n_envs: usize,
    pub env_lens: Vec<usize>,
    pub obs: Vec<f32>,
    pub mask: Vec<bool>,
    pub verb: Vec<usize>,
    pub cell: Vec<usize>,
    pub logp: Vec<f32>,
    pub val: Vec<f32>,
    pub rew: Vec<f32>,
    pub done: Vec<bool>,
    pub last_val: Vec<f32>,
}

pub struct SpatialPpo {
    pub cfg: PpoConfig,
    model: Option<SpatialPolicy>,
    optim: ModuleOptimizer,
    dev: Device,
    plain: Device,
    pub rng: Rng,
    pub scalar_dim: usize,
    pub grid_c: usize,
    pub grid_size: usize,
    pub n_verbs: usize,
    pub bs_verb: usize,
    pub bg_verb: usize,
    pub reference: Option<SpatialPolicy>,
    pub kl_coef: f32,
    pub value_only: bool,
}

impl SpatialPpo {
    pub fn new(
        cfg: PpoConfig,
        scalar_dim: usize,
        grid_c: usize,
        grid_size: usize,
        n_verbs: usize,
        bs_verb: usize,
        bg_verb: usize,
        dev: Device,
    ) -> Self {
        let ad = dev.clone().autodiff();
        let model = SpatialPolicy::new(scalar_dim, grid_c, cfg.hidden, n_verbs, &ad);
        let optim = AdamConfig::new()
            .with_epsilon(1e-5)
            .with_grad_clipping(Some(burn::optim::grad_clipping::GradientClippingConfig::Norm(cfg.max_grad_norm)))
            .init();
        let rng = Rng::new(cfg.seed);
        Self {
            cfg,
            model: Some(model),
            optim,
            dev: ad,
            plain: dev,
            rng,
            scalar_dim,
            grid_c,
            grid_size,
            n_verbs,
            bs_verb,
            bg_verb,
            reference: None,
            kl_coef: 0.0,
            value_only: false,
        }
    }

    pub fn model(&self) -> &SpatialPolicy {
        self.model.as_ref().expect("model present")
    }

    pub fn set_model(&mut self, m: SpatialPolicy) {
        self.model = Some(m);
    }

    #[inline]
    pub fn cells(&self) -> usize {
        self.grid_size * self.grid_size
    }

    #[inline]
    pub fn obs_dim(&self) -> usize {
        self.scalar_dim + self.grid_c * self.cells()
    }

    #[inline]
    pub fn mask_dim(&self) -> usize {
        self.n_verbs + 2 * self.cells()
    }

    fn split_obs(&self, obs: &[f32], b: usize, d: &Device) -> (Tensor<2>, Tensor<4>) {
        let od = self.obs_dim();
        let g_len = self.grid_c * self.cells();
        let mut sc = Vec::with_capacity(b * self.scalar_dim);
        let mut gr = Vec::with_capacity(b * g_len);
        for i in 0..b {
            let row = &obs[i * od..(i + 1) * od];
            sc.extend_from_slice(&row[..self.scalar_dim]);
            gr.extend_from_slice(&row[self.scalar_dim..]);
        }
        (
            Tensor::<2>::from_data(TensorData::new(sc, [b, self.scalar_dim]), d),
            Tensor::<4>::from_data(TensorData::new(gr, [b, self.grid_c, self.grid_size, self.grid_size]), d),
        )
    }

    /// Splits flattened `[verb (N_VERBS), bs_cells (C), bg_cells (C)]` masks into `invalid` bool
    /// tensors, guaranteeing every cell row has at least one unmasked entry so `log_softmax`
    /// never emits NaN even when a building verb is disabled.
    fn split_masks(&self, mask: &[bool], b: usize, d: &Device) -> (Tensor<2, Bool>, Tensor<2, Bool>, Tensor<2, Bool>) {
        let md = self.mask_dim();
        let cells = self.cells();
        let mut inv_v = Vec::with_capacity(b * self.n_verbs);
        let mut inv_bs = Vec::with_capacity(b * cells);
        let mut inv_bg = Vec::with_capacity(b * cells);
        for i in 0..b {
            let row = &mask[i * md..(i + 1) * md];
            for &ok in &row[..self.n_verbs] {
                inv_v.push(!ok);
            }
            let bs = &row[self.n_verbs..self.n_verbs + cells];
            let bs_off = inv_bs.len();
            let mut bs_any = false;
            for &ok in bs {
                bs_any |= ok;
                inv_bs.push(!ok);
            }
            if !bs_any {
                inv_bs[bs_off] = false;
            }
            let bg = &row[self.n_verbs + cells..md];
            let bg_off = inv_bg.len();
            let mut bg_any = false;
            for &ok in bg {
                bg_any |= ok;
                inv_bg.push(!ok);
            }
            if !bg_any {
                inv_bg[bg_off] = false;
            }
        }
        (
            Tensor::<2, Bool>::from_data(TensorData::new(inv_v, [b, self.n_verbs]), d),
            Tensor::<2, Bool>::from_data(TensorData::new(inv_bs, [b, cells]), d),
            Tensor::<2, Bool>::from_data(TensorData::new(inv_bg, [b, cells]), d),
        )
    }

    fn with_prior(&self, lg: Tensor<2>, d: &Device) -> Tensor<2> {
        if self.cfg.logit_prior.is_empty() {
            return lg;
        }
        assert_eq!(self.cfg.logit_prior.len(), self.n_verbs);
        let p = Tensor::<2>::from_data(TensorData::new(self.cfg.logit_prior.clone(), [1, self.n_verbs]), d);
        lg + p
    }

    fn has_choice(&self, mask_row: &[bool]) -> bool {
        let nv = mask_row[..self.n_verbs].iter().filter(|&&m| m).count();
        if nv > 1 {
            return true;
        }
        let cells = self.cells();
        if mask_row[self.bs_verb] {
            return mask_row[self.n_verbs..self.n_verbs + cells].iter().filter(|&&m| m).count() > 1;
        }
        if mask_row[self.bg_verb] {
            return mask_row[self.n_verbs + cells..self.mask_dim()].iter().filter(|&&m| m).count() > 1;
        }
        false
    }

    /// Samples (or takes argmax when `greedy`) `(actions, joint_logp, values, verb_probs)`.
    pub fn act_probs(&mut self, obs: &[f32], mask: &[bool], greedy: bool) -> (Vec<SpatialAction>, Vec<f32>, Vec<f32>, Vec<f32>) {
        let od = self.obs_dim();
        let md = self.mask_dim();
        let cells = self.cells();
        let b = obs.len() / od;
        let m = self.model().valid();
        let (sc, gr) = self.split_obs(obs, b, &self.plain);
        let (inv_v, inv_bs, inv_bg) = self.split_masks(mask, b, &self.plain);
        let (v_lg, bs_lg, bg_lg, v) = m.forward(sc, gr);
        let v_lg = self.with_prior(v_lg, &self.plain);
        let v_lp = masked_log_softmax(v_lg, inv_v).into_data().try_to_vec::<f32>().unwrap();
        let bs_lp = masked_log_softmax(bs_lg, inv_bs).into_data().try_to_vec::<f32>().unwrap();
        let bg_lp = masked_log_softmax(bg_lg, inv_bg).into_data().try_to_vec::<f32>().unwrap();
        let v = v.into_data().try_to_vec::<f32>().unwrap();

        let mut acts = Vec::with_capacity(b);
        let mut logp = Vec::with_capacity(b);
        let mut probs = vec![0.0f32; b * self.n_verbs];
        for i in 0..b {
            let mrow = &mask[i * md..(i + 1) * md];
            let vrow = &v_lp[i * self.n_verbs..(i + 1) * self.n_verbs];
            for k in 0..self.n_verbs {
                if mrow[k] {
                    probs[i * self.n_verbs + k] = vrow[k].exp();
                }
            }
            let verb = if greedy {
                (0..self.n_verbs).max_by(|&x, &y| vrow[x].total_cmp(&vrow[y])).unwrap()
            } else {
                self.rng.sample_logp(vrow)
            };
            debug_assert!(mrow[verb], "sampled a masked verb {verb}");
            let (cell, cell_lp) = if verb == self.bs_verb {
                let crow = &bs_lp[i * cells..(i + 1) * cells];
                let c = if greedy {
                    (0..cells).max_by(|&x, &y| crow[x].total_cmp(&crow[y])).unwrap()
                } else {
                    self.rng.sample_logp(crow)
                };
                debug_assert!(mrow[self.n_verbs + c], "sampled masked BS cell {c}");
                (c, crow[c])
            } else if verb == self.bg_verb {
                let crow = &bg_lp[i * cells..(i + 1) * cells];
                let c = if greedy {
                    (0..cells).max_by(|&x, &y| crow[x].total_cmp(&crow[y])).unwrap()
                } else {
                    self.rng.sample_logp(crow)
                };
                debug_assert!(mrow[self.n_verbs + cells + c], "sampled masked BG cell {c}");
                (c, crow[c])
            } else {
                (0, 0.0)
            };
            acts.push(SpatialAction { verb, cell });
            logp.push(vrow[verb] + cell_lp);
        }
        (acts, logp, v, probs)
    }

    pub fn act(&mut self, obs: &[f32], mask: &[bool], greedy: bool) -> (Vec<SpatialAction>, Vec<f32>, Vec<f32>) {
        let (a, lp, v, _) = self.act_probs(obs, mask, greedy);
        (a, lp, v)
    }

    /// One PPO update over a [`SpatialRollout`].
    pub fn update(&mut self, r: &SpatialRollout) -> UpdateStats {
        let (adv, ret) = if r.env_lens.is_empty() {
            gae(&r.rew, &r.val, &r.done, &r.last_val, r.n_envs, self.cfg.gamma, self.cfg.lam)
        } else {
            gae_varlen(&r.rew, &r.val, &r.done, &r.env_lens, &r.last_val, self.cfg.gamma, self.cfg.lam)
        };
        let md = self.mask_dim();
        let od = self.obs_dim();
        let cells = self.cells();
        let mut order: Vec<usize> = (0..adv.len())
            .filter(|&i| self.has_choice(&r.mask[i * md..(i + 1) * md]))
            .collect();
        if order.is_empty() {
            return UpdateStats::default();
        }
        let n = order.len();
        let (mean, std) = {
            let m = order.iter().map(|&i| adv[i]).sum::<f32>() / n as f32;
            let v = order.iter().map(|&i| (adv[i] - m).powi(2)).sum::<f32>() / n as f32;
            (m, v.sqrt().max(1e-8))
        };

        // Reference policy log-probs once per rollout (flattened to CPU Vecs, zero autodiff).
        let ref_lps: Option<(Vec<f32>, Vec<f32>, Vec<f32>)> = self.reference.as_ref().filter(|_| self.kl_coef > 0.0).map(|m| {
            let b = adv.len();
            let (sc, gr) = self.split_obs(&r.obs, b, &self.plain);
            let (inv_v, inv_bs, inv_bg) = self.split_masks(&r.mask, b, &self.plain);
            let (v_lg, bs_lg, bg_lg, _) = m.forward(sc, gr);
            let v_lg = self.with_prior(v_lg, &self.plain);
            let v_lp = masked_log_softmax(v_lg, inv_v.clone()).mask_fill(inv_v, 0.0).into_data().try_to_vec::<f32>().unwrap();
            let bs_lp = masked_log_softmax(bs_lg, inv_bs.clone()).mask_fill(inv_bs, 0.0).into_data().try_to_vec::<f32>().unwrap();
            let bg_lp = masked_log_softmax(bg_lg, inv_bg.clone()).mask_fill(inv_bg, 0.0).into_data().try_to_vec::<f32>().unwrap();
            (v_lp, bs_lp, bg_lp)
        });

        let ord_val: Vec<f32> = order.iter().map(|&i| r.val[i]).collect();
        let ord_ret: Vec<f32> = order.iter().map(|&i| ret[i]).collect();
        let mut st = UpdateStats { explained_var: explained_variance(&ord_val, &ord_ret), ..Default::default() };
        let mut k = 0.0;

        for _ in 0..self.cfg.epochs {
            self.rng.shuffle(&mut order);
            for chunk in order.chunks(self.cfg.minibatch) {
                let b = chunk.len();
                let obs: Vec<f32> = chunk.iter().flat_map(|&i| r.obs[i * od..(i + 1) * od].iter().copied()).collect();
                let mask: Vec<bool> = chunk.iter().flat_map(|&i| r.mask[i * md..(i + 1) * md].iter().copied()).collect();
                let (sc, gr) = self.split_obs(&obs, b, &self.dev);
                let (inv_v, inv_bs, inv_bg) = self.split_masks(&mask, b, &self.dev);

                let t1 = |v: Vec<f32>| Tensor::<1>::from_data(TensorData::new(v, [b]), &self.dev);
                let act_v = Tensor::<2, Int>::from_data(
                    TensorData::new(chunk.iter().map(|&i| r.verb[i] as i64).collect::<Vec<_>>(), [b, 1]),
                    &self.dev,
                );
                let act_c = Tensor::<2, Int>::from_data(
                    TensorData::new(
                        chunk
                            .iter()
                            .map(|&i| if r.verb[i] == self.bs_verb || r.verb[i] == self.bg_verb { r.cell[i] as i64 } else { 0 })
                            .collect::<Vec<_>>(),
                        [b, 1],
                    ),
                    &self.dev,
                );
                let is_bs = t1(chunk.iter().map(|&i| if r.verb[i] == self.bs_verb { 1.0 } else { 0.0 }).collect());
                let is_bg = t1(chunk.iter().map(|&i| if r.verb[i] == self.bg_verb { 1.0 } else { 0.0 }).collect());
                let old_lp = t1(chunk.iter().map(|&i| r.logp[i]).collect());
                let a = t1(chunk.iter().map(|&i| (adv[i] - mean) / std).collect());
                let rt = t1(chunk.iter().map(|&i| ret[i]).collect());

                let (v_lg, bs_lg, bg_lg, v) = self.model().forward(sc, gr);
                let v_lg = self.with_prior(v_lg, &self.dev);
                let v_lp = masked_log_softmax(v_lg, inv_v.clone());
                let bs_lp = masked_log_softmax(bs_lg, inv_bs.clone());
                let bg_lp = masked_log_softmax(bg_lg, inv_bg.clone());

                let v_lp_safe = v_lp.clone().mask_fill(inv_v, 0.0);
                let bs_lp_safe = bs_lp.clone().mask_fill(inv_bs, 0.0);
                let bg_lp_safe = bg_lp.clone().mask_fill(inv_bg, 0.0);

                let taken_v = v_lp.clone().gather(1, act_v).reshape([b]);
                let taken_bs = bs_lp_safe.clone().gather(1, act_c.clone()).reshape([b]);
                let taken_bg = bg_lp_safe.clone().gather(1, act_c).reshape([b]);
                let new_lp = taken_v + is_bs * taken_bs + is_bg * taken_bg;

                let pl = clipped_policy_loss(new_lp.clone(), old_lp.clone(), a, self.cfg.clip);
                let vl = (v - rt).powi_scalar(2).mean();

                let v_p = v_lp.exp();
                let p_bs = v_p.clone().slice([0..b, self.bs_verb..self.bs_verb + 1]).reshape([b]);
                let p_bg = v_p.clone().slice([0..b, self.bg_verb..self.bg_verb + 1]).reshape([b]);
                let ent_v = (v_p.clone() * v_lp_safe.clone()).sum_dim(1).neg().reshape([b]);
                let ent_bs = (bs_lp.clone().exp() * bs_lp_safe.clone()).sum_dim(1).neg().reshape([b]);
                let ent_bg = (bg_lp.clone().exp() * bg_lp_safe.clone()).sum_dim(1).neg().reshape([b]);
                let ent = (ent_v + p_bs.clone() * ent_bs + p_bg.clone() * ent_bg).mean();

                let mut loss = pl.clone() + vl.clone() * self.cfg.vf_coef - ent.clone() * self.cfg.ent_coef;
                if let Some((rv, rbs, rbg)) = &ref_lps {
                    let nv = self.n_verbs;
                    let rvt: Vec<f32> = chunk.iter().flat_map(|&i| rv[i * nv..(i + 1) * nv].iter().copied()).collect();
                    let rbt: Vec<f32> = chunk.iter().flat_map(|&i| rbs[i * cells..(i + 1) * cells].iter().copied()).collect();
                    let rgt: Vec<f32> = chunk.iter().flat_map(|&i| rbg[i * cells..(i + 1) * cells].iter().copied()).collect();
                    let t_rv = Tensor::<2>::from_data(TensorData::new(rvt, [b, nv]), &self.dev);
                    let t_rbs = Tensor::<2>::from_data(TensorData::new(rbt, [b, cells]), &self.dev);
                    let t_rbg = Tensor::<2>::from_data(TensorData::new(rgt, [b, cells]), &self.dev);
                    let kl_v = (v_p * (v_lp_safe - t_rv)).sum_dim(1).reshape([b]);
                    let kl_bs = (bs_lp.exp() * (bs_lp_safe - t_rbs)).sum_dim(1).reshape([b]);
                    let kl_bg = (bg_lp.exp() * (bg_lp_safe - t_rbg)).sum_dim(1).reshape([b]);
                    let kl = (kl_v + p_bs * kl_bs + p_bg * kl_bg).mean();
                    loss = loss + kl * self.kl_coef;
                }
                if self.value_only {
                    loss = vl.clone() * self.cfg.vf_coef;
                }

                let ratio = (new_lp.clone() - old_lp.clone()).exp();
                st.clip_frac += (ratio.clone() - 1.0).abs().greater_elem(self.cfg.clip).float().mean().into_scalar::<f32>();
                st.approx_kl += ((ratio - 1.0) - (new_lp - old_lp)).mean().into_scalar::<f32>();
                st.policy_loss += pl.into_scalar::<f32>();
                st.value_loss += vl.into_scalar::<f32>();
                st.entropy += ent.into_scalar::<f32>();
                k += 1.0;

                let grads = GradientsParams::from_grads(loss.backward(), self.model());
                let model = self.model.take().unwrap();
                self.model = Some(self.optim.step(self.cfg.lr, model, grads));
            }
        }
        st.policy_loss /= k;
        st.value_loss /= k;
        st.entropy /= k;
        st.approx_kl /= k;
        st.clip_frac /= k;
        st
    }

    /// Behavior cloning on both the verb head and spatial building cell heads (`bs`/`bg`), plus value head.
    pub fn bc_update(&mut self, obs: &[f32], mask: &[bool], verb: &[usize], cell: &[usize], ret: &[f32], epochs: usize, w_act: f32) -> f32 {
        let od = self.obs_dim();
        let md = self.mask_dim();
        let mut order: Vec<usize> = (0..verb.len())
            .filter(|&i| self.has_choice(&mask[i * md..(i + 1) * md]))
            .collect();
        if order.is_empty() {
            return 0.0;
        }
        let mut acc = 0.0;
        for _ in 0..epochs {
            self.rng.shuffle(&mut order);
            let (mut hit, mut tot) = (0usize, 0usize);
            for chunk in order.chunks(self.cfg.minibatch) {
                let b = chunk.len();
                let o: Vec<f32> = chunk.iter().flat_map(|&i| obs[i * od..(i + 1) * od].iter().copied()).collect();
                let m: Vec<bool> = chunk.iter().flat_map(|&i| mask[i * md..(i + 1) * md].iter().copied()).collect();
                let (sc, gr) = self.split_obs(&o, b, &self.dev);
                let (inv_v, inv_bs, inv_bg) = self.split_masks(&m, b, &self.dev);
                let a_v = Tensor::<2, Int>::from_data(
                    TensorData::new(chunk.iter().map(|&i| verb[i] as i64).collect::<Vec<_>>(), [b, 1]),
                    &self.dev,
                );
                let a_c = Tensor::<2, Int>::from_data(
                    TensorData::new(
                        chunk
                            .iter()
                            .map(|&i| if verb[i] == self.bs_verb || verb[i] == self.bg_verb { cell[i] as i64 } else { 0 })
                            .collect::<Vec<_>>(),
                        [b, 1],
                    ),
                    &self.dev,
                );
                let is_bs = Tensor::<1>::from_data(
                    TensorData::new(chunk.iter().map(|&i| if verb[i] == self.bs_verb { 1.0f32 } else { 0.0 }).collect(), [b]),
                    &self.dev,
                );
                let is_bg = Tensor::<1>::from_data(
                    TensorData::new(chunk.iter().map(|&i| if verb[i] == self.bg_verb { 1.0f32 } else { 0.0 }).collect(), [b]),
                    &self.dev,
                );
                let spatial_cnt = chunk.iter().filter(|&&i| verb[i] == self.bs_verb || verb[i] == self.bg_verb).count().max(1) as f32;
                let rt = Tensor::<1>::from_data(TensorData::new(chunk.iter().map(|&i| ret[i]).collect::<Vec<_>>(), [b]), &self.dev);

                let (v_lg, bs_lg, bg_lg, v) = self.model().forward(sc, gr);
                let v_lg = self.with_prior(v_lg, &self.dev);
                let v_lp = masked_log_softmax(v_lg, inv_v);
                let bs_lp_safe = masked_log_softmax(bs_lg, inv_bs.clone()).mask_fill(inv_bs, 0.0);
                let bg_lp_safe = masked_log_softmax(bg_lg, inv_bg.clone()).mask_fill(inv_bg, 0.0);

                let pred: Vec<i64> = v_lp.clone().argmax(1).into_data().iter::<i64>().collect();
                hit += chunk.iter().zip(&pred).filter(|&(&i, &p)| verb[i] != 0 && p as usize == verb[i]).count();
                tot += chunk.iter().filter(|&&i| verb[i] != 0).count();

                let wv: Vec<f32> = chunk.iter().map(|&i| if verb[i] == 0 { 1.0 } else { w_act }).collect();
                let wsum: f32 = wv.iter().sum();
                let wt = Tensor::<2>::from_data(TensorData::new(wv, [b, 1]), &self.dev);
                let nll_v = (v_lp.gather(1, a_v) * wt).sum().neg() / wsum;
                let nll_c = (is_bs * bs_lp_safe.gather(1, a_c.clone()).reshape([b]) + is_bg * bg_lp_safe.gather(1, a_c).reshape([b]))
                    .sum()
                    .neg()
                    / spatial_cnt;
                let vl = (v - rt).powi_scalar(2).mean();
                let loss = nll_v + nll_c + vl * self.cfg.vf_coef;

                let grads = GradientsParams::from_grads(loss.backward(), self.model());
                let model = self.model.take().unwrap();
                self.model = Some(self.optim.step(self.cfg.lr, model, grads));
            }
            acc = hit as f32 / tot.max(1) as f32;
        }
        acc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_policy_shapes_masked_logp_and_all_masked_safety() {
        let cfg = PpoConfig { hidden: 32, seed: 42, ..Default::default() };
        let mut ppo = SpatialPpo::new(cfg, 8, 4, 4, 7, 5, 6, Device::flex());
        let od = ppo.obs_dim();
        let md = ppo.mask_dim();
        assert_eq!(od, 8 + 4 * 16);
        assert_eq!(md, 7 + 32);

        // Batch of 2: row 0 allows Wood (1) & BuildBS (5) at cell 9; row 1 allows only Berries (2) with ALL spatial cells false!
        let obs = vec![0.5f32; 2 * od];
        let mut mask = vec![false; 2 * md];
        mask[1] = true;
        mask[5] = true;
        mask[7 + 9] = true;
        mask[md + 2] = true;

        let (acts, logp, vals, vprobs) = ppo.act_probs(&obs, &mask, false);
        assert_eq!(acts.len(), 2);
        assert_eq!(vprobs.len(), 2 * 7);
        assert!(logp.iter().all(|x| x.is_finite()));
        assert!(vals.iter().all(|x| x.is_finite()));
        assert_eq!(acts[1], SpatialAction { verb: 2, cell: 0 });
        if acts[0].verb == 5 {
            assert_eq!(acts[0].cell, 9);
        }
    }

    #[test]
    fn spatial_ppo_update_and_bc_finite() {
        let cfg = PpoConfig {
            hidden: 32,
            epochs: 2,
            minibatch: 2,
            n_steps: 2,
            seed: 7,
            ..Default::default()
        };
        let mut ppo = SpatialPpo::new(cfg, 8, 4, 4, 7, 5, 6, Device::flex());
        let od = ppo.obs_dim();
        let md = ppo.mask_dim();
        let obs = vec![0.25f32; 4 * od];
        let mut mask = vec![false; 4 * md];
        for i in 0..4 {
            mask[i * md + 1] = true;
            mask[i * md + 5] = true;
            mask[i * md + 7 + 3] = true;
            mask[i * md + 7 + 12] = true;
        }
        let verbs = [1, 5, 1, 5];
        let cells = [0, 3, 0, 12];
        let ret = [1.0f32, 0.5, 1.0, 0.5];
        let acc = ppo.bc_update(&obs, &mask, &verbs, &cells, &ret, 2, 1.0);
        assert!(acc.is_finite());

        ppo.reference = Some(ppo.model().valid());
        ppo.kl_coef = 0.05;
        let (acts, lp, vals, _) = ppo.act_probs(&obs, &mask, false);
        let r = SpatialRollout {
            n_envs: 2,
            obs,
            mask,
            verb: acts.iter().map(|a| a.verb).collect(),
            cell: acts.iter().map(|a| a.cell).collect(),
            logp: lp,
            val: vals,
            rew: vec![0.1, 0.2, 0.3, -0.1],
            done: vec![false, true, false, true],
            last_val: vec![0.0, 0.0],
            ..Default::default()
        };
        let st = ppo.update(&r);
        assert!(st.policy_loss.is_finite());
        assert!(st.value_loss.is_finite());
        assert!(st.entropy.is_finite());
        assert!(st.approx_kl.is_finite());
    }

    #[test]
    fn spatial_ppo_varlen_update_finite() {
        let cfg = PpoConfig {
            hidden: 32,
            epochs: 2,
            minibatch: 4,
            n_steps: 4,
            seed: 11,
            ..Default::default()
        };
        let mut ppo = SpatialPpo::new(cfg, 8, 4, 4, 7, 5, 6, Device::flex());
        let od = ppo.obs_dim();
        let md = ppo.mask_dim();
        let n = 7;
        let obs = vec![0.3f32; n * od];
        let mut mask = vec![false; n * md];
        for i in 0..n {
            mask[i * md + 1] = true;
            mask[i * md + 2] = true;
        }
        let (acts, lp, vals, _) = ppo.act_probs(&obs, &mask, false);
        let r = SpatialRollout {
            n_envs: 3,
            env_lens: vec![0, 2, 5],
            obs,
            mask,
            verb: acts.iter().map(|a| a.verb).collect(),
            cell: acts.iter().map(|a| a.cell).collect(),
            logp: lp,
            val: vals,
            rew: vec![0.1, 0.2, -0.1, 0.0, 0.3, 0.4, -0.2],
            done: vec![false, true, false, false, true, false, false],
            last_val: vec![0.0, 0.1, -0.05],
        };
        let st = ppo.update(&r);
        assert!(st.policy_loss.is_finite());
        assert!(st.value_loss.is_finite());
        assert!(st.entropy.is_finite());
    }
}
