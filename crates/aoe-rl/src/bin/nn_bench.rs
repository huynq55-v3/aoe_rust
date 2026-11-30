//! M0: picks the NN backend by measurement (docs/RL_DESIGN.md §3.2).
//!
//!   cargo run --release -p aoe-rl --bin nn_bench [-- --dat ~/AOE1] [--quick]
//!
//! For each backend (flex CPU, ndarray CPU, Vulkan on the Iris Xe) and two micro-sized
//! networks, measures:
//!   * inference at batch 256 / 4096 (no autodiff)
//!   * one PPO-style train step at batch 4096: forward + backward + Adam
//! each alone, and again while 4 simulator threads run a 50-unit battle, also reporting
//! how much the simulator slows down. Every timed region ends with a device→host read
//! (`into_data` / `into_scalar`) so asynchronous GPU work is fully counted.

use aoe_core::{Command, PlayerId, UnitKind, World};
use burn::module::Module;
use burn::nn::transformer::{TransformerEncoder, TransformerEncoderConfig, TransformerEncoderInput};
use burn::nn::{Linear, LinearConfig};
use burn::optim::{AdamConfig, GradientsParams, Optimizer};
use burn::tensor::activation::{log_softmax, relu};
use burn::tensor::{Device, DeviceKind, Distribution, Tensor};
use glam::Vec2;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

const SELF_DIM: usize = 24;
const ENT: usize = 12;
const ENT_DIM: usize = 12;
const MAP_DIM: usize = 3 * 15 * 15;
const N_ACT: usize = 22;

// ------------------------------------------------------------------ networks

/// ~25k params: flat MLP over [self, enemies, local map].
#[derive(Module, Debug)]
struct Mlp {
    l1: Linear,
    l2: Linear,
    pi: Linear,
    v: Linear,
}

impl Mlp {
    fn new(d: &Device) -> Self {
        let inp = SELF_DIM + ENT * ENT_DIM + MAP_DIM;
        Self {
            l1: LinearConfig::new(inp, 24).init(d),
            l2: LinearConfig::new(24, 96).init(d),
            pi: LinearConfig::new(96, N_ACT).init(d),
            v: LinearConfig::new(96, 1).init(d),
        }
    }
    fn forward(&self, x: &Batch) -> (Tensor<2>, Tensor<2>) {
        let [b, _, _] = x.ents.dims();
        let flat = Tensor::cat(vec![x.slf.clone(), x.ents.clone().reshape([b, ENT * ENT_DIM]), x.map.clone()], 1);
        let h = relu(self.l2.forward(relu(self.l1.forward(flat))));
        (self.pi.forward(h.clone()), self.v.forward(h))
    }
}

/// ~60k params: per-entity embedding + 1 transformer layer + pooled MLP.
#[derive(Module, Debug)]
struct Attn {
    emb: Linear,
    enc: TransformerEncoder,
    slf: Linear,
    map: Linear,
    h: Linear,
    pi: Linear,
    v: Linear,
}

impl Attn {
    fn new(d: &Device) -> Self {
        Self {
            emb: LinearConfig::new(ENT_DIM, 64).init(d),
            enc: TransformerEncoderConfig::new(64, 128, 4, 1).init(d),
            slf: LinearConfig::new(SELF_DIM, 64).init(d),
            map: LinearConfig::new(MAP_DIM, 16).init(d),
            h: LinearConfig::new(64 + 64 + 16, 128).init(d),
            pi: LinearConfig::new(128, N_ACT).init(d),
            v: LinearConfig::new(128, 1).init(d),
        }
    }
    fn forward(&self, x: &Batch) -> (Tensor<2>, Tensor<2>) {
        let [b, _, _] = x.ents.dims();
        let e = self.emb.forward(x.ents.clone());
        let e = self.enc.forward(TransformerEncoderInput::new(e));
        let pooled = e.mean_dim(1).reshape([b, 64]);
        let cat = Tensor::cat(
            vec![pooled, relu(self.slf.forward(x.slf.clone())), relu(self.map.forward(x.map.clone()))],
            1,
        );
        let h = relu(self.h.forward(cat));
        (self.pi.forward(h.clone()), self.v.forward(h))
    }
}

struct Batch {
    slf: Tensor<2>,
    ents: Tensor<3>,
    map: Tensor<2>,
    act_onehot: Tensor<2>,
    adv: Tensor<1>,
    ret: Tensor<1>,
}

fn batch(b: usize, d: &Device) -> Batch {
    let u = Distribution::Uniform(-1.0, 1.0);
    let acts = Tensor::<2>::random([b, N_ACT], u, d).argmax(1).reshape([b]).one_hot::<2>(N_ACT).float();
    Batch {
        slf: Tensor::random([b, SELF_DIM], u, d),
        ents: Tensor::random([b, ENT, ENT_DIM], u, d),
        map: Tensor::random([b, MAP_DIM], u, d),
        act_onehot: acts,
        adv: Tensor::random([b], u, d),
        ret: Tensor::random([b], u, d),
    }
}

/// PPO-like loss: -logp(a)*A + 0.5 (V - R)^2 - 0.01 H.
fn loss(logits: Tensor<2>, value: Tensor<2>, x: &Batch) -> Tensor<1> {
    let [b, _] = logits.dims();
    let lp = log_softmax(logits, 1);
    let lpa = (lp.clone() * x.act_onehot.clone()).sum_dim(1).reshape([b]);
    let ent = -(lp.clone().exp() * lp).sum_dim(1).reshape([b]);
    let pg = -(lpa * x.adv.clone()).mean();
    let vl = (value.reshape([b]) - x.ret.clone()).powi_scalar(2).mean() * 0.5;
    pg + vl - ent.mean() * 0.01
}

trait Net: Module + Sized {
    fn make(d: &Device) -> Self;
    fn fwd(&self, x: &Batch) -> (Tensor<2>, Tensor<2>);
}
impl Net for Mlp {
    fn make(d: &Device) -> Self {
        Mlp::new(d)
    }
    fn fwd(&self, x: &Batch) -> (Tensor<2>, Tensor<2>) {
        self.forward(x)
    }
}
impl Net for Attn {
    fn make(d: &Device) -> Self {
        Attn::new(d)
    }
    fn fwd(&self, x: &Batch) -> (Tensor<2>, Tensor<2>) {
        self.forward(x)
    }
}

struct NetResult {
    params: usize,
    infer256_us: f64,
    infer4k_ms: f64,
    train4k_ms: f64,
}

fn bench_net<N: Net>(dev: &Device, reps: usize) -> NetResult
{
    // inference
    let m = N::make(dev);
    let params = m.num_params();
    let mut infer = |b: usize, reps: usize| {
        let x = batch(b, dev);
        for _ in 0..2 {
            let _ = m.fwd(&x).0.into_data();
        }
        let t = Instant::now();
        for _ in 0..reps {
            let _ = m.fwd(&x).0.into_data();
        }
        t.elapsed().as_secs_f64() / reps as f64
    };
    let i256 = infer(256, reps * 4);
    let i4k = infer(4096, reps);

    // training
    let ad = dev.clone().autodiff();
    let mut model = N::make(&ad);
    let mut optim = AdamConfig::new().init();
    let x = batch(4096, &ad);
    let mut step = |model: N| -> N {
        let (lg, v) = model.fwd(&x);
        let l = loss(lg, v, &x);
        let _ = l.clone().into_scalar::<f32>();
        let g = GradientsParams::from_grads(l.backward(), &model);
        optim.step(3e-4, model, g)
    };
    for _ in 0..2 {
        model = step(model);
    }
    let t = Instant::now();
    for _ in 0..reps {
        model = step(model);
    }
    let tr = t.elapsed().as_secs_f64() / reps as f64;
    let _ = model.num_params();
    NetResult { params, infer256_us: i256 * 1e6, infer4k_ms: i4k * 1e3, train4k_ms: tr * 1e3 }
}

// ------------------------------------------------------------------ background simulator load

fn combat_world(seed: u64, dat: Option<&aoe_assets::DatFile>) -> (World, Vec<(PlayerId, Command)>) {
    let mut w = World::new_skirmish(96, 96, seed, dat);
    let c = Vec2::splat(48.0);
    let mut cmds = Vec::new();
    for (owner, center, tgt) in [
        (PlayerId::PLAYER1, c + Vec2::new(-8.0, 8.0), c + Vec2::new(8.0, -8.0)),
        (PlayerId::PLAYER2, c + Vec2::new(8.0, -8.0), c + Vec2::new(-8.0, 8.0)),
    ] {
        let mut ids = Vec::new();
        for i in 0..25 {
            let p = center + Vec2::new((i % 5) as f32 * 0.9 - 2.0, (i / 5) as f32 * 0.9 - 2.0);
            if !w.map.is_walkable(p.x as i32, p.y as i32) {
                continue;
            }
            let kind = if i % 3 == 0 { UnitKind::Bowman } else { UnitKind::Axeman };
            ids.push(w.spawn_entity(owner, kind, p, 0, 1.0, (p.x as i32, p.y as i32)));
        }
        cmds.push((owner, Command::AttackMove { units: ids, target: tgt }));
    }
    (w, cmds)
}

struct SimLoad {
    stop: Arc<AtomicBool>,
    ticks: Arc<AtomicU64>,
    handles: Vec<std::thread::JoinHandle<()>>,
    t0: Instant,
}

impl SimLoad {
    fn start(n: usize, dat: Option<Arc<aoe_assets::DatFile>>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let ticks = Arc::new(AtomicU64::new(0));
        let handles = (0..n)
            .map(|i| {
                let (stop, ticks, dat) = (stop.clone(), ticks.clone(), dat.clone());
                std::thread::spawn(move || {
                    let mut k = 0u64;
                    while !stop.load(Ordering::Relaxed) {
                        let (mut w, cmds) = combat_world(900 + i as u64 + k * 16, dat.as_deref());
                        w.step(&cmds);
                        for _ in 0..600 {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            w.step(&[]);
                            ticks.fetch_add(1, Ordering::Relaxed);
                        }
                        k += 1;
                    }
                })
            })
            .collect();
        Self { stop, ticks, handles, t0: Instant::now() }
    }
    fn reset_counter(&mut self) {
        self.ticks.store(0, Ordering::Relaxed);
        self.t0 = Instant::now();
    }
    fn rate(&self) -> f64 {
        self.ticks.load(Ordering::Relaxed) as f64 / self.t0.elapsed().as_secs_f64()
    }
    fn stop(self) {
        self.stop.store(true, Ordering::Relaxed);
        for h in self.handles {
            let _ = h.join();
        }
    }
}

// ------------------------------------------------------------------ main

fn main() {
    let mut args = std::env::args().skip(1);
    let mut dat = None;
    let mut quick = false;
    let mut only: Option<String> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dat" => {
                let root = std::path::PathBuf::from(args.next().unwrap());
                dat = aoe_assets::DatFile::load_file(&root.join("data2/empires.dat")).ok().map(Arc::new);
            }
            "--quick" => quick = true,
            "--only" => only = args.next(),
            _ => {}
        }
    }
    let reps = if quick { 3 } else { 8 };
    let devices: Vec<(&str, Device)> = vec![
        ("flex (CPU)", Device::flex()),
        ("ndarray (CPU)", Device::ndarray()),
        ("vulkan (Iris Xe)", Device::vulkan(DeviceKind::DefaultDevice)),
    ];

    // Simulator alone, 4 threads, for reference.
    let mut load = SimLoad::start(4, dat.clone());
    std::thread::sleep(std::time::Duration::from_millis(500));
    load.reset_counter();
    std::thread::sleep(std::time::Duration::from_secs(if quick { 2 } else { 4 }));
    let sim_alone = load.rate();
    load.stop();
    println!("# simulator alone: 4 threads, 50-unit battles: {sim_alone:.0} ticks/s total");
    println!(
        "{:<18} {:<5} {:>8} {:>13} {:>13} {:>14} | {:>16} {:>16}",
        "backend", "net", "params", "infer256 µs", "infer4096 ms", "train4096 ms", "train ms +sim", "sim ticks/s +nn"
    );

    for (name, dev) in devices {
        if let Some(o) = &only {
            if !name.contains(o.as_str()) {
                continue;
            }
        }
        // A quick probe so one broken backend does not abort the whole run.
        let probe = std::panic::catch_unwind(|| {
            let t = Tensor::<2>::random([4, 4], Distribution::Default, &dev);
            t.sum().into_scalar::<f32>()
        });
        if probe.is_err() {
            println!("{name:<18} unavailable (panicked on a 4x4 tensor)");
            continue;
        }
        for net in ["mlp", "attn"] {
            let run = |dev: &Device| match net {
                "mlp" => bench_net::<Mlp>(dev, reps),
                _ => bench_net::<Attn>(dev, reps),
            };
            let alone = run(&dev);
            let mut load = SimLoad::start(4, dat.clone());
            std::thread::sleep(std::time::Duration::from_millis(300));
            load.reset_counter();
            let busy = run(&dev);
            let sim_rate = load.rate();
            load.stop();
            println!(
                "{:<18} {:<5} {:>8} {:>13.0} {:>13.1} {:>14.1} | {:>16.1} {:>9.0} ({:>3.0}%)",
                name,
                net,
                alone.params,
                alone.infer256_us,
                alone.infer4k_ms,
                alone.train4k_ms,
                busy.train4k_ms,
                sim_rate,
                sim_rate / sim_alone * 100.0
            );
        }
    }
}
