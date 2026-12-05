//! Per-unit PPO over an entity list (DeepSets: a per-entity MLP, mean + max pooled; attention
//! costs 60–80× more, `docs/RL_DESIGN.md` §3.2) with factored heads: a verb, a pointer into
//! the entity list (right-click target), and a cell of the coarse map (move / build), for one
//! asked unit at a time. The critic also reads privileged features the actor never sees.
//!
//! Observation row: `[scalars (S) | privileged (P) | entities (K × F) | grid (C × G × G)]`.
//! Mask row: `[verbs (V) | entity slots (K) | cells per spatial verb (NSP × G × G)]`.

use crate::gae::{explained_variance, gae_varlen};
use crate::net::masked_log_softmax;
use crate::ppo::{PpoConfig, UpdateStats};
use crate::rng::Rng;
use burn::module::Module;
use burn::nn::conv::{Conv2d, Conv2dConfig};
use burn::nn::{Linear, LinearConfig, PaddingConfig2d};
use burn::optim::{AdamConfig, GradientsParams, ModuleOptimizer};
use burn::tensor::activation::{relu, tanh};
use burn::tensor::{Bool, Device, Int, Tensor, TensorData};

/// Shapes of the observation and the action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dims {
    /// Actor scalars.
    pub s: usize,
    /// Critic-only scalars.
    pub p: usize,
    /// Entity slots (slot 0: the asked unit).
    pub k: usize,
    /// Features per entity; feature `F_VALID` is 1 for a filled slot.
    pub f: usize,
    /// Grid channels and side.
    pub c: usize,
    pub g: usize,
    /// Verbs.
    pub v: usize,
    /// Spatial verbs (`verb_cell[verb]` is its cell head, or `None`).
    pub nsp: usize,
}

impl Dims {
    pub fn cells(&self) -> usize {
        self.g * self.g
    }
    pub fn obs(&self) -> usize {
        self.s + self.p + self.k * self.f + self.c * self.cells()
    }
    pub fn mask(&self) -> usize {
        self.v + self.k + self.nsp * self.cells()
    }
}

/// Feature index that marks a filled entity slot.
pub const F_VALID: usize = 0;

/// One unit's action: verb, entity slot (pointer verbs), cell (spatial verbs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UnitAction {
    pub verb: usize,
    pub slot: usize,
    pub cell: usize,
}

/// Which head each verb uses besides the verb head.
#[derive(Debug, Clone)]
pub struct Heads {
    pub pointer: Vec<bool>,
    pub cell: Vec<Option<usize>>,
}

#[derive(Module, Debug)]
pub struct EntityPolicy {
    embed: Linear,
    embed2: Linear,
    conv1: Conv2d,
    conv2: Conv2d,
    p1: Linear,
    p2: Linear,
    pi_verb: Linear,
    pi_query: Linear,
    pi_cond: Linear,
    conv_cell: Conv2d,
    v1: Linear,
    v2: Linear,
    v: Linear,
}

const D: usize = 64;
const CONV: usize = 24;

impl EntityPolicy {
    /// Loads `path` (without `.bpk`) into a model shaped as `self`, padding any newly added
    /// entity features (any of `extra_f`: models of several past sizes), privileged critic
    /// features (`extra_p`), or trailing verbs (`extra_v`) with zero weights (and mean bias for
    /// new verbs) so prior behaviour stays.
    pub fn load_growing(self, path: &str, dm: Dims, hidden: usize, extra_f: &[usize], extra_p: usize, extra_v: &[usize]) -> Self {
        // Detach lazy file-backed tensors from disk so overwriting or deleting `.bpk` cannot fail.
        struct Materialize;
        impl burn::module::ModuleMapper for Materialize {
            fn map_float<const R: usize>(&mut self, param: burn::module::Param<Tensor<R>>) -> burn::module::Param<Tensor<R>> {
                let val = param.val();
                let dev = val.device();
                burn::module::Param::from_tensor(Tensor::<R>::from_data(val.into_data(), &dev))
            }
        }
        let dev = self.pi_verb.weight.val().device();
        let e = match self.try_load_file(path) {
            Ok(m) => return m.map(&mut Materialize),
            Err(e) => e,
        };
        let mut candidates = vec![(0, extra_p, 0)];
        for &dv in extra_v {
            candidates.extend([(0, 0, dv), (0, extra_p, dv)]);
        }
        for &df in extra_f {
            candidates.extend([(df, 0, 0), (df, extra_p, 0)]);
            for &dv in extra_v {
                candidates.extend([(df, extra_p, dv), (df, 0, dv)]);
            }
        }
        for (df, dp, dv) in candidates {
            if (df == 0 && dp == 0 && dv == 0) || df >= dm.f || dp > dm.p || dv >= dm.v {
                continue;
            }
            let old_dm = Dims { f: dm.f - df, p: dm.p - dp, v: dm.v - dv, ..dm };
            if let Ok(old) = EntityPolicy::new(old_dm, hidden, &dev).try_load_file(path) {
                let mut old = old.map(&mut Materialize);
                // Rebuilt from their data: the new parameters are leaves of the autodiff graph.
                let leaf2 = |t: Tensor<2>| Tensor::<2>::from_data(t.into_data(), &dev);
                let leaf1 = |t: Tensor<1>| Tensor::<1>::from_data(t.into_data(), &dev);
                if df > 0 {
                    let w = old.embed.weight.val();
                    old.embed.weight = burn::module::Param::from_tensor(leaf2(Tensor::cat(vec![w, Tensor::zeros([df, D], &dev)], 0)));
                }
                if dp > 0 {
                    let w = old.v1.weight.val();
                    old.v1.weight = burn::module::Param::from_tensor(leaf2(Tensor::cat(vec![w, Tensor::zeros([dp, hidden], &dev)], 0)));
                }
                if dv > 0 {
                    let w = old.pi_verb.weight.val();
                    old.pi_verb.weight = burn::module::Param::from_tensor(leaf2(Tensor::cat(vec![w, Tensor::zeros([hidden, dv], &dev)], 1)));
                    if let Some(b) = old.pi_verb.bias.take() {
                        let b = b.val();
                        let mean: f32 = b.clone().mean().into_scalar();
                        old.pi_verb.bias = Some(burn::module::Param::from_tensor(leaf1(Tensor::cat(vec![b, Tensor::full([dv], mean, &dev)], 0))));
                    }
                }
                eprintln!("{path}: grown model (+{df} ent, +{dp} priv, +{dv} verbs)");
                return old;
            }
        }
        panic!("{path}: {e}");
    }

    pub fn new(dm: Dims, hidden: usize, d: &Device) -> Self {
        let actor_in = dm.s + 3 * D + 2 * CONV;
        let critic_in = actor_in + dm.p;
        Self {
            embed: LinearConfig::new(dm.f, D).init(d),
            embed2: LinearConfig::new(D, D).init(d),
            conv1: Conv2dConfig::new([dm.c, CONV], [3, 3]).with_padding(PaddingConfig2d::Same).init(d),
            conv2: Conv2dConfig::new([CONV, CONV], [3, 3]).with_padding(PaddingConfig2d::Same).init(d),
            p1: LinearConfig::new(actor_in, hidden).init(d),
            p2: LinearConfig::new(hidden, hidden).init(d),
            pi_verb: LinearConfig::new(hidden, dm.v).init(d),
            pi_query: LinearConfig::new(hidden, D).init(d),
            pi_cond: LinearConfig::new(hidden, CONV).init(d),
            conv_cell: Conv2dConfig::new([CONV, dm.nsp], [1, 1]).with_padding(PaddingConfig2d::Valid).init(d),
            v1: LinearConfig::new(critic_in, hidden).init(d),
            v2: LinearConfig::new(hidden, hidden).init(d),
            v: LinearConfig::new(hidden, 1).init(d),
        }
    }

    /// `(verb [B, V], pointer [B, K], cells [B, NSP, G*G], value [B])`.
    pub fn forward(&self, sc: Tensor<2>, pr: Tensor<2>, ent: Tensor<3>, pad: Tensor<2, Bool>, grid: Tensor<4>) -> (Tensor<2>, Tensor<2>, Tensor<3>, Tensor<1>) {
        let [b, k, _] = ent.dims();
        let [_, _, gh, gw] = grid.dims();
        let valid = ent.clone().slice([0..b, 0..k, F_VALID..F_VALID + 1]); // [B, K, 1]
        let tok = relu(self.embed2.forward(relu(self.embed.forward(ent))));
        let me = tok.clone().slice([0..b, 0..1, 0..D]).reshape([b, D]);
        let n = valid.clone().sum_dim(1).clamp_min(1.0); // [B, 1, 1]
        let pool = ((tok.clone() * valid.clone()).sum_dim(1) / n).reshape([b, D]);
        // Max over filled slots (tokens are >= 0, so empty slots at 0 never win wrongly).
        let pmax = (tok.clone() * valid).max_dim(1).reshape([b, D]);
        let _ = pad;

        let f = relu(self.conv2.forward(relu(self.conv1.forward(grid))));
        let flat = f.clone().flatten::<3>(2, 3);
        let gmean = flat.clone().mean_dim(2).reshape([b, CONV]);
        let gmax = flat.max_dim(2).reshape([b, CONV]);

        let a_in = Tensor::cat(vec![sc, me, pool, pmax, gmean, gmax], 1);
        let c_in = Tensor::cat(vec![a_in.clone().detach(), pr], 1);
        let h = tanh(self.p2.forward(tanh(self.p1.forward(a_in))));
        let hv = tanh(self.v2.forward(tanh(self.v1.forward(c_in))));

        let verb = self.pi_verb.forward(h.clone());
        let q = self.pi_query.forward(h.clone()).reshape([b, D, 1]);
        let ptr = tok.matmul(q).reshape([b, k]) / (D as f32).sqrt();
        let cond = self.pi_cond.forward(h).reshape([b, CONV, 1, 1]);
        let cells = self.conv_cell.forward(relu(f + cond));
        let nsp = cells.dims()[1];
        let cells = cells.reshape([b, nsp, gh * gw]);
        let val = self.v.forward(hv).reshape([b]);
        (verb, ptr, cells, val)
    }
}

/// Advantages less their mean, over their spread, per group (`group[i]`; empty: all one);
/// a group with fewer than `MIN_GROUP` steps takes the whole batch's mean and spread.
pub fn normalized_advantages(adv: &[f32], group: &[u16]) -> Vec<f32> {
    const MIN_GROUP: usize = 32;
    let stats = |idx: &mut dyn Iterator<Item = f32>| {
        let v: Vec<f32> = idx.collect();
        let n = v.len().max(1) as f32;
        let mean = v.iter().sum::<f32>() / n;
        let std = (v.iter().map(|a| (a - mean).powi(2)).sum::<f32>() / n).sqrt().max(1e-8);
        (v.len(), mean, std)
    };
    let (_, gm, gs) = stats(&mut adv.iter().copied());
    if group.len() != adv.len() {
        return adv.iter().map(|a| (a - gm) / gs).collect();
    }
    let mut by: std::collections::HashMap<u16, (f32, f32)> = std::collections::HashMap::new();
    for &g in group {
        by.entry(g).or_insert_with(|| {
            let (n, m, s) = stats(&mut adv.iter().zip(group).filter(|(_, h)| **h == g).map(|(a, _)| *a));
            if n >= MIN_GROUP { (m, s) } else { (gm, gs) }
        });
    }
    adv.iter().zip(group).map(|(a, g)| (a - by[g].0) / by[g].1).collect()
}

/// Equalises total loss weight across lessons (`group[i]`) so step-heavy lessons cannot
/// dominate gradient updates; clamped to `[0.25, 4.0]` before rescaling to mean `1.0`.
pub fn group_weights(group: &[u16]) -> Vec<f32> {
    if group.is_empty() {
        return Vec::new();
    }
    let mut counts: std::collections::HashMap<u16, usize> = std::collections::HashMap::new();
    for &g in group {
        *counts.entry(g).or_insert(0) += 1;
    }
    let n = group.len() as f32;
    let k = counts.len().max(1) as f32;
    let mut w: Vec<f32> = group.iter().map(|g| (n / (k * counts[g] as f32)).clamp(0.25, 4.0)).collect();
    let mean = w.iter().sum::<f32>() / n;
    if mean > 0.0 {
        for x in &mut w {
            *x /= mean;
        }
    }
    w
}

pub struct EntityRollout {
    pub n_envs: usize,
    pub env_lens: Vec<usize>,
    pub obs: Vec<f32>,
    pub mask: Vec<bool>,
    pub act: Vec<UnitAction>,
    pub logp: Vec<f32>,
    pub val: Vec<f32>,
    pub rew: Vec<f32>,
    pub done: Vec<bool>,
    pub last_val: Vec<f32>,
    /// Per step its group (the lesson), whose advantages are normalised apart, so that a
    /// lesson with wide returns does not drown the others' gradient; empty: one group.
    pub group: Vec<u16>,
}

pub struct EntityPpo {
    pub cfg: PpoConfig,
    pub dims: Dims,
    pub heads: Heads,
    model: Option<EntityPolicy>,
    optim: ModuleOptimizer,
    dev: Device,
    plain: Device,
    pub rng: Rng,
    /// Epsilon exploration on the verb head: the policy is `(1 − ε)·π + ε·uniform` over the
    /// legal verbs, in sampling and in the PPO ratio alike (so it stays on-policy).
    pub eps: f32,
    /// Targeted exploration: verbs to try more (`boost[verb]`), and the share of the choice
    /// given to them, uniform over those legal in the row (none legal: back to the policy).
    /// Counted in sampling and in the PPO ratio alike, as `eps`.
    pub boost: Vec<bool>,
    pub boost_eps: f32,
    /// Self-imitation: what exploration (`eps`, `boost`) picked and turned out better than
    /// expected (advantage > 0) is learnt into the policy itself, weighted by the share of the
    /// pick owed to exploration. Without it a verb the policy gives ~0 learns ~nothing from
    /// the picks exploration makes (its gradient through the mix is `π / mix` of the usual).
    pub sil: f32,
    /// Over the last update, per verb: the policy's own probability (no exploration) summed
    /// over the rows where the verb was legal, and those rows.
    pub own_prob: Vec<(f64, u64)>,
    /// Spatial heads for which `act_probs` takes the most likely cell even when it samples
    /// the verb (evaluating build placement: a rare verb such as a build is never the most
    /// likely one). Empty: none. A walk keeps its sampled cell (always the same most likely
    /// cell makes a scout or a hunter walk to the same spot over and over).
    pub greedy_cells: Vec<bool>,
    /// Fixed reference policy for KL anchoring when fine-tuning (`kl_coef > 0.0`).
    pub reference: Option<EntityPolicy>,
    pub kl_coef: f32,
    /// Only update the value head (warm-up before policy moves).
    pub value_only: bool,
}

struct Batch {
    sc: Tensor<2>,
    pr: Tensor<2>,
    ent: Tensor<3>,
    pad: Tensor<2, Bool>,
    grid: Tensor<4>,
    inv_v: Tensor<2, Bool>,
    inv_k: Tensor<2, Bool>,
    inv_c: Tensor<3, Bool>,
}

impl EntityPpo {
    pub fn new(cfg: PpoConfig, dims: Dims, heads: Heads, dev: Device) -> Self {
        assert_eq!(heads.pointer.len(), dims.v);
        assert_eq!(heads.cell.len(), dims.v);
        let ad = dev.clone().autodiff();
        let model = EntityPolicy::new(dims, cfg.hidden, &ad);
        let optim = AdamConfig::new()
            .with_epsilon(1e-5)
            .with_grad_clipping(Some(burn::optim::grad_clipping::GradientClippingConfig::Norm(cfg.max_grad_norm)))
            .init();
        let rng = Rng::new(cfg.seed);
        Self {
            cfg,
            dims,
            heads,
            model: Some(model),
            optim,
            dev: ad,
            plain: dev,
            rng,
            eps: 0.0,
            boost: Vec::new(),
            boost_eps: 0.0,
            sil: 0.0,
            own_prob: Vec::new(),
            greedy_cells: Vec::new(),
            reference: None,
            kl_coef: 0.0,
            value_only: false,
        }
    }

    pub fn freeze_reference(&mut self) {
        self.reference = Some(self.model().valid());
    }

    pub fn model(&self) -> &EntityPolicy {
        self.model.as_ref().expect("model present")
    }

    pub fn set_model(&mut self, m: EntityPolicy) {
        self.model = Some(m);
    }

    /// Tensors for `b` rows. Empty mask groups get one allowed entry so log-softmax stays finite.
    fn batch(&self, obs: &[f32], mask: &[bool], b: usize, d: &Device) -> Batch {
        let dm = self.dims;
        let (od, md, cells) = (dm.obs(), dm.mask(), dm.cells());
        let (mut sc, mut pr, mut ent, mut pad, mut gr) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut iv, mut ik, mut ic) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..b {
            let o = &obs[i * od..(i + 1) * od];
            sc.extend_from_slice(&o[..dm.s]);
            pr.extend_from_slice(&o[dm.s..dm.s + dm.p]);
            let e = &o[dm.s + dm.p..dm.s + dm.p + dm.k * dm.f];
            ent.extend_from_slice(e);
            for j in 0..dm.k {
                // Slot 0 (the asked unit) is always attended, so no row is all padding.
                pad.push(j > 0 && e[j * dm.f + F_VALID] <= 0.0);
            }
            gr.extend_from_slice(&o[dm.s + dm.p + dm.k * dm.f..]);
            let m = &mask[i * md..(i + 1) * md];
            iv.extend(m[..dm.v].iter().map(|&x| !x));
            let ks = &m[dm.v..dm.v + dm.k];
            let off = ik.len();
            ik.extend(ks.iter().map(|&x| !x));
            if !ks.iter().any(|&x| x) {
                ik[off] = false;
            }
            for s in 0..dm.nsp {
                let cs = &m[dm.v + dm.k + s * cells..dm.v + dm.k + (s + 1) * cells];
                let off = ic.len();
                ic.extend(cs.iter().map(|&x| !x));
                if !cs.iter().any(|&x| x) {
                    ic[off] = false;
                }
            }
        }
        Batch {
            sc: Tensor::<2>::from_data(TensorData::new(sc, [b, dm.s]), d),
            pr: Tensor::<2>::from_data(TensorData::new(pr, [b, dm.p]), d),
            ent: Tensor::<3>::from_data(TensorData::new(ent, [b, dm.k, dm.f]), d),
            pad: Tensor::<2, Bool>::from_data(TensorData::new(pad, [b, dm.k]), d),
            grid: Tensor::<4>::from_data(TensorData::new(gr, [b, dm.c, dm.g, dm.g]), d),
            inv_v: Tensor::<2, Bool>::from_data(TensorData::new(iv, [b, dm.v]), d),
            inv_k: Tensor::<2, Bool>::from_data(TensorData::new(ik, [b, dm.k]), d),
            inv_c: Tensor::<3, Bool>::from_data(TensorData::new(ic, [b, dm.nsp, cells]), d),
        }
    }

    /// Log-probs of the three heads: `(verb [B, V], pointer [B, K], cells [B, NSP, G*G], value [B])`.
    fn log_probs(m: &EntityPolicy, t: Batch, eps: f32, boost: (&[bool], f32)) -> (Tensor<2>, Tensor<2>, Tensor<3>, Tensor<1>, Batch) {
        let (v_lp, _, _, k_lp, c_lp, val, t) = Self::log_probs_parts(m, t, eps, boost);
        (v_lp, k_lp, c_lp, val, t)
    }

    /// As `log_probs`, with the verb head's parts: `(verb with exploration, the policy's own
    /// verb log-probs, the exploration's probability of each verb [B, V], ...)`.
    #[allow(clippy::type_complexity)]
    fn log_probs_parts(m: &EntityPolicy, t: Batch, eps: f32, boost: (&[bool], f32)) -> (Tensor<2>, Tensor<2>, Tensor<2>, Tensor<2>, Tensor<3>, Tensor<1>, Batch) {
        let (v_lg, k_lg, c_lg, val) = m.forward(t.sc.clone(), t.pr.clone(), t.ent.clone(), t.pad.clone(), t.grid.clone());
        let [b, nsp, cells] = c_lg.dims();
        let mut v_lp = masked_log_softmax(v_lg, t.inv_v.clone());
        let own = v_lp.clone();
        let mut explore = v_lp.clone().zeros_like();
        let (bmask, beps) = boost;
        let boosting = beps > 0.0 && bmask.iter().any(|&x| x);
        if eps > 0.0 || boosting {
            // Mix with the uniform over legal verbs, and over the legal boosted ones; illegal
            // verbs stay at ~0.
            let legal = t.inv_v.clone().bool_not().float();
            let n = legal.clone().sum_dim(1).clamp_min(1.0);
            let mut mix = legal.clone() / n * eps;
            let mut keep = v_lp.clone().exp().ones_like() * (1.0 - eps);
            if boosting {
                let v = legal.dims()[1];
                let bm: Vec<f32> = (0..v).map(|i| bmask.get(i).copied().unwrap_or(false) as u8 as f32).collect();
                let bm = Tensor::<2>::from_data(TensorData::new(bm, [1, v]), &legal.device());
                let boosted = legal.clone() * bm;
                let nb = boosted.clone().sum_dim(1);
                let share = nb.clone().greater_elem(0.0).float() * beps; // [B, 1]
                mix = mix + boosted / nb.clamp_min(1.0) * share.clone();
                keep = keep - share;
            }
            explore = mix.clone();
            let mix = v_lp.exp() * keep + mix + 1e-12;
            v_lp = mix.log().mask_fill(t.inv_v.clone(), -1e9);
        }
        let k_lp = masked_log_softmax(k_lg, t.inv_k.clone());
        let c_lp = masked_log_softmax(c_lg.reshape([b * nsp, cells]), t.inv_c.clone().reshape([b * nsp, cells])).reshape([b, nsp, cells]);
        (v_lp, own, explore, k_lp, c_lp, val, t)
    }

    fn pick(&mut self, row: &[f32], greedy: bool) -> usize {
        if greedy {
            (0..row.len()).max_by(|&x, &y| row[x].total_cmp(&row[y])).unwrap()
        } else {
            self.rng.sample_logp(row)
        }
    }

    /// Samples (or argmax) `(actions, joint logp, values, verb probs)`.
    pub fn act_probs(&mut self, obs: &[f32], mask: &[bool], greedy: bool) -> (Vec<UnitAction>, Vec<f32>, Vec<f32>, Vec<f32>) {
        let dm = self.dims;
        let b = obs.len() / dm.obs();
        let t = self.batch(obs, mask, b, &self.plain);
        let (v_lp, k_lp, c_lp, val, _) = Self::log_probs(&self.model().valid(), t, self.eps, (&self.boost, self.boost_eps));
        let v_lp = v_lp.into_data().try_to_vec::<f32>().unwrap();
        let k_lp = k_lp.into_data().try_to_vec::<f32>().unwrap();
        let c_lp = c_lp.into_data().try_to_vec::<f32>().unwrap();
        let val = val.into_data().try_to_vec::<f32>().unwrap();
        let cells = dm.cells();
        let (mut acts, mut logp, mut probs) = (Vec::with_capacity(b), Vec::with_capacity(b), vec![0.0; b * dm.v]);
        for i in 0..b {
            let vr = &v_lp[i * dm.v..(i + 1) * dm.v];
            for j in 0..dm.v {
                probs[i * dm.v + j] = vr[j].exp();
            }
            let verb = self.pick(vr, greedy);
            let mut lp = vr[verb];
            let mut a = UnitAction { verb, slot: 0, cell: 0 };
            if self.heads.pointer[verb] {
                let kr = &k_lp[i * dm.k..(i + 1) * dm.k];
                a.slot = self.pick(kr, greedy);
                lp += kr[a.slot];
            }
            if let Some(s) = self.heads.cell[verb] {
                let cr = &c_lp[(i * dm.nsp + s) * cells..(i * dm.nsp + s + 1) * cells];
                a.cell = self.pick(cr, greedy || self.greedy_cells.get(s).copied().unwrap_or(false));
                lp += cr[a.cell];
            }
            acts.push(a);
            logp.push(lp);
        }
        (acts, logp, val, probs)
    }

    /// Value estimates only.
    pub fn values(&mut self, obs: &[f32], mask: &[bool]) -> Vec<f32> {
        self.act_probs(obs, mask, true).2
    }

    /// Per-row selectors for the taken action: `(verb idx, slot idx, cell flat idx, uses pointer, uses cell)`.
    fn taken(&self, acts: &[&UnitAction], d: &Device) -> (Tensor<2, Int>, Tensor<2, Int>, Tensor<2, Int>, Tensor<1>, Tensor<1>) {
        let b = acts.len();
        let cells = self.dims.cells();
        let i2 = |v: Vec<i64>| Tensor::<2, Int>::from_data(TensorData::new(v, [b, 1]), d);
        let f1 = |v: Vec<f32>| Tensor::<1>::from_data(TensorData::new(v, [b]), d);
        (
            i2(acts.iter().map(|a| a.verb as i64).collect()),
            i2(acts.iter().map(|a| if self.heads.pointer[a.verb] { a.slot as i64 } else { 0 }).collect()),
            i2(acts.iter().map(|a| self.heads.cell[a.verb].map_or(0, |s| (s * cells + a.cell) as i64)).collect()),
            f1(acts.iter().map(|a| self.heads.pointer[a.verb] as u8 as f32).collect()),
            f1(acts.iter().map(|a| self.heads.cell[a.verb].is_some() as u8 as f32).collect()),
        )
    }

    /// Probability mass the verb head puts on pointer verbs and on each spatial verb: `([B], [B, NSP])`.
    fn head_weights(&self, v_p: Tensor<2>, d: &Device) -> (Tensor<1>, Tensor<2>) {
        let dm = self.dims;
        let b = v_p.dims()[0];
        let ptr_sel = Tensor::<2>::from_data(TensorData::new(self.heads.pointer.iter().map(|&x| x as u8 as f32).collect::<Vec<_>>(), [dm.v, 1]), d);
        let mut sp = vec![0.0f32; dm.v * dm.nsp];
        for (j, c) in self.heads.cell.iter().enumerate() {
            if let Some(s) = c {
                sp[j * dm.nsp + s] = 1.0;
            }
        }
        let sp_sel = Tensor::<2>::from_data(TensorData::new(sp, [dm.v, dm.nsp]), d);
        (v_p.clone().matmul(ptr_sel).reshape([b]), v_p.matmul(sp_sel))
    }

    /// One PPO update over an env-major rollout.
    pub fn update(&mut self, r: &EntityRollout) -> UpdateStats {
        let (adv, ret) = gae_varlen(&r.rew, &r.val, &r.done, &r.env_lens, &r.last_val, self.cfg.gamma, self.cfg.lam);
        let dm = self.dims;
        let (od, md, cells) = (dm.obs(), dm.mask(), dm.cells());
        let mut order: Vec<usize> = (0..adv.len()).collect();
        if order.is_empty() {
            return UpdateStats::default();
        }
        let norm = normalized_advantages(&adv, &r.group);
        let weights = if r.group.len() == adv.len() { group_weights(&r.group) } else { vec![1.0; adv.len()] };
        let mut st = UpdateStats { explained_var: explained_variance(&r.val, &ret), ..Default::default() };
        let mut k = 0.0;
        self.own_prob = vec![(0.0, 0); dm.v];
        for epoch in 0..self.cfg.epochs {
            self.rng.shuffle(&mut order);
            for chunk in order.chunks(self.cfg.minibatch) {
                let b = chunk.len();
                let obs: Vec<f32> = chunk.iter().flat_map(|&i| r.obs[i * od..(i + 1) * od].iter().copied()).collect();
                let mask: Vec<bool> = chunk.iter().flat_map(|&i| r.mask[i * md..(i + 1) * md].iter().copied()).collect();
                let t = self.batch(&obs, &mask, b, &self.dev);
                let acts: Vec<&UnitAction> = chunk.iter().map(|&i| &r.act[i]).collect();
                let (tv, tk, tc, use_k, use_c) = self.taken(&acts, &self.dev);
                let f1 = |v: Vec<f32>| Tensor::<1>::from_data(TensorData::new(v, [b]), &self.dev);
                let old_lp = f1(chunk.iter().map(|&i| r.logp[i]).collect());
                let a = f1(chunk.iter().map(|&i| norm[i]).collect());
                let rt = f1(chunk.iter().map(|&i| ret[i]).collect());
                let w = f1(chunk.iter().map(|&i| weights[i]).collect());

                let (v_lp, v_own, v_explore, k_lp, c_lp, v, t) = Self::log_probs_parts(self.model(), t, self.eps, (&self.boost, self.boost_eps));
                if epoch == 0 {
                    let own: Vec<f32> = v_own.clone().exp().into_data().iter::<f32>().collect();
                    for (row, &i) in chunk.iter().enumerate() {
                        for j in 0..dm.v {
                            if r.mask[i * md + j] {
                                self.own_prob[j].0 += own[row * dm.v + j] as f64;
                                self.own_prob[j].1 += 1;
                            }
                        }
                    }
                }
                let v_safe = v_lp.clone().mask_fill(t.inv_v.clone(), 0.0);
                let k_safe = k_lp.clone().mask_fill(t.inv_k.clone(), 0.0);
                let c_safe = c_lp.clone().mask_fill(t.inv_c.clone(), 0.0);
                let c_flat = c_safe.clone().reshape([b, dm.nsp * cells]);
                // Self-imitation: the share of the pick owed to exploration, times how much
                // better than expected it went, learnt into the policy's own verb.
                let sil = if self.sil > 0.0 {
                    let taken_mix = v_lp.clone().gather(1, tv.clone()).reshape([b]).detach().exp();
                    let owed = (v_explore.gather(1, tv.clone()).reshape([b]).detach() / taken_mix.clamp_min(1e-12)).clamp(0.0, 1.0);
                    let good = a.clone().clamp_min(0.0);
                    let own_taken = v_own.clone().mask_fill(t.inv_v.clone(), 0.0).gather(1, tv.clone()).reshape([b]);
                    Some((own_taken * owed * good * w.clone()).mean().neg() * self.sil)
                } else {
                    None
                };
                let new_lp = v_lp.clone().gather(1, tv).reshape([b]) + use_k * k_safe.clone().gather(1, tk).reshape([b]) + use_c * c_flat.gather(1, tc).reshape([b]);

                let ratio = (new_lp.clone() - old_lp.clone()).exp();
                let s1 = ratio.clone() * a.clone();
                let s2 = ratio.clone().clamp(1.0 - self.cfg.clip, 1.0 + self.cfg.clip) * a;
                let pl = (s1.min_pair(s2) * w.clone()).mean().neg();
                let vl = ((v - rt).powi_scalar(2) * w.clone()).mean();
                let v_p = v_lp.exp();
                let (w_k, w_c) = self.head_weights(v_p.clone(), &self.dev);
                let ent_v = (v_p.clone() * v_safe.clone()).sum_dim(1).neg().reshape([b]);
                let ent_k = (k_lp.exp() * k_safe).sum_dim(1).neg().reshape([b]);
                let ent_c = (c_lp.exp() * c_safe).sum_dim(2).neg().reshape([b, dm.nsp]);
                // Sub-head entropies scaled to at most 1 (by ln of their size): unscaled, a verb
                // with a 256-cell head would earn ~5.5 nats of bonus just for being picked.
                let ent_k = ent_k / (dm.k as f32).ln();
                let ent_c = ent_c / (cells as f32).ln();
                let ent = ((ent_v + w_k * ent_k + (w_c * ent_c).sum_dim(1).reshape([b])) * w.clone()).mean();
                let mut loss = pl.clone() + vl.clone() * self.cfg.vf_coef - ent.clone() * self.cfg.ent_coef;
                if let Some(sil) = sil {
                    loss = loss + sil;
                }
                if self.kl_coef > 0.0
                    && let Some(ref_m) = &self.reference
                {
                    let t_ref = self.batch(&obs, &mask, b, &self.plain);
                    let (ref_v_lp, _, _, _, t_ref) = Self::log_probs(ref_m, t_ref, self.eps, (&self.boost, self.boost_eps));
                    let ref_safe_data = ref_v_lp.mask_fill(t_ref.inv_v, 0.0).into_data();
                    let ref_safe = Tensor::<2>::from_data(ref_safe_data, &self.dev);
                    let kl = (v_p * (v_safe - ref_safe)).sum_dim(1).reshape([b]);
                    loss = loss + (kl * w).mean() * self.kl_coef;
                }
                if self.value_only {
                    loss = vl.clone() * self.cfg.vf_coef;
                }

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

    /// Imitation of a script's orders (all heads, the policy's own probabilities, no value
    /// target), weighted by `coef`, one pass; returns the share of rows whose verb the policy
    /// already picks most.
    pub fn imitate(&mut self, obs: &[f32], mask: &[bool], acts: &[UnitAction], coef: f32) -> f32 {
        let dm = self.dims;
        let (od, md, cells) = (dm.obs(), dm.mask(), dm.cells());
        let mut order: Vec<usize> = (0..acts.len()).collect();
        self.rng.shuffle(&mut order);
        let (mut hit, mut tot) = (0usize, 0usize);
        for chunk in order.chunks(self.cfg.minibatch) {
            let b = chunk.len();
            let o: Vec<f32> = chunk.iter().flat_map(|&i| obs[i * od..(i + 1) * od].iter().copied()).collect();
            let m: Vec<bool> = chunk.iter().flat_map(|&i| mask[i * md..(i + 1) * md].iter().copied()).collect();
            let t = self.batch(&o, &m, b, &self.dev);
            let a: Vec<&UnitAction> = chunk.iter().map(|&i| &acts[i]).collect();
            let (tv, tk, tc, use_k, use_c) = self.taken(&a, &self.dev);
            let (v_lp, k_lp, c_lp, _, t) = Self::log_probs(self.model(), t, 0.0, (&[], 0.0));
            let pred: Vec<i64> = v_lp.clone().argmax(1).into_data().iter::<i64>().collect();
            hit += chunk.iter().zip(&pred).filter(|(i, p)| acts[**i].verb == **p as usize).count();
            tot += b;
            let v_safe = v_lp.mask_fill(t.inv_v, 0.0);
            let k_safe = k_lp.mask_fill(t.inv_k, 0.0);
            let c_flat = c_lp.mask_fill(t.inv_c, 0.0).reshape([b, dm.nsp * cells]);
            let lp = v_safe.gather(1, tv).reshape([b]) + use_k * k_safe.gather(1, tk).reshape([b]) + use_c * c_flat.gather(1, tc).reshape([b]);
            let loss = lp.mean().neg() * coef;
            let grads = GradientsParams::from_grads(loss.backward(), self.model());
            let model = self.model.take().unwrap();
            self.model = Some(self.optim.step(self.cfg.lr, model, grads));
        }
        hit as f32 / tot.max(1) as f32
    }

    /// Weighted behaviour cloning of `acts` (all heads) plus the value head on `ret`;
    /// returns `(overall_verb_acc, per_verb_hits_and_totals)`.
    pub fn bc_update(
        &mut self,
        obs: &[f32],
        mask: &[bool],
        acts: &[UnitAction],
        ret: &[f32],
        verb_weights: &[f32],
        epochs: usize,
    ) -> (f32, Vec<(usize, usize)>) {
        let dm = self.dims;
        let (od, md, cells) = (dm.obs(), dm.mask(), dm.cells());
        let mut order: Vec<usize> = (0..acts.len()).collect();
        let mut acc = 0.0;
        let mut per_verb = vec![(0usize, 0usize); dm.v];
        for _ in 0..epochs {
            self.rng.shuffle(&mut order);
            let (mut hit, mut tot) = (0usize, 0usize);
            per_verb.fill((0, 0));
            for chunk in order.chunks(self.cfg.minibatch) {
                let b = chunk.len();
                let o: Vec<f32> = chunk.iter().flat_map(|&i| obs[i * od..(i + 1) * od].iter().copied()).collect();
                let m: Vec<bool> = chunk.iter().flat_map(|&i| mask[i * md..(i + 1) * md].iter().copied()).collect();
                let t = self.batch(&o, &m, b, &self.dev);
                let a: Vec<&UnitAction> = chunk.iter().map(|&i| &acts[i]).collect();
                let (tv, tk, tc, use_k, use_c) = self.taken(&a, &self.dev);
                let rt = Tensor::<1>::from_data(TensorData::new(chunk.iter().map(|&i| ret[i]).collect::<Vec<_>>(), [b]), &self.dev);
                let w_data: Vec<f32> = chunk.iter().map(|&i| verb_weights.get(acts[i].verb).copied().unwrap_or(1.0).max(0.0)).collect();
                let wt = Tensor::<1>::from_data(TensorData::new(w_data, [b]), &self.dev);
                // Behaviour cloning fits the policy itself, without the exploration mix.
                let (v_lp, k_lp, c_lp, v, t) = Self::log_probs(self.model(), t, 0.0, (&[], 0.0));
                let pred: Vec<i64> = v_lp.clone().argmax(1).into_data().iter::<i64>().collect();
                for (&i, &p) in chunk.iter().zip(&pred) {
                    let v_true = acts[i].verb;
                    if v_true < dm.v {
                        per_verb[v_true].1 += 1;
                        if p as usize == v_true {
                            per_verb[v_true].0 += 1;
                            hit += 1;
                        }
                    }
                    tot += 1;
                }
                let k_safe = k_lp.mask_fill(t.inv_k, 0.0);
                let c_flat = c_lp.mask_fill(t.inv_c, 0.0).reshape([b, dm.nsp * cells]);
                let lp = v_lp.gather(1, tv).reshape([b]) + use_k * k_safe.gather(1, tk).reshape([b]) + use_c * c_flat.gather(1, tc).reshape([b]);
                let loss = (lp * wt).mean().neg() + (v - rt).powi_scalar(2).mean() * self.cfg.vf_coef;
                let grads = GradientsParams::from_grads(loss.backward(), self.model());
                let model = self.model.take().unwrap();
                self.model = Some(self.optim.step(self.cfg.lr, model, grads));
            }
            acc = hit as f32 / tot.max(1) as f32;
        }
        (acc, per_verb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two lessons, one with ten times the other's spread: each comes out with mean 0 and
    /// spread 1; a group too small takes the batch's.
    #[test]
    fn advantages_are_normalised_per_lesson() {
        let adv: Vec<f32> = (0..200).map(|i| if i % 2 == 0 { (i % 7) as f32 * 10.0 } else { (i % 5) as f32 * 0.1 + 3.0 }).collect();
        let group: Vec<u16> = (0..200).map(|i| (i % 2) as u16).collect();
        let a = normalized_advantages(&adv, &group);
        for g in 0..2u16 {
            let v: Vec<f32> = a.iter().zip(&group).filter(|(_, h)| **h == g).map(|(x, _)| *x).collect();
            let m = v.iter().sum::<f32>() / v.len() as f32;
            let s = (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
            assert!(m.abs() < 1e-4 && (s - 1.0).abs() < 1e-3, "group {g}: mean {m} spread {s}");
        }
        let mut few = group.clone();
        few[1] = 9;
        let b = normalized_advantages(&adv, &few);
        assert_eq!(b[1], normalized_advantages(&adv, &[])[1]);
    }

    fn dims() -> Dims {
        Dims { s: 3, p: 2, k: 5, f: 4, c: 2, g: 4, v: 4, nsp: 2 }
    }

    fn heads() -> Heads {
        Heads { pointer: vec![false, true, false, false], cell: vec![None, None, Some(0), Some(1)] }
    }

    fn rows(dm: Dims, b: usize, rng: &mut Rng) -> (Vec<f32>, Vec<bool>) {
        let mut obs = Vec::new();
        let mut mask = Vec::new();
        for _ in 0..b {
            let mut o: Vec<f32> = (0..dm.obs()).map(|_| rng.below(100) as f32 / 100.0).collect();
            for j in 0..dm.k {
                o[dm.s + dm.p + j * dm.f + F_VALID] = (j < 3) as u8 as f32;
            }
            obs.extend(o);
            let mut m = vec![true; dm.mask()];
            m[0] = false; // verb 0 forbidden
            for j in 3..dm.k {
                m[dm.v + j] = false; // empty slots
            }
            mask.extend(m);
        }
        (obs, mask)
    }

    #[test]
    fn epsilon_gives_every_legal_verb_its_share() {
        let dims = Dims { s: 2, p: 1, k: 3, f: 2, c: 1, g: 2, v: 4, nsp: 1 };
        let heads = Heads { pointer: vec![false; 4], cell: vec![None; 4] };
        let mut ppo = EntityPpo::new(PpoConfig { hidden: 8, ..Default::default() }, dims, heads, Device::flex());
        ppo.eps = 0.2;
        let obs = vec![0.3; dims.obs()];
        let mut mask = vec![true; dims.mask()];
        mask[3] = false;
        let (_, _, _, probs) = ppo.act_probs(&obs, &mask, false);
        assert!((probs.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{probs:?}");
        assert!(probs[..3].iter().all(|&p| p >= 0.2 / 3.0 - 1e-5), "{probs:?}");
        assert!(probs[3] < 1e-6, "{probs:?}");
    }

    #[test]
    fn boosted_verbs_get_their_share_when_legal() {
        let dims = Dims { s: 2, p: 1, k: 3, f: 2, c: 1, g: 2, v: 4, nsp: 1 };
        let heads = Heads { pointer: vec![false; 4], cell: vec![None; 4] };
        let mut ppo = EntityPpo::new(PpoConfig { hidden: 8, ..Default::default() }, dims, heads, Device::flex());
        ppo.boost = vec![false, false, true, true];
        ppo.boost_eps = 0.3;
        let obs = vec![0.3; dims.obs()];
        let mut mask = vec![true; dims.mask()];
        mask[3] = false; // only verb 2 of the boosted is legal
        let (_, _, _, probs) = ppo.act_probs(&obs, &mask, false);
        assert!((probs.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{probs:?}");
        assert!(probs[2] >= 0.3 - 1e-5 && probs[3] < 1e-6, "{probs:?}");
        // No boosted verb legal: the policy alone.
        mask[2] = false;
        let (_, _, _, probs) = ppo.act_probs(&obs, &mask, false);
        assert!((probs.iter().sum::<f32>() - 1.0).abs() < 1e-4 && probs[2] < 1e-6, "{probs:?}");
    }

    /// A verb exploration picks (`boost`) that always pays: with self-imitation the policy's
    /// own probability of it grows much more than without.
    #[test]
    fn self_imitation_learns_what_exploration_found() {
        let dims = Dims { s: 2, p: 1, k: 3, f: 2, c: 1, g: 2, v: 4, nsp: 1 };
        let heads = Heads { pointer: vec![false; 4], cell: vec![None; 4] };
        let gain = |sil: f32| {
            let cfg = PpoConfig { hidden: 8, epochs: 2, minibatch: 32, seed: 5, lr: 3e-3, ..Default::default() };
            let mut ppo = EntityPpo::new(cfg, dims, heads.clone(), Device::flex());
            ppo.boost = vec![false, false, false, true];
            ppo.boost_eps = 0.3;
            ppo.sil = sil;
            let obs = vec![0.3; dims.obs() * 64];
            let mask = vec![true; dims.mask() * 64];
            let own = |ppo: &mut EntityPpo| {
                ppo.boost_eps = 0.0;
                let p = ppo.act_probs(&obs[..dims.obs()], &mask[..dims.mask()], true).3[3];
                ppo.boost_eps = 0.3;
                p
            };
            // The policy first all but forgot verb 3 (as houses after a long run without).
            let zeros = vec![UnitAction { verb: 0, slot: 0, cell: 0 }; 64];
            while own(&mut ppo) > 0.005 {
                ppo.imitate(&obs, &mask, &zeros, 1.0);
            }
            let p0 = own(&mut ppo);
            for _ in 0..10 {
                let (act, logp, val, _) = ppo.act_probs(&obs, &mask, false);
                let rew: Vec<f32> = act.iter().map(|a| (a.verb == 3) as u8 as f32).collect();
                let r = EntityRollout { n_envs: 64, env_lens: vec![1; 64], obs: obs.clone(), mask: mask.clone(), act, logp, val, rew, done: vec![true; 64], last_val: vec![0.0; 64], group: Vec::new() };
                ppo.update(&r);
            }
            let p1 = own(&mut ppo);
            assert!(ppo.own_prob[3].1 > 0);
            p1 - p0
        };
        let (without, with) = (gain(0.0), gain(1.0));
        println!("own probability gained: without {without:.4}, with {with:.4}");
        assert!(with > 3.0 * without.max(0.0) + 0.01, "own probability gained: without {without:.3}, with {with:.3}");
    }

    #[test]
    fn sampling_respects_masks_and_update_is_finite() {
        let dm = dims();
        let cfg = PpoConfig { hidden: 16, epochs: 2, minibatch: 8, seed: 3, ..Default::default() };
        let mut ppo = EntityPpo::new(cfg, dm, heads(), Device::flex());
        let mut rng = Rng::new(9);
        let b = 24;
        let (obs, mask) = rows(dm, b, &mut rng);
        let (acts, logp, val, probs) = ppo.act_probs(&obs, &mask, false);
        assert_eq!(acts.len(), b);
        for (i, a) in acts.iter().enumerate() {
            assert_ne!(a.verb, 0, "masked verb sampled");
            if a.verb == 1 {
                assert!(a.slot < 3, "pointer into an empty slot");
            }
            assert!(logp[i].is_finite() && logp[i] <= 0.0);
            assert!(val[i].is_finite());
            assert!(probs[i * dm.v].abs() < 1e-6);
        }
        let r = EntityRollout {
            n_envs: 2,
            env_lens: vec![12, 12],
            obs,
            mask,
            act: acts,
            logp,
            val,
            rew: (0..b).map(|i| (i % 3) as f32 - 1.0).collect(),
            done: (0..b).map(|i| i % 12 == 11).collect(),
            last_val: vec![0.0, 0.0],
            group: (0..b).map(|i| (i % 2) as u16).collect(),
        };
        let st = ppo.update(&r);
        assert!(st.policy_loss.is_finite() && st.value_loss.is_finite() && st.entropy.is_finite());
        let (acc, per_verb) = ppo.bc_update(&r.obs, &r.mask, &r.act, &r.rew, &[1.0, 2.0, 1.0], 2);
        assert!((0.0..=1.0).contains(&acc));
        assert_eq!(per_verb.len(), dims().v);
        assert_eq!(per_verb.iter().map(|x| x.1).sum::<usize>(), r.act.len());
    }

    #[test]
    fn group_weights_equalize_lesson_totals() {
        let mut group = vec![0u16; 200];
        group.extend(vec![1u16; 50]);
        let w = group_weights(&group);
        assert_eq!(w.len(), 250);
        let mean = w.iter().sum::<f32>() / w.len() as f32;
        let tot0: f32 = w[..200].iter().sum();
        let tot1: f32 = w[200..].iter().sum();
        assert!((mean - 1.0).abs() < 1e-4, "mean {mean}");
        assert!((tot0 - tot1).abs() < 1e-3, "tot0={tot0} tot1={tot1}");
    }

    #[test]
    fn load_growing_pads_extra_entity_and_privileged_features() {
        let new_dm = Dims { s: 3, p: 6, k: 4, f: 7, c: 2, g: 3, v: 6, nsp: 2 };
        let old_dm = Dims { p: 2, f: 4, v: 4, ..new_dm };
        let old_heads = Heads { pointer: vec![false, true, false, false], cell: vec![None, None, Some(0), Some(1)] };
        let new_heads = Heads { pointer: vec![false, true, false, false, false, false], cell: vec![None, None, Some(0), Some(1), None, None] };
        let cfg = PpoConfig { hidden: 12, epochs: 1, minibatch: 4, seed: 5, ..Default::default() };
        let mut old_ppo = EntityPpo::new(cfg.clone(), old_dm, old_heads, Device::flex());
        let mut rng = Rng::new(77);
        let (old_obs, old_mask) = rows(old_dm, 1, &mut rng);
        let (_, _, old_val, old_probs) = old_ppo.act_probs(&old_obs, &old_mask, true);

        let path = format!("/tmp/aoe_test_grow_{}", std::process::id());
        old_ppo.model().clone().save_file(&path).unwrap();

        let mut new_ppo = EntityPpo::new(cfg, new_dm, new_heads, Device::flex());
        let grown = new_ppo.model().clone().load_growing(&path, new_dm, 12, &[3], 4, &[2]);
        new_ppo.set_model(grown);
        let _ = std::fs::remove_file(format!("{path}.bpk"));

        let mut new_obs = vec![0.0f32; new_dm.obs()];
        new_obs[..old_dm.s].copy_from_slice(&old_obs[..old_dm.s]);
        new_obs[new_dm.s..new_dm.s + old_dm.p].copy_from_slice(&old_obs[old_dm.s..old_dm.s + old_dm.p]);
        for j in 0..old_dm.k {
            let so = old_dm.s + old_dm.p + j * old_dm.f;
            let sn = new_dm.s + new_dm.p + j * new_dm.f;
            new_obs[sn..sn + old_dm.f].copy_from_slice(&old_obs[so..so + old_dm.f]);
        }
        let go = old_dm.s + old_dm.p + old_dm.k * old_dm.f;
        let gn = new_dm.s + new_dm.p + new_dm.k * new_dm.f;
        new_obs[gn..].copy_from_slice(&old_obs[go..]);

        let mut new_mask = vec![false; new_dm.mask()];
        new_mask[..old_dm.v].copy_from_slice(&old_mask[..old_dm.v]);
        new_mask[new_dm.v..new_dm.v + new_dm.k].copy_from_slice(&old_mask[old_dm.v..old_dm.v + old_dm.k]);
        new_mask[new_dm.v + new_dm.k..].copy_from_slice(&old_mask[old_dm.v + old_dm.k..]);

        let (acts, logp, new_val, new_probs) = new_ppo.act_probs(&new_obs, &new_mask, true);
        assert!((old_val[0] - new_val[0]).abs() < 1e-4, "val: {} vs {}", old_val[0], new_val[0]);
        for v in 0..old_dm.v {
            assert!((old_probs[v] - new_probs[v]).abs() < 1e-4, "verb {v}: {} vs {}", old_probs[v], new_probs[v]);
        }
        let r = EntityRollout {
            n_envs: 1,
            env_lens: vec![1],
            obs: new_obs,
            mask: new_mask,
            act: acts,
            logp,
            val: new_val,
            rew: vec![0.5],
            done: vec![true],
            last_val: vec![0.0],
            group: vec![0],
        };
        let st = new_ppo.update(&r);
        assert!(st.policy_loss.is_finite() && st.value_loss.is_finite());
    }

    #[test]
    fn kl_anchor_and_value_only_update() {
        let dm = dims();
        let cfg = PpoConfig { hidden: 16, epochs: 1, minibatch: 8, seed: 11, ..Default::default() };
        let mut ppo = EntityPpo::new(cfg, dm, heads(), Device::flex());
        ppo.freeze_reference();
        ppo.kl_coef = 0.05;
        ppo.value_only = true;
        let mut rng = Rng::new(13);
        let b = 16;
        let (obs, mask) = rows(dm, b, &mut rng);
        let (acts, logp, val, _) = ppo.act_probs(&obs, &mask, false);
        let before_pi: Vec<f32> = ppo.model().pi_verb.weight.val().into_data().try_to_vec().unwrap();
        let r = EntityRollout {
            n_envs: 2,
            env_lens: vec![8, 8],
            obs,
            mask,
            act: acts,
            logp,
            val,
            rew: (0..b).map(|i| (i % 3) as f32 - 1.0).collect(),
            done: (0..b).map(|i| i % 8 == 7).collect(),
            last_val: vec![0.0, 0.0],
            group: (0..b).map(|i| (i % 2) as u16).collect(),
        };
        let st = ppo.update(&r);
        assert!(st.value_loss.is_finite());
        let after_pi: Vec<f32> = ppo.model().pi_verb.weight.val().into_data().try_to_vec().unwrap();
        assert_eq!(before_pi, after_pi, "value_only must not alter actor pi_verb weights");

        ppo.value_only = false;
        let st2 = ppo.update(&r);
        assert!(st2.policy_loss.is_finite() && st2.value_loss.is_finite());
    }
}
