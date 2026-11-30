//! Generalized Advantage Estimation on time-major buffers (`idx = t * n_envs + e`).

/// `done[t*n+e]`: the episode of env `e` ended with step `t` (no bootstrap across it).
/// `last_val[e]`: value of the observation after the last step. Returns (advantages, returns).
pub fn gae(rew: &[f32], val: &[f32], done: &[bool], last_val: &[f32], n_envs: usize, gamma: f32, lam: f32) -> (Vec<f32>, Vec<f32>) {
    let len = rew.len();
    assert!(n_envs > 0 && len % n_envs == 0 && val.len() == len && done.len() == len && last_val.len() == n_envs);
    let steps = len / n_envs;
    let mut adv = vec![0.0; len];
    for e in 0..n_envs {
        let mut next_val = last_val[e];
        let mut next_adv = 0.0;
        for t in (0..steps).rev() {
            let i = t * n_envs + e;
            let nonterm = if done[i] { 0.0 } else { 1.0 };
            let delta = rew[i] + gamma * next_val * nonterm - val[i];
            next_adv = delta + gamma * lam * nonterm * next_adv;
            adv[i] = next_adv;
            next_val = val[i];
        }
    }
    let ret = adv.iter().zip(val).map(|(a, v)| a + v).collect();
    (adv, ret)
}

/// 1 - Var(ret - val) / Var(ret).
pub fn explained_variance(val: &[f32], ret: &[f32]) -> f32 {
    let n = ret.len() as f32;
    let mean = |x: &mut dyn Iterator<Item = f32>| x.sum::<f32>() / n;
    let mr = mean(&mut ret.iter().copied());
    let var_r = mean(&mut ret.iter().map(|r| (r - mr).powi(2)));
    let d: Vec<f32> = ret.iter().zip(val).map(|(r, v)| r - v).collect();
    let md = mean(&mut d.iter().copied());
    let var_d = mean(&mut d.iter().map(|x| (x - md).powi(2)));
    if var_r < 1e-12 { f32::NAN } else { 1.0 - var_d / var_r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_computed() {
        // gamma 0.9, lambda 0.8, episode ends after t=1.
        // t2: 1 + 0.9*2.0 - 0.5 = 2.3
        // t1: 1 - 0.5 = 0.5 (terminal)
        // t0: (1 + 0.9*0.5 - 0.5) + 0.72*0.5 = 0.95 + 0.36 = 1.31
        let (adv, ret) = gae(&[1.0; 3], &[0.5; 3], &[false, true, false], &[2.0], 1, 0.9, 0.8);
        for (a, b) in adv.iter().zip([1.31, 0.5, 2.3]) {
            assert!((a - b).abs() < 1e-5, "{adv:?}");
        }
        for (a, b) in ret.iter().zip([1.81, 1.0, 2.8]) {
            assert!((a - b).abs() < 1e-5, "{ret:?}");
        }
    }

    /// Against the direct definition A_t = sum_k (gamma*lambda)^k delta_{t+k}, cut at dones,
    /// with interleaved envs.
    #[test]
    fn matches_direct_sum() {
        let mut r = crate::rng::Rng::new(3);
        let (n, steps, g, l) = (3usize, 17usize, 0.97f32, 0.9f32);
        let len = n * steps;
        let rew: Vec<f32> = (0..len).map(|_| r.range(-1.0, 1.0)).collect();
        let val: Vec<f32> = (0..len).map(|_| r.range(-1.0, 1.0)).collect();
        let done: Vec<bool> = (0..len).map(|_| r.f32() < 0.15).collect();
        let last: Vec<f32> = (0..n).map(|_| r.range(-1.0, 1.0)).collect();
        let (adv, _) = gae(&rew, &val, &done, &last, n, g, l);
        for e in 0..n {
            for t in 0..steps {
                let mut a = 0.0f64;
                let mut w = 1.0f64;
                for k in t..steps {
                    let i = k * n + e;
                    let nv = if done[i] { 0.0 } else if k + 1 < steps { val[(k + 1) * n + e] } else { last[e] };
                    let delta = rew[i] as f64 + g as f64 * nv as f64 - val[i] as f64;
                    a += w * delta;
                    if done[i] {
                        break;
                    }
                    w *= (g * l) as f64;
                }
                let got = adv[t * n + e] as f64;
                assert!((got - a).abs() < 1e-5, "e{e} t{t}: {got} vs {a}");
            }
        }
    }

    #[test]
    fn explained_variance_perfect_and_zero() {
        let ret = [1.0, 2.0, 3.0, 4.0];
        assert!((explained_variance(&ret, &ret) - 1.0).abs() < 1e-6);
        assert!(explained_variance(&[2.5; 4], &ret).abs() < 1e-6);
    }
}
