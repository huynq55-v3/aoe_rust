use aoe_core::*;
use glam::Vec2;
fn main() {
    if std::env::args().nth(1).as_deref() != Some("skip") {
    // 1) Why does P1 stall at 16/16?
    let mut w = World::new_skirmish(96, 96, 42, None);
    let mut a1 = ScriptedAi::new(PlayerId::PLAYER1);
    let mut a2 = ScriptedAi::new(PlayerId::PLAYER2);
    for _ in 0..12000 { let mut c = a1.decide(&w); c.extend(a2.decide(&w)); w.step(&c); }
    for p in [PlayerId::PLAYER1, PlayerId::PLAYER2] {
        println!("== {:?} res {:?}", p, w.player(p).resources);
        for e in w.entities.iter().filter(|e| e.owner == p) {
            if e.kind.is_building() { println!("  {:?} prog {:.2} hp {:.0} q{}", e.kind, e.build_progress, e.hp, e.train_queue.len()); }
            else {
                let walk = w.map.is_walkable(e.pos.x as i32, e.pos.y as i32);
                println!("  {:?} {:?} pos {:.1},{:.1} walkable {} state {:?}", e.kind, e.villager_role, e.pos.x, e.pos.y, walk, match &e.state { EntityState::Gather{kind,..} => format!("Gather {:?}", kind), s => format!("{:?}", s).chars().take(40).collect() });
            }
        }
    }
    }
    // 2) Combat symmetry: swap which player stands where.
    let args: Vec<String> = std::env::args().collect();
    let _ = args;
    for (swap, p2_first) in [(false,false),(true,false),(false,true),(true,true)] {
        let mut wins = (0, 0, 0usize, 0usize);
        for seed in 0..20u64 {
            let mut w = World::new_skirmish(96, 96, 100 + seed, None);
            let c = Vec2::new(48.0, 48.0);
            let (pa, pb) = (c + Vec2::new(-10.0, 10.0), c + Vec2::new(10.0, -10.0));
            let (pos1, pos2) = if swap { (pb, pa) } else { (pa, pb) };
            let mut ids = [vec![], vec![]];
            for (k, (owner, center)) in { let mut v = vec![(0usize, (PlayerId::PLAYER1, pos1)), (1usize, (PlayerId::PLAYER2, pos2))]; if p2_first { v.reverse(); } v } {
                // identical, open arena: clear blocked tiles around the armies
                for dy in -12..=12 { for dx in -12..=12 { w.map.set_blocked(center.x as i32 + dx, center.y as i32 + dy, false); } }
                for i in 0..50 {
                    let p = center + Vec2::new((i % 10) as f32 * 0.8 - 4.0, (i / 10) as f32 * 0.8 - 2.0);
                    let kind = match i % 4 { 0 | 1 => UnitKind::Axeman, 2 => UnitKind::Bowman, _ => UnitKind::Scout };
                    ids[k].push(w.spawn_entity(owner, kind, p, 0, 1.0, (p.x as i32, p.y as i32)));
                }
            }
            let [i1, i2] = ids;
            w.step(&[(PlayerId::PLAYER1, Command::AttackMove{units:i1, target:pos2}), (PlayerId::PLAYER2, Command::AttackMove{units:i2, target:pos1})]);
            for _ in 0..2400 { w.step(&[]); }
            let s1 = w.entities.iter().filter(|e| e.owner==PlayerId::PLAYER1 && e.kind.is_military() && !e.is_dying()).count();
            let s2 = w.entities.iter().filter(|e| e.owner==PlayerId::PLAYER2 && e.kind.is_military() && !e.is_dying()).count();
            if s1 > s2 { wins.0 += 1 } else if s2 > s1 { wins.1 += 1 }
            wins.2 += s1; wins.3 += s2;
        }
        println!("swap={swap} p2_spawned_first={p2_first}: P1 wins {} P2 wins {} | total survivors P1 {} P2 {}", wins.0, wins.1, wins.2, wins.3);
    }
}
