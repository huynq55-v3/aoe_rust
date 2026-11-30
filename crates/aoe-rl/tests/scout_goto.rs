use aoe_rl::envs::scout_goto::{ACT, OBS, ScoutGoto};
use aoe_rl::vecenv::VecEnv;

fn dat() -> Option<aoe_assets::DatFile> {
    let path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("AOE1/data2/empires.dat");
    path.exists().then(|| aoe_assets::DatFile::load_file(&path).unwrap())
}

/// Hand baseline: allowed direction best aligned with the target. Gives the success rate a
/// policy needs no learning for, and checks masks / resets / rewards.
#[test]
fn straight_line_baseline() {
    let d = dat();
    let mut env = ScoutGoto::new(16, 777 + 1, 8, d.as_ref());
    let n = env.n_envs();
    let (mut obs, mut mask) = (vec![0.0; n * OBS], vec![false; n * ACT]);
    let (mut rew, mut done) = (vec![0.0; n], vec![false; n]);
    env.reset(&mut obs, &mut mask);
    let dirs: [(f32, f32); 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0), (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0)];
    let mut eps = Vec::new();
    while eps.len() < 500 {
        let act: Vec<usize> = (0..n)
            .map(|i| {
                let o = &obs[i * OBS..];
                let (tx, ty) = (o[0], o[1]);
                (0..8)
                    .filter(|&k| mask[i * ACT + 1 + k])
                    .max_by(|&a, &b| {
                        let s = |k: usize| {
                            let l = (dirs[k].0 * dirs[k].0 + dirs[k].1 * dirs[k].1).sqrt();
                            (dirs[k].0 * tx + dirs[k].1 * ty) / l
                        };
                        s(a).total_cmp(&s(b))
                    })
                    .map_or(0, |k| k + 1)
            })
            .collect();
        for (i, &a) in act.iter().enumerate() {
            assert!(mask[i * ACT + a]);
        }
        let before: Vec<_> = (0..n).map(|i| env.debug_state(i)).collect();
        let fin = env.step(&act, &mut obs, &mut mask, &mut rew, &mut done);
        for (i, b) in before.iter().enumerate() {
            if done[i] && b.2 + 1 >= 90 && std::env::var("GOTO_DIAG").is_ok() {
                eprintln!("fail: pos {:?} target {:?} dist {:.2} state {} act {} mask {:?}", b.0, b.1, b.0.distance(b.1), b.3, act[i], &mask[i * ACT..(i + 1) * ACT]);
            }
        }
        eps.extend(fin);
    }
    let s = eps.iter().filter(|e| e.success).count() as f32 / eps.len() as f32;
    let len = eps.iter().filter(|e| e.success).map(|e| e.len).sum::<u32>() as f32 / eps.iter().filter(|e| e.success).count().max(1) as f32;
    eprintln!("straight-line baseline: success {:.1}% over {} episodes, {len:.1} decisions when reached; unreachable targets resampled: {}", s * 100.0, eps.len(), env.unreachable_targets());
    assert!(s > 0.5, "arena broken? baseline success {s}");
}
