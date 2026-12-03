# Thiết kế RL cho aoe_rust (thuần Rust, một laptop)

- **Máy:** i7-1165G7 (4 nhân / 8 luồng), 32 GB RAM, Intel Iris Xe (Vulkan qua Mesa), không có GPU NVIDIA.
- **Phạm vi:** bot chỉ cần chơi tốt trên engine này. Không cần chạy được trên AoE1 gốc.
- **Ràng buộc:** toàn bộ RL viết bằng Rust, không dùng Python.
- **Số đo:** đo trên chính máy này ngày 2026-11-29, ở commit `2148c35`. Đường dẫn file tính từ `crates/aoe-core/src` nếu không ghi khác.

Bản này đã sửa theo phản biện độc lập. Thay đổi chính so với bản trước:
- Chuyển sang stack thuần Rust.
- Thêm luật ai điều khiển đơn vị nào.
- Thêm mask dạng bool.
- Macro bắt đầu bằng script có tham số được tối ưu bằng CMA-ES.
- Sửa hệ số thời gian thực.
- Sửa giả định sai về dân ở M1.

## 0. Kết luận

1. **Không train RL trên cả ván ngay từ đầu.** Train **từng kỹ năng micro** trên các arena nhỏ, mỗi lần một kỹ năng.
2. **Tầng macro ban đầu không dùng mạng neural.** Dùng một bot script có khoảng 20–40 tham số: build order,
   tỉ lệ dân, thời điểm lên đời, thời điểm tấn công. Bot chỉ được biết những gì nó nhìn thấy qua fog.
   Tham số được tối ưu bằng **CMA-ES với self-play**.
   - Mô phỏng chạy nhanh khoảng 1.000–2.000x thời gian thực, nên cách này cho bot mạnh trong vài giờ.
   - Không cần autodiff, và giải luôn vấn đề "bot script hiện quá yếu".
3. **Ghép hai tầng lại:** macro script điều phối, các kỹ năng micro đã học thay unit AI trong những lúc giao tranh.
4. **Macro bằng mạng neural** (behavior cloning từ script đã tối ưu, rồi PPO) là bước **tùy chọn về sau**. Chỉ làm khi bước 3 đã chạy tốt.

Vì sao không train cả ván:
- Một ván 20 phút là 36.000 tick.
- Mạng micro chạy cho mọi đơn vị 3 lần mỗi giây game. Khi mô phỏng nhanh khoảng 1.000x thời gian thực, mỗi env sẽ cần cỡ 100.000 lần suy luận mỗi giây. Laptop không gánh nổi.
- Phần thưởng thắng/thua đến quá muộn để học.

## 1. Hiện trạng engine liên quan đến RL

| Điều kiện | Kết luận | Bằng chứng / việc cần làm |
|---|---|---|
| Chạy headless | **ĐẠT** | `aoe-core` không phụ thuộc client. |
| Deterministic | **ĐẠT** trên cùng máy | Clock tính bằng ms nguyên và `MsvcRand` reseed mỗi bước (`sim.rs`). Có test cùng seed và test clone (`tests/audit.rs`, commit `2148c35`). |
| Không thiên vị P1/P2 | **ĐẠT** | Combat 200 lính sống sót 96/97. Mặc định dùng `AiSchedule::Interval` đối xứng (`sim.rs:60-79`). |
| Clone snapshot | **ĐẠT** | 0,12–0,21 ms. Bảng DAT dùng chung qua `Arc` (`world.rs:426-432`). |
| Song song | **ĐẠT** | Không có global mutable state. `World: Send + Sync`. |
| Replay | **ĐẠT, không cần Serialize** | Lưu seed + `GameConfig` + log `Command` (cả hai đều Serialize), phát lại deterministic. |
| Serialize `World` | **CHƯA ĐẠT**, chỉ cần khi muốn lưu snapshot ra đĩa | `World` chỉ có `Debug, Clone` (`world.rs:413`). Còn thiếu Serialize ở `PlayerTech` (`tech.rs:46`), `UnitStatsTable` (`types.rs:765`), `SpatialGrid`, `ZoneMap`, `PathingSystem` (`pathfinding.rs:8/256/390`). |
| Bộ đếm cho reward | **CHƯA ĐẠT** | `PlayerState` (`world.rs:333-357`) không đếm kill, damage, tài nguyên đã thu. |
| Action mask | **CHƯA ĐẠT** | Xem §3.4. Các hàm `*_reasons` thiếu kiểm tra so với `apply_command` và tốn chi phí cấp phát `String`. |
| Unit AI với lệnh RL | **Phụ thuộc `is_human`** | Xem §3.3. |
| Bot script | **Quá yếu và nhìn xuyên fog** | Hill Country Medium, sau 5 phút game tổng dân số chỉ 9–10. Trên Tiny với giới hạn 50 dân, cả 4 ván thử đều không có ai thắng sau 15 phút, và cả hai bên vẫn ở Stone Age. `ScriptedAi` đọc thẳng `world.entities` và tấn công kẻ địch đầu tiên nó tìm thấy trên toàn bản đồ (`ai.rs:54, 265-268`). Không nên dùng làm thầy cho behavior cloning. |

## 2. Số đo hiệu năng

Chạy bằng `cargo run --release --bin bench -- --dat ~/AOE1 --quick`, cộng một phép đo trên bản đồ thật.
Engine chạy 30 tick mỗi giây game. Mỗi số chỉ đo một lần nên có sai số.

**Hệ số thời gian thực ở bản trước sai**, vì bench chia cho 20 thay vì 30. Đã sửa trong `crates/aoe-bench/src/main.rs`.

| Kịch bản (1 luồng) | Số entity | tick/s | Nhanh hơn thời gian thực |
|---|---|---|---|
| Kinh tế đầu game, Tiny 72×72 | 1.021 | 65.400 | 2.180x |
| Kinh tế đầu game, Small 96×96 | 1.702 | 44.100 | 1.470x |
| Kinh tế đầu game, Medium 120×120 | 2.622 | 29.300 | 977x |
| Giao tranh 20 lính | 1.238 | 31.800 | 1.060x |
| Giao tranh 50 lính | 1.268 | 13.300 | 443x |
| Giao tranh 200 lính | 1.418 | 4.600 | 155x |

**Chạy song song** (kinh tế, map 96):

| Số luồng | tick/s tổng | Hiệu suất |
|---|---|---|
| 1 | 35.000 | 100% |
| 2 | 69.300 | 99% |
| 4 | 101.300 | 72% |
| 8 | 121.000 | 43% |

**Chi phí khác:**
- `World::clone`: 0,12 ms (Tiny), 0,16 ms (Small), 0,21 ms (Medium).
- `observe()`: 7–18 µs.
- `find_path`: 18–71 µs mỗi lần gọi.

**Chưa đo được, phải đo ở M0:**
1. **Tốc độ khi RL ra lệnh dày.** Mỗi người chơi chỉ được 5 lần tìm đường mỗi bước (`world.rs:367, 5186`).
   RL ra `Move` cho N đơn vị mỗi 10 tick thì đường đi của chúng bị rải ra trong N/5 tick, và mỗi lần tìm đường tốn thêm 18–71 µs.
   Các số trên đo khi script chơi, nên lúc RL chơi có thể chậm đi 2–3 lần.
2. **Thông lượng của phần học** (mục §3.2).

## 3. Kiến trúc thuần Rust

### 3.1 Crate

```
crates/aoe-env    (phụ thuộc aoe-core, không dùng thư viện NN)
  ├─ scenario.rs  arena: map trống không cây (xóa entity Gaia rồi spawn_entity), hoặc lấy từ SnapshotPool
  ├─ encode.rs    World → buffer f32 cố định (§4), ghi vào slice có sẵn, không cấp phát
  ├─ mask.rs      mask dạng bool, giống hệt kiểm tra trong apply_command (§3.4)
  ├─ decode.rs    action id → Command
  ├─ control.rs   ai điều khiển đơn vị nào (§3.3)
  ├─ reward.rs    reward theo kỹ năng, đọc bộ đếm thống kê mới
  ├─ pool.rs      EnvPool: Vec<World>, step song song bằng rayon
  └─ snapshot.rs  SnapshotPool + Prioritized Level Replay
crates/aoe-macro  (không dùng NN) script macro có tham số, chỉ nhìn qua fog, cộng CMA-ES (tự viết khoảng 300 dòng, hoặc dùng một crate CMA-ES)
crates/aoe-rl     (burn 0.22) mạng, PPO, GAE, (sau này BC), league, đánh giá, log CSV
  └─ bin/         train_micro, train_macro_es, eval, arena_view (mở replay trong aoe-client)
```

API trong Rust (thay cho bản Python cũ):

```rust
let mut pool = EnvPool::new(EnvConfig { n_envs: 64, skill: Skill::ScoutRaid, seed: 0, threads: 4, .. }, &dat);
pool.reset(&mut obs, &mut mask);                         // obs: &mut [f32] (n_agents × obs_dim)
pool.step(&actions, &mut obs, &mut mask, &mut rew, &mut done);
pool.reset_from_snapshots(&env_ids, &snap_ids);
let ids = pool.save_snapshots(&env_ids);                 // clone World vào SnapshotPool
```

Buffer được cấp phát một lần. `aoe-rl` bọc buffer thành `Tensor` của burn qua `TensorData`.

**Đã làm ở M0** (`crates/aoe-env`). Encode, decode, control và snapshot để sang M1.
- **Phe và người chơi:**
  - Đúng 2 phe, tổng 2–8 người. Phe A là team 2, phe B là team 3.
  - Mọi người chơi đặt `is_human = true`.
  - Cấu hình sai (9 người, hoặc chỉ có 1 phe) thì panic ngay khi tạo env.
- **Bộ điều khiển:** mỗi người chơi có một `Controller`:
  - `Rl`: lệnh do bên gọi đưa vào.
  - `Script`: `ScriptedAi`.
  - `Idle`: không ra lệnh gì.
  - Một agent RL là một cặp (env, người chơi).
- **`Env::step(&[(PlayerId, Command)])`:**
  - Chạy `frame_skip` tick. Lệnh RL chỉ áp dụng ở tick đầu.
  - **Mặc định chặn:** chỉ những lệnh qua `check_command(..).allowed()` được gửi, cộng thêm `Stop`.
    Loại lệnh chưa có mask (`AttackGround`, `Heal`...) cũng bị chặn. Lệnh bị chặn được đếm trong `StepResult.dropped`.
  - Reward tính cho từng người chơi và chia chung cả phe: Δ(kill_value + converted_value − loss_value) / `value_scale`, cộng ±1 khi có phe thắng.
  - Có cờ `truncated` để phân biệt ván bị cắt vì `max_secs` với ván kết thúc thật.
- **`EnvPool`:**
  - Chạy song song bằng rayon, tự reset.
  - Lần reset thứ k của env i dùng seed `base + k·n + i`, nên kết quả không phụ thuộc số luồng. Test: 1 luồng và 4 luồng cho cùng hash.
- **Kịch bản:**
  - `Match { map_size, side_a, side_b, pop_limit }`.
  - `ScoutRaid { scouts, villagers }` cho M1, trên map Tiny:
    - Cả hai bên dùng civ Greek cố định, vì dân Palmyra giá 75 food sẽ làm reward lệch giữa các ván.
    - Không có thú. Vẫn giữ cây và quả để dân có việc hái lượm.
    - Ván kết thúc khi hết dân hoặc hết scout.
- **Baseline:** `policy::greedy_raid` đánh dân gần nhất đang nhìn thấy, không nhìn xuyên fog. Ở seed 11, nó giết 6/6 dân sau 3723 tick.
- **Lưu ý về engine (không sửa):** hai đơn vị `spawn_entity` lên cùng một ô thì chặn đường nhau và đứng yên mãi.
  Vì vậy kịch bản chọn ô sinh cách mọi object ít nhất 1,5 ô.

**Thông lượng đo ở M0** (`cargo run --release -p aoe-env --bin env_bench`, DAT, 5 s mỗi dòng, 1 env-step = 10 tick):

| kịch bản | lệnh | 1 luồng tick/s | 4 luồng tick/s | 4 luồng env-step/s |
|---|---|---|---|---|
| ScoutRaid, 2 scout | không ra lệnh | 59k | 161k | 16,1k |
| ScoutRaid, 2 scout | greedy | 52k | 115k | 11,5k |
| ScoutRaid, 2 scout | spam (mỗi đơn vị một lệnh mỗi step) | 43k | 102k | 10,2k |
| ScoutRaid, 10 scout | spam | 17k | 49k | 4,9k |
| Match 1v1 Tiny | 2 script | 42k | 82k | 8,2k |
| Match 1v1 Tiny | RL spam vs script | 40k | 82k | 8,2k |
| Match 4v4 Large | 8 script | 9,4k | 17,4k | 1,7k |

- Ra lệnh dày làm chậm 30–40% so với không ra lệnh, chủ yếu do tìm đường lại liên tục.
- Với M1, 10–12k quyết định/s nằm trong khoảng 5k–15k đã ước lượng ở §5.3. Đó là khoảng 40 triệu mẫu mỗi giờ.
- Tạo một env mất khoảng 9 ms trên Tiny (1 luồng) và 15–43 ms trên Large.
  Ván ScoutRaid 60 s dài 1800 tick, tức khoảng 35 ms ở 52k tick/s. Như vậy riêng việc reset đã bằng khoảng 1/4 thời gian chạy một ván.
  Ở M1 nên reset bằng cách clone một world mẫu đã dựng sẵn cho mỗi seed (0,1–0,2 ms) thay vì gọi `World::new`.
- **Baseline M1 đo trên 200 seed, 60 s, 6 dân:**
  - `greedy_raid` giết trung bình **1,83 dân**. Phân bố số dân giết được từ 0 đến 6: [6, 65, 92, 32, 5, 0, 0].
  - Chưa chạm trần 6/6, nên tiêu chí "hơn greedy ≥ 30%" (tức ≥ 2,4 dân) đo được.
  - Không seed nào có đơn vị bị kẹt. Khi không bị raid, dân hái trung bình 84 tài nguyên mỗi seed trong 60 s.

### 3.2 Backend mạng neural: chọn bằng số đo

- **burn 0.22.1** đã có trong `~/.cargo/registry`. Hai cách chạy:
  - CPU: `Autodiff<NdArray>` hoặc burn-cpu.
  - GPU Iris Xe: `Autodiff<Wgpu>` qua Vulkan/Mesa. Client đang render được bằng wgpu, nên phần driver đã chạy được.
- **candle** chỉ hỗ trợ CPU, CUDA và Metal. Theo hiểu biết hiện tại, nó không có đường chạy trên GPU Intel (chưa kiểm chứng). Vì vậy không chọn.
- **Đã đo ở M0** (2026-11-29, `cargo run --release -p aoe-rl --bin nn_bench -- --dat ~/AOE1 --quick`).
  - `mlp`: khoảng 25k tham số.
  - `attn`: embedding 64 chiều, 1 lớp Transformer 4 head.
  - Cột "+sim" là số đo trong lúc 4 luồng mô phỏng trận 50 đơn vị chạy song song. Riêng mô phỏng đạt 43k tick/s.

  | backend | mạng | suy luận b=256 | suy luận b=4096 | train b=4096 | train +sim | mô phỏng +NN |
  |---|---|---|---|---|---|---|
  | flex (CPU) | mlp | 222 µs | 4,1 ms | **11,0 ms** | 14,3 ms | 82% |
  | flex (CPU) | attn | 8,8 ms | 181 ms | 853 ms | 1006 ms | 80% |
  | ndarray (CPU) | mlp | 603 µs | 22,5 ms | 44,6 ms | 58,6 ms | 72% |
  | ndarray (CPU) | attn | 12,7 ms | 222 ms | 1097 ms | 1869 ms | 79% |
  | vulkan (Iris Xe) | mlp | 231 µs | 0,3 ms | 90,0 ms | 92,7 ms | 95% |
  | vulkan (Iris Xe) | attn | 4,6 ms | 1,5 ms | 685 ms | 743 ms | 84% |

- **Kết luận:**
  - **Mặc định dùng flex (CPU) với MLP.** Một bước train 4096 mẫu mất 11–14 ms, tức khoảng 70–90k mẫu/s nếu tính 4 epoch.
  - Vulkan chỉ thắng khi suy luận batch lớn, và nó ít làm chậm mô phỏng nhất (95%). Khi train thì Vulkan chậm hơn flex khoảng 8 lần.
    Phương án để dành: suy luận rollout trên Vulkan, train trên flex.
  - Attention đắt hơn MLP khoảng 60–80 lần khi train, trên mọi backend.
    M1 và M2 dùng MLP trên đặc trưng cố định (k đơn vị gần nhất). Attention chỉ xét lại khi MLP rõ ràng không đủ.
- **Giữ khả năng đổi backend:** viết code mạng generic theo `B: AutodiffBackend`, đổi backend chỉ bằng một alias kiểu.
  Pin chính xác phiên bản burn, vì API của burn thay đổi giữa các bản.
- **Lịch dùng CPU:** một pool rayon 4 luồng dùng chung. Mô phỏng và mạng chạy **luân phiên đồng bộ**
  (thu rollout, rồi học) để không tranh nhân. Nếu đo thấy Wgpu thắng, có thể cho mạng chạy trên GPU song song với mô phỏng.
- **Log:** ghi CSV mỗi lần cập nhật (reward, entropy, KL, clip fraction, explained variance, tick/s, mẫu/s, tỉ lệ hành động bị mask).
  Vẽ đồ thị bằng `plotters`, hoặc mở CSV bằng bất cứ công cụ nào.

### 3.3 Ai điều khiển đơn vị nào

- **Người chơi do RL hay script macro điều khiển phải đặt `is_human = true`, ở cả hai phe.**
  - Cấu hình mặc định để P1 là người, P2 là máy (`config.rs:274/280`).
  - Với người chơi máy, unit AI tự đổi mục tiêu ngay giữa lệnh (`unit_ai.rs:1184-1215`).
  - Lính đứng không của người chơi máy, kể cả Scout, tự tấn công mỗi 1,1–1,9 s (`unit_ai.rs:179-183, 1136`).
  - Hai loại người chơi còn khác nhau ở cách tìm đường (`continue_counter`, `world.rs:5196`) và cách xử lý khi hái lượm thất bại (`world.rs:3641`).
  - Với người chơi người, đơn vị đang có lệnh thì bị đánh vẫn giữ lệnh (`unit_ai.rs:1185`), nên lệnh của RL không bị ghi đè.
- **Mỗi đơn vị luôn có đúng một chủ**, lưu trong `control.rs`: `Macro`, `Micro(skill)` hoặc `EngineAI`.
  - **Macro → Micro:** khi có kẻ địch nhìn thấy trong vòng LOS + 2 ô của một nhóm quân do macro sở hữu, cả nhóm chuyển cho kỹ năng micro tương ứng. Lệnh macro đang thực hiện được lưu lại, ví dụ `AttackMove` tới vùng r.
  - **Micro → Macro:** khi không còn kẻ địch nhìn thấy trong 5 s, hoặc kỹ năng tự trả về (rút xong, mục tiêu chết), nhóm quay về macro và **lệnh đã lưu được ra lại**.
  - **Ưu tiên quyết định:** macro có thể giành lại nhóm (ví dụ lệnh rút toàn quân); khi đó micro bị ngắt.
  - **Không trùng chức năng:** hành động "rút" của micro chỉ là rút cục bộ trong lúc giao tranh. "Rút về nhà" chỉ có ở macro.
- **Dân** luôn thuộc macro. Macro dùng script gán dân theo tỉ lệ; khi dân bị tấn công thì unit AI của engine lo phần bỏ chạy.

### 3.4 Action mask

**Đã làm ở M0:** `aoe-core/src/world/mask.rs`.
- `World::check_command(player, &cmd) -> Option<Check>`, với `Check { engine, policy }`.
  - `engine`: `apply_command` thực sự đổi trạng thái.
  - `policy`: luật thêm cho RL.
  - Hành động được phép khi cả hai cờ đều đúng.
- Test: `aoe-core/tests/mask.rs`.
  - 15.000 lệnh ngẫu nhiên trên 3 thời điểm của ván. Mỗi lệnh được so cờ `engine` với kết quả chạy thật trên bản clone (`--ignored`).
  - 1 triệu lệnh ngẫu nhiên không panic, tài nguyên không âm, hp không vượt max.
  - Cả hai đều đạt.
- **Bất biến cho `aoe-env`:** chỉ gửi vào `step` những lệnh có `check_command(..).allowed()`. Lệnh bị chặn thì đếm lại (đưa vào log) và **không gửi**.
  Lý do: `step` gọi `ai_tasked_by_player` cho **mọi** lệnh, kể cả lệnh bị `apply_command` từ chối (`world.rs:2174`).
  Hàm này đặt lại order, mục tiêu cũ và `notify` của các đơn vị có tên trong lệnh. Một lệnh sai vì thế vẫn làm đơn vị mất việc đang làm.
  Lệnh mà engine nhận nhưng policy cấm cũng phải bị chặn.
- **Luật policy đã cài:**
  - attack hoặc gather: mục tiêu đang hiện với người chơi (không nhìn xuyên fog);
  - train: còn chỗ trong pop cap, và không đổi loại khi hàng đợi chưa trống;
  - build: có ít nhất một dân hợp lệ, và móng nằm trên ô đã khám phá.

Thiết kế ban đầu, còn giữ để tham khảo:

- **`can_train`**, gồm các kiểm tra mà `train_reasons` (`world.rs:975`) đang thiếu:
  - người chơi sở hữu công trình, công trình đã xây xong, công trình đó train được loại này (`world.rs:2711-2717`);
  - còn chỗ trong pop cap, vì pop cap chỉ được kiểm tra khi sản xuất chạy (`world.rs:2923`);
  - loại khác với loại đang xếp hàng sẽ xóa cả hàng đợi kèm hoàn tiền (`world.rs:2721`). Mask chặn việc đổi loại khi hàng đợi chưa trống, để policy không xoay vòng hàng đợi.
- **`can_build`** cộng `check_build_placement`. `build_reasons` không kiểm tra vị trí đặt.
- **`can_attack`:** mục tiêu nhìn thấy, tấn công được, không nằm trong tầm tối thiểu. Thêm luật `bronze_age_combat_only`: trước Bronze Age, `AttackUnit` vào người chơi bị bỏ qua âm thầm (`world.rs:2449`).
- **Hiệu năng:** cache trạng thái mở khóa tech theo từng người chơi, chỉ tính lại khi có tech hoàn thành. `unlock_reasons` hiện quét toàn bộ tech mỗi lần gọi (`world.rs:921`).
- **Mask cố tình chặt hơn engine ở hai chỗ** (gọi là *luật chỉ dành cho policy*):
  - train khi dân số đã đầy (engine vẫn nhận lệnh và thu tiền, rồi đơn vị kẹt trong hàng đợi);
  - đổi loại đơn vị khi hàng đợi chưa trống.
- **Test fuzz (M0) theo hai chiều:**
  1. Lệnh nào engine bỏ qua thì mask phải cấm.
  2. Lệnh nào mask cho phép thì trạng thái phải thay đổi.
  - Các luật chỉ dành cho policy được liệt kê rõ và không tính vào chiều ngược lại.

### 3.5 Việc cần sửa trong engine

Trạng thái sau M0:
- Mục 1–4 đã xong. Các bản sửa engine được ghi ở §9.
- Mục 3: test `aoe-core/tests/arena.rs`. Xóa cây xong thì đơn vị đi xuyên được chỗ cũ.
  `ZoneMap` chỉ chia vùng theo nước (`pathfinding.rs:277`), nên xóa cây không làm nó sai.

1. Thêm bộ đếm vào `PlayerState`: kill và death theo loại, damage gây và nhận, tài nguyên đã thu.
2. Các hàm `can_*` dạng bool, có thể đặt trong `aoe-core` cạnh `apply_command` để không bị lệch nhau theo thời gian.
3. Một hàm tạo arena: `GameConfig` cho map trống không cây, hoặc hàm `World::clear_gaia_in(rect)`.
   - `retain_entities` (`world.rs:6163`) đã dựng lại obstruction map và các ô tĩnh cho những entity còn giữ.
   - **Chưa kiểm chứng:** khi xóa cây, các ô bị chặn trong `TileMap` và `ZoneMap` có được giải phóng không. Nếu không, cây đã xóa sẽ để lại tường vô hình.
   - Cần một test: xóa cây xong, đơn vị phải đi xuyên qua được chỗ cũ.
4. Test fuzz: 1 triệu hành động ngẫu nhiên không gây panic, các bất biến luôn đúng (tài nguyên ≥ 0, hp ≤ max, đơn vị không đứng trên ô bị chặn).
5. (Muộn hơn) Serialize cho `World`, chỉ khi cần lưu SnapshotPool ra đĩa.

## 4. Quan sát, hành động, mask

### 4.1 Micro

- **Nhịp quyết định:** mỗi 10 tick (0,33 s).
  - Hành động "giữ lệnh" **không gửi lệnh nào**, để tiết kiệm lượt tìm đường.
  - Giữa hai lần quyết định, unit AI thực thi lệnh.
- **Quan sát cho mỗi đơn vị:**
  - `self [24]`: hp/max, loại (one-hot theo nhóm), tầm bắn, tốc độ, armor, cooldown của chính nó, độ cao, khoảng cách tới điểm tập kết, có đang có lệnh không.
  - `allies [8 × 12]` và `enemies [12 × 12]`: dx, dy (chuẩn hóa theo LOS), hp, loại, khoảng cách, vận tốc, độ cao.
    Chỉ đưa vào những gì **nhìn thấy được trên màn hình**. Không có cooldown hay mục tiêu đang nhắm của địch, vì `Observation` không có (`command.rs:44-72`) và người chơi thật cũng không thấy.
    Mỗi danh sách có kèm `slot_mask`.
  - `local_map [3 × 15 × 15]`: đi được, độ cao, có công trình.
- **Hành động:**
  - **M1 (Scout):** 22 lựa chọn: giữ lệnh, đi 8 hướng (2 ô), tấn công kẻ địch thứ k (12), rút cục bộ.
  - **M2:** trước tiên điều khiển **theo nhóm**: chọn mục tiêu tập trung cho cả nhóm, bật/tắt thả diều, rút. Sau đó mới tách ra điều khiển từng đơn vị.
- **Mask:** dùng `can_attack` và `can_move` (ô đích đi được). Gán logit của lựa chọn bị cấm bằng −1e9 trước softmax.
  Có unit test kiểm tra rằng xác suất của lựa chọn bị cấm luôn bằng 0.

### 4.2 Macro, giai đoạn 1: script có tham số (không dùng NN)

> Từ 2026-11-29: script này là **thầy và mốc so sánh** cho macro mạng neural (§4.3), không còn là macro chính.

- **Nguyên tắc:** script chỉ đọc `observe(player)` (đã lọc fog) và trạng thái của chính người chơi đó. **Không đọc `world.entities` của đối thủ.**
- **Tham số (khoảng 30, đều liên tục hoặc làm tròn):**
  - số dân mục tiêu theo từng age;
  - tỉ lệ food/wood/gold/stone theo từng age;
  - thứ tự và thời điểm xây công trình;
  - thời điểm lên đời (theo số dân);
  - tỉ lệ các loại quân;
  - kích thước đợt tấn công và điều kiện rút;
  - khi nào đi lùa dân bằng Scout;
  - số tháp phòng thủ.
- **Chọn vị trí xây:** heuristic quanh TC hoặc gần tài nguyên.
- **Điều quân:** gửi lệnh `AttackMove` theo nhóm. Khi có giao tranh thì giao cho kỹ năng micro (§3.3).

### 4.3 Macro bằng mạng neural (người dùng chọn 2026-11-29; thay cho "tùy chọn")

Script có tham số ở §4.2 không còn là macro chính. Nó chỉ còn hai vai: **thầy** cho behavior cloning, và **đối thủ hoặc mốc so sánh**.

**Interface: mỗi quyết định là một lệnh có cấu trúc, gồm 4 đầu ra chọn lần lượt.** Đầu sau được chọn khi đã biết kết quả của đầu trước, và mask của nó phụ thuộc vào đầu trước.

1. **`verb`, tức làm gì:**
   - `NoOp`;
   - `Build(kind)`;
   - `Repair`;
   - `Gather(loại tài nguyên)`;
   - `Train(kind)`, `Untrain`;
   - `Research(tech)`;
   - `AdvanceAge`;
   - `Tribute(tài nguyên, người nhận, mức 50/100/200/500)`;
   - `Skill(k)`: gọi kỹ năng micro (trinh sát, lùa hươu, câu voi; sau này thêm quấy dân, giao tranh);
   - `AttackMove`, `Retreat`;
   - `Delete`.
2. **`count`, tức bao nhiêu đơn vị:** 1, 2, 3, 4, 6, 8, hoặc "mọi đơn vị hợp lệ". Đầu này giúp cùng một lệnh "xây nhà" có thể giao cho 1 hay 2 dân, và "sửa nhà khi đang bị đánh" có thể giao cho 3 dân.
3. **`who`, tức những đơn vị nào:**
   - Mạng con trỏ chấm điểm từng đơn vị của mình (dân, lính, hoặc nhà sản xuất đối với `Train`/`Research`).
   - Lấy mẫu không hoàn lại `count` đơn vị, log-prob là tổng các bước softmax.
   - Mask: chỉ những đơn vị làm được `verb` này (ví dụ chỉ dân mới `Build`/`Repair`).
4. **`target`, tức nhắm vào đâu:** mạng con trỏ chọn trong một danh sách ứng viên mà env sinh ra theo `verb`:
   - **thực thể đã thấy** (đã lọc fog, kể cả ghost): tài nguyên, thú, công trình cần sửa, quân địch;
   - **chỗ xây**: các móng hợp lệ sinh quanh các điểm neo (TC, từng cụm tài nguyên, công trình đã có, tâm các vùng trên map), mỗi điểm neo vài vị trí;
   - **ô vùng** trên lưới thô 16×16 để `AttackMove`, `Retreat`, trinh sát.

**Ví dụ:**
- `Build(House), count 2, who = 2 dân gần nhất, target = móng cạnh rừng`.
- `Repair, count 3, who = 3 dân, target = nhà đang bị đánh`.
- `Gather(Wood), count 4, target = cây gần Storage Pit`.
- `Skill(câu voi), count 1, target = con voi`.
- `Tribute(Food, đồng đội 3, 200)`.

**Chia việc với engine:**
- Lệnh macro được dịch thành `Command` của engine và đi qua mask dùng chung (§3.4, default-deny).
- Sau khi nhận lệnh, đơn vị tự làm tiếp bằng vòng lặp của engine: hái, mang về, săn, sửa.
- Macro chỉ điều hướng lại khi cần. Quan sát có cờ "đang rảnh" và "đang do kỹ năng micro giữ".
- Kỹ năng micro giữ đơn vị cho tới khi kết thúc rồi trả lại cho macro (§3.3).

**Nhịp ra quyết định:**
- Mỗi người chơi một quyết định mỗi 0,5 s game (15 tick), tức khoảng 3.000 quyết định cho ván 25 phút.
- Đầu game cần ra nhiều lệnh liên tiếp; nhịp này vẫn đủ, vì ra 8 lệnh chỉ mất 4 s.

**Quan sát và mạng** (không dùng self-attention đầy đủ, vì đã đo được nó chậm khoảng 70 lần, §3.2):
- Thực thể là một danh sách có độ dài thay đổi, pad tới mức tối đa:
  - đơn vị và công trình của mình;
  - địch đã thấy hoặc ghost;
  - tài nguyên và thú đã biết.
- Mỗi thực thể đi qua một MLP chung để ra embedding, rồi gộp lại bằng masked mean và max.
- Thêm vào đó các số vô hướng (tài nguyên, dân số, age, tech, thời gian, tribute) và minimap thô của chính người chơi.
- Đầu ra `verb` và `count` đi ra từ trunk. Hai đầu con trỏ tính bằng tích vô hướng giữa embedding ứng viên và truy vấn, trong đó truy vấn được tạo từ trunk cộng với embedding của `verb` đã chọn.
- Bộ nhớ: bắt đầu không dùng GRU, vì engine đã giữ ghost và fog thay cho phần lớn bộ nhớ. Chỉ thêm GRU nếu đo thấy thiếu.
- PPO cần thêm phần action nhiều đầu: log-prob của cả lệnh bằng tổng log-prob các đầu, entropy tính theo từng đầu.

**Cách train (thứ tự là bắt buộc).** Học từ số không bằng thắng thua trên laptop gần như chắc chắn không thành.
1. **BC từ thầy:** một script macro nói bằng đúng interface này (`ScriptedAi` được viết lại cho interface, hoặc script ở §4.2). Mục đích là để mạng chơi được ngay từ đầu.
2. **Đua lên đời, chơi một mình** (bài người dùng chọn):
   - reward theo thời điểm lên Tool, Bronze, Iron;
   - cộng điều kiện còn đủ tài nguyên và dân số lúc lên đời;
   - nhiều map và cả 16 civ (civ là một input).
3. **1v1** với `ScriptedAi` và các snapshot của chính nó (league, §6).
   - Reward ban đầu có shaping: Δ giá trị tài nguyên đã khai thác, Δ(giá trị giết − giá trị mất).
   - Giảm dần shaping về chỉ còn thắng thua.
4. **2v2 rồi 4v4:** reward chung cho cả đội, có tribute, các người chơi dùng chung tham số mạng.
5. **Đa dạng lối chơi:**
   - league với PFSP;
   - một input "phong cách", lấy mẫu mỗi ván, ví dụ đời mục tiêu, thời điểm đánh trận đầu, vai đánh hay vai nuôi;
   - thưởng nhỏ khi lối chơi thực tế khớp với phong cách đã chọn (giống thống kê z của AlphaStar).
   - Nhờ vậy cùng một mạng có thể chơi rush ở Tool, làm ruộng nuôi đồng minh, hay boom lên Iron, và league buộc các lối chơi đó phải thắng được nhau.

**Giới hạn cần chấp nhận:**
- Compute nhỏ hơn AlphaStar nhiều bậc.
- Mục tiêu thực tế là thắng chắc `ScriptedAi` và các script đã tối ưu, trên 1v1 Tiny và Small trước.
- 4v4 Large chỉ chạy khoảng 1.200 ván/giờ, nên chủ yếu dùng để kiểm tra và tinh chỉnh.

## 5. Thuật toán, siêu tham số, compute

### 5.1 Micro: PPO

- **M1 là bài toán một agent.** Dùng PPO bình thường; MAPPO và critic tập trung chưa giúp gì.
  - Mạng: MLP. Mỗi kẻ địch đi qua MLP chung 12→32 rồi gộp bằng max-pool; ghép với `self` và `local_map` (qua một conv nhỏ); tiếp theo MLP 2×128.
  - Head: 10 logit cố định, cộng 12 logit "tấn công kẻ địch k" tính bằng tích vô hướng giữa trạng thái ẩn và embedding của kẻ địch đó.
  - Tổng cỡ 20–30k tham số.
- **M2 (nhiều đơn vị):** thêm một lớp attention (4 head, d = 64). Critic tập trung nhận trung bình embedding của cả đội (kiểu MAPPO).
- **Siêu tham số khởi điểm:** lr 3e-4, γ = 0,99 (nửa đời khoảng 23 s), λ = 0,95, clip 0,2, entropy 0,01 giảm dần về 0,003,
  64 env × 128 bước mỗi rollout, minibatch 4.096, 4 epoch, grad-clip 0,5, Adam, chuẩn hóa advantage theo minibatch.

### 5.2 Macro: CMA-ES

- **Kích thước:** khoảng 30 tham số, quần thể λ = 16.
- **Cách chấm điểm mỗi ứng viên:**
  - 16 ván 1v1 trên Tiny, giới hạn 50 dân, **giới hạn cứng 20 phút game**.
  - Đối thủ: một nửa là các bộ tham số tốt nhất trong hall of fame, một nửa là `ScriptedAi` cũ.
  - **Ở các thế hệ đầu, điểm chính là chênh lệch điểm liên tục** (kinh tế + quân sự + công trình bị phá, đọc từ bộ đếm mới).
    Lý do: `ScriptedAi` hiện không kết thúc nổi một ván (§1), nên tỉ lệ thắng sẽ gần như toàn hòa và không mang tín hiệu.
  - Khi các ván đã có kết quả thắng thua, tăng dần trọng số của tỉ lệ thắng.
  - Mọi ứng viên trong cùng một thế hệ dùng **cùng bộ seed bản đồ** (common random numbers), để giảm nhiễu khi so sánh.
  - 16 ván cho sai số chuẩn khoảng ±12% trên tỉ lệ thắng. Đây là một lý do nữa để dùng điểm liên tục.
- **Ước lượng:**
  - Một ván 15 phút là 27.000 tick. **Giả định** trung bình 20.000 tick/s, nên mỗi ván mất khoảng 1,4 s trên một luồng.
  - 4 luồng chạy khoảng 2 ván/s, nên một thế hệ (16 × 16 = 256 ván) mất khoảng 2 phút.
  - Bài toán 30 chiều có nhiễu thường cần **100–300 thế hệ**, tức **khoảng 3–10 giờ** (ước lượng).
- **Ưu điểm so với PPO macro:**
  - Toàn bộ CPU dành cho mô phỏng, không cần chạy mạng.
  - Kết quả là một bot dễ đọc và dễ debug.

### 5.3 Ước lượng compute cho micro (hiệu chỉnh ở M0)

- **Mô phỏng:** arena Tiny không cây, khoảng 10 đơn vị. **Giả định** đạt ≥ 50.000 tick/s mỗi luồng, tức ≥ 5.000 quyết định/s mỗi luồng.
  Với 4 luồng × 72% ≈ 15.000 quyết định/s, nếu tính cả giới hạn tìm đường thì còn khoảng 5.000–15.000.
- **Phần học (burn flex CPU, MLP 25k tham số):** **đã đo** một bước train 4096 mẫu mất 11–14 ms (§3.2), tức khoảng 70–90k mẫu/s với 4 epoch.
  Với MLP, phần học không phải nút thắt; mô phỏng mới là nút thắt.
- **M1 chỉ có 1–2 Scout**, nên số mẫu ≈ số quyết định. Ước lượng **15–30 triệu mẫu mỗi giờ**. Nếu kỹ năng cần 5–30 triệu mẫu (**giả định**), sẽ ra kết quả sau khoảng 15 phút đến 2 giờ.
- **M2 có nhiều đơn vị**, nên số mẫu mỗi quyết định tăng theo số đơn vị, và phần học sẽ là nút thắt. Ước lượng vài giờ đến một đêm.
- **Ghép micro vào ván đầy đủ:** mạng micro chỉ chạy cho các nhóm đang trong cửa sổ giao tranh. Mọi env chạy chung một batch suy luận.

## 6. Snapshot, league, đánh giá

- **SnapshotPool (RAM):** khoảng 0,2 ms mỗi lần clone.
  Dung lượng mỗi snapshot chưa đo (ước chừng 1 MB), sẽ đo ở M0 bằng cách đếm bộ nhớ thực tế.
  - Ở M1–M2, tình huống khởi đầu được **sinh có tham số ngẫu nhiên**: số lượng, loại quân, hp ban đầu, vị trí, địa hình.
  - Từ M4, lấy thêm snapshot từ các ván do script đã tối ưu chơi, tại những thời điểm có giao tranh hoặc có lùa dân.
  - **Prioritized Level Replay:** điểm của mỗi snapshot là |GAE advantage| trung bình lần gần nhất chơi từ nó. Lấy mẫu theo rank với β = 0,3, trộn 10% theo độ cũ.
- **Reward:**
  - Ở M1–M2 dùng reward viết tay, quy ra giá trị tài nguyên, đọc từ bộ đếm mới.
  - Phần thưởng tính bằng thay đổi giá trị ước lượng từ mạng value để dành cho M6, khi đã có ván chất lượng để train mạng value.
- **League** (micro, khi hai bên đối xứng):
  - Mỗi lần cập nhật, phân bổ đối thủ: 50% bản mới nhất, 35% các bản cũ chọn theo PFSP (trọng số (1−p_win)²), 15% mốc cố định.
  - Mốc cố định gồm unit AI mặc định, cộng **một baseline viết tay biết thả diều và dồn hỏa lực**.
  - Cứ 20 lần cập nhật lưu một checkpoint vào pool.
- **Đánh giá:**
  - Định kỳ cho các checkpoint đấu vòng tròn trên seed cố định để tính Elo.
  - Luôn báo khoảng tin cậy 95% của tỉ lệ thắng (khoảng Wilson).
  - Mỗi lần đánh giá lưu 10 replay (seed + log lệnh) để xem trong client. Đây là cách phát hiện khai thác lỗi engine.

## 7. Lộ trình

| # | Nội dung | Tiêu chí đạt |
|---|---|---|
| M0 | `aoe-env`: bộ đếm, mask bool, arena, EnvPool. Benchmark backend burn. Đo thông lượng khi RL ra lệnh dày. | Fuzz 1 triệu hành động: không panic, bất biến luôn đúng, hai chiều kiểm tra mask ở §3.4 đều đạt. Xóa cây trong arena thì đơn vị đi xuyên được chỗ cũ. Cùng seed và cùng chuỗi hành động cho cùng hash. Có bảng số đo NdArray/Cpu/Wgpu và số tick/s khi RL ra lệnh dày. |
| M0.5 | **Kiểm tra PPO tự viết** (đạt, §7.0) | Unit test: GAE, clipped loss, masked softmax cho kết quả trùng giá trị tính tay (sai số 1e-5). PPO giải được CartPole (port sang Rust, trung bình ≥ 475 trong ≤ 500k bước) và một arena "Scout đi tới điểm đích" (≥ 95% đến đích). |
| M1 | **Kỹ năng của dân (§7.0b, §7.0c):** M1a trinh sát bằng dân và artifact, M1b săn hoặc lùa hươu, M1c câu voi. (ScoutRaid, tức ngựa lùa dân, lùi về sau; greedy đạt 1,83 dân trong 60 s.) **Dân bỏ chạy khi bị lính tấn công** (`unit_ai.rs:1239-1281`), nên kỹ năng cần học là đuổi và chặn đường dân. | Train ≤ 3 giờ. Trên 1.000 seed, trung bình số dân giết được cao hơn baseline "đuổi dân gần nhất" ≥ 30%, và khoảng tin cậy 95% không chồng lên nhau. Xem 10 replay không thấy khai thác lỗi engine. |
| M2 | **Giao tranh 5v5 hỗn hợp:** điều khiển theo nhóm trước, sau đó từng đơn vị | Tỉ lệ thắng ≥ 70% so với baseline viết tay biết thả diều và dồn hỏa lực (1.000 ván), ≥ 90% so với unit AI mặc định. Kiểm tra thiên vị: 2.000 ván mỗi phe; khoảng tin cậy 95% của chênh lệch tỉ lệ thắng P1 − P2 phải nằm trọn trong ±3%. |
| M3 | **Script macro có tham số + CMA-ES** | Bản đã tối ưu thắng `ScriptedAi` cũ ≥ 95% và thắng bộ tham số ban đầu ≥ 80%, mỗi chỉ số trên 500 ván với seed bản đồ chưa từng thấy. Không có bộ tham số nào trong hall of fame thắng nó > 60%. |
| M4 | **Ghép micro vào ván đầy đủ** (luật ở §3.3), lấy snapshot từ ván thật | Script đã tối ưu có thêm các kỹ năng M1/M2 thắng chính nó khi không có kỹ năng ≥ 60% (1.000 ván). Kỹ năng train lại trên snapshot thật cho kết quả không kém bản train trên arena. |
| M5 | **Macro bằng mạng (§4.3):** M5a env macro với interface verb/count/who/target và PPO nhiều đầu; M5b script thầy và BC; M5c đua lên đời chơi một mình; M5d 1v1 + league; M5e 2v2 và 4v4 có tribute | M5a: fuzz lệnh macro ngẫu nhiên, mọi lệnh có mask cho phép đều được engine chấp nhận. M5b: độ chính xác trên hành động khác no-op ≥ 70%, BC đạt 35–65% so với thầy. M5c: lên Bronze sớm hơn thầy, dân số lúc lên không ít hơn. M5d: thắng thầy ≥ 60% và thắng `ScriptedAi` ≥ 95% (500 ván, map chưa thấy). |
| M6 | Mạng value và reward ΔV cho micro | Reward ΔV cho kết quả bằng hoặc tốt hơn reward viết tay trên tiêu chí M1/M2 và trên tỉ lệ thắng ở M4. |

### 7.0 Kết quả M0.5 (2026-11-29): đạt

Code nằm trong `crates/aoe-rl`, chạy bằng burn flex (CPU).
- `gae.rs`
- `net.rs`: MLP 2 nhánh tanh, softmax có mask
- `ppo.rs`: clip, Adam với cắt gradient 0,5, KL k3
- `vecenv.rs`
- `envs/cartpole.rs`, `envs/scout_goto.rs`
- `bin/ppo_check.rs`: ghi CSV từng lần cập nhật vào `target/ppo_check_<env>.csv`

**Unit test (6):** GAE tính tay, GAE so với tổng trực tiếp trên 3 env xen kẽ có `done`, explained variance, softmax có mask, loss clip ở vùng bị clip và không bị clip. Tất cả khớp với sai số 1e-5.

**CartPole-v1 (port sang Rust):** đánh giá greedy đạt 500/500 trên 100 ván ở cả 3 seed.
- Số bước train trước khi dừng: 51k–70k (tiêu chí ≤ 500k). Mỗi lần chạy khoảng 10 s.
- Cấu hình: SB3 mặc định, 8 env × 256 bước, minibatch 64, 10 epoch.

**ScoutGoto (engine thật, map Tiny có cây):** 1 scout phải tới đích cách 6–15 ô.
- Quan sát: offset tới đích, khoảng cách, thời gian, và lưới đi được 11×11.
- 9 hành động, có mask theo ô đích. Train trên 64 map, đánh giá trên 16 map chưa thấy.
- Policy đi thẳng (viết tay): 92,8%.

| seed | số bước | policy lấy mẫu | policy greedy |
|---|---|---|---|
| 1 | 111k | **96,0%** | 87,8% |
| 2 | 111k | **96,6%** | 86,6% |
| 3 | 94k | **98,2%** | 92,6% |
| 1, chạy đủ 500k bước | 504k | 96,4% | 88,8% |

**Bài học cho M1:**
- **Tọa độ tuyệt đối làm mạng học thuộc map.** Khi có tọa độ tuyệt đối và chỉ train trên 8 map, kết quả trên map chưa thấy là 69%. Quan sát nên tương đối (quanh đơn vị), và cần train trên nhiều map.
- **Dùng policy lấy mẫu khi chạy thật.** Policy greedy không có trí nhớ nên đôi khi lặp vòng khi kẹt. Có thể thêm trí nhớ (vài hành động gần nhất) nếu cần greedy.
- **Phần học đang là nút thắt.** Tốc độ học 4,5–5k mẫu/s (10 epoch, minibatch 256, MLP 128), trong khi thu thập nhanh hơn khoảng 4 lần.
  Ở M1 nên dùng minibatch lớn hơn (2048–4096, ở đó flex đạt khoảng 300k mẫu-gradient/s theo §3.2) và 3–4 epoch.

### 7.0b Thứ tự kỹ năng: kinh tế đầu game trước (người dùng đề xuất 2026-11-29)

**Đã kiểm chứng trên engine:**
- **Khởi đầu:** mỗi người chơi có 1 TC và 3 dân, không có Scout. Đếm trên map Tiny và Medium do engine sinh ra.
  Muốn trinh sát đầu game thì phải dùng dân.
- **Thú trên map:** Tiny có 14 hươu, 2 voi, 1 sư tử. Medium có 31 hươu, 6 voi, 4 sư tử.
- **Hươu** (`world.rs:3065`): đứng yên cho tới khi có đơn vị của người chơi (hoặc sư tử) vào tầm nhìn khoảng 3 ô, rồi chạy xa khỏi mối đe dọa một đoạn bằng tốc độ × 3.
  Khi bị đánh thì chạy xa hơn (tốc độ × 4), và cả đàn trong bán kính 3,5 ô hoảng chạy theo (`world.rs:4933`).
  → **Lùa hươu** (đi phía sau để đẩy nó về phía TC) có cơ chế để học.
- **Voi** (`world.rs:3102`, `4924`):
  - Thụ động, chỉ đuổi theo **đơn vị đã đánh nó**.
  - Thời gian đuổi được nạp lại 8 s mỗi khi mục tiêu còn trong 9 ô.
  - **Bỏ đuổi và về chỗ cũ nếu cách "nhà" của nó quá 28 ô.**
  → Câu voi về TC chỉ làm được khi TC cách chỗ voi ≤ 28 ô.
  Map Tiny seed 1 có 2 voi cách TC 57–58 ô, không câu về được; map Medium seed 2 có một con cách 30,8 ô.
  Muốn dùng được voi ở xa thì phải xây Storage Pit gần voi rồi câu về đó.
  - **Câu nhiều voi cùng lúc:** mỗi con đuổi theo đơn vị đã đánh nó, nên một dân lần lượt đánh 2 con thì sẽ bị cả hai đuổi.
    Engine cho phép làm vậy; chưa thử trong test.
- **Diễn đàn:** wiki AoE ghi là câu được 2 voi cùng lúc. Một thread trên forums.ageofempires.com nói việc này thường làm bằng 1 dân,
  nhưng có báo lỗi ở bản DE. Không có nguồn nào xác nhận cho bản Rise of Rome gốc.
  Bot chỉ cần chơi engine này, nên engine là chuẩn.

**Đề xuất đổi lộ trình:** M1 thành chuỗi kỹ năng của dân, mỗi kỹ năng một arena trên engine thật. ScoutRaid lùi về sau.
1. **M1a, trinh sát bằng dân:** reward là số ô mới khám phá và số nguồn tài nguyên mới thấy (quả, vàng, đá, rừng, hươu, voi). Có phạt khi dân bị thú giết.
2. **M1b, lùa hươu:** reward là food giao về trên mỗi phút, tức là thịt phải được giết gần TC hoặc Storage Pit.
3. **M1c, câu voi:** cấu hình 1–3 voi, khoảng cách tới TC thay đổi (có cả trường hợp xa quá 28 ô, phải xây Storage Pit).
   Reward là food giao về trên mỗi phút, trừ giá trị dân bị voi giết.
   Câu nhiều voi cùng lúc phải tự nổi lên nếu nó có lợi; không viết luật riêng cho nó.

### 7.0c Kết quả M1a và M1b (2026-11-29, mỗi kết quả chỉ chạy 1 seed)

**M1a, trinh sát bằng dân** (`envs/villager_scout.rs`, `bin/train_m1a.rs`)
- Cấu hình:
  - Mỗi ván dài 3 phút game.
  - RL điều khiển 1 dân cộng các artifact chiếm được (tối đa 6 slot, dùng chung một mạng).
  - Train 30 phút trên 128 map: 38,7 triệu mẫu, 18k ván.
- Đánh giá: 200 ván trên 32 map chưa thấy.

| policy | diện tích map đã khám phá | tài nguyên thấy | tìm được TC địch | artifact/ván | dân chết |
|---|---|---|---|---|---|
| frontier (script) | 17,8% ± 1,2 | 19,5 | 21/200 | 0,30 | 0/200 |
| RL (lấy mẫu) | **28,3% ± 1,4** | 33,1 | **83/200** | 0,55 | **2/200** |

- **Đánh đổi cần người dùng quyết:**
  - RL chấp nhận thêm rủi ro để khám phá được nhiều hơn: mất dân 1% số ván, so với 0% của script.
  - Phạt khi mất dân là −3, nhỏ so với tổng return khoảng 25. Nếu cần an toàn hơn thì tăng phạt rồi train lại.
- **Lưu ý:** lần chạy này còn rò fog ở lưới đi được (đọc `is_walkable` ở ô chưa khám phá, nên lộ vị trí cây và mỏ). Đã sửa sau đó: ô chưa khám phá có giá trị 0,5, và cho phép đi tới ô chưa khám phá. Đã chạy lại ở M1a v2 dưới đây.

**M1a v2: thưởng hai mức, đã sửa lỗi lộ fog** (2026-11-30; `docs/HIERARCHY_DRAFT.md` §5)
- **Phần thưởng (người dùng chốt):**
  - mở fog, tức ô chưa khám phá nay được thấy: `NEW_TILE` = 0,01 mỗi ô;
  - nhìn sáng lại một ô đã mở nhưng đang bị fog che: `AGAIN_TILE` = 0,0025 mỗi ô (tỉ lệ 1/4 là chọn tạm);
  - mỗi ô chỉ được thưởng một lần trong một ván; ô thấy được ngay từ đầu ván không được thưởng;
  - vẫn phạt −3 khi dân chết.
- **Bỏ:** thưởng khi thấy TC địch, mỏ, thú, bụi quả, và thưởng khi chiếm artifact. Những thứ này chỉ còn được đếm khi đánh giá. Lý do: dùng thông tin trinh sát vào việc gì là việc của kỹ năng cha.
- **Quan sát:** thêm một lưới thô 9×9 về những ô đã mở mà chưa được nhìn lại. Script frontier cũng dùng lưới này, cân theo tỉ lệ hai mức thưởng.
- **Train:** 30 phút, 36,8 triệu mẫu, 17k ván.
- **Đánh giá:** 200 ván trên 32 map chưa thấy. Hươu, voi, bụi quả và artifact tính trung bình mỗi ván.

| policy | khám phá | ô nhìn sáng lại | hươu | voi | bụi quả | thấy TC địch | artifact | dân chết |
|---|---|---|---|---|---|---|---|---|
| frontier (script) | 17,7% ± 1,1 | 12 | 3,6 | 0,3 | 3,9 | 21/200 | 0,30 | 0/200 |
| RL (lấy mẫu) | **28,6% ± 1,4** | 29 | **4,5** | **1,0** | **6,4** | 48/200 | 0,61 | 3/200 |

- **So với lần trước:** sau khi sửa lỗi lộ fog, RL vẫn khám phá nhiều hơn frontier khoảng 62%, tương đương lần trước (28,3% so với 28,6%).
- **Đánh đổi:** RL tìm TC địch ít hơn lần trước (83 → 48 ván), vì không còn thưởng riêng. Bù lại, nó thấy nhiều voi và bụi quả hơn script.
- **Dân chết** 1,5% số ván, còn script là 0%.
- **Replay:** `bin/replay_scout.rs` ghi script frontier và RL trên cùng bản đồ và cùng chỗ bắt đầu. Ở ván 4 của replay, frontier chỉ mở được 3,4% (chưa xem nguyên nhân).

**Dân trinh sát đánh trả sư tử** (2026-11-30; `ĐánhTrảThú` trong `docs/HIERARCHY_DRAFT.md`; người dùng chốt: không gọi thêm dân, chỉ ngắt lệnh trinh sát)
- **Đo trên engine** (`bin/probe_lion.rs`; 15 trận mỗi trường hợp, 8 map Tiny, dân bắt đầu cách sư tử 2,5 ô):
  - Chỉ số DAT: sư tử 20 máu, sát thương 2, hồi đòn 1 s, tốc độ 1,1, tầm nhìn 3, cho 100 thịt. Dân 25 máu, sát thương 3, hồi đòn 1,5 s, tốc độ 1,1.

| tình huống | sư tử chết | dân chết mỗi trận | thời gian |
|---|---|---|---|
| 1 dân đứng yên, để engine tự đánh trả | 40% | 0,60 | 13,7 s |
| 1 dân đang đi (lệnh Move) | 53% | 0,47 | 18,9 s |
| 1 dân chạy về TC | 67% | 0,33 | 19,3 s |
| **1 dân được lệnh săn sư tử** | **100%** | **0** | 9,5 s (còn 9,5 máu) |
| 2 dân được lệnh săn | 100% | 0 | 3,9 s |

- **Vì sao tự đánh trả kém:**
  - Dân rảnh bị thú cắn thì engine ra lại lệnh săn mỗi lần bị cắn (`ai_civilian_attacked` → `ai_hunt_object`), nên cú ném bắt đầu lại, khoảng 5,5 s mới trúng một lần.
  - Code gốc làm giống vậy (`taiuaimd.cpp:568` → `huntObject` → `stopObject` + `hunt`), nên không coi là lỗi engine.
  - Dân đã có lệnh săn sư tử từ trước thì engine bỏ qua các lần bị cắn.
  - Dân đang có lệnh Move thì engine không đánh trả.
- **Cách làm trong env** (`villager_scout.rs`, `fight_back`):
  - Ngay khung hình dân bị sư tử cắn, env ra lệnh săn con đó và chặn lệnh đi của policy, cho tới khi sư tử chết hoặc bỏ đi.
  - **Chỉ đánh khi thắng được:** các con sư tử đang đuổi dân, bị giết lần lượt theo tốc độ đâm của dân, phải cắn ít hơn số máu dân còn. Tính từ chỉ số DAT, không có số tự đặt.
  - Không đủ điều kiện thì để policy đi tiếp.
- **Đánh giá** (model M1a v2, không train lại, 200 ván map chưa thấy):

| | khám phá | dân chết | trận đánh | sư tử bị giết |
|---|---|---|---|---|
| không đánh trả | 29,1% | 2/200 | 0 | 0 |
| đánh mọi lúc bị cắn | 28,7% | 7/200 | 44 | 34 |
| **đánh khi thắng được** | **28,9%** | **0/200** | 32 | 31 |

  - **Đánh mọi lúc bị cắn thì chết nhiều hơn.** Sư tử hay đi theo cặp (14/45 trận có 2 con), và đánh xong con đầu dân còn khoảng 9 máu.
  - Mỗi hàng là một lần chạy với policy lấy mẫu ngẫu nhiên.

**M1b, săn hươu** (`envs/hunt.rs`, `bin/train_hunt.rs gazelle`)
- **Đo được trên engine, với DAT:**
  - Tầm nhìn của hươu là **2 ô**, không phải 3.
  - Dân phải đứng cách khoảng 1,4 ô hươu mới chạy. Mỗi lần đẩy, hươu chạy khoảng 2,7 ô.
- **Hai script so sánh** (đàn 3–5 con, cách TC 8–25 ô, 3 dân, 200 ván):

| script | 4 phút | 8 phút |
|---|---|---|
| săn tại chỗ (engine tự xẻ thịt và mang về) | 127 food | 237 food |
| đẩy hươu về gần TC rồi mới săn | 110 food | 139 food |

  - Script đẩy chỉ hơn khi đàn ở xa 20–28 ô, và chỉ trong cửa sổ 4 phút (94 so với 86).
  - **Chưa có bằng chứng rằng đẩy hươu có lợi trên engine này.** Có thể do script đẩy của mình kém, vì cả 3 dân cùng đẩy một con.
- **Tiêu chí M1b:** RL phải mang về nhiều food hơn script tốt hơn trong hai script (hiện là săn tại chỗ), trong ván 8 phút.
- **Kết quả lần 1** (train 35 phút, 15,6 triệu mẫu; đánh giá 200 ván ván 8 phút trên map chưa thấy): **không đạt.**

| policy | food/ván | đàn < 20 ô (n=170) | đàn 20–28 ô (n=30) |
|---|---|---|---|
| săn tại chỗ | **237 ± 8** | 249 | 173 |
| đẩy hươu | 139 ± 11 | 140 | 132 |
| RL | 221 ± 10 | 238 | 126 |

  - RL học được việc săn: sau 15 phút train đã đạt 236 food (số trong lúc train), nhưng vẫn kém săn tại chỗ 6,8%, và kém nhiều nhất khi đàn ở xa.
  - Entropy tụt về 0,1–0,2 từ phút 20, nên RL hội tụ sớm vào một lối chơi gần giống săn tại chỗ.
  - **Kết luận:** với đàn cách 8–25 ô, lùa hươu không có lợi trên engine này. Đất để học chỉ có ở đàn xa, nơi phải chọn giữa lùa hươu, xây chỗ nộp cạnh đàn, hay bỏ qua đàn đó.
- **Các bản sửa trong quá trình làm:**
  - Prior +2 cho hành động "đi tiếp". Nếu không có prior này, hành động ngẫu nhiên liên tục hủy chuỗi săn, và RL không mang về được chút food nào.
  - Shaping γΦ' − Φ theo lượng food đang mang trên người.
  - Bỏ hành động xây Storage Pit khỏi M1b: policy chưa train cứ xây nó ngay ở bước đầu (200/200 ván).

**Đo trên engine: 3 dân nên săn một đàn 4 hươu thế nào** (`tests/hunt_strategies.rs`, có DAT, 16 map Tiny, trung bình food đã nộp)

| đàn cách TC | cách săn | 2 phút | 4 phút | 8 phút | thối mất trong 8 phút |
|---|---|---|---|---|---|
| 4 ô | A. dồn 3 dân vào từng con | **104** | **197** | **333** | 174 |
| 4 ô | B. mỗi dân một con | 78 | 178 | 299 | 273 |
| 10 ô | A | **66** | **138** | **258** | 188 |
| 10 ô | B | 57 | 133 | 233 | 294 |
| 10 ô | C. lùa cả đàn, rồi B | 2 | 33 | 218 | 230 |
| 10 ô | D. lùa cả đàn, rồi A | 4 | 35 | 212 | **113** |
| 18 ô | A | **46** | **100** | 190 | 207 |
| 18 ô | B | 36 | 97 | 183 | 315 |
| 18 ô | D | 0 | 27 | **203** | **94** |

- **Thịt thối là yếu tố chính.** Mỗi xác mất 0,3 food/s, bất kể bao nhiêu dân đang xẻ.
  - Chia mỗi dân một con nghĩa là có 3–4 xác cùng thối một lúc, nên mất thêm khoảng 100 food. Vì vậy B luôn kém A.
- **Lùa cả đàn** bằng script của mình chậm: sau 3 phút chỉ đưa được trung bình 2,4/4 con về trong vòng 6 ô quanh TC.
  - Lùa giúp đỡ mất thịt (hươu sống thì không thối), nên tổng food cuối cùng cao hơn.
  - Nhưng food về chậm: sau 4 phút chỉ có khoảng 30 food, so với 100–140 của A.
  - Đầu game cần food sớm để làm dân, nên lùa chỉ đáng khi đàn ở xa và không cần food gấp. Đây là quyết định của macro, hoặc của một RL có horizon dài.
- **Hệ quả cho env M1b:** reward chỉ tính food đã nộp trong 8 phút thì không thấy được phần food còn giữ được trong hươu sống. Nên tính thêm phần đó, hoặc kéo dài ván.

**Quyết định của người dùng (2026-11-29): xây Storage Pit tách khỏi kỹ năng săn.**
- Storage Pit nhận gỗ, đá, vàng và thịt (Granary không nhận thịt, `types.rs:607`), nên việc chọn chỗ đặt nó là của macro.
- Kỹ năng săn chỉ săn rồi mang thịt về chỗ nộp gần nhất, làm sao cho hiệu quả nhất.
- Env M1b v3: hành động 12 luôn bị mask. Một nửa số ván bắt đầu với một Storage Pit có sẵn, cách đàn 3–12 ô (giả lập chỗ macro đã đặt). Đàn giống map thật: 4–7 con, cách TC 12–27 ô. Ván dài 16 phút game, mỗi giây một quyết định. γ = 0,997, hệ số entropy 0,015.

**M1b v4 (người dùng chọn, 2026-11-29): kỹ năng săn = 1 dân + 1 con hươu mục tiêu** (`envs/hunt_one.rs`, `bin/train_hunt_one.rs`)
- **Chia việc:** macro quyết định giao bao nhiêu dân và con nào cho dân nào. Muốn dồn nhiều dân vào một con thì macro giao cùng một mục tiêu cho họ.
- **Kỹ năng:** tiếp cận, bắn, xẻ thịt, mang về chỗ nộp gần nhất, cho tới khi hết xác.
- **Env:**
  - đàn 4–7 con, cách TC 12–27 ô;
  - một nửa số ván có BS cách đàn 3–12 ô;
  - dân bắt đầu ở chỗ ngẫu nhiên, cách TC 2–20 ô;
  - 0–2 dân khác (do script điều khiển) săn những con khác trong đàn, bắt đầu vào thời điểm ngẫu nhiên trong phút đầu.
- **Reward:** food/10 trừ 0,02 cho mỗi giây, tức trả công theo food/phút. Thước đo là food/phút tính từ lúc nhận việc tới lúc xong.
- **Script mốc** (300 ván, map chưa thấy):

| script | food/phút | có BS | không BS | đường mang về > 20 ô |
|---|---|---|---|---|
| Gather ngay | 12,9 ± 0,5 | 15,4 | 10,4 | 7,0 |
| đi vòng ra sau rồi Gather | 11,8 ± 0,7 | 14,6 | 9,1 | 5,8 |
| **đẩy về cách chỗ nộp 4 ô rồi Gather** | **14,0 ± 0,8** | 16,2 | 11,8 | **10,7** |

  - Một dân chỉ mang về khoảng 70/150 thịt: mỗi chuyến chỉ chở 10, còn xác thối 18 thịt/phút.
  - Vì vậy với một dân, rút ngắn đường mang về là quan trọng nhất. Đẩy hươu sống về gần chỗ nộp (hươu sống không thối) tăng food/phút thêm 53% khi đường mang về trên 20 ô.
- **Lỗi đã sửa trong env:** `find_build_spot_near` cần vùng đã khám phá, nên BS chỉ đặt được ở 13% số ván. Env giờ kiểm tra thẳng các ô trên bản đồ.
- **Các lần train** (mỗi lần 10–30 phút; đánh giá 300 ván trên map chưa thấy; food/phút):

| lần | thay đổi | RL | script tốt nhất | ghi chú |
|---|---|---|---|---|
| 1 | hành động: đi 2 ô, Gather, nộp | 10,0 | 14,0 | 12 phút đầu không tìm thấy hươu |
| 2 | + "đi tới chỗ thấy hươu lần cuối" | 13,4 | 14,0 | học lại cách Gather ngay, không đẩy |
| 3 | + "đẩy" là hành động 1 bước | 13,0 | 14,0 | gần như không dùng đẩy |
| 4 | + học bắt chước script đẩy, rồi PPO (γ 0,995) | 13,3 | 14,4 | PPO bỏ đẩy (0%) |
| 5 | γ 0,999 | 13,4 | 14,4 | PPO vẫn bỏ đẩy |
| 6 | **"đẩy" là lệnh kéo dài**, tự dừng khi hươu cách chỗ nộp 4 ô | **14,9 ± 0,6** | 14,9 | đẩy 8% số quyết định |

  - **Bài học:** một hành động phải lặp lại vài chục lần liền mới có lợi thì PPO sẽ bỏ nó, kể cả khi đã học bắt chước và nhìn xa (γ 0,999). Lý do là đẩy lỡ nhịp còn kém cả không đẩy. Khi biến nó thành lệnh kéo dài thì RL giữ được. Nguyên tắc này áp dụng cho các kỹ năng sau và cho interface macro.
  - Học bắt chước: độ chính xác tổng (99%) không nói lên gì, vì 93% số quyết định là "tiếp tục". Phải đo riêng trên các hành động khác, và tăng trọng số cho chúng (×8).
  - **Kết quả lần 6:** RL ngang script tốt nhất nhưng chưa vượt. Thứ đáng giá nhất của M1b là chính lệnh "đẩy về" và số đo của nó: đẩy hươu về trước khi bắn tăng food/phút 15–40% khi không có BS.


### 7.0d Interface kỹ năng săn hươu (đề xuất chốt, 2026-11-29)

**Macro gọi:** `Skill(SănHươu, who = [dân 1..k], target = một con hươu)`.
- Mỗi dân chạy một bản của kỹ năng; tất cả các bản dùng chung một policy.
- k dân có thể cùng nhắm một con, hoặc mỗi dân một con: macro gọi nhiều lần với các mục tiêu khác nhau.
- Kỹ năng không xây gì. Nó nộp thịt ở TC hoặc BS gần nhất mà macro đã có.

**Quan sát của mỗi bản** (tương đối so với dân, đã lọc fog):
- dân: thịt đang mang, đang bận gather hoặc mang về, đang đi, cờ "đang đẩy";
- mục tiêu: vị trí thấy lần cuối, sống hay chết, thịt còn lại, vận tốc, có đang thấy không;
- chỗ nộp gần mục tiêu nhất và chỗ nộp gần dân nhất;
- 4 con hươu khác gần mục tiêu nhất;
- 4 dân khác gần nhất, mỗi dân có các cờ: "cùng mục tiêu", "đang đẩy", "đang mang thịt";
- lưới đi được 11×11 quanh dân;
- thời gian.

**Hành động** (đều có mask):

| # | hành động | loại |
|---|---|---|
| 0 | tiếp tục | để engine hoặc lệnh kéo dài làm tiếp |
| 1–8 | đi 2 ô theo 8 hướng | một bước |
| 9 | bắn (nếu còn sống) hoặc xẻ (nếu đã chết) con được giao | engine tự làm vòng gather |
| 10 | nộp thịt ở chỗ gần nhất | một bước |
| 11 | đi tới chỗ thấy mục tiêu lần cuối | một bước |
| 12 | **đẩy về** | lệnh kéo dài: tự dừng khi mục tiêu cách chỗ nộp 4 ô, chết, khuất tầm nhìn, hoặc bị chắn đường |

**Kết thúc và trả về cho macro:**
- `Xong`: xác hết thịt và đã nộp xong;
- `Mất`: không thấy mục tiêu 30 s ở chỗ thấy lần cuối;
- `Hủy`: macro lấy dân đi làm việc khác, bất cứ lúc nào;
- (sau này) `Nguy hiểm`: dân bị tấn công.

Kèm theo kết quả: số thịt đã nộp, thời gian, và **V**, ước lượng thịt/phút còn lại, lấy từ mạng value. Macro dùng V để quyết định giao thêm dân, rút bớt, hay chuyển sang hái quả.

**Phần của macro:**
- săn hay hái quả, săn đàn nào;
- giao bao nhiêu dân, con nào cho dân nào;
- xây BS ở đâu (chọn cho cả gỗ, đá, vàng);
- giao mục tiêu mới khi một bản trả về `Xong`.

**M1b v5, nhiều dân** (`envs/hunt_group.rs`, `bin/train_hunt_group.rs`; mỗi lần 10 phút; 300 ván ở map chưa thấy; thịt mỗi phút-dân)
- **Env:** 1–4 dân RL săn chung một đàn. Một "macro giả" giao mục tiêu: cả nhóm một con (25%), mỗi người một con (35%), hoặc ngẫu nhiên (40%). Dân tham gia rải rác trong phút đầu.
- **Reward mỗi dân:** một nửa thịt của chính mình, một nửa trung bình cả nhóm, trừ 0,02 mỗi giây. Mỗi dân nhận báo kết thúc riêng ngay khi xong.

| | trung bình | 1 dân | 2 dân | 3–4 dân | không BS |
|---|---|---|---|---|---|
| script bắn ngay | 12,7 | 12,5 | 13,4 | 12,3 | 10,4 |
| **script đẩy về rồi bắn** | **14,0 ± 0,5** | 14,8 | 14,2 | 13,5 | 11,9 |
| RL, λ 0,95 | 12,9 | 12,7 | 13,5 | 12,6 | 10,5 |
| RL, λ 0,95, báo kết thúc riêng từng dân | 12,9 | — | — | — | — |
| RL, λ 0,99 | 13,6 ± 0,5 | 13,7 | 14,3 | 13,2 | 11,7 |

- Ngay sau khi học bắt chước, RL đạt 14,5–14,7, nhưng PPO kéo nó về gần mức "bắn ngay" chỉ trong 1–3 phút.
- Tăng λ lên 0,99 giữ lại được một phần việc đẩy, vì lợi ích của đẩy tới sau nhiều phút, quá xa so với tầm của GAE khi λ = 0,95.
- Đến giờ chưa lần nào RL vượt được script đẩy.

**Sửa lỗi sau khi xem replay** (ván 6, 3 dân giao trộn: chết một con hươu không ai được giao, và có dân đẩy hươu ra xa nhà). Đã sửa ở cả `hunt_one` và `hunt_group`:
1. **Giết nhầm:** khi một dân bắn chết con hươu chung, engine chuyển dân kia sang con gần nhất. Cờ "đang bận" (obs 14) vẫn bật nên script không gọi lại. Cờ bận giờ chỉ bật khi dân đang xẻ đúng mục tiêu được giao, hoặc đang mang thịt về (`busy_with`).
2. **Đẩy ra xa nhà:** dân đi thẳng tới điểm sau lưng hươu, đi ngang qua phía nhà nên làm hươu sợ, chạy ngược ra xa. Giờ dân vòng theo cung cách hươu 3 ô (`push_spots`). Hướng vòng được chọn một lần khi bắt đầu đẩy, nếu không dân sẽ đi qua đi lại hai bên mãi. Nếu đẩy 15 giây mà hươu không gần nhà thêm 0,5 ô thì bỏ đẩy con đó (`Push`, `PUSH_STALL`).
3. **Mục tiêu không tới được** (xác nằm sát mép bản đồ): engine tự chuyển dân sang con khác, kể cả hươu sống. Nếu dân xẻ con khác 3 giây liền thì tính là "Mất". Dân xong việc hoặc Mất đều được ra lệnh Stop.
4. **Xác hết thịt:** engine tắt `is_carcass` trước khi xoá xác, nên "hết thịt" giờ chỉ xét `resource_left <= 0`. Script cũng nộp nốt phần thịt lẻ khi mục tiêu đã hết.

Script mốc sau khi sửa (300 ván):

| | trung bình | 1 dân | 2 dân | 3–4 dân | có BS | không BS |
|---|---|---|---|---|---|---|
| script bắn ngay | 13,0 ± 0,5 | 12,8 | 13,8 | 12,6 | 15,4 | 10,6 |
| **script đẩy về rồi bắn** | **16,5 ± 0,5** | 18,0 | 17,2 | 15,5 | 18,1 | 15,0 |

5. **Bỏ đẩy quá sớm** (ván 1): dân 2 đi tới con của mình, ngang qua con của dân 1 và làm nó chạy xa nhà. Bộ đếm 15 giây lại tính cả lúc dân 1 đang vòng ra sau lưng, nên hết giờ đúng lúc nó vừa vào vị trí. Giờ bộ đếm chỉ chạy khi dân đã đứng sau lưng hươu (lệch dưới 57°), và một lần đẩy kéo dài tối đa 45 giây (`PUSH_MAX`). Nếu điểm ngay sau lưng là cây thì thử các điểm lệch ±20° và ±40°.

Sau sửa 5: script đẩy đạt **17,7 ± 0,4** (1 dân 18,7; 2 dân 18,6; 3–4 dân 16,7; có BS 18,9; không BS 16,6). Script bắn ngay vẫn 13,0.

Các lần train RL ở bảng trên chạy trên env còn lỗi, nên không so trực tiếp được với bảng này. Script đẩy được chọn làm kỹ năng săn hươu cho macro (hướng 1).

**M1b v6: lùa hươu bằng bộ lập kế hoạch mô phỏng** (`envs/hunt_group.rs`, `plan_ways`; 2026-11-30)

Script đẩy ở trên thay bằng một bộ lập kế hoạch: mỗi lần chọn, nó thử từng cách trên bản sao của thế giới (engine chạy thật), rồi làm theo cách tốt nhất. Không dùng RL.

*Cách hoạt động*
1. **Các cách thử.**
   - Đẩy: 12 hướng × 2 khoảng cách đứng (1 và 1,4 ô, `PLAN_RADII`).
   - Ném 1 lao: 12 hướng, chỉ khi hươu chưa trúng lao lần nào.
   - Mỗi cách: dân lén đi tới điểm cách hươu 3 ô (`STAGE`) về phía đã chọn, ngoài tầm nhìn của cả đàn, rồi bước vào đẩy hoặc ném.
   - Cách mà dân không vòng tới được (đứng yên 2 s trước khi tới) thì bị loại.
2. **Độ dài một lần thử:** 8 s sau khi dân tới chỗ (`PLAN_AFTER`, khoảng 2 lần hươu chạy). Lần thử dừng sớm nếu hươu về tới nhà; với cách ném, dừng khi con hươu trúng lao chạy xong.
3. **Điểm** (thấp là tốt), cộng ba phần:
   - đường đi bộ từ hươu về mép TC/BS gần nhất (`home_dist`);
   - 5 nếu mất dấu hươu;
   - 1 cho mỗi ô làm hươu của dân khác chạy xa nhà thêm.
   Dân làm theo cách tốt nhất trong 8 s rồi chọn lại.
   - Nếu cách tốt nhất còn tệ hơn hiện tại: đứng yên chờ hươu dừng rồi chọn lại.
   - Nếu hươu chạy trong lúc dân đang vòng, khác với lúc thử: bỏ cách đó, chọn lại.
4. **Nhìn trước 2 lần đẩy:** khi không cách nào đưa hươu gần nhà hơn, thử các cặp hai lần đẩy liền nhau, chấp nhận lùi một bước để tiến hai.
   - Lần đẩy ngay sau bước lùi phải đưa hươu gần nhà hơn chỗ trước khi lùi.
   - Các lần khác chấm so với chỗ hươu lúc chọn.
5. **Góc chết:** khi hai lần chọn liền không có lời, hoặc hươu đứng yên mà không cách nào đưa nó gần hơn, thì thử các cách bắn:
   - nếu xác sẽ nằm ở nhà thì giết;
   - nếu không thì bỏ hươu.
6. **Ở nhà** (mép nhà ≤ 1 ô, `HOME_AT`): bộ lập kế hoạch chọn phía bắn rồi giết.
   - Lao của dân gây 4,5 sát thương (`world.rs:3800`), hươu có 8 máu và không hồi máu. Hươu đã trúng lao lần đầu thì phát thứ hai là chết.
   - Sau khi giết, dân xẻ thịt và mang về nộp như cũ.
   - Nếu chỗ xẻ đông quá, engine cho dân đi tìm việc khác (`enter_gather_search`). Khi đó env ra lệnh Gather lại thay vì tính là mất dấu (`no_room`).
7. **Mất dấu:** 30 s không thấy hươu (`LOST_AFTER`).

*Bản lai có NN* (`plan_net.rs`; `bin/collect_plan.rs`, `bin/train_plan.rs`)
- MLP 914 → 256 → 256 với hai đầu ra cho 24 cách đẩy: điểm dự đoán, và có vòng tới được không.
- Đầu vào:
  - 4 điểm trên đường về nhà;
  - lưới 15×15 quanh hươu: đi được, hươu, dân khác, mục tiêu của dân khác.
- Dữ liệu: các lần chọn của bộ mô phỏng đầy đủ, 4 lượt × 10 phút (khoảng 22.800 lần chọn), tăng ×8 bằng xoay và lật.
- Bật bằng `PLAN_NET=target/plan_net.bpk PLAN_TOPK=5`:
  - chỉ thử thật 5 cách NN xếp đầu;
  - nếu không cách nào trong 5 cách đó đưa hươu gần hơn thì thử nốt các cách còn lại;
  - cách ném lao luôn được thử.
- Trên tập giữ lại, cách tốt nhất của bộ mô phỏng nằm trong top 5 của NN 80% số lần.
- Các lần thử chạy song song (rayon), kết quả lấy theo thứ tự, nên tất định.

*Kết quả* (`bin/bench_plan.rs`: 300 ván, 32 env, seed 5001, 32 map chưa thấy; thịt mỗi dân mỗi phút; khoảng 750 lần nhận hươu)

| bản | đầy đủ: thịt | mất dấu | bỏ hươu | thời gian | lai top 5: thịt | mất dấu | bỏ hươu | thời gian |
|---|---|---|---|---|---|---|---|---|
| mô phỏng, trước khi nhìn trước 2 lần đẩy | 16,6 ± 0,5 | 5 | 87 | 406 s | 16,3 | 10 | 107 | 195 s |
| + nhìn trước 2 lần đẩy | 16,9 ± 0,4 | 9 | 47 | 676 s | 16,6 ± 0,5 | 10 | 65 | 272 s |
| **+ ném 1 lao, luật bước lùi** (hiện tại) | **17,1 ± 0,4** | 6 | 20 | 781–885 s | **17,1 ± 0,4** | 8 | 23 | 397 s |

Số 17,7 của script đẩy cũ ở trên đo trên env trước các thay đổi này (lúc đó "về nhà" là cách chỗ nộp 4 ô). Chưa đo lại script cũ trên env hiện tại, nên không so trực tiếp được.

*Các lần thử không giữ lại* (so từng ván với bản hiện tại bằng `bench_plan --per` và `replay_hunt_group --bench env:seq`)

| thay đổi | thịt (đầy đủ) | bỏ hươu | lý do |
|---|---|---|---|
| bỏ 8 s, đẩy tới khi một lần chạy không đưa hươu gần hơn | 16,4 ± 0,4 | 15 | Điểm không tính thời gian. Lần thử chạy được tới khi về nhà, nên cặp "đẩy ra 33 ô rồi về" được điểm 0, ngang một lần đẩy ngắn. Ván 30:0: cùng lượng thịt nhưng tốn 2,4× thời gian. |
| như trên, học lại NN theo cách chấm mới (lai) | 16,3 ± 0,4 | 15 | Bản đầy đủ cũng kém, nên lỗi không nằm ở NN. |
| điểm = giây + khoảng cách còn lại / tốc độ dân | — | — | Thử trên 4 ván: 6 dân bỏ hươu. Đẩy thật chậm hơn tốc độ dân đi bộ, nên đứng yên cho điểm tốt hơn đẩy. |
| điểm = số ô gần thêm / giây | — | — | Chưa đo đủ 300 ván, vẫn còn đường vòng (ván 1:1). |
| mỗi lần thử chỉ tới khi hươu chạy xong một lần | 16,7 ± 0,4 | 27 | Kém hơn 147 ván, tốt hơn 105 ván. Có ván cả 3 dân bỏ hươu (14:4, 5:1). |

- **Bài học:** điểm chỉ đo khoảng cách lúc kết thúc, nên độ dài lần thử (8 s) là thứ giới hạn mỗi lần đẩy đi được bao xa. Bỏ nó đi thì phải đưa thời gian vào điểm, mà hai cách thử ở trên đều chưa đạt.
- **Chưa tối ưu:** thời gian dân lén vòng (có cách tới 36 s) không có trong điểm.

**Việc tiếp theo (người dùng chốt, 2026-11-30)**
1. **Dân trinh sát.**
2. **Dân đánh trả sư tử khi bị cắn.**
3. **Săn voi:**
   - cần khoảng 5 dân để giết một con voi;
   - câu voi về BS thì chỉ cần 1 dân.

### 7.0e Kỹ năng script: săn voi, khai thác, xây nhà; điều kiện lên đời 2 (2026-11-30)

Thư mục `crates/aoe-rl/src/skills/` chứa các kỹ năng dạng script, theo `docs/HIERARCHY_DRAFT.md`:
- Mỗi kỹ năng giữ một nhóm dân và được gọi `tick` mỗi khung hình.
- Mỗi lần `tick` nó ra lệnh cho nhóm dân và trả về trạng thái `Running`, `Done` hoặc `Failed` cho kỹ năng gọi nó.

**Điều kiện lên đời 2** (`bin/probe_age.rs`; DAT tech 74 và 101)
- Cần 500 thịt và 2 trong 4 nhà: Dock, BG, BS, Barracks. Không bắt buộc phải có cả BG lẫn BS.
- Giá: BG 120 gỗ, BS 120 gỗ, Barracks 125 gỗ, nhà ở 30 gỗ, dân 50 thịt.
- Thời gian nghiên cứu là 120 s.
- Thử trên engine: dân xây BG và BS bằng lệnh Build, cho đủ 500 thịt rồi bấm `AdvanceAge`. Cả 16/16 map lên đời 2, mất 121 s.
- Nhà tạo bằng `spawn_entity` (không do dân xây) cũng được tính.

**Săn voi** (`skills/elephant.rs`; `bin/probe_elephant.rs`, `bin/bench_elephant.rs`)
- Chỉ số DAT: voi 45 máu, sát thương 10, tốc độ 1,0, cho 300 thịt. Dân có tốc độ 1,1, nhanh hơn voi.
- Cách người dùng chốt:
  - 4 dân chờ ở mép nhà nộp (TC hoặc BS) mà voi đi tới gần nhất, phía bên voi.
  - 1 dân ném một ngọn lao, dừng ngay, rồi đi về qua nhóm chờ.
  - Khi voi vào tầm nhìn của chính nó tới nhóm chờ thì cả 5 cùng săn.
  - Voi bỏ đuổi (1 s liền không đuổi ai) thì săn nó tại chỗ.
- Bench: 400 ván, voi cách TC 10–30 ô, nửa số ván có BS cách voi 3–12 ô, 5 dân bắt đầu gần TC.

| | xong | thịt mỗi dân mỗi phút | dân chết | voi bỏ đuổi |
|---|---|---|---|---|
| đi thẳng tới, săn tại chỗ | 97% | 13,6 | 0 | — |
| **câu về** | 98% | **16,4** | 1/400 ván | 9/400 |

  - Câu về lợi nhất khi voi xa: ở 24–31 ô là 13,7 so với 9,8 khi đi thẳng.

**Khai thác: hái quả, chặt gỗ, đào mỏ** (`skills/harvest.rs`, `bin/bench_harvest.rs`)
- Nhà nộp: BG cho bụi quả, BS cho các loại còn lại.
  - Đặt ở chỗ có tổng quãng đi từ các nguồn tới mép nhà ngắn nhất, trong các chỗ engine cho đặt.
  - Engine chỉ cho đặt khi đã thấy một phần chỗ đó, nên dân đi tới đó trước rồi mới chọn chỗ.
- Dân đang rảnh, hoặc bị engine bỏ "đi khai thác" mà không có mục tiêu (target 0), được giao nguồn ít người nhất, gần nhà nộp nhất. Các nguồn đã giao trong cùng một khung hình cũng được đếm.
- Cây: chỉ chọn cây có ô đi được bên cạnh, gần cây đầu tiên nhất, đủ cho lượng gỗ còn cần.
- Bench: 300 ván mỗi dòng, 3–5 dân, tối đa 20 phút. Hái quả lấy một cụm bụi gần TC mình hơn TC địch. Chặt gỗ lấy 200 gỗ.

| | mang về TC | xây nhà nộp tại chỗ |
|---|---|---|
| quả, cụm cách TC 0–10 ô | 16,7 | 22,9 |
| quả, 10–16 ô | 12,9 | 20,1 |
| quả, trên 16 ô | 7,3 | 14,9 |
| gỗ 200, tổng | 11,6 | 4,6 (lãi 88 gỗ sau khi trừ 120 gỗ tiền BS) |

  - Đơn vị: thịt hoặc gỗ mỗi dân mỗi phút. Dòng quả chưa trừ 120 gỗ tiền BG.
  - Với 200 gỗ, xây BS không đáng. Nó chỉ đáng khi chặt lâu dài, hoặc để có đủ nhà lên đời.

**Xây nhà** (`skills/build.rs`, `bin/bench_house.rs`)
- Chỗ đặt: chỗ engine cho đặt, gần dân xây nhất, thỏa hai điều kiện:
  - viền 1 ô quanh nhà đi được và chưa có nhà, để nhà không xếp thành tường chặn đường;
  - cách nhà nộp và tài nguyên ít nhất 1 ô, để chừa lối cho dân khai thác.
- Kết quả trên 16 map × 4 nhà: 64/64 nhà xây xong, mỗi nhà +4 dân tối đa. 1 dân xây mất 21,3 s, 2 dân mất 12,1 s (tính cả lúc đi tới).
- Móng nhà xuất hiện ngay khung hình sau lệnh Build.

### 7.0f Săn hươu thành kỹ năng; script LênĐời2 theo góp ý từng map (2026-12-01)
Chi tiết và số đo: `docs/SESSION_2026-12-01.md`.
- **`skills/gazelle.rs` (SănHươu):** chạy đúng code của env `hunt_group` (`HuntCtl`) trên world dùng chung. `bench_plan` trước và sau khi tách cho kết quả trùng từng ván (17,1 ± 0,4). `bench_gazelle`: 1–4 dân được 18,7 / 16,9 / 15,0 / 13,1 thịt mỗi dân mỗi phút.
- **Script `LênĐời2`, theo góp ý của người dùng:**
  - 1 dân xây nhà, 2 dân đi tìm bụi quả theo 2 hướng.
  - Granary trước, đặt sát bụi; mỗi bụi 1 dân.
  - Gỗ đầu chặt cạnh TC. Storage Pit xây sát rừng, gần con voi hoặc đàn hươu gần nhất; có Storage Pit rồi mới săn (voi 5 dân, hươu 4 dân).
  - Granary thứ 2 ở cụm quả thứ 2; Storage Pit thứ 2 (1 dân xây) cho thú cách mọi chỗ nộp thịt quá 20 ô.
  - Xây nhà khi còn 2 chỗ (tính từ DAT). Trinh sát tới khi biết 2 đàn hươu và 1 voi.
- **Chuẩn mới (người dùng):** 24 dân. Bronze Age để phase sau; trước đó lên đời 2 rồi đánh nhau trên map 1v1 nhỏ nhất. Bronze cần 800 thịt và 2 trong 3 nhà Market / Archery Range / Stable; Archery Range và Stable cần Barracks (`probe_age`).
- **Cách làm:** quan sát replay từng map, map nào đạt tiêu chí thì sang map khác; ứng hết thì chuyển sang RL. Map 1 (24 dân): bấm lên đời 9:44, lên Tool Age 11:44, 678 thịt; người dùng cho rằng map xấu, chuyển sang map 2.

### 7.0g Từ LênĐời2 sang 1v1 Shang chỉ thưởng thắng/thua (người dùng chốt 2026-12-02)

**Hiện trạng LênĐời2 RL (commit `73b0557`):**
- RL giao việc cho từng dân rảnh và chọn chỗ đặt BS/BG. Các kỹ năng (hái, săn, câu voi, xây) chạy bằng script.
- Ván kết thúc ngay khi bấm lên đời 2. Thời gian lên đời = lúc bấm + thời gian nghiên cứu (DAT). Không phạt food: đủ 500 là phải bấm ngay.
- Reward: tổng cả ván = (thời gian của script − thời gian của AI) tính bằng phút; không lên đời thì phạt thêm.
- Shaping theo hiệu thế năng (`gamma = 1`, đòi lại ở cuối ván nên không đổi cách chơi tối ưu):
  - Tài nguyên đã hái: 400 tài nguyên = 1 phút.
  - Vị trí BG đầu tiên so với bụi quả đã thấy: ±0,2 phút.
  - `--lam 0.9` để shaping có tác dụng thật lên advantage.
- Quân Shang (dân 35 food). Env chạy bất đồng bộ, mỗi env một luồng.
- **Điều kiện chuyển sang 1v1:** Score50 ≥ 0 so với script và Done50 gần 100%. Kiểm tra lại bằng `eval_age` trên 32 map cố định.

**Mục tiêu:** 2 quân Shang đánh nhau trên map nhỏ nhất. Reward duy nhất là thắng/thua (hòa khi hết giờ). Shaping chỉ được dùng loại theo hiệu thế năng.

**Luật ván:**
- **Khóa đời 4 (Iron) cho cả hai bên.** Engine hiện chưa có cấu hình giới hạn đời; cần thêm vào `GameConfig` và kiểm tra trong `can_advance_age`.
- Giới hạn độ dài ván, dự kiến 30 phút game. Hết giờ thì phân thắng thua theo điểm (quân, nhà, dân còn lại) hoặc tính hòa; chốt khi viết env.

**Hai giai đoạn chiến thuật:**
1. **Đời 2, đánh sớm.** Map nhỏ nên quân tới nhà địch nhanh. Shang dân rẻ nên vừa đánh vừa đẻ dân được. Quyết định của AI:
   - Loại quân và số nhà lính.
   - Lúc xuất quân: bao nhiêu quân thì đi.
   - Mục tiêu: dân đang hái, hay nhà và TC.
   - Lúc rút quân.
2. **Đời 3, khi đánh đời 2 không thắng được.** Quyết định quan trọng nhất là lúc bỏ đánh để bấm lên đời 3: sớm quá thì phí đợt đánh, muộn quá thì tụt kinh tế. Ở đời 3: chọn đội quân chính và lúc đánh trận quyết định. Đời 3 coi như đủ để kết thúc ván.

**Kiến trúc: hai tầng.**
- **Tầng chiến thuật / kinh tế:** đẻ lính gì, xây nhà lính, lên đời 3, giao việc cho dân. Quyết định vài chục giây một lần, hoặc khi có sự kiện. Phần kinh tế dùng các kỹ năng hiện có; LênĐời2 là kỹ năng đầu tiên.
- **Tầng micro: điều khiển riêng từng con lính, không có tầng nhóm.** Đây là chỗ AI vượt người rõ nhất. Người chơi giỏi thường cho cả đội quân đi cùng nhau hoặc đưa quân ra dần từng tốp. AI có thể ra lệnh cho từng con mỗi phần giây: dồn sát thương vừa đủ hạ một con, kéo con sắp chết ra sau, bắt tốp quân lẻ trước khi chúng gộp lại.
- Shaping (tùy chọn, theo hiệu thế năng): chênh lệch giá trị quân và kinh tế giữa hai bên.

**Micro: 3 lệnh cho mỗi con lính (người dùng chốt 2026-12-02):**
1. **Hold** → `Command::Stop`: đứng tại chỗ.
2. **Đi tới tọa độ X** → `Command::Move`. X chọn theo một trong hai cách:
   - Ô quanh con lính (ví dụ 8 hướng × 3 khoảng cách) cho micro: lùi, né, dàn quân.
   - Ô trên lưới thô cả bản đồ (như lưới 16×16 của BS/BG) để đi xa.
3. **Tấn công Y** → `Command::AttackUnit`. Mạng chọn trong danh sách đơn vị và nhà địch đang thấy được (dạng pointer). Mask chỉ mở mục tiêu nhìn thấy và còn sống.

Không có lệnh "đi theo": gộp quân là nhiều con cùng nhận lệnh đi tới một tọa độ.

**Mạng và chi phí tính toán:**
- Mọi con lính dùng **chung một mạng**, nhìn thấy cả quân mình lẫn quân địch (attention trên danh sách đơn vị). Phối hợp như dồn sát thương hay chờ nhau trước khi đánh phải tự hình thành khi train, như OpenAI Five điều khiển từng hero.
- Mỗi lệnh kéo dài tới khi con lính được **hỏi lại**:
  - Đã tới nơi, hoặc mục tiêu chết hay ra khỏi tầm nhìn.
  - Bị đánh.
  - Đang ở gần địch: hỏi định kỳ 2–4 lần mỗi giây game.
  - Ở xa địch: chỉ hỏi khi lệnh cũ kết thúc. Một con có thể đi cả bản đồ với một quyết định.
- Mọi con cần hỏi trong cùng một tick được gom thành một lô (kết hợp với env bất đồng bộ), nên chi phí chủ yếu theo số con đang giao tranh, không theo tổng số quân.
- **Được và mất:** hỏi dày thì micro giỏi hơn nhưng mô phỏng chậm hơn, nên train được ít ván hơn. Tần suất hỏi khi đang đánh là một tham số; chọn bằng số đo, ví dụ so 2 / 4 / 8 lần mỗi giây game theo tỉ lệ thắng và số ván mỗi giờ.

**Phải kiểm tra trong engine trước khi làm micro:**
- Sau `Stop`, đơn vị về trạng thái rảnh. Nếu unit AI làm nó tự lao vào đánh và đuổi theo địch, thì Hold không thực sự là đứng yên. Khi đó cần sửa: đơn vị do RL điều khiển chỉ bắn mục tiêu trong tầm, không tự đuổi.
- Khi đang `Move`, đơn vị có tự đánh trả hay không.
- Lệnh của RL không bị unit AI ghi đè giữa chừng (xem §3.3: `is_human = true` cho cả hai phe).

**Đánh giá micro trước khi ghép vào ván đầy đủ:** các bài 5v5 và 10v10 với hai kiểu đối thủ: đưa quân ra dần từng tốp, và đi cả đội. So với unit AI mặc định và với baseline viết tay biết dồn sát thương (M2, §7).

**Một mô hình chung cho mọi loại đơn vị (người dùng chốt 2026-12-02):**
- Không làm mỗi loại quân một mô hình: quân hiếm (lạc đà, ngựa chém) sẽ thiếu dữ liệu, các mô hình riêng không thấy ý đồ của nhau, và nhiều lần chạy lô nhỏ thì phí GPU.
- Mỗi đơn vị vào mô hình kèm embedding loại, máu, vị trí, việc đang làm. Phần thân attention trên danh sách đơn vị của cả hai phe.
- Đầu ra theo nhóm lệnh, chọn bằng mask theo loại đơn vị:
  - **Lệnh chung cho mọi đơn vị, kể cả dân:** di chuyển tới X, tấn công Y, hold. Dân cũng tấn công được dân hay thợ săn của địch.
  - **Lệnh riêng của dân:** tiếp tục việc đang làm (Keep), gỗ, quả, hươu, làm ruộng, xây, sửa.
- Săn voi vẫn là script cho cả đội 5–6 dân; dân trong đội voi ra khỏi vòng lặp tới khi xong.
- Chỉ tách mô hình nếu đo được hai việc làm hỏng nhau. Có thể bắt đầu bằng hai mô hình (kinh tế, chiến đấu) rồi gộp phần thân sau.

**Vòng lặp hỏi từng đơn vị (bước 1 đã làm, 2026-12-02):**
- Trước đây dân chỉ được hỏi khi rảnh; đã đi chặt gỗ thì chặt mãi.
- Bước 1: dân chặt gỗ và hái quả được hỏi lại **ngay sau mỗi lần nộp hàng** (lúc đổi việc không mất gì). Lệnh mới Keep; script luôn chọn Keep nên thời gian của script không đổi. Thợ săn hươu chưa được hỏi lại (kỹ năng săn hươu chưa có hàm rút một thợ săn).
- Bước 2: thêm xây nhà, sửa nhà, làm ruộng, đi tới X, tấn công; gộp chung vòng lặp với lính.
- Hỏi lại còn khi: rảnh, nguồn đang khai thác hết, bị tấn công, có việc mới (sắp hết chỗ dân).

**Hai phe Shang trên cùng một bản đồ:**
- Env một phe không dạy được việc tranh hươu, voi, bụi quả ở giữa bản đồ, hay bị quấy khi đang hái. Vào 1v1 thì cách chơi đã học có thể hỏng.
- Lộ trình: (1) phe 2 cũng chạy LênĐời2 trên cùng bản đồ, chưa đánh nhau, chỉ tranh tài nguyên; mẫu của cả hai phe đều dùng để train (gấp đôi dữ liệu, và đối thủ mạnh dần theo AI); (2) phe 2 quấy rối nhẹ; (3) đánh nhau thật.
- Bước (1) đã làm (commit `e68ad35`): mỗi phe là một quỹ đạo riêng. Phe nào bấm lên đời trước thì tiếp tục chơi bằng script tới khi lên đời 2, để phe kia vẫn có đối thủ tranh tài nguyên.

**Networth làm shaping, chỉ critic được xem (người dùng chốt 2026-12-02):**
- Networth là chỉ số người chơi AoE hay dùng để đánh giá thế trận. Nó cộng giá trị của quân, nhà và công nghệ, cộng thêm phần bản đồ đã khám phá. Hệ số lấy theo bảng điểm của AoE.
- **Không đưa vào engine:** để người chơi không soi được networth của đối phương. Networth chỉ là một hàm tính từ `World`, viết trong `aoe-rl`.
- **Shaping theo hiệu số:** Φ = networth phe mình − networth phe địch, trả dần theo hiệu thế năng như `phi` của LênĐời2, nên chính sách tối ưu vẫn là thắng ván.
  - Dùng hiệu số để AI không cày điểm vô ích, ví dụ xây nhà thừa, vì phần đó cũng có thể được dùng để tăng quân.
  - Giết dân địch vừa làm giảm networth địch vừa làm tăng hiệu số.
- **Asymmetric actor-critic** (như AlphaStar):
  - **Actor** chỉ nhận obs có sương mù, không bao giờ thấy networth hay trạng thái của địch.
  - **Critic** chỉ dùng lúc train, nên được xem toàn bộ trạng thái, gồm networth hai phe. Ước lượng giá trị chính xác hơn thì advantage ít nhiễu hơn.
  - Lúc chơi chỉ chạy actor, nên không có thông tin ẩn nào lọt ra.
- **Trọng số:**
  - Networth đánh giá thấp vị trí, thời điểm và việc đang chuẩn bị đánh, nên chỉ làm tín hiệu phụ với hệ số nhỏ.
  - Khi AI đã mạnh thì giảm dần hệ số về 0, để thắng/thua quyết định tất cả.

**Đối thủ và cách học:**
1. Viết 2–3 bot script Shang có lối chơi khác nhau, ví dụ đánh sớm ở đời 2, và lên thẳng đời 3. Chúng vừa là thầy để học theo (BC), vừa là đối thủ.
2. BC theo các bot, để ngay từ đầu các ván có thắng thua thật chứ không phải may rủi.
3. PPO đánh với các bot script, tới khi thắng ổn định.
4. Self-play có league (§6): giữ kho phiên bản cũ, chọn đối thủ theo PFSP, luôn trộn các bot script làm mốc. Tránh chỉ đánh với bản mới nhất, vì dễ xoay vòng kiểu A thắng B, B thắng C, C thắng A.

**Việc phải làm trước khi train:**
- Đọc DAT để liệt kê quân của Shang ở đời 2 và đời 3: giá, chỉ số, công nghệ tiền đề. Chưa kiểm tra quân nào mạnh.
- Kiểm tra giao tranh trong engine khớp decomp: sát thương, giáp, tầm bắn, cách lính tự chọn mục tiêu. Kiểm tra cả việc đánh nhà và TC bắn.
- Đo tốc độ mô phỏng của một ván 1v1 đầy đủ, để ước lượng số ván train được mỗi giờ.

**Thứ tự:**
1. LênĐời2 đạt điều kiện ở trên.
2. Khóa đời 4, có luật hết giờ.
3. Bot Shang đánh sớm bằng script.
4. Kiểm tra engine cho micro, rồi train micro từng con lính trên các bài 5v5 / 10v10.
5. AI chọn chiến thuật, học theo bot; micro đã train điều khiển lính khi giao tranh.
6. AI đánh với các bot.
7. Self-play có league.

### 7.0h ĐánhNhau1: 2 phe Shang đánh nhau, mở mọi đời (người dùng chốt 2026-12-02)

**Vì sao đổi hướng:** tài nguyên trên bản đồ có hạn, nên phe chiếm được nhiều tài nguyên hơn và đánh tốt hơn sẽ thắng; lên đời sớm không quyết định thắng thua. Vì vậy bỏ mục tiêu lên đời nhanh, cho hai phe đánh nhau luôn.

**Luật ván** (`envs/fight.rs`):
- Map Tiny, hai phe Shang. Ban đầu khóa ở đời 1; từ 2026-12-02 (người dùng: "bỏ khóa đời đá") mở mọi đời, AI tự học lúc nào lên đời và nâng cấp gì.
- Thắng như AoE thật: phe kia không còn quân hay nhà hoàn chỉnh nào (`world.winner`, đúng theo decomp).
- Không giới hạn thời gian (người dùng: 30 phút là ít). `train_fight --cap-min N` đặt lại giới hạn; hết giờ thì hòa.
- Luật solo chuẩn (người dùng chốt 2026-12-03, kiểu "Đời 3 Không Thành"): bản đồ Large 144×144 Hill Country, tối đa Đời Đồng, không tường không tháp. Lưới quan sát và lưới chọn ô tăng từ 16×16 lên 32×32 (mỗi ô lớn khoảng 4,5 ô thật như trên Tiny trước đây); train lại từ đầu (model Tiny cũ giữ ở `target/fight_model_tiny.bpk`). Tốc độ train còn khoảng 28 mẫu/giây, so với khoảng 170 trên Tiny.
- Tài nguyên khởi đầu (2026-12-03): mặc định mức Low của game gốc, 200 thịt, 200 gỗ, 0 vàng, 100 đá (Medium là 500/500/0/250) (`--res`, `GameConfig::resource_level`, `tworld.cpp:806-831`). Với mức thấp (200/200), AI học cho dân đánh nhau ngay và không bao giờ đủ gỗ xây Barracks (eval_fight: 12/12 ván kết thúc trong 5–12 phút, không có lính nào).
- Phe hết đường (2026-12-02): không còn quân, không có gì đang huấn luyện và không đủ tiền ra bất kỳ quân nào thì tính là thua (cả hai cùng hết đường thì hòa). Engine chỉ xử thua khi mất hết nhà, nên trước đây có ván một phe chỉ còn nhà, phe kia (bot) không đi phá, ván chạy mãi và giữ chân cả đợt cập nhật.
- Thưởng thắng nhanh (người dùng chốt 2026-12-02, vì ván quá dài): thắng ở phút t được `1 + 0,5 × max(0, 1 − t/60)` (`--fast-bonus`, `--fast-min`); thua vẫn −1. Không phạt theo thời gian cho cả hai phe và không giảm γ, vì như vậy phe thua sẽ có lợi khi câu giờ hoặc tự thua nhanh.
- Reward: +1 thắng (cộng thưởng thắng nhanh), −1 thua, 0 hòa. Cộng thêm shaping theo hiệu số networth (0,5 cho mỗi 1000 chênh lệch), hiệu số dân (0,05 mỗi con) và hiệu số **điểm game** (0,3 cho mỗi 100 điểm, từ 2026-12-02), trả lại ở cuối ván nên tổng reward đúng bằng kết quả (potential-based shaping với γ = 1).
- Điểm game (`aoe_core::score`) theo đúng bản gốc: các mục `TRIBE_World::new_game` đăng ký (`tworld.cpp:876-900`), tính lại mỗi giây theo luật của `RGE_Victory_Conditions` (`victory.cpp:1206-1339`). Gồm quân sự (giết/2, phá nhà, giết trừ mất, đạo quân lớn nhất +25), kinh tế (vàng/100, cống/60, đỉnh số dân, nhiều dân nhất +25, % bản đồ khám phá/3, khám phá nhiều nhất +25), tôn giáo, công nghệ (2 điểm mỗi công nghệ, nhiều nhất +50, lên Đồng / Sắt đầu tiên +25 mỗi mốc), sống sót +100. Đây là con số màn hình Thành tựu và Timeline hiển thị.
- Networth tính cả phần đã đầu tư: móng nhà, quân trong hàng đợi, đồ dân đang mang, và giá các công nghệ đã nghiên cứu hoặc đang nghiên cứu (kể cả lên đời). Nhờ vậy tiêu tiền chỉ đổi dạng tài sản, không bị phạt; trước đây thiếu phần này nên AI sụp về `Hold`.

**Lệnh cho từng con:**

| Đơn vị | Lệnh |
|---|---|
| Dân | `Hold`, `Move` tới ô, `Click` (chuột phải) vào một vật thể trong danh sách, xây một trong 13 loại nhà (`BUILD_KINDS`: House, Storage Pit, Granary, Barracks, Archery Range, Stable, Market, Farm, Watch Tower, Academy, Government Center, Siege Workshop, Temple) lên ô, săn hươu (script cũ), `Keep` (giữ việc đang làm) |
| Quân (mọi loại, kể cả Priest) | `Hold`, `Move`, `Click`, `Keep` |
| Artifact đã chiếm | `Hold`, `Move`, `Keep` |
| Nhà sản xuất / nghiên cứu (TC, Barracks, Range, Stable, Academy, Siege Workshop, Temple, Storage Pit, Granary, Market, Government Center) | Ra một trong 19 loại quân (`TRAIN_KINDS`), nghiên cứu một trong 77 công nghệ (`TECHS`, gồm lên đời 101–103), hoặc chờ |

- Lệnh được đánh số cố định: 5 lệnh lõi, rồi xây, ra quân, nghiên cứu (114 lệnh, 14 lệnh không gian). Mask chỉ theo luật engine (`can_build`, `trainable_at`, `research_blocker`, đủ tiền, còn chỗ dân số), không có luật chiến thuật.

- Chuột phải được đổi thành lệnh engine theo mục tiêu:
  - tài nguyên (cây, bụi quả, mỏ, xác thú, thú sống): dân thu hoạch / săn;
  - địch: tấn công;
  - nhà mình chưa xong hoặc bị hỏng: xây tiếp hoặc sửa;
  - ruộng của mình: dân làm ruộng;
  - Priest nhấn vào địch: cải đạo (engine tự đổi).

**Khi nào một đơn vị được hỏi:**
- Lúc rảnh (đứng yên).
- Sau mỗi lần nộp đồ.
- Khi bị đánh.
- Theo hẹn giờ: lính mỗi 5 giây, dân mỗi 30 giây.
- Nhà sản xuất / nghiên cứu khi hàng đợi trống.
- Câu hỏi chỉ có một lựa chọn thì bỏ qua.

**Obs** (từ belief có sương mù của phe đó):
- 24 số vô hướng, cộng đời hiện tại (one-hot 4) và 77 cờ "đã nghiên cứu" theo `TECHS`.
- 64 vật thể × 61 đặc trưng (one-hot theo `UnitKind`, cộng cờ xác thú). Ô 0 là đơn vị đang được hỏi; sau đó tới quân/nhà của mình, của địch, rồi tài nguyên, mỗi nhóm xếp gần trước.
- Lưới 8 kênh × 16×16.
- Critic được xem thêm networth thật của hai phe; actor không thấy.

**Mạng** (`entity_ppo.rs`):
- Encoder DeepSets: mỗi vật thể qua một MLP rồi gộp bằng mean và max. Attention đắt hơn khoảng 4 lần trên CPU (lô 256: 106 ms so với 29 ms).
- Ba head:
  - verb;
  - con trỏ: tích vô hướng giữa vật thể và query;
  - ô: CNN cho từng lệnh không gian.
- PPO dùng log-prob chung của các head mà verb đã chọn.

**Đối thủ:** `--bot F` là tỉ lệ ván đấu với `ScriptedAi` của engine; phần còn lại là self-play (cả hai phe đều là quỹ đạo).

**Đã đo** (2026-12-02):
- Hai bot đấu nhau: chỉ 3/8 ván kết thúc trong 30 phút. Mô phỏng một ván mất khoảng 3,5 s.
- Planner săn hươu chiếm phần lớn thời gian chạy env. Khi train phải đặt `PLAN_NET=target/plan_net.bpk PLAN_TOPK=5`, nếu không thì chậm khoảng 3 lần. `PLAN_FAST=spot` còn nhanh hơn khoảng 3 lần nữa, nhưng săn kém hơn.
- 8 env với `net_k5`: khoảng 140 mẫu/s. 16 env chậm hơn vì suy luận tranh CPU với mô phỏng.

**Việc tiếp theo:**
- Xem ván đầu tiên: stream hoặc replay cho env này.
- Nếu học quá chậm, cân nhắc BC từ script kinh tế (dịch lựa chọn của script sang lệnh chuột phải) hoặc từ `ScriptedAi`.

### 7.1 Kỹ năng bố trí căn cứ (bọc bằng nhà và nhà quân sự), cập nhật 2026-11-29

Đề xuất trước dùng thuật toán min-cut viết tay. Người dùng phản biện là cách đó không đủ tổng quát vì ba lý do:
- Công trình dùng để bọc gồm cả nhà quân sự, không chỉ nhà ở.
- Địa hình mỗi ván mỗi khác.
- Có trường hợp dời quân sang vùng đất mới và xây TC mới.

Vì vậy đổi sang **học đối kháng về bố cục**:

- **Layout policy:**
  - Đầu vào: ảnh lưới quanh một **điểm neo** (TC hiện có hoặc TC mới), khoảng 48×48 ô. Các kênh gồm địa hình, cây, nước, ô xây được, công trình hiện có và hướng địch.
    Mạng chỉ nhìn tương đối quanh điểm neo, nên áp dụng được cho bất kỳ căn cứ nào.
  - Hành động: đặt lần lượt các công trình mà macro yêu cầu (loại và số lượng do macro quyết định), mỗi lần chọn một ô có mask `check_build`.
  - Mạng: conv nhỏ xuất bản đồ nhiệt, chạy được trên CPU.
- **Raider policy:** RL micro (Scout, sau đó thêm lính bộ và cung). Nó tìm khe, phá nhà, chặt cây và vòng đường để chạm tới dân.
- **Trọng tài là engine:**
  - Arena đặt sẵn công trình đã xây xong (`spawn_entity` với `build_progress=1`), dân đang hái lượm, raider đánh 60 s.
  - Reward của layout: − thiệt hại kinh tế (giá trị dân mất, thời gian dân phải chạy) − chi phí công trình.
  - Phạt thêm nếu một đơn vị dò của phe mình không đi được từ trong ra ngoài (tự nhốt mình).
  - Không có hàm kiểm tra "kín hay hở" nào viết tay.
- **"Khó bị exploit":**
  - Đo bằng thiệt hại trước raider tốt nhất trong league. Raider được train làm best response; layout train với lịch sử raider theo PFSP (§6).
  - Bố cục dễ bị exploit là bố cục mà một raider mới train vài chục phút đã phá được.
  - Cùng khung này cho phép so các kiểu bố cục: bọc kín, bọc một phần có tháp, không bọc.
- **Tổng quát hóa:**
  - Train trên hàng nghìn seed bản đồ với điểm neo ngẫu nhiên: cạnh rừng, bãi trống, ven nước, căn cứ tiền tuyến mới.
  - Đánh giá trên seed chưa từng thấy.
- **Compute:** một lần đánh giá bố cục là một ván raid khoảng 1800 tick, tức khoảng 35 ms. Với 4 luồng, mỗi giờ khoảng 100 nghìn bố cục.
- **Ghép vào ván thật:**
  - Macro quyết định khi nào xây và xây gì. Layout policy quyết định đặt ở đâu.
  - Sau đó tinh chỉnh trong ván thời gian thực, nơi công trình phải xây dần và có thể bị đánh lúc đang xây.
- **Vai trò của min-cut:** chỉ còn là kênh đặc trưng đầu vào tùy chọn hoặc dùng để khởi động ban đầu (behavior cloning).
- **Vị trí trong lộ trình:** sau M2, khi đã có raider micro. Đây là một mốc riêng (M2.5).

## 8. Rủi ro

1. **PPO tự viết bị sai mà không ai phát hiện.** Không có bản tham chiếu như CleanRL để đối chiếu, nên lỗi trong GAE, clipping, chuẩn hóa advantage hay xử lý logit bị mask sẽ trông giống như "bài này khó học".
   Cách giảm: M0.5 bắt buộc; test so với giá trị tính tay; giữ CartPole làm test hồi quy mỗi khi sửa `aoe-rl`.
2. **RL khai thác lỗi engine.** Engine vẫn đang thay đổi, `LOGIC_DISCREPANCIES.md` còn mục mở.
   Cách giảm: fuzz bất biến; xem replay sau mỗi lần đánh giá; gắn mỗi lần train với hash commit của engine.
3. **Mask lệch với `apply_command`** khi engine thay đổi.
   Cách giảm: đặt các hàm `can_*` cạnh `apply_command`; fuzz test so khớp chạy trong `cargo test`.
4. **burn thay đổi API giữa các bản, hoặc backend wgpu lỗi trên Iris Xe.**
   Cách giảm: pin phiên bản; code mạng generic theo backend; mặc định chạy trên CPU.
5. **Thiếu compute khi quân đông.** Combat 200 lính chỉ nhanh 155x thời gian thực.
   Cách giảm: arena nhỏ; giới hạn 50 dân khi tối ưu macro; profile engine mới trước khi tối ưu (spatial grid, fog, tìm đường).
6. **Không ổn định khi train hai tầng.**
   Cách giảm: đóng băng micro khi tối ưu macro và ngược lại; luật điều khiển ở §3.3 cố định và có test.
7. **Thay đổi engine làm vỡ checkpoint.**
   Cách giảm: đánh version cho schema quan sát và hành động, encoder kiểm tra version; tầng micro train lại rẻ.

## 9. Sổ sửa engine (M0)

Mỗi mục ghi chỗ sửa, hành vi trước và sau, và test đã fail trước khi sửa.
Ngoài hai bản sửa lỗi dưới đây, mọi thay đổi khác đều là thêm vào, không đổi hành vi.

1. **`ai_tasked_by_player` không kiểm tra chủ đơn vị**
   - Chỗ sửa: `world/unit_ai.rs:641`; nơi gọi ở `world.rs:2174` truyền thêm `player`.
   - Trước: một lệnh của P1 có chứa id đơn vị của P2 (ví dụ `Stop`) vẫn đặt lại order, mục tiêu và `notify` của đơn vị P2.
     Kẻ địch có thể dừng dân của mình chỉ bằng cách gửi một lệnh chứa id của chúng.
   - Sau: hàm bỏ qua mọi đơn vị không thuộc người ra lệnh.
   - Test: `tests/mask.rs::foreign_units_in_a_command_are_not_touched`. Trước khi sửa, 8/8 dân P2 bị đổi trạng thái.
   - Script và client chỉ gửi id quân của chính mình, nên không bị ảnh hưởng.
2. **`retain_entities` không giải phóng `map.blocked`**
   - Chỗ sửa: `world.rs`, trong `retain_entities`.
   - Trước: cây, mỏ hay công trình bị xóa bằng `retain_entities` vẫn để lại ô bị chặn trong `TileMap`, tức là tường vô hình.
     Bản đồ 96×96 seed 5: cả 1575/1575 ô cây vẫn bị chặn.
   - Sau: hàm làm giống đường xóa thường (`world.rs:6203-6214`): bỏ dấu móng công trình, và mở ô của tài nguyên Gaia nếu không có công trình đè lên.
   - Test: `tests/arena.rs`.
   - Nơi gọi: chỉ có các test. `new_skirmish` không gọi hàm này, nên số đo combat ở §2 không bị ảnh hưởng.
     Các test cũ trong `lib.rs` vốn đã tự gọi `set_blocked(.., false)` trước khi gọi hàm.
     `tests/fog.rs`, `gather_rates.rs` và `gather_crowd.rs` giờ chạy trên địa hình đã được mở ô, và vẫn pass.

Các phần thêm vào khác:
- `PlayerStats` trong `PlayerState`: chỉ ghi, game logic không đọc. Test `tests/stats.rs`.
- `world/mask.rs`.
- **Lệnh `Command::Tribute { to, resource, amount }`** (2026-11-29, người dùng yêu cầu).
  - Theo `TRIBE_Command::do_command_give_attribute` (`tcommand.cpp:453`).
  - Phí là thuộc tính 46 của người gửi: 0,25 với mọi civ trừ Palmyra (0). Tech Coinage (id 30, ở Market) đặt về 0. Không có DAT thì dùng 0,25.
  - Phí cộng thêm vào phần người gửi trả: gửi 100 thì người gửi mất 125.
  - Nếu không đủ thì người gửi mất hết số đang có, và người nhận được (1 − phí) × số đó.
  - Gửi được cho mọi người chơi khác, kể cả không phải đồng minh.
  - Code mới: `World::tribute_fee`, `World::tribute_amounts`, và `check_tribute` trong mask. Mask chặn trường hợp không đủ tiền, vì khi đó gửi bị lỗ.
  - `PlayerStats` có thêm `tribute_sent` và `tribute_received`.
  - Test: `tests/tribute.rs` (4 test).
- Các test mới.
