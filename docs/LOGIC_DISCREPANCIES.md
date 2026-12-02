# Các chỗ engine Rust chưa đúng logic AoE1 (so với `~/aoe1-decomp`)

Ngày kiểm tra: 2026-11-28. Phạm vi: `crates/aoe-core` (`world.rs`, `types.rs`, `config.rs`,
`pathfinding.rs`, `fog.rs`, `map.rs`). Bản đối chiếu là mã decomp của *Age of Empires: The Rise
of Rome* (beta 17/07/1998, `empiresx.exe`) tại `~/aoe1-decomp/src`. Bản decomp đã chạy được và cho
kết quả giống bản gốc khi phát lại replay, nên ở đây ta coi nó là chuẩn.

Tài liệu đi kèm là [`GAME_LOGIC_MAP.md`](GAME_LOGIC_MAP.md). Nó mô tả logic gốc và chỉ rõ từng
phần nằm ở file nào trong decomp.

## Mức độ

| Mức | Ý nghĩa với RL |
|---|---|
| **P0** | Sai về cấu trúc. Chính sách học được trên engine sẽ không áp dụng được vào game thật (lệch timing, cách thắng, kinh tế, combat). |
| **P1** | Sai công thức hoặc hằng số. Kết quả lệch đáng kể về số. |
| **P2** | Thiếu tính năng hoặc lệch nhỏ. Phải bổ sung thì mới đủ phạm vi game. |

## Tóm tắt

Hiện engine Rust là một RTS "lấy cảm hứng" từ AoE1. Nó dùng di chuyển liên tục kiểu SC2 (RVO,
đẩy đồng minh, gia tốc), projectile luôn trúng, chỉ số đơn vị và bonus civ viết cứng trong code, và
không có hệ thống action/task/unit-AI như Genie Engine. Vấn đề không nằm ở một vài con số. Các
hệ thống sau cần làm lại theo mô hình gốc:

1. Vòng lặp mô phỏng và thứ tự cập nhật (mục 1)
2. Combat: công thức sát thương, armor theo class, nhịp đánh theo frame, missile vật lý (mục 2)
3. Di chuyển và va chạm (mục 3)
4. Kinh tế theo task/work_rate từ DAT (mục 4)
5. Hàng đợi sản xuất và cách tính dân số (mục 5)
6. Unit AI: tự tìm mục tiêu, phản công, hành vi thú (mục 6)
7. Điều kiện thắng/thua (mục 7)
8. Dữ liệu: phải đọc DAT đầy đủ (armor, work_rate, task, tech/effect) thay vì viết cứng (mục 8)

---

## 1. Vòng lặp mô phỏng và thứ tự cập nhật

> **Trạng thái (2026-11-28): đã sửa phần khung.** Code ở `crates/aoe-core/src/sim.rs` và
> `World::step`.
>
> **Đã có:**
> - Đồng hồ ms nguyên (`SimClock`, tối đa 100 ms mỗi bước).
> - Update tuần tự theo player (Gaia trước), trong mỗi player thì object mới nhất trước.
>   Object sinh ra trong bước hiện tại thì để sang bước sau mới update.
> - Sát thương và missile được áp ngay sau update của object gây ra chúng.
> - Object "ngủ" (tài nguyên của Gaia) không được update.
> - RNG MSVC được reseed ở đầu mỗi bước.
> - Unit AI tách riêng khỏi object update, có notify queue và hai chế độ (`AiSchedule`):
>   - `PlayerTurn`: giống bản gốc, dùng để kiểm chứng.
>   - `Interval`: đối xứng giữa các player, mặc định có độ trễ trung bình bằng bản gốc.
>
> **Còn lại:** độ trễ lệnh, và logic bên trong từng object và từng AI (mục 2 đến 6). Các mục
> 1.1 đến 1.4 dưới đây là mô tả *trước khi sửa*.

### 1.1 [P0] Bước thời gian
- **Rust:** cố định 30 Hz, `TICK_DT = 1/30` s (`types.rs:6`). `GameConfig.game_speed = 2.0` không
  được dùng trong mô phỏng.
- **Gốc:** `RGE_Game_World::update()` (`world.cpp:1206`). `world_time` tính bằng **mili-giây
  nguyên**. Mỗi frame: `elapsed = min(now - old_time, 100)`, rồi
  `world_time += (unsigned long)(elapsed * game_speed)`. Phần lẻ bị bỏ (bug có ghi chú trong code).
  `world_time_delta_seconds = delta_ms * 0.001`. Ở multiplayer, `cycle` lấy từ
  `com_hand->DoCycle()`, tức là bước thời gian do mạng quyết định.
- **Cần làm:** giữ đồng hồ bằng `u32` ms, cho mỗi tick một `delta_ms` cố định (ví dụ 50 hoặc 100 ms
  để giống "turn" của game), tính dt bằng `delta_ms as f32 * 0.001` và nhân `game_speed` giống bản
  gốc. Mọi timer (attack_timer, work, rot) đều dùng dt này.

### 1.2 [P0] Thứ tự cập nhật và cách áp sát thương
- **Rust:** `step()` chạy theo pha toàn cục: `apply_command → rebuild_spatial → update_production →
  update_wildlife → update_entities → update_projectiles → prune → pop → fog(mỗi 3 tick) →
  check_winner` (`world.rs:466-509`). Sát thương cận chiến được gom lại và áp ở cuối
  (`world.rs:1891`).
- **Gốc:** `commands->do_commands()` chạy trước, rồi `scenario->update()`. Sau đó **lần lượt từng
  player**, từ player 0 (Gaia) đến N: `players[i]->update()` → `RGE_Object_List::update()` duyệt
  từng object theo thứ tự danh sách (`obj_list.cpp:226`). Tiếp theo là `doppleganger_objects` và
  `check_game_state()` (`world.cpp:1265-1300`). Sát thương được áp **ngay lập tức**
  (`RGE_Combat_Object::do_attack → target->damage`). Đối tượng chết được xử lý ở lần update kế tiếp
  của chính nó: `RGE_Static_Object::update` thấy `hp < 1` thì chuyển sang `DYING`
  (`stat_obj.cpp:1166`). Missile cũng là object nằm trong danh sách của player.
- **Hệ quả:** bản gốc *có* thiên vị theo thứ tự (player có id nhỏ, object tạo trước được update
  trước). Rust đang khử thiên vị này, nên lệch với game thật.
- **Cần làm:** mỗi player có danh sách object theo thứ tự tạo. Update tuần tự theo player rồi theo
  object, áp sát thương tức thì.

### 1.3 [P1] Unit AI chạy theo lượt player
- **Gốc:** `RGE_Combat_Object::update` chỉ gọi `unitAIValue->update(accum_delta)` khi
  `world->is_player_turn(owner)` (`com_obj.cpp:504`). `player_turn` xoay vòng 1 player mỗi update
  (`world.cpp:1284`). Vì vậy unit AI (tự tìm địch, phản công) có độ trễ khoảng N×dt.
- **Rust:** quét địch mỗi tick cho mọi unit.

### 1.4 [P1] RNG
- **Gốc:** dùng `rand()` của MSVC. Mỗi update gọi `debug_srand(random_seed)`, cuối update lưu lại
  seed (`world.cpp:1236, 1300`). RNG quyết định: tỉ lệ trúng `base_hit_chance`
  (`com_obj.cpp:281`), vị trí spawn khi train (`tact_mob.cpp place_obj`), thời gian chờ khi va chạm
  (`move_obj.cpp doTrivialMove`), hướng né của AI, v.v.
- **Rust:** có `rng: ChaCha8Rng` nhưng không dùng trong sim (`world.rs:197` `#[allow(dead_code)]`).
  Các chỗ "ngẫu nhiên" được thay bằng hash cố định.
- **Cần làm:** cài lại LCG của MSVC (`seed = seed*214013+2531011; (seed>>16)&0x7fff`) để có cùng
  phân phối và vẫn tất định.

### 1.5 [P2] Lệnh
- **Gốc:** lệnh đi vào hàng đợi `RGE_Command` và được thực thi đầu update (`Command.cpp`,
  `tcommand.cpp`). Ở multiplayer có độ trễ theo turn.
- **Rust:** áp lệnh ngay trong tick. Chấp nhận được cho RL, nhưng nên có tham số độ trễ lệnh.

---

## 2. Combat

### 2.1 [P0] Công thức sát thương
- **Rust:** `dmg = max(raw - armor, 1)`, với một giá trị attack và một giá trị armor
  (`world.rs:2025`). Armor lấy từ fallback viết cứng (`types.rs`), không lấy từ DAT. Attack lấy
  `max` của class 3/4/12 rồi `max` thêm lần nữa với fallback (`types.rs:589`).
- **Gốc:** `RGE_Combat_Object::calculateDamage` (`com_obj.cpp:305`):
  ```
  mult = terrain_table[defense_terrain_bonus][tile.terrain]   (nếu defense_terrain_bonus >= 0)
  for mỗi weapon (type, value) của attacker:
      armor = base_armor
      for mỗi armor (type, value) của target: nếu type khớp thì armor = value
      d = (value - armor) * mult * attack_modifier
      nếu d > 0 thì total += d
  ```
  Sau đó `TRIBE_Combat_Object::damage` (`t_c_obj.cpp:212`) ép sát thương tối thiểu bằng 1
  (`if (temp_hp - hp < 1) hp = temp_hp - 1`). **Building** (`t_b_obj.cpp:769`): nếu attacker là
  archer, chariot archer, horse archer, elephant archer hoặc tower thì sát thương tối thiểu là
  **0.1**, các loại khác là 1.
- **Cần làm:** lưu `Vec<(class, value)>` cho weapon và armor, cộng thêm `base_armor`, tính đúng như
  trên.

### 2.2 [P0] Bonus độ cao (elevation)
- **Gốc:** `TRIBE_Combat_Object::calc_attack_modifier` (`t_c_obj.cpp:288`). Unit bắn xa (có
  missile) đứng cao hơn mục tiêu (`higher_than_target`) được ×1.5. Unit cận chiến có `world_z` thấp
  hơn mục tiêu bị ×0.6666.
- **Rust:** chưa có. Map đã có `vertex_elev` nhưng không dùng trong combat.

### 2.3 [P0] Tỉ lệ trúng
- **Gốc:** trước khi áp sát thương (`com_obj.cpp:281`, `t_c_obj.cpp:300`), tính
  `chance = rand()*100/0x7fff` và chỉ áp nếu `chance <= base_hit_chance`.
- **Rust:** luôn trúng.

### 2.4 [P0] Missile là object vật lý và có thể trượt — **ĐÃ SỬA (2026-11-28, xem cuối file)**
- **Rust:** projectile bám theo target mỗi tick và **luôn** trúng khi `progress >= 1`
  (`world.rs:1987`). Tốc độ cố định 14.0 (`world.rs:1908`).
- **Gốc:** `RGE_Combat_Object::attack` (`com_obj.cpp:195`) tạo `RGE_Missile_Object` từ master
  `missile_id` tại vị trí có offset (`weapon_offset_x/y/z`), với
  `max_range = sqrt(rx²+ry²) + weapon_range + 6`. `RGE_Action_Missile` (`act_misl.cpp`):
  - Hướng bay được **chốt lúc bắn** (state 3). Nếu `targetting_type == 1` thì có ngắm đón đầu theo
    vận tốc mục tiêu.
  - Có quỹ đạo parabol (`ballistics_ratio`).
  - Mỗi update gọi `make_object_collision_list` để kiểm tra va chạm. `missile_hit_info` quyết định
    trúng ai: 0 là chỉ trúng target, 1 là trúng bất kỳ đơn vị địch nào, 2 là địch hoặc nổ lan.
  - Chạm đất hoặc bay hết `max_range` thì `area_attack` hoặc biến mất. Mục tiêu đang di chuyển có
    thể **né** được.
- **Hệ quả cho RL:** micro né mũi tên, sức mạnh tương đối của archer với unit nhanh, và đánh trúng
  nhầm đều sai hết.

### 2.5 [P0] Nhịp đánh theo frame animation — **ĐÃ SỬA (2026-11-28, xem cuối file)**
- **Rust:** `attack_cooldown` hết là áp sát thương ngay. Mũi tên bay ngay lập tức.
- **Gốc:** `RGE_Action_Attack` (`act_atak.cpp`):
  - state 6: `ready_to_attack()`. Phải `turn_towards` xong (quay đủ facet), mục tiêu phải nằm trong
    tầm, và `attack_timer <= 0`.
  - Đủ điều kiện thì `reset_attack_timer()` (`attack_timer = speed_of_attack`) rồi sang state 7, bật
    fight sprite.
  - state 7: chỉ khi `sprite_list->frame_passed(fire_missile_at_frame)` thì mới `do_attack()`. Nếu
    `fire_missile_at_frame == 0` thì dùng frame giữa (`frame_num * 0.5`).
  - `attack_timer` giảm trong `RGE_Combat_Object::update` theo `world_time_delta_seconds`.
- **Hệ quả:** có độ trễ từ lúc vào tầm đến lúc gây sát thương. Unit bị giết trước frame bắn thì
  không gây sát thương.

### 2.6 [P1] Tầm đánh và khoảng cách
- **Rust:** dùng khoảng cách tâm-tâm hình tròn. Cận chiến: `radius + t_rad + 0.55`. Bắn xa:
  `range + t_rad` (`world.rs:1281, 1367`).
- **Gốc:** `RGE_Static_Object::distance_to_object` (`stat_obj.cpp:2299`) dùng **khoảng cách giữa
  hai hộp** (`radius_x`, `radius_y`). Unit sẵn sàng đánh khi
  `distance_to_object <= sqrt(rx²+ry²) + range + 0.3` (`g_attack_radius_distance_adjustment = -0.3`,
  `act_atak.cpp ready_to_attack`). Nếu `weapon_range == 0` thì range = 0.4. Có `min_range`, dưới
  mức này unit không đánh được.

### 2.7 [P1] Phải nhìn thấy mục tiêu
- **Gốc:** `ready_to_attack` kiểm tra `visible->get_visible(target_tile)`. Nếu mục tiêu là unit
  (không phải building/wall) mà ô của nó không visible thì action thất bại (state 13).
- **Rust:** đánh được kể cả trong sương mù.

### 2.8 [P1] Thịt thú khi bị giết
- **Gốc:** `TRIBE_Combat_Object::damage` + `produceWhenKilledBy` (`t_c_obj.cpp:676`). Thú
  (hunted/predator) bị giết bởi unit **không phải villager** (group ≠ 4) thì lượng thịt bị đặt về 0.
  Kill bằng `area_attack` cũng xoá thịt.
- **Rust:** con nào chết cũng thành xác còn đủ thịt.

### 2.9 [P1] Tower và bonus civ cho combat
- **Rust:** tower là logic riêng, bắn mục tiêu gần nhất mỗi lần hồi chiêu (`world.rs` khối
  `WatchTower`).
- **Gốc:** tower là `TRIBE_Combat_Object` dùng chung `RGE_Action_Attack` và có
  `TribeTowerUnitAIModule` (`taiuaimd.cpp`), tức là cùng cơ chế frame/missile/hit chance như unit.

---

## 3. Di chuyển, va chạm, tìm đường

### 3.1 [Đã port] Mô hình di chuyển
- **Gốc:** `RGE_Moving_Object::doMove` / `doTrivialMove` (`move_obj.cpp`):
  - Đạt **tốc độ tối đa ngay lập tức** (không gia tốc liên tục kiểu RVO/SC2).
  - Góc di chuyển lượng tử hoá theo **8 facet** (`boundAngle`), quay theo `turn_speed`.
  - Nếu bước kế tiếp không đi được (`PathingSystem::passable`), unit **dừng lại và chờ** khoảng ngẫu
    nhiên (`collisionAvoidanceDistance` dùng `MsvcRand`), không có cơ chế đẩy đồng minh đang đứng
    yên (`push-aside`); nếu bị chặn khi đã ở gần mục tiêu (`< 0.5`) thì coi như tới nơi.
- **Rust (hiện tại):** Đã gỡ bỏ hoàn toàn mô hình SC2 (`apply_push_aside`, `step_along_path`,
  `step_toward`, `brake_vel`, `hex_formation_offsets`) và port `MovePhase`, `do_move`,
  `do_trivial_move`, `bound_angle`, `facet_from_angle` trong `world.rs` cùng `turn_speed` trong
  `types.rs`. Sai khác nhỏ còn lại chỉ ở một số trường hợp DAT fallback có `turn_speed == 0` hoặc
  chi tiết animation sprite từng unit.

### 3.2 [Đã port] Va chạm giữa các unit
- **Gốc:** `PathingSystem::passable` (`pathsys.cpp`) dùng **obstruction map độ phân giải 1/4 ô**
  (`ObstructionMap` 2-bit packed). Mỗi unit có `radius_z > 0` chiếm vùng `radius_x × radius_y`,
  còn farm có `radius_z = 0.0` nên đi qua được.
- **Rust (hiện tại):** Đã port `ObstructionMap` 1/4 ô vào `pathfinding.rs` và bảo trì tự động
  trong `world.rs` (`add/remove_entity_to_obstruction`, `register_static_tiles`, `teleport_entity`,
  `mark_entity_dying`), đồng thời cập nhật `collision_size` và `radius_z` cho toàn bộ 27 `UnitKind`
  theo RoR DAT (`Farm` có `radius_z = 0.0`). `TileMap.blocked` vẫn được giữ cho tường tổng hợp
  trong test khi `static_tile_count == 0`, còn entity thật dùng `ObstructionMap` 1/4 ô. Sai khác
  còn lại là chưa dùng đầy đủ bảng passability theo cặp terrain-unit như bản gốc.

### 3.3 [Đã port] Tìm đường
- **Gốc:** `PathingSystem::findTilePath` (`pathsys.cpp`) dùng swept-AABB A* trên ô kết hợp
  `ObstructionMap` 1/4 ô và `ZoneMap` (`zone_map.cpp`, 4-connected). Có `actionRange`, early exit
  khi chạm mục tiêu (`hit_target`), fallback đường đi tốt nhất một phần (`MGP_bestTraversedPath`),
  nén các bước thẳng hàng (collinear compression), mảng `facet` dùng generation counter, và giới hạn
  số lần tìm đường mỗi player mỗi tick.
- **Rust (hiện tại):** Đã port `ObstructionMap`, `ZoneMap`, `PathingSystem`, `TilePathParams` vào
  `pathfinding.rs` và giới hạn `PlayerState::pathing_attempts` (5 lần/tick) cùng `find_path_for_entity`
  / `can_path` trong `world.rs`.

### 3.4 [Đã port] Di chuyển theo nhóm
- **Gốc:** `RGE_Command::do_command_move` (`Command.cpp`): nếu khung bao cả nhóm <= **8 ô** theo cả
  hai trục thì giữ offset quanh trọng tâm (`click + (pos - centroid)`), nếu > 8 ô thì tất cả tới
  **cùng một điểm**, đồng thời thêm vào `pathing_group` để bỏ qua va chạm lẫn nhau khi tìm đường.
- **Rust (hiện tại):** Đã port đúng quy tắc 8 ô và `pathing_group` trong `issue_group_move`
  (`world.rs`).

### 3.5 [P2] Tốc độ
- **Rust:** villager ×1.3 (Assyrian/Yamato), infantry ×1.2 (Greek), gazelle đang chạy ×1.45, lion
  đang đuổi ×1.2 (`world.rs:2105-2122`), tất cả viết cứng.
- **Gốc:** `maximumSpeed() = master.speed * sprite.base_speed` (`move_obj.cpp:1927`). Khi chạy
  (run sprite) thì `base_speed` của sprite đó quyết định tốc độ. Bonus civ đến từ effect trong DAT,
  sửa thẳng `master.speed`.

---

## 4. Kinh tế

### 4.1 [P0] Tốc độ thu hoạch và sức chở
- **Rust:** tốc độ viết cứng (gỗ 0.62, vàng 0.58, đá 0.55, thức ăn 0.60, săn 0.78/s), sức chở cố
  định **10** (`world.rs:1548-1560`).
- **Gốc:** `RGE_Action_Gather::update` state 7 (`act_gath.cpp:332`):
  ```
  give = task.work_val1 * master.work_rate * dt       (giới hạn bởi lượng còn ở nguồn)
  modifier = task.attribute_type2 == -1 ? 1 : player.attributes[attribute_type2]
  max_hold = master.attribute_max_amount * modifier
  ```
  Villager nhận `give*modifier`, nguồn mất `give`. Tất cả đều lấy từ DAT (task của villager theo
  từng loại, `work_rate`, `attribute_max_amount`), và tech có thể nâng lên.
- **Cần làm:** đọc `work_val1`, `work_range`, `attribute_type*` của task và `work_rate`,
  `resource_capacity` của unit từ DAT.

### 4.2 [P0] Villager đổi master theo task
- **Gốc:** villager (83) khi nhận task sẽ `transform()` sang master tương ứng: Builder 118,
  Forager 120, Hunter 122, Lumberjack 123, Miner 124, Farmer 259, Repair man...
  (`act_obj.cpp:170/479`, `ttsk_lst.cpp`). Mỗi master có `work_rate`, `drop_site`,
  `backup_drop_site`, tốc độ và attack riêng.
- **Rust:** chỉ một `UnitKind::Villager`. `VillagerRole` chỉ dùng để chọn đồ hoạ.

### 4.3 [P1] Chặt cây
- **Gốc:** lumberjack đánh cây bằng attack thật (hack `quick_build` trong
  `TRIBE_Combat_Object::do_attack`, `t_c_obj.cpp:303`, xác nhận Lumberjack và Hunter giết mục tiêu
  bằng attack). Cây chết thì `spawn_death_obj` tạo gốc cây (dead unit trong DAT) chứa gỗ. Khoảng
  thời gian này phụ thuộc HP cây, attack của lumberjack và reload.
- **Rust:** trừ HP cây 6.5/s viết cứng (`world.rs:1519`). Lượng gỗ (40/75) chọn theo `variant`.

### 4.4 [P1] Săn bắn
- **Gốc:** `TRIBE_Action_Hunt` (`tact_hnt.cpp:157`) tạo `RGE_Action_Attack` với `task.work_range`,
  `minimum_weapon_range`, `missile_id`, `fire_missile_at_frame` của master Hunter, tức là cùng cơ
  chế combat ở mục 2.
- **Rust:** sát thương 4.5, hồi 1.25 s, tầm 2.6, projectile slp 243 đều viết cứng
  (`world.rs:1465-1480`).

### 4.5 [Đã port một phần] Điểm trả tài nguyên và chọn tài nguyên kế tiếp
- **Gốc:**
  - Lấy điểm trả theo `drop_site` hoặc `backup_drop_site` của task, kiểm tra trong khoảng
    `distance_to_object <= 1.0`. Nếu điểm trả bị chặn không vào được thì chờ **3 s** trước khi
    chuyển sang xử lý/thử lại.
  - Sau khi trả tài nguyên, `RGE_Action_Gather` quay về `res_pos` (state 11) trước khi tìm đối
    tượng kế tiếp (state 3), chọn bằng `closestResourceObject`: dùng khoảng cách octile trong tầm
    `los + 5`, bỏ qua các đối tượng trong `excludeList` (tối đa 100) và chỉ nhận đối tượng kiểm
    tra `can_path` đi được tới cạnh trống.
- **Rust (hiện tại):** Đã port máy trạng thái `GatherPhase` (states 3/4/8/11) trong `world.rs` bao
  gồm khoảng cách hộp `<= 1.0`, timer chờ **3 s** khi điểm trả bị chặn, quay lại `res_pos`, và
  `closest_resource_object` (`los + 5`, `exclude_list` tối đa 100, `can_path`). Sai khác nhỏ còn
  lại: việc xác định công trình nhận tài nguyên vẫn kiểm tra theo cấu trúc unit hiện có trong
  `types.rs` thay vì đọc toàn bộ bảng task `drop_site` / `backup_drop_site`.

### 4.6 [P1] Xác thú và tài nguyên khi chết
- **Gốc:** `RGE_Static_Object::update` (`stat_obj.cpp:1166`). Ở state DYING/DEAD, nếu vẫn còn
  `attribute_amount_held > 0` thì object **vẫn là nguồn tài nguyên** và mục đi theo
  `master.attribute_rot * dt`. Hết thì chuyển sang PENDING_REMOVAL và `spawn_death_obj()`.
- **Rust:** cờ `is_carcass` và `is_skeleton_corpse` cùng tốc độ thối viết cứng (0.30/0.20/1.00),
  không lấy `resource_decay` từ DAT.

### 4.7 [P1] Tài nguyên khởi đầu
- **Rust:** 200F / 200W / **50G** / **150S** (`types.rs:94`).
- **Gốc:** `TRIBE_World::new_game` (`tworld.cpp:806`):
  - Low (mặc định): **200F / 200W / 0G / 100S**
  - Medium: 500/500/0/250
  - High: 1000/1000/0/750
  - Deathmatch: 20000/20000/10000/5000

  Bonus vàng của Palmyra (nếu có) đến từ effect của civ, không viết cứng.

### 4.8 [P1] Repair tốn tài nguyên
- **Gốc:** `TRIBE_Building_Object::heal` (`t_b_obj.cpp:215`).
  `healing *= hp/build_pts_required`, rồi trả `pay_obj_cost(id, healing/(2*hp))`, tức là mất một
  nửa chi phí theo tỉ lệ HP hồi. Hết tiền thì không sửa được.
- **Rust:** sửa miễn phí (`world.rs` khối `Build`, nhánh `else`).

### 4.9 [P2] Bảo trì thức ăn
- **Gốc:** `TRIBE_Player::update` trừ
  `food -= dt * attributes[33] * pop / 60` (`tplayer.cpp:399`). Mặc định attribute 33 bằng 0, nhưng
  scenario hoặc tham số có thể bật.

---

### 4.x Tốc độ khai thác hard-code (kiểm tra 2026-11-28)

Gốc: tốc độ = `task.work_val1 × master.work_rate` (đơn vị/giây) của master villager tương ứng, rồi
nhân modifier từ tech/civ effect. Giá trị DAT (mọi civ như nhau):

| Việc | DAT (gốc) | Rust (`world.rs` nhánh Gather) |
|---|---|---|
| Hái quả (Forager 120) | 0.45 | 0.60 |
| Ruộng (Farmer 259) | 0.45 | 0.60 |
| Săn (Hunter 122) | 0.45 | 0.78 |
| Gỗ (Lumberjack 123) | 0.55 | 0.62 |
| Đá (Miner 124) | 0.45 | 0.55 |
| Vàng (Miner 251) | 0.45 | 0.58 |
| Cá (Fishing boat) | 0.40 / 0.60 (thuyền nâng cấp) | không có task riêng |

> **ĐÃ SỬA (2026-11-28):** tốc độ = `work_rate × work_val1`, sức chở = `attribute_max_amount`
> của master tương ứng sau effect (`VillagerWork`). Ruộng: tổng food = player attribute 36
> (250, Sumerian 500, Minoan 310), tốc độ ≤ tốc độ sinh food của ruộng (0.4/s, `RGE_Action_Make`).

Sức chở 10 (đúng). Rust đang khai thác **nhanh hơn gốc 13–73%**. Cần đọc `work_rate` và task từ DAT
(parser đã đọc được) và bỏ hằng số. Bonus civ (`*_gather_mult`, `villager_work_mult`) phải chuyển
sang effect.

## 5. Sản xuất, xây dựng, dân số

### 5.1 [P0] Hàng đợi sản xuất
- **Rust:** queue hỗn hợp tối đa 8 job, trả tiền khi enqueue. Nếu hết pop thì job đã xong vẫn nằm
  chờ ở đầu hàng (`world.rs:905`).
- **Gốc:** `TRIBE_Building_Object::add_to_production_queue` (`t_b_obj.cpp:800`):
  - Queue chỉ chứa **một loại unit**. Thêm loại khác thì toàn bộ queue cũ bị **huỷ và hoàn tiền**.
  - Trả tiền khi enqueue (`pay_obj_cost(..., ignore_pop=1)`).
  - `update_production_queue` (`t_b_obj.cpp:960`) chỉ **bắt đầu** một unit khi
    `POPULATION < POPULATION_LIMIT` và `POPULATION_HEADROOM > 0`. Nếu không đủ thì đứng chờ và báo
    `GAME_NOTIFY_ATTRIBUTE_NEEDED`.
  - `TRIBE_Action_Make_Obj::update` (`tact_mob.cpp`) cộng `work_done += building.work_rate * dt`
    cho tới `build_pts_required`.
  - `place_obj` thử ngẫu nhiên 4 cạnh của building, tối đa 3 vòng × 60 lần, dùng `check_placement`.
    Không có chỗ thì **hoàn tiền và huỷ**.
- **Rust** tìm chỗ spawn theo 16 hướng cố định, không có chỗ thì đặt chồng lên vật khác
  (`world.rs:2472`).

### 5.2 [P0] Dân số
- **Gốc:** có hai thuộc tính riêng của player. `POPULATION_HEADROOM` (attr 4) do house/TC cộng vào
  qua `give_building_attribute_to_owner` khi building ACTIVE, và mỗi unit tiêu một phần qua cost
  type 4 trong `build_inventory`. `POPULATION_LIMIT` (attr 32) là trần tuyệt đối. Ở
  **single-player, `popLimit()` luôn bằng 50** (`tribegam.cpp:3736`). Ở multiplayer thì lấy theo
  tuỳ chọn.
- **Rust:** `pop_cap = min(Σ pop_bonus, pop_limit)` được tính lại mỗi tick
  (`world.rs:2654`), `pop_limit` mặc định **200** (`config.rs:370`).

### 5.3 [P1] Đặt building
- **Gốc:** `TRIBE_Command::do_command_build` (`tcommand.cpp:175`) gọi
  `check_placement(..., check_vis=1, check_flat=1, overlay=1, construction_radius=1, built_on=1,
  check_objects=1)` (`m_s_obj.cpp:843`):
  - Terrain phải passable theo bảng của building.
  - Ít nhất một ô phải đã được **khám phá** (code 5).
  - Độ phẳng theo `elevation_flag`: 1 cho phép tile_type 0/5/6/7/8, 2 chỉ cho phép 0.
  - **Không chồng lên object khác có `radius_z > 0`** (code 6), kể cả unit.
  - Building mới bắt đầu với **hp = 1**, `build_pts = 0`, state UNBUILT (`t_b_obj.cpp:143`).
- **Rust:** cho đặt chồng lên unit rồi **đẩy unit ra ngoài** (`world.rs:722, 2488`). Không kiểm tra
  đã khám phá hay chưa. Bắt buộc phẳng và cùng độ cao. HP ban đầu `max(10% maxhp, 10)`
  (`world.rs:338`).

### 5.4 [P1] Tốc độ xây
- **Gốc:** `TRIBE_Action_Build` state 7 (`tact_bld.cpp:208`):
  `work = task.work_val1 * builder.work_rate * dt`, `TRIBE_Building_Object::build(work)`,
  `hp += maxhp * work / build_pts_required`. Nhiều builder thì cộng tuyến tính.
- **Rust:** `delta = dt*work_mult / max(build_time, 4.0)` (`world.rs:1789`). Mức sàn 4 s là tự đặt.

### 5.5 [P1] Nâng đời và tech
- **Rust:** chỉ có Stone, Tool, Bronze. Chi phí 500/800 food và thời gian 35/45 s viết cứng
  (`types.rs:49-63`). Điều kiện là 2 building viết cứng (`world.rs:424`). **Không có Iron Age, không
  có tech nào khác.**
- **Gốc:** nâng đời là tech (`TRIBE_Player_Tech`, `tech.cpp`). Chi phí, điều kiện tiên quyết và thời
  gian lấy từ DAT. `TRIBE_Action_Make_Tech::update` (`tact_tek.cpp:71`) cộng
  `research(tech, dt * work_rate)`. Hoàn thành thì `do_tech` áp effect (`effects.cpp`,
  `teffects.cpp`), có thể sửa master object, attribute, enable/disable unit. Bắt đầu ở đời cao hơn
  thì dùng `rev_tech` (`tworld.cpp:843`).

### 5.6 [P2] Rally point
- **Rust:** có `SetRally` và unit vừa train tự đi tới rally (`world.rs:844`, `update_production`).
- **Gốc:** AoE1/RoR **không có rally point** (không có mã nào cho chức năng này ngoài AI). Nên bỏ,
  hoặc tắt mặc định.

---

## 6. Unit AI

### 6.1 [P0] Tự tìm mục tiêu
- **Rust:** unit quân sự Idle quét địch trong LOS **mỗi tick** và chọn con **gần nhất**
  (`world.rs` nhánh `Idle`, `find_nearest_enemy`).
- **Gốc:** `UnitAIModule::update` (`aiuaimod.cpp:409`) chỉ gọi `processIdle(1)` khi
  `idleTimer > adjustedIdleTimeout` và unit không có action hay target.
  `TribeSoldierUnitAIModule` có idle timeout **1500 ms** (`taiuaimd.cpp:1672`). `processIdle`
  (`taiuaimd.cpp:1852`) gọi `bestUnitToAttack(1,0,0)` (`aiuaimod.cpp:1177`), một hàm chọn mục tiêu
  có trọng số theo `importantObjects`, độ nguy hiểm và khả năng tấn công, không phải "gần nhất".
  **Scout của người chơi không tự tấn công** (`MASTER_OBJECT_SOLDIER_SCOUT`). Stand-ground có luật
  riêng.

### 6.2 [P0] Phản công khi bị đánh
- **Rust:** chỉ unit quân sự **đang Idle** mới phản công (`world.rs:2098`). Villager không phản ứng.
- **Gốc:** `UnitAIModule::processNotify(ATTACKED)` (`aiuaimod.cpp:2756`):
  - Ghi attacker vào `attackingUnits`, `setUnderAttack(1)`.
  - Unit người chơi đang có lệnh khác stand-ground thì **không** phản công. Nếu attacker không phải
    target hiện tại thì gọi `askForHelp(attacker)`, tức là gọi đồng đội xung quanh tới giúp.
  - Nếu đang đánh một building không phải tower thì quay sang đánh attacker, hoặc chạy nếu không
    đánh được.
  - AI máy so sánh `kill time` giữa target hiện tại và attacker để chọn.
- **Villager** (`TribeCivilianUnitAIModule::processNotify`, `taiuaimd.cpp:568`): bị **Gaia (thú)**
  đánh thì đánh lại. Bị **player** đánh thì **dừng việc và chạy trốn** (`runAwayFromAttackers`),
  trừ khi đang move, attack hoặc repair.

### 6.3 [P0] Hành vi thú hoang
| Thú | Gốc (`taiuaimd.cpp`) | Rust (`world.rs:971 update_wildlife`) |
|---|---|---|
| Gazelle (`TribeHuntedAnimalUnitAIModule`) | Idle timeout **4000 ms**. `processIdle` lấy `closestObject` (trong `importantObjects`) rồi `evasiveMoveTo` xa `maxSpeed * 3`. Bị đánh thì `runAwayFromAttackers`. | Quét LOS mỗi tick, chạy ×1.45 tốc độ, cooldown 1.6/2.2 s, có "herd panic" bán kính 3.5 (**không có trong gốc**). |
| Elephant (`TribeElephantUnitAIModule`) | Không tự gây sự (`processIdle` trả 5). Bị đánh thì `attackObject(closestAttacker)`. **Không** có leash hay tự về nhà. | **Đã sửa (2026-12-02):** bỏ aggro timer, leash 28 ô và tự về `home_pos`; voi đuổi tới khi mục tiêu chết/mất rồi đứng tại chỗ. Còn lệch: đổi mục tiêu theo **người đánh sau cùng** thay vì `closestAttacker`. |
| Lion (`TribeLionUnitAIModule`) | Quét mỗi **6000 ms**. Tấn công nếu `distance_to_object <= 2×LOS` (scenario dễ: 0.5 đến 0.75 LOS). Giết xong nghỉ **25000 ms**. Mục tiêu ra ngoài LOS (notify 0x1FC) thì dừng. | Quét mỗi 6 tick, phạm vi LOS (gazelle 3.2), leash 14 ô từ home, ×1.2 tốc độ, nghỉ 25 s hoặc 1.5 s. |

### 6.4 [P1] AI máy tính
- **Gốc:** AI đầy đủ trong `aimodule.cpp`, `aimdmod.cpp`, `taimdmd.cpp`, `taibldmd.cpp`,
  `taiinfmd.cpp`, `taitacmd.cpp`, `taistrmd.cpp`, `aipbook.cpp` (playbook), dựa trên file AI/PER và
  strategic number.
- **Rust:** `ScriptedAi` (`ai.rs`) là AI tự viết. Nếu dùng làm đối thủ huấn luyện thì phải hiểu nó
  không tương đương AI gốc.

---

## 7. Thắng và thua

### 7.1 [P0] Điều kiện bị loại
- **Rust:** player còn sống nếu còn bất kỳ entity nào không chết và không phải Farm
  (`world.rs:2702`). **Foundation chưa xây vẫn giữ player sống.** Farm thì không tính.
- **Gốc:** `TRIBE_Player::update` (`tplayer.cpp:381`), chạy mỗi giây game. Player thua
  (`set_game_status(2)`) nếu **không còn object nào ở state ACTIVE** ngoài các group 0x0B, FLAG,
  WALL, ARTIFACT, FISHING/TRANSPORT/TRADE_BOAT, DOPPLEGANGER. Foundation có state **UNBUILT** nên
  **không** giữ player sống. **Farm (group BUILDING) thì có tính.**
- Sau đó `RGE_Game_World::check_game_state` (`world.cpp:1377`) xét `check_victory()` của từng
  player, allied victory và conquest (`scenario->Get_conquest_victory`). Thêm vào đó còn có
  `TRIBE_World::check_game_state` cho các kiểu thắng khác (điểm, countdown, wonder, relic, ruins:
  `tworld.cpp`, `victory.cpp`, `tvictory.cpp`).

### 7.2 [P2] Ngưỡng 1 giây đầu
- **Rust:** bỏ qua `check_winner` khi `tick < 30`. Bản gốc không có quy tắc này.

---

## 8. Dữ liệu

### 8.1 [P0] Bonus civ viết cứng — **ĐÃ SỬA (2026-11-28)**

> Trạng thái: `aoe-assets` đọc tuần tự toàn bộ DAT (random map → effect → civ → tech, tới byte
> cuối). `aoe-core/src/tech.rs` (`PlayerTech`) giữ bản sao master object cho từng player và áp
> `tribe_effect` theo đúng `RGE_Effects::do_effect` (lệnh 0/1/2/3/4/5/102, dispatch `modify*`
> theo loại master, giữ cả các bug gốc). `World::stats_for(player)` thay `CivBonus` (đã xóa).
> Damage tính theo `calculateDamage` (attack/armor theo class). Lên đời áp effect của tech đời
> (nâng cấp building, scout +2 LOS) với giá và thời gian từ DAT (Tool 500F/120 s, Bronze
> 800F/140 s, trước đây engine để 35 s / 45 s). Bảng bonus thật của 16 civ ở
> `docs/UNIT_METADATA.md`. Test: `tests/civ_effects.rs`.
>
> Bonus hard-code cũ sai ở nhiều civ, ví dụ: Assyrian villager +0.2 tốc độ (cũ ×1.3), Greek +0.3
> tốc độ cho phalanx và chiến thuyền (cũ bộ binh ×1.2), Palmyra villager giá ×1.5 và miễn phí
> cống nạp (cũ +50 vàng), Macedonian +2 LOS chỉ cho một số class, cộng phalanx +2 giáp pierce
> và siege giá ×0.5, Sumerian siege reload 3.5 (cũ không có).
>
> Còn lại: chưa có hệ thống nghiên cứu tech thường (chỉ có tech đời), chưa có Iron age, các
> lệnh effect của "allowTrading"/"longCombat" (effect 105/100) chưa áp, `hit%` và hệ số địa hình
> / độ cao trong damage chưa có.

- **Rust:** `CivId::bonus()` (`config.rs:92`) là bảng tự viết. Nhiều giá trị nghi sai, ví dụ Greek
  "infantry +20%", Babylonian "tower +60% HP", Palmyra "75F villager". Mọi civ dùng chung chỉ số của
  civ index 1 trong DAT (`types.rs:541-545`).
- **Gốc:** mỗi player load bản sao master object theo civ của mình (`master_objects` của
  `TRIBE_Player`). Sau đó `effects->do_effect(tribe_effect)` áp **effect của civ (tech tree và
  bonus)** từ DAT (`tworld.cpp:793-800`). Bonus là các effect sửa thuộc tính master object hoặc
  player attribute.
- **Cần làm:** parse **techs + effects** trong `empires.dat` (`aoe-assets/dat.rs` hiện chưa có) và
  áp theo civ.

### 8.2 [P0] Các trường DAT còn thiếu
`aoe-assets/dat.rs` đã đọc được `armors`, `collision_size`, `resource_capacity`, `resource_decay`
nhưng `aoe-core` **không dùng**. Các trường chưa đọc hoặc chưa dùng:
- unit: `base_armor`, `defense_terrain_bonus`, `base_hit_chance`, `missile_id`,
  `fire_missile_at_frame`, `weapon_offset`, `minimum_weapon_range`, `area_effect_range/level`,
  `speed_of_attack` (đã có `reload_time`), `turn_speed`, `work_rate`, `drop_site`,
  `backup_drop_site`, `build_pts_required`, `build_inventory` (cost có flag), `attribute_rot`,
  `dead_unit_id`, `elevation_flag`, `construction_radius`, `can_be_built_on`, `object_group`
  (class), `terrain` (bảng passability)
- task: `work_val1`, `work_range`, `attribute_type/2/3`, `object_group`, `target unit`
- missile: `missile_type`, `targetting_type`, `missile_hit_info`, `ballistics_ratio`, `speed`
- sprite: `frame_num`, `facet_num`, `base_speed`, thời lượng frame (để tính `frame_passed`)
- terrain tables: passability và hệ số phòng thủ theo terrain
- tech và effect

### 8.3 [P1] Fallback viết cứng
`fallback_stats` (`types.rs:876`) có HP, tốc độ, tầm, attack, armor, chi phí, thời gian của từng
unit. Khi có DAT, chỉ một số trường được ghi đè, còn **armor, radius, initial resource của
building/farm, decay, build_time** vẫn là số viết cứng.

---

## 9. Tầm nhìn và sương mù

### 9.1 [P1] Hình dạng và tần suất cập nhật LOS
- **Gốc:** `RGE_Visible_Map` (`visible.cpp`). LOS là **số nguyên** (`(int)master.los`). Vùng nhìn
  dùng bảng offset dựng sẵn (`Edge_Offsets_N*`, `LOSTBL`) tính từ ô nguyên của unit
  (`(long)world_x`). Có đếm tham chiếu và cập nhật tăng dần khi unit đổi ô
  (`explore_terrain`/`unexplore_terrain`, `stat_obj.cpp:2114`). Object chết vẫn để lộ footprint
  (`explore_type 1`). Có shared LOS cho đồng minh (`allied_LOS`).
- **Rust:** hình tròn thực, bán kính `max(los, 2)` (`fog.rs:66`), xét tâm ô, quét lại toàn bộ mỗi
  3 tick (`world.rs:507`).

### 9.1b Kiểm tra chi tiết LOS (2026-11-28)

**Mỗi loại unit có LOS riêng: đúng.** `UnitStats.los` đọc từ DAT `master.los` (`types.rs:555`), ví dụ
villager 4, clubman 4, bowman 7, scout 8, ballista 11, gazelle 2, lion 3, elephant 4, alligator 5. Mọi
LOS trong DAT đều là số nguyên, nên `(int)los` không làm mất gì. Bảng đầy đủ ở `docs/UNIT_METADATA.md`.

Những chỗ còn sai:

| # | Gốc | Rust | Hệ quả |
|---|---|---|---|
| a | Bảng `NormalLOS[r]` (`Edge_Offsets_N0..N16`), hình kim cương bo góc, **đặt tại ô nguyên** `((long)x, (long)y)` | Hình tròn thực quanh vị trí float, xét tâm ô (`fog.rs:65`) | LOS 4 của gốc phủ **61 ô**, Rust chỉ 49–52 ô tùy vị trí. Rust nhìn ít hơn khoảng 15–20%, biên vùng nhìn “rung” khi unit đi trong ô. |
| b | Không có bán kính tối thiểu (r=0 thì chỉ ô hiện tại) | `radius.max(2.0)` | Gazelle (LOS 2) đúng, các object LOS 0–1 bị nhìn rộng hơn. |
| c | Bán kính bị chặn ở 16 (`RGE_LOS_MAX_RADIUS`) | Không chặn | Chỉ ảnh hưởng LOS > 16 (cheat/tech). |
| d | Đếm số người nhìn mỗi ô, `explore`/`unexplore` khi unit **đổi ô** (`stat_obj.cpp:1510-1528`), cập nhật tức thì | Xóa Visible rồi quét lại mọi unit mỗi 3 tick | Trễ tới 2 tick (≈66 ms). Kết quả cuối giống nhau nếu bảng hình dạng giống. |
| e | Building **đang xây** chỉ mở footprint (`explore_type 1`, `t_b_obj.cpp:365`). Xây xong thì đổi sang LOS đầy đủ. | Foundation có LOS đầy đủ ngay | Lộ thêm thông tin quanh foundation. |
| f | Unit **đang chết/xác** vẫn giữ footprint (`set_object_state`, `stat_obj.cpp:1939-1950`) đến khi bị xóa | `!is_dying()`, xác không lộ gì | Mất thông tin ô nơi unit chết. |
| g | Đồng minh **mutual ally** dùng chung visible bit (`visible.cpp` explore_terrain + `PLAYER_ATTRIBUTE_ALLIED_LOS`) | Mỗi player một grid riêng | Sai trong game đồng đội. |
| h | Bonus LOS của civ là effect trong DAT | `los_bonus = 2.0` hard-code cho Macedonian (`config.rs:152`). Tech LOS (Watch/Sentry Tower…) không có. | Sai sau khi nghiên cứu tech, và sai với civ khác nếu có effect LOS. |
| i | Unit AI dùng `master.los` cho tìm mục tiêu (`aiuaimod.cpp:1142`, `taiuaimd.cpp:152`), tìm tài nguyên dùng `los - adjustment` (`aiuaimod.cpp:1574`), tầm phản ứng `los × 2` (`taiuaimd.cpp:341`) | `find_nearest_enemy` dùng cùng một LOS cho mọi trường hợp | Cần tách theo từng mục đích khi viết lại unit AI. |

Đề xuất: sinh bảng `NormalLOS/SquareLOS` từ `visible.cpp` sang Rust (copy nguyên số), reveal theo ô
nguyên, thêm reference count và explore/unexplore khi đổi ô. Như vậy fog sẽ khớp từng ô với gốc và
còn rẻ hơn quét lại toàn bộ.

### 9.2 [P2] Doppelganger
- **Gốc:** building và resource của địch đã thấy được ghi nhớ bằng **doppelganger object**
  (`m_dg_obj.cpp`, `dpl_obj.cpp`, `create_doppleganger_when_dying`). Observation của player nhìn
  thấy *bản sao* trong sương mù, không phải trạng thái thật.
- **Rust:** `observe()` trả trạng thái *thật* của building địch ở ô đã khám phá
  (`world.rs` `observe`). Như vậy là **lộ thông tin** cho RL.

---

## 10. Bản đồ

### 10.1 [P1] Sinh bản đồ ngẫu nhiên
- **Gốc:** RMM gồm `rmm_base.cpp`, `rmm_cntr.cpp`, `rmm_dbct.cpp`/`rmm_tdbc.cpp` (đọc script map),
  `rmm_land.cpp`, `rmm_elev.cpp`, `rmm_terr.cpp`, `rmm_clif.cpp`, `rmm_shal.cpp`, `rmm_obj.cpp`.
  Tham số lấy từ file dữ liệu random map. Đơn vị khởi đầu (TC + 3 villager tại vòng 2 đến 4 ô) và
  tài nguyên (gazelle 6±3 × 10 nhóm, đá và vàng 6±2 cách 9 đến 15 ô, berry 5±2...) như
  `RGE_RMM_Controller::add_object_module` (`rmm_cntr.cpp:218`) là bản mặc định.
- **Rust:** `TileMap::generate` (`map.rs:325`) là bộ sinh tự viết, dùng value noise.

#### Kiểm tra chi tiết (2026-11-28)

Bản gốc dùng `TRIBE_RMM_Database_Controller`. Script map nằm **trong DAT**, gồm 10 map
(`DatFile::random_maps`, đọc được từ lần này). `RGE_RMM_Controller::add_object_module` chỉ là bản
mặc định, không dùng cho game thường. Ánh xạ: `maps[map_type]` theo **vị trí trong mảng**
(0 Small Islands, 1 Large Islands, 2 Coastal, 3 Inland, 4 Highland, 5 Continental,
6 Mediterranean, 7 Hill Country, 8 Narrows), không theo trường `map_id`.

| Phần | Gốc | Rust | Trạng thái |
|---|---|---|---|
| Seed | Không nhập seed thì `srand(rand())` / seed map = `rand()` (`tribegam.cpp:2853`, `map.cpp:1163`), mỗi trận khác nhau | Client luôn dùng seed 42 | **Đã sửa:** client lấy seed từ đồng hồ, in ra để replay bằng `--seed` |
| Civ random | `rand()*16/0x7FFF + 1` từ RNG của game (`tribegam.cpp:2865`) | ChaCha8 theo seed, seed cố định nên luôn ra Sumerian | **Đã sửa:** dùng đúng công thức với `MsvcRand`. Seed người dùng được trộn SplitMix trước `srand`, vì `rand()` MSVC với seed nhỏ luôn ra Egyptian |
| Vị trí người chơi | `calc_land_start` placement 2: random trong `[edge, size-edge)`, loại ô vuông giữa map `size/2 ± 0.9·r`, cách nhau ≥ `r = (size-2·edge)/√n` (×0.9 / ×0.8 khi nhiều người) | 2 người gán cứng: P1 `(18, size-21)` (góc 9 giờ), P2 góc đối diện. Từ 3 người: vòng tròn | **Đã sửa:** port `calc_land_start`, giữ bug quét lại từ land đầu và ghi đè land trước |
| Kích thước | Huge 200 | 180 | **Đã sửa** |
| Mọc đất (land) | `rmm_land`: mỗi player một land mọc từ gốc (`base_square_radius` 7, `land_avoidance_tiles` 8–10, % đất `grown_land_percent`), zone, mép map `map_edge_buffer` / fade | `rmm.rs` `land_generate` | **Đã port** (kể cả đổi chỗ đồng minh khi không random vị trí, tường/zone ngẫu nhiên của TRIBE, đảo phụ, hồ Mediterranean) |
| Terrain | `rmm_terr`: các cụm terrain theo % / clumps / spacing / base terrain (rừng 20%, sa mạc 3%...) | `rmm.rs` `terrain_generate` + `clean_terrain`, `check_borders` (bãi biển) | **Đã port**, có hệ số clumps theo diện tích và biến thể rừng/palm ngẫu nhiên của TRIBE |
| Elevation | `rmm_elev` + cliff (`rmm_clif`), shallow (`rmm_shal`) | `rmm.rs`: elevation 4 tầng cứng trong `add_elevation_module` + `clean_elevation`; cliff (`rand() > 0x1fff`); shallow nối các player qua nước | **Đã port**. Cliff hiện chỉ là terrain 16 rồi đổi lại thành cỏ như TRIBE `generate`; object cliff chưa có (sim chưa có loại object này) |
| Object | `rmm_obj`: theo bảng DAT, mỗi entry đặt `number_of_groups` nhóm × `per_group ± variance` trong vành `[inner, outer]` quanh gốc land của từng player (`land_id` 1), hoặc toàn map (`land_id -1`), hoặc cách mọi player ≥ inner (`-2`). Ví dụ: TC 1, villager 3 tại 2–4, đá 2×7 tại 10–35, vàng 9 tại 14–18 và 9 tại 20–40, quả 7±1 tại 7–16 và 6±1 tại 18–40, hươu 6±2 tại 12–40, voi 2±1 tại 10–40, 5 loại cây × 2 tại 8–22, sư tử 6 nhóm cách người chơi ≥ 18 | `rmm.rs` `objects_generate`: đúng `place_land_objects` / `place_objects` / `place_avoid_objects`, nhóm và cluster, `check_placement`, zone map theo terrain restriction, cây/trang trí theo terrain (`create_terrain_object`) | **Đã port**. Cá, chim, cá sấu, trang trí vẫn được sinh (để RNG khớp) nhưng bị bỏ khi chuyển sang `World` vì sim chưa có loại đó |
| Loại map | 9 loại (có đảo, ven biển, Địa Trung Hải, Narrows) | `rmm::generate` nhận cả 9 chỉ số; `MapType` của config mới có 4 | Generator **đã đủ**; config/client chưa mở 5 loại còn lại |

**Đã port (2026-11-28):** `crates/aoe-core/src/rmm.rs` chạy `map_generate2` trên
`DatFile::random_maps`, `tile_sets`, `terrain_restrictions` và một luồng `MsvcRand` theo đúng thứ tự
gọi gốc: `srand(seed)` trước init và trước generate, `rand()` sau mỗi module, `rand()+srand()` trong
`RGE_Static_Object::setup` của mọi object, `rand()` hướng mặt của unit động, `build(10000)` và
`check_destructables` của building. Các bug gốc được giữ và đánh dấu trong code (ví dụ
`link_stack_randomly` của elevation, `remove_area` của elevation, `land_size` lưu theo zone).
`World::new` dùng RMM khi có DAT; không có DAT thì vẫn dùng bộ sinh value noise cũ.

Còn lệch:
- Chưa đối chiếu được từng byte với game gốc vì chưa có dump map từ bản gốc. Cần một trace
  (terrain + object theo seed) để xác nhận.
- Vertex elevation của client lấy max 4 ô kề, rồi qua `smooth_elevations`, nên dáng dốc có thể
  khác `get_tile_type` ở chỗ yên ngựa.
- Mỗi ô chỉ giữ một tài nguyên tĩnh; object thứ hai trên cùng ô bị bỏ.

**Ruins và artifact (2026-11-28):** đã thêm theo `TRIBE_World::new_game` (`tworld.cpp:729`):
game random đặt 5 artifact (159) và/hoặc 5 ruins (158), mỗi loại xác suất 50%
(`rand() % 100 < 50`), bằng `add_quick_obj(id, 5, map_width / 5)` (land -1, cách nhau ≥ width/5).
Luồng `rand()` được nối tiếp sau map, nhưng chưa xác nhận được trong gốc còn lệnh `rand()` nào
chen giữa map và bước này. Chiếm:
- Nhìn thấy lần đầu (`capture_flag`, `com_obj.cpp:450`): object Gaia về tay người chơi **người**
  có id nhỏ nhất đang nhìn thấy ô đó. Cờ chỉ xoá khi kiểu chiếm này xảy ra, nên ruins mà AI đã chiếm
  từ Gaia vẫn bị người chơi người lấy khi nhìn thấy (giữ như gốc).
- `TRIBE_Action_Artifact` (`tact_art.cpp`): cứ 3 s, nếu đúng một người chơi có object active
  trong hộp `radius + 1` quanh nó thì người đó lấy.
- Thắng: cả đội giữ đủ artifact hoặc đủ ruins thì đếm ngược 2000 "năm", 2 năm mỗi giây
  (`tworld.cpp:965`).
- Ruins và artifact không bị tấn công, không tính dân số, không tính khi xét còn sống.
- Hình: object đổi sang master của chủ mới (`RGE_Static_Object::change_ownership`,
  `stat_obj.cpp:1696`). Bản Gaia (civ 0) là `Artifact R1Gaia` (SLP 249), xám, không có pixel màu
  người chơi; bản người chơi là `Artifact R1` (SLP 248), mang màu người chơi. Client vẽ theo đó.
- `Dead_Chariot` (213/261/389) không phải object của map: nó là `death_spawn_obj_id` của Chariot,
  Chariot Archer, Heavy Chariot, chỉ xuất hiện khi các unit đó chết.

### 10.2 [P2] Thiếu nội dung
Chưa có: nước và tàu, cá, vách đá (cliff), tường, priest và convert, siege, ruins/artifact, trade,
wonder, tribute, alliance động, đá và vàng theo đời, và các unit RoR.

---

## 11. Các vấn đề cũ (từ lần audit trước), trạng thái hiện tại

| Vấn đề | Trạng thái | Ghi chú so với gốc |
|---|---|---|
| Thiên vị thứ tự khi hai bên đánh nhau giống hệt | Rust đã khử (gom sát thương cuối tick) | **Bản gốc có thiên vị theo thứ tự update**, xem mục 1.2. |
| Đặt building lên unit | Rust đẩy unit ra | Gốc **từ chối đặt** (`check_placement` code 6), xem mục 5.3. |
| Bắn xa không gây phản công | Rust đã truyền attacker | Đúng hướng, nhưng điều kiện phản công vẫn sai (mục 6.2). |
| Vượt pop cap | Rust chặn ở lúc spawn | Gốc chặn ở lúc **bắt đầu** sản xuất (mục 5.1). |
| Lọt qua khe chéo | Đã chặn | Gốc dùng obstruction 1/4 ô (mục 3.2). |
| Foundation giữ player sống | **Vẫn còn** | Mục 7.1. |
| `World` không có Serialize | **Vẫn còn** (`world.rs:178`: chỉ `Clone`) | Cần cho checkpoint và replay. |

---

## 12. Thứ tự sửa đề xuất

1. **Dữ liệu (mục 8):** mở rộng `aoe-assets` để đọc đủ unit, task, missile, sprite, tech, effect và
   terrain table. Bỏ `fallback_stats` và `CivBonus`.
2. **Vòng lặp (mục 1):** đồng hồ ms, thứ tự update theo player rồi object, áp sát thương tức thì,
   RNG giống MSVC.
3. **Object/action model:** dựng lại cấu trúc `Static → Animated → Moving → Action → Combat →
   Building` cùng action stack (`Move_To`, `Attack`, `Gather`, `Hunt`, `Build`, `Repair`,
   `Make_Obj`, `Make_Tech`, `Missile`) và task list. Đây là nền cho mục 2, 4 và 5.
4. **Combat (mục 2)** và **kinh tế (mục 4)** theo đúng công thức.
5. **Di chuyển (mục 3):** obstruction map 1/4 ô, quay theo facet, dừng và chờ khi va chạm,
   `findTilePath`.
6. **Unit AI (mục 6)** và **thắng/thua (mục 7)**.
7. **Fog và doppelganger (mục 9)**, rồi tới **map (mục 10)**.

Để kiểm chứng, bản decomp có replay harness (`~/aoe1-decomp/workflow/README.md`). Nên ghi trace
(vị trí, HP, tài nguyên theo `world_time`) từ bản decomp cho vài kịch bản nhỏ (1v1 cận chiến, archer
bắn unit đang chạy, villager thu gỗ) rồi so từng bước với engine Rust.

### Đặt công trình và lệnh di chuyển nhóm (sửa 2026-11-28)

- **Trả tiền:** gốc `TRIBE_Command::do_command_build` (`tcommand.cpp:195-221`) kiểm
  `check_placement`, rồi `pay_obj_cost(id, 1.0)`, tức trả **đủ** chi phí lúc đặt móng; lúc xây
  (`t_b_obj.cpp:690-715`) không trừ thêm gì. Rust trước đây đã trả đủ nhưng bỏ qua kết quả
  `spend()`, nên thiếu tài nguyên vẫn đặt được móng. Đã sửa.
- **Chỗ đặt:** `World::check_build_placement` port `check_placement(player, x, y, _, 1,1,1,1,1,1)`
  (`m_s_obj.cpp:843`):
  - bảng terrain restriction theo terrain id DAT của từng ô (`TileMap::dat_terrain`);
  - ít nhất một ô đã khám phá (trả về 5);
  - độ dốc theo `elevation_flag` (House, Watch Tower = 0 nên được xây trên dốc);
  - mọi object (unit mọi phe, tài nguyên, công trình, farm) có `radius_z > 0` mà hộp `radius`
    giao hộp `construction_radius` thì chặn (trả về 6). Object `can_be_built_on = 1` (cây lẻ,
    trang trí) không chặn công trình `can_be_built_on = 0`.

  Bỏ việc đẩy unit ra khỏi móng (không có trong gốc). Client (ghost xanh/đỏ) và AI dùng cùng hàm.
- **Di chuyển nhóm** (`RGE_Command::do_command_move`, `Command.cpp:322`): nhóm gọn trong 8×8 thì
  giữ độ lệch so với trọng tâm, nên bấm đúng trọng tâm thì không ai đi (gốc cũng vậy).
  - Đã port đúng lỗi tính khung của gốc: `if (x < minX) … else if (x > maxX)` với `maxX = 0`, nên
    thứ tự chọn quân quyết định nhóm có bị coi là gọn hay không.
  - Đã port đúng cách kẹp đích theo mép map: `< 0` thành 1, `≥ size` thành `size − 1`.

### Xoá, huỷ móng và sửa công trình (thêm 2026-11-28)

- **Xoá** (`Command::Delete`, phím Del): theo `do_command_cancel_build` rồi `cancel_object`.
  - Móng chưa xong gọi `cancel_build` (`t_b_obj.cpp:672`): hoàn
    `(required − build_pts) / required × 0.5` chi phí (`g_build_cancel_refund_factor`), không hoàn
    nếu hp ≤ 0.
  - Công trình đã xong hoặc unit chỉ chết bằng `die_die_die`, không hoàn gì.
  - Chỉ xoá được đồ của mình.
- **Móng mới** có `build_pts = 0`, `hp = 1` (`t_b_obj.cpp:154`). Rust trước đây cho sẵn 2% tiến độ;
  đã sửa.
- **Sửa** (`TRIBE_Action_Repair` → `TRIBE_Building_Object::heal`, `tact_rep.cpp:262`,
  `t_b_obj.cpp:215`):
  - điểm sửa/giây = `work_rate × work_val1` của Repairman (156) theo class mục tiêu. Công trình
    rơi vào task class −1, tức 0.4 × 0.75 = 0.3;
  - hp hồi = điểm × `max_hp / build_pts`;
  - mỗi lần trả `chi phí × hp_hồi / (2 × max_hp)`, nên sửa từ 0 lên đầy tốn nửa giá;
  - hết tiền thì dân dừng ("cannot repair");
  - sửa được công trình của đồng minh.

### Chặt cây, săn và mang hàng dở dang (kiểm 2026-11-28)

- **Mang về khi mục tiêu hết:** gốc (`act_gath.cpp:338-381`, `tact_hnt.cpp:376-416`) chuyển sang
  state 8 (về chỗ trả) khi đầy, hoặc khi mục tiêu hết/biến mất mà đang cầm `> 0`
  (`g_gather_positive_amount_threshold = g_hunt_empty_amount = 0`). Vì vậy nhiều dân chung một
  cây sẽ có người mang 0.1 gỗ về; đây là hành vi gốc.
  - Rust trước dùng ngưỡng tự đặt (0.1, 0.01, `cap − 0.05`, cạn ở 0.01); đã đổi về 0.
  - Test `gather_crowd` (phần A) dựa vào ngưỡng 0.1 cũ; đã sửa để cây hết hẳn trước khi dân tới.
- **Đốn cây** (`TRIBE_Action_Hunt` state 12 → `RGE_Action_Attack`; `RGE_Static_Object::damage`):
  cây nhận tổng đòn đánh, không trừ giáp, đổ khi hp < 1.
  - Lumberjack (123): 3 sát thương mỗi 1.0 s; cây 25 hp nên cần 9 nhát, khoảng 9 s.
  - Rust trước trừ 6.5 hp/s (khoảng 3.8 s); đã sửa.
- **Thợ săn:** tầm và reload lấy từ Hunter (122): 4 ô, 1.5 s. Trước hard-code 2.6 ô và 1.25 s.
- **Tìm mục tiêu kế** (`closestResourceObject`, `Get_Closest_Resource`): bán kính `los + 5`,
  khoảng cách octile nguyên, `canPath` với danh sách loại trừ 100. Rust khớp.
  - Còn lệch: khi hoà khoảng cách, gốc chọn theo thứ tự danh sách VR (thêm lúc nhìn thấy, xoá
    kiểu swap-remove), Rust chọn theo thứ tự entity.

### Menu xây và sửa nhà bằng chuột phải (2026-11-28)

- **Menu xây** (`TRIBE_Screen_Game::command_build`, `handle_key`, `scr_game.cpp:1587, 1757, 3736`):
  - Bảng của dân chỉ có Build (B) và Stop (S). Bấm B mới vào `BUILD_MENU`; khi đó phím chữ chọn
    công trình, và phím lệnh unit (S, A…) tắt.
  - Phím là chuỗi language.dll của `hotkey_id` trong DAT: House E, Barracks B, Granary G,
    Storage Pit S, Archery Range A, Stable L, Market M, Farm F, Watch Tower T, Town Center N
    (Dock D, Temple P, Wall W khi có).
  - Esc huỷ đặt móng, bấm thêm lần nữa thì đóng menu. Đặt móng xong (không giữ Shift) cũng đóng menu.
- **Chuột phải** (`TRIBE_Task_List::get_target_task`, `ttsk_lst.cpp:15-92`), xét riêng từng dân:
  1. Dân đang cầm hàng mà công trình nhận loại đó thì đi trả hàng.
  2. Móng của mình thì xây.
  3. Công trình của mình hoặc đồng minh, `hp < max`, **không phải Farm**, thì sửa.

  Trước đây Rust cho sửa Farm và ưu tiên sửa hơn trả hàng.
- **Tầm sửa** (`tact_rep.cpp:229`): dân đi sát nhà (Repairman tầm 0). Nếu bị chặn, vẫn sửa được khi
  `distance_to_object − 2.0 ≤ 0.4`, tức cách mép tối đa 2.4 ô.
- **Chưa làm:** nút Repair (R) để bấm chọn rồi click nhà (gốc có); hiện chỉ sửa bằng chuột phải.

## Tech tree, research, upgrades (2026-11-28)

Ported from `tech.cpp` (`TRIBE_Player_Tech`), `do_command_research`, `TRIBE_Action_Make_Tech`:

- Tech states -1/0/1/2/3. `check_for_new_tech` runs once when the player is built, before the civ
  effect, and after every `do_tech`. It keeps the original bug where a prerequisite slot of 0
  counts as "needs tech 0".
- On completion, a building runs `do_tech(on_build_make_tech)` (Barracks 62, Granary 10, Market 26,
  Government Center 33, Siege Workshop 53, ...). Buildings that exist at game start do this too.
- Whether a building or unit is available comes only from the master's `available` field (effect
  command 2). The old age and Market checks are used only when there is no DAT.
- Research pays the full cost at the start and sets state 2. Work per step is dt × the building's
  `work_rate`. A building that is training or researching rejects both commands.
- If the building dies during research, `cancel_research` runs with no refund. A cancel command
  with a refund is not implemented yet.
- Age advance = research of the age tech (attributes 25/23/24: 101/102/103). Iron Age is now in.
- A unit upgrade is `copy_obj`: the master of the line is replaced, its id stays the same. The
  client shows the name of the current master (e.g. Soldier-Inf4 → Broad Swordsman) and its
  graphics.
- `area_attack`:
  - melee with area > 0 (War Elephant, Scythe Chariot) hits the target plus everything around it;
  - a missile from a launcher with area > 0 (Stone Thrower) only does an area attack at the
    impact point;
  - victims need `area_effect_object_level >= area_effect_level`;
  - it uses box distance and hits own units too, except for masters 46/40/339/345.
- Units hit by friendly splash do not counter-attack.
- `minimum_weapon_range`: a unit closer than this is not shot at.
- Not done yet: Dock/ships, Wonder.

## Temple, priest, walls, hit chance, research cancel, cheat (2026-11-28)

- **Temple (104):** `on_build_make_tech` 17 enables the Priest (125). The Temple is enabled by
  tech 98 (Market + Bronze Age).
- **Conversion (`tact_cnv.cpp`):**
  - Requires faith ≥ 100. Cannot convert the Town Center, walls, artifacts or ruins. Priests
    need attribute 27 and buildings need attribute 28 (Monotheism).
  - Range: the priest's `weapon_range`, or 1 against a building.
  - Every `work_val2` seconds (3 s) it rolls `rand × 1/32767`:
    - the roll is ×4 if the target's owner is Macedonian, ×2 against a priest, ×8 against a
      chariot;
    - the target converts if the roll ≤ `work_val1 × work_rate` (0.3 × work_rate; Astrology
      raises work_rate).
  - On success, `change_ownership` runs and faith goes to 0. If the target becomes an ally
    during conversion (another priest converted it), faith is also lost (original behaviour).
  - The target receives an "attacked" notification every step during conversion.
- **Faith:** +attribute 35 per second (2/s; ×1.5 with Fanaticism), capped at 100.
- **Healing (`tact_hea.cpp`):**
  - Move to within 0.4, then heal `work_val1 × work_rate × dt` (3 HP/s), times attribute 56
    when it is above 0.1 (Medicine).
  - When the target is full, `bestUnitToHeal` picks the next unit within 4 tiles: own units
    first, then allies. The score keeps the original operator-precedence bug:
    `max_hp - hp / distance`.
  - Idle human priests do nothing on their own (`processIdle` returns 5).
  - Not modelled: Martyrdom (attribute 57), the AI's priest logic, and the
    conversions-count attribute 41.
- **Walls (`do_command_build_wall` / `place_line_of_walls`):**
  - The drag places a diagonal when |dx| = |dy|, otherwise an L with the longer leg first.
  - Each tile that passes `check_placement` is paid in full; placing stops when money runs
    out. The villagers go to the first foundation.
  - When a builder finishes, it moves to the nearest own unfinished foundation in sight of
    the same group (wall or building), then of the other group (`UNIT_AI_ACTION_BUILD`
    request-task).
  - `connect()` picks the wall facet: 1 for north-south, 0 for east-west, 2 for a post. It
    only joins the same master and the same owner.
- **Hit chance:** every attack rolls `rand × 100 / 0x7FFF <= base_hit_chance`. This covers
  melee, missile hits and each victim of an area attack. Military units have 100 (they still
  consume a random number); the Hunter (122) has 80. Without a DAT there is no roll.
- **Stop on a building:** `TRIBE_Action_Make_Tech::stop` cancels the research with a full
  refund (`cancel_research(id, 1)`).
- **Cheat mode** (lobby checkbox, `GameConfig::cheats`): a "+1000 all" button in the top bar
  adds 1000 of each resource. This is a project feature, not one of the original cheats.

## Spawn position, multi-placement, lock reasons (2026-11-28)

- **Trained units:** `TRIBE_Action_Make_Obj::place_obj` (`tact_mob.cpp:161`).
  - A random point just outside one side of the building, at `building radius + unit radius + 0.01`.
  - The first 40 tries use the south or west side, the rest east or north.
  - Each point must pass the unit's `check_placement`.
  - After 60 tries the ring grows by the unit's diameter; there are 3 rings at most.
  - If no room is found the cost is refunded and no unit appears.
  - This replaces the engine's old fixed ring, which started east.
- **No gather point:** AoE1 has none, so a new unit stands where it was placed.
  - The default `rally_point` is now the building itself.
  - Before, it was 2.5 tiles south, so every unit walked there.
  - `SetRally` (right-click with a building selected) is an engine extra and still works.
- **Multi-placement:** holding Ctrl or Shift keeps build mode, for walls too
  (`reset_mode = !ctrl && !shift`, `vw_main.cpp:632, 442`). A Town Center always ends
  placement.
- **UI lock reasons:**
  - `unlock_reasons`, `build_reasons`, `train_reasons`, `research_reasons` and
    `advance_age_reasons` describe each unmet condition by walking the tech's prerequisites:
    - "build a X" for a building's own tech;
    - "reach the Y Age";
    - "research Z at the W";
    - "N more of: …" when only some of the prerequisites are needed;
    - "need 30 more wood" for missing resources.
  - Locked buildings, units and researches are shown greyed with these lines.
  - This is a UI aid only: the original hides them.

## Animals killed by soldiers (2026-11-28)

- Soldiers can attack wildlife. In the client, right-clicking a live animal with soldiers
  selected attacks it; villagers in the same selection hunt it.
- `TRIBE_Combat_Object::damage` → `produceWhenKilledBy`: a hunted animal (group 9) or a
  predator (group 10) keeps its food only when the killer is a civilian (group 4: villager or
  hunter task masters).
- A kill by any other unit sets the carcass food to 0, so the carcass rots away at once and
  gives no meat.
- `area_attack` empties every victim it kills, whoever the attacker.

## Gaia attacks fixed (2026-11-28)

- Bug fixed: the priest work added a check that dropped targets which were no longer
  hostile. `is_hostile` is false whenever one side is Gaia, so lions and elephants stopped
  attacking at once. A unit bitten by a lion also no longer fought back.
- The check now applies only between two players. A Gaia attacker is always answered.
- Several priests on one target each run their own `TRIBE_Action_Convert`: one roll each
  every 3 s. With 4 priests the chance per 3 s is 1 − 0.7⁴ ≈ 76%.
- When one priest succeeds, the target becomes an ally for the others. Every priest still in
  state 4, 6 or 7 on it loses its faith (`tact_cnv.cpp:226`). One conversion by 4 priests
  costs all 4 their 100 faith.

## Stop on buildings, farm refresh, builder search, groups (2026-11-28)

- `do_command_stop` → `TRIBE_Building_Object::stop`: the action list is deleted and every
  queued unit / age / research is refunded. Ported as `World::stop_building`.
- Farm: its only action is `RGE_Action_Make` (timer = attribute 36). Stop deletes it; the
  next update re-creates it from the default task and `first_in_stack` sets the timer to a
  full load again. Food already made stays. The farm is never depleted while its timer
  keeps being reset. This is the "group the farm with its farmer, press group then S" trick.
  The entity field `farm_timer` tracks the timer; `resource_left` = timer + made stock.
- Builder auto-continue: `UnitAIModule::search` doubles the LOS for master 118 (builder),
  capped at 15 (`GetVisibleUnits`). `next_foundation` now uses that range (was LOS).
- Groups (`key_down_action`, `RGE_Player::group_objects` / `select_group`): Ctrl+N makes
  group N (an object is in one group only), N selects, Shift+N adds to the selection,
  Alt+N selects and centres; 0 is group 10. Client only.

## Infinite farms (deliberate, 2026-11-28)

- `GameConfig::infinite_farms` (default **true**): a finished farm is refilled to attribute 36
  (250 food) every step, so it never runs out. The original empties it unless the player
  stops it (see the farm trick above). Set it to false for the original rule (RL runs that
  must match the real game).

## Interface icons (client only)

- The panels use the original `Interfac.drs` pictures: `btncmd.shp` 50721 (Stop 3, Build 2,
  Back 1, Cancel 10, Attack 12), `btnunit.shp` 50730 (unit `button_pict`), `btnbldg<culture>`
  50704+icon_set (building `button_pict`), `btntech.shp` 50729 (tech `icon`), `itemicon.shp`
  50731 (wood 0, stone 1, food 2, gold 3, pop 4, range 6, attack 7, armor 8, progress 9).
  Names, costs and missing requirements are in the tooltips.

## Missiles, fire frame, attack ground, wall facets (2026-11-28)

- **Missile (`act_misl.cpp`, `misl_obj.cpp`, `com_obj.cpp:195/237`).** A projectile is now the
  launcher's `missile_id` master:
  - It starts at the weapon offset rotated by the launcher's angle, at height
    `weapon_offset_z`.
  - Its speed, `missile_type`, `targetting_type`, `missile_hit_info`, `ballistics_ratio`,
    radius and graphic come from the DAT. For example, the catapult stone flies at 2.7 tiles/s,
    not the old fixed 14.
  - State 3 locks the direction at launch. It aims at the target's middle height
    (`radius_z/2`), leads a moving target for `targetting_type` 1 (the hunter's spear), and sets
    up the ballistic arc.
  - Each step it moves `speed·dt`. `timer` adds up the distance flown, and the missile dies at
    `max_range = sqrt(rx²+ry²) + weapon_range + 6`.
  - Each step the `make_object_collision_list` box test (±3 tiles, both boxes plus the step
    length, height window) decides the hit. `missile_hit_info` 0 hits only the target, 1 hits
    any non-Gaia enemy, and 2 hits an enemy or else blasts.
  - Landing (z ≤ 0) does `area_attack`. That only matters for a blast weapon.
  - A missile whose target walked away flies past and misses.
  - Once the launcher is gone, the missile's own master is the source (`source = this->obj`).
  - The ground is flat (z = 0); the engine has no unit elevation yet.
- **Fire frame (`RGE_Action_Attack` states 6→7).** When ready, the timer resets and the fight
  sprite starts. The blow or missile comes when the sprite reaches `fire_missile_at_frame`
  (`frame_num/2` if 0), timed from the DAT sprite (`frame_num`, `frame_duration`).
  - Examples: Bowman 0.35 s, Stone Thrower 0.2 s, Clubman 0.7 s.
  - A melee unit keeps its fight sprite looping and strikes the next time the loop passes that
    frame. A missile unit restarts it for each shot.
  - Any other action drops a blow that is still pending.
  - Towers still fire at once.
- **Attack ground (`TRIBE_Command_Attack_Ground`, `RGE_Combat_Object::attack(x,y,z,1)`).** This
  is `Command::AttackGround` and `EntityState::AttackGround`.
  - The unit walks into range (`sqrt(rx²+ry²) + range + 0.3`) and fires at the spot again and
    again.
  - `indirect_fire_flag` starts at 2. It drops by 1 on each walk into range, so it is 1 after the
    first walk. At 0, the attack ends after the next shot.
  - The UI offers the command, like `scr_game.cpp:2566`, only when every selected unit has a
    missile and a blast radius (the Stone Thrower line). Button: btncmd frame 12. Hotkey: T.
- **Client.**
  - **Missile sprites.** Missiles draw the missile master's sprite. The facet comes from
    `set_angle` + `get_facetindex` (the arrow has 72 facets, the bolt 8). They are lifted by
    `z·16 px`, and their shadow layer stays on the ground.
  - **Attack animation.** It now runs from the real attack start (`fight_t`), so the stone
    leaves at the top of the arm swing.
  - **Wall frames.** This view is the original turned 90° (screen x = x−y here, x+y there), so
    the east-west and north-south wall frames are swapped when drawn.
  - **Attack-move icon.** Attack-move is not in the original. Its icon is now the soldiers
    (frame 4); frame 12 is Attack Ground.

## Foundations, trees under catapult fire, attack ground on ballistas, HUD pan strip (2026-11-29)

- **A destroyed foundation is not placed again** (checked with a test).
  - When an enemy razes or deletes a foundation, it is removed. Its builders go idle
    (`TRIBE_Action_Build` target lost).
  - Only a new `Command::Build` places another one.
  - The scripted opponent AI does issue a new Build as soon as it has no foundation. That is
    the AI script's own choice, not the engine.
  - The client no longer draws a dying foundation as scaffolding.
- **Trees and blast weapons** (`TRIBE_Combat_Object::area_attack`). An object is hit only when
  its `area_effect_object_level` is at least the attacker's `area_effect_level`.
  - Trees are level 1.
  - Stone Thrower (35) and Catapult (36) are level 2, so they do not hurt trees.
  - Heavy Catapult (280) is level 1, so it fells trees. A tree killed by the blast loses its
    wood (`set_attribute_amount(0)`).
  - The engine already did this. A test now covers it.
- **Attack ground for the ballista.** The original offers it only to units with a missile and
  a blast radius (`scr_game.cpp:2566`, `area_effect_range != 0`). The ballista's range is 0, so
  it has no Attack Ground, as here.
- **HUD (client).**
  - The bottom 24 px of the map view pans the map down.
  - Over the bottom panel the map never pans, including at the left and right screen edges.
  - The panel is filled: a 2:1 minimap of full panel height, larger command buttons, and a
    larger selection picture and stats.

## Wall placement outline (2026-11-29)

- `TRIBE_Main_View::draw_wall_outline` draws the dragged wall line tile by tile, each with
  its own facet (`World::wall_line_outline`):
  - a 45° line is all posts (2);
  - a leg along y is facet 1, a leg along x is facet 0;
  - posts go where a leg meets the drag's start or end column / row.
- The client drew every tile of the outline with frame 0. So only one direction looked like
  a wall, and the others showed disconnected, wrongly turned segments.
- The outline now uses the same facet and the same 90° view swap as a built wall.
- Built walls were already right in every direction: tested with one builder, all 8
  directions and L-shapes.
- A 45° wall that runs horizontally on screen is a row of posts. A post is 57 px wide and the
  tiles are 64 px apart, so the original shows the same small visual gaps.
  - Units cannot pass between two diagonal wall tiles (tested).

## Building age looks and trees under foundations (2026-11-29)

- **Age looks (`building_facet`, attribute 17).** A building's standing sprite has one facet
  per age look. `TRIBE_Building_Object::facet` picks the facet.
  - The facet is set from the master's `building_facet` when the object is made and again
    when it is finished.
  - Age effects set attribute 17 (`modify_tobj`, effect command 0). That changes the master
    and every live building of that master. Effect 4 (add) changes only the master.
  - Upgrading a master (`copy_obj`) does not touch live objects' facets.
  - Before this fix the engine updated the masters but no entity carried the facet, and the
    client drew a building's facet from its facing. Tool Age Town Centers and later houses
    therefore kept the wrong look.
  - Now `Entity::bldg_facet` follows those rules. The client draws with it.
  - The placement ghost and the building's button picture use the master's
    `building_facet` (`button_pict + building_facet`).
- **Trees under a foundation (`TRIBE_World::check_destructables`).** When a building object
  is made, every object within 3 tiles whose master `can_be_built_on` and that overlaps the
  building's radius is destroyed. This covers trees, stumps, dead units and animals, and
  rubble.
  - Placement already let a building go over trees, but the tree stayed.
  - The tree is now removed with its wood. The building's tiles stay blocked.

## Attack animations, minimum range, building over trees (2026-11-29)

- **Attack animations, all 19 unit kinds.** Checked from frame sequences, each unit attacking
  an enemy house. Melee units loop the fight sprite. Missile units play it once per shot,
  then show the wait sprite. Siege fires at its fire frame.
  - **Fixed: villagers.** An attacking villager was drawn standing, because the villager
    branch picked its sprite from the gather action only. It now uses its master's fight
    sprite, driven by `fight_t` like other melee units.
- **Minimum range (`RGE_Action_Attack::ready_to_attack`).** A target closer than
  `minimum_weapon_range` notifies 0x1FE. The unit AI then stops the action and drops the
  target (`stopAction`, `removeCurrentTarget`, `stopObject`).
  - The engine used to keep the unit in attack state forever without firing. For example, a
    Ballista (minimum range 3) next to a house just stood there.
  - Now the unit goes idle, for `AttackUnit` and `AttackGround` alike.
- **Building over trees (`check_placement` with `can_be_built_on_flag = 1`).** Placement skips
  every object whose master `can_be_built_on`, however many there are.
  - Scattered trees have the flag: Tree01–24, Tree94 and the pines (75 wood).
  - Forest trees do not: Tree_Forest_*, Tree90–93 (40 wood). They block placement.
  - So a building can go over any number of lone trees, but not into a forest. The engine
    already did this.

## 2026-11-29 — height modifier, hidden targets, defeat

- **Height modifier (`TRIBE_Combat_Object::calc_attack_modifier`).** This is now applied in
  `calc_damage`.
  - A missile unit (`missile_id >= 0`) higher than its target does ×1.5.
  - A melee unit lower than its target does ×0.6666.
  - `higher_than_target` here is only the `world_z` comparison. Its cliff line test needs
    cliff objects, and the simulation has none.
  - `world_z` matches `RGE_Static_Object::new_location`: the tile height plus the slope
    switch over `tile_type`. For this, `TileMap` now keeps `tile_height` (`RGE_Tile::height`,
    from the RMM) and `tile_type` (a port of `RGE_Map::get_tile_type`), and has `object_z`.
  - The flat check in `check_placement` now reads this `tile_type` instead of the vertex
    slope.
- **Terrain multiplier.** `calculateDamage` also multiplies by
  `terrains[defense_terrain_bonus][tile terrain]`, which was 1 before. Buildings use
  table 4, docks table 6.
- **Hidden targets (`RGE_Action_Attack::ready_to_attack`).** A player's unit (not a
  building or wall) can no longer be attacked when it stands on a tile that is:
  - unexplored, or
  - explored but not visible, while its master's `fog_flag` is 0.

  Such an attack fails and the unit goes idle (state 13). Watch towers skip these targets.
- **Defeat (`TRIBE_Player::update`).** Once per second of the player's `update_time`, a
  player with no ACTIVE object loses (`PlayerState::defeated`).
  - Objects in these groups do not count: 11, flag, wall, artifact, fishing / transport /
    trade boat, doppelganger.
  - Foundations (UNBUILT) no longer keep a player in the game. A finished farm does.

## 2026-11-29 — unit AI: idle search, attacked reaction, priest, tower (items 4–7)

The new `crates/aoe-core/src/world/unit_ai.rs` ports `UnitAIModule` and the tribe
modules for the player's objects. Wildlife keeps its own AI.

- **Per-unit AI state (`UnitAi`).** Each unit keeps the unit AI's own state:
  - `order`, `action` and `target`, plus `target_pos` (`currentTargetX/Y`);
  - the idle timer;
  - the attackers list;
  - the order queue.

  A player's command sets the order from the task it starts (`work2` →
  `setTaskedByPlayer`). `Stop` is `stopObject(1)`, which keeps the current target.
  Quirk: a stopped unit that had an enemy target does not search again, or react to
  attacks, until that target object is deleted.
- **Visible-unit lists (`Visible_Unit_Manager`).** Each player has its own lists, by object
  group.
  - An object's record changes only when the sight bits of its tile change
    (`Update_Unit_Info`). A unit that moves while the player keeps seeing it stays listed at
    the tile where it was first seen. A search filters by that stale tile, as in the original.
  - Distances come from the `NormalLOS` distance table. A search reaches at most 15 tiles.
  - The AI sees by real line of sight even when the map is shown all visible (`ai_sight`).
- **Idle search.**
  - The idle timer is `adjustedIdleTimeout`: random in [1125, 1875) ms for soldiers and
    [2250, 3750) ms for others. It runs only while the unit has no action and no target.
  - `bestUnitToAttack` is ported in full: threat × 50 + base damage × 100, divided by HP
    and distance (distance cubed when several units deal damage). The closest enemy unit
    wins when two or more are around. Candidates must pass `canPath` or be in attack range.
  - A human player's scout does not auto-attack.
  - Villagers never search (`TribeCivilianUnitAIModule::processIdle` returns 5).
- **Target killed.** The unit picks a new target at once (`processIdle(0)`). If none is
  found, it walks to where the target was when the order began.
- **Attacked (`processNotify`).**
  - A human player's unit under an order (move, attack, gather…) does not react.
  - A unit hitting a building (not a tower) turns on its attacker.
  - An idle unit attacks back when it can reach the attacker, else it runs (4× speed).
  - A computer player's unit compares kill times.
  - `askForHelp`: idle soldiers within 3 tiles of a human player's unit or building join
    the fight. Buildings now have `TribeBuildingUnitAIModule`. A villager's call reaches
    nobody, because the civilian search list has no soldier groups.
  - Villagers run from players' units and resume their order afterwards. They fight back
    against animals (by hunting them), except while moving, attacking or repairing.
  - Notifies to objects that are not ACTIVE (foundations) are dropped.
- **Priest.**
  - A human player's idle priest does nothing. A computer player's priest converts what
    `bestUnitToAttack` picks, and sometimes heals.
  - A priest that is attacked converts the attacker when it has full faith (`canConvert`
    as `canAttackUnit`), and runs otherwise.
  - The next heal target comes from `bestUnitToHeal`: the visible lists, table distance ≤ 4,
    `canPath`, groups without boats.
  - Conversion resistance goes by group: all boats and priests ×2, chariots ×8.
- **Tower (`TribeTowerUnitAIModule`).**
  - A tower picks its target with `bestUnitToAttack` on its idle check
    (2.25–3.75 s) and keeps it while it stays in range and in sight. It does not re-pick
    the nearest enemy each shot.
  - Range is measured only after the target moved more than 0.5 tiles
    (`ready_to_attack`).
  - Out of range, hidden or too close, the attack fails and the tower waits for its next
    idle check. A dying target makes it re-pick at once.
- **Not ported:**
  - notifies other than ATTACKED (completion is read from the entity state);
  - stand ground (no such command);
  - group commanders;
  - a computer player's soldier micro (0x200 / 0x20F back-off) and the computer priest's
    distance keeping;
  - neutral diplomacy.
- **Cost:** about 10% fewer ticks/s in the bench, mostly from `canPath` in
  `bestUnitToAttack`.

## 2026-11-29 — line of sight and fog ghosts (item 12)

`fog.rs` now ports `RGE_Visible_Map` and the unified visible map. The new
`world/sight.rs` ports each object's `explore_terrain` / `unexplore_terrain` and the
doppelgangers.

- **Viewer counts.**
  - Each player keeps a count of the objects seeing each tile: `0xFF` unexplored, `0`
    explored, `n` viewers, capped at 249.
  - An object adds its shape when it enters a tile and removes that same shape when it
    leaves (`Entity::sight`). Sight changes right after the object's own update, and in one
    pass at the end of the step that catches spawns, conversions, completion and LOS
    upgrades.
  - Before, sight was a circle of radius `los` redrawn every 3 ticks.
- **Shape.**
  - `NormalLOS[(int) los]` around the object's tile, capped at 16 (`visible.cpp`).
  - A foundation and a dying object see only their footprint rectangle (`explore_type` 1,
    `master radius - 0.01`). A unit is seen from the tick it is created.
- **Unified map.**
  - Per tile: bit `p` while player `p` sees it, bit `16 + p` once explored.
  - A player's view goes through its mutual masks (`update_mutual_allies`). With the
    allied-LOS attribute (50, Writing) it also sees its allies' tiles. This is one-way: the
    ally needs Writing too to see the player's tiles.
  - The unit AI's visible-unit records and artifact capture read the raw bits, as in the
    original.
- **AllVisible mode is display only.** `fog` always holds real sight, explored everywhere
  as with `explore_all`. `observe()` and the client show everything; logic call sites keep
  their own AllVisible checks. The separate `ai_sight` is gone.
- **Fog display rules (`RGE_Object_List::draw`).** Another player's object on an explored
  tile that is not seen is shown according to its master's `fog_flag`:
  - 1 (animals, mines, bushes, artifacts, Wonder): always;
  - 2 (trees): while standing;
  - 4 (stumps): always;
  - 0: never.

  `observe()` and the client used to show every building and every Gaia object on
  explored tiles. As a result, an enemy building placed in the fog leaked to the player,
  and a building destroyed in the fog vanished.
- **Ghosts (`Doppleganger_Creator` / `Doppleganger_Object`).** They appear in
  `Observation::remembered` as a snapshot taken when the ghost was made.
  - Every building is checked at its centre tile. When a player that saw that tile stops
    seeing it, it gets a ghost.
  - The check ends when the building dies. A ghost made before that stays after the
    building is destroyed.
  - A felled tree (`create_doppleganger_on_death` 2) gives ghosts to the players that
    explored but do not see it, and is checked from then on.
  - A mine, bush or fish removed out of sight (flag 1) leaves a ghost
    (`remove_visible_resource`).
  - A ghost goes when its viewer, or an ally sharing sight, sees its tile change to seen.
  - The check keeps the owner from its creation, so a converted building gives ghosts for
    the old owner's view (the original bug).
- **Client.** The client draws a remembered building as it is now. Ghosts of buildings
  that no longer exist are not drawn.
- **Not ported:**
  - Gaia's own sight map (nothing reads it);
  - `nonMutualVisibleMask` / `CantSeeBits` (one-way ally sight seen by a third player);
  - `VR_List` new-tile processing.
- **Cost:** about 10% fewer ticks/s in the eco bench. `observe()` builds the player's grid
  from the unified map (≈12–26 µs, was ≈7).

## 2026-11-29 — allies at the start, flares

- **Writing** (attribute 50, set by the tech) shares both what the ally sees and what it
  has explored: the mutual visible and explored masks (`update_mutual_allies`). This
  sharing is in place since item 12; it now has a test for explored tiles.
- **`TRIBE_Player::random_start`.** For each ally of a player:
  - The town center's sight is explored and then unexplored for the ally, so its LOS
    circle starts explored.
  - The ally gets a flare at the town center. The flare sees the centre tile, so the dop
    check gives the ally a fog ghost of the town center once the flare is gone.

  As a result, allies start knowing where each other's town center is. Enemies learn
  nothing.
- **Flares (`MASTER_OBJECT_FLARE`, hp 0, los 1).** A flare sees `NormalLOS[1]` in the tick
  it is made. The next tick it is dying and sees only its footprint (±1). The tick after,
  it is removed. Flares are made:
  - at the start (above);
  - when a unit with a missile (`missile_id >= 0`) starts an attack on a player's object
    (`TRIBE_Combat_Object::attack`), through the attack command or the unit AI (towers
    included). The target's owner gets the flare where the attacker stands.
  - when a priest begins converting and at each conversion roll (`TRIBE_Action_Convert`
    state 7), for the target's owner at the priest's position.

  Engine-only attack starts (attack-move, wildlife) make no flare.

## 2026-11-29 — production queue and population (item 9)

- **One unit type per queue (`add_to_production_queue`).** Queuing a different unit than
  the last record first empties the queue. Every queued unit is refunded, and the unit in
  training loses its progress. Before, Rust queued any mix of units.
- **No queue limit.** Each `Train` command pays at once and adds one unit
  (`TRIBE_Command_Queue`, `train_count` 1). The engine's cap of 8 is gone for units.
- **`Command::Untrain` (new: right click, `train_count` -1).** It removes one unit of that
  kind from the end of the queue and refunds it. If that was the last one, the unit in
  training loses its progress.
- **Research and the unit queue.**
  - Research can start while units are queued (`do_command_research` only checks the
    building's own action). The unit queue is then cancelled and refunded (the next
    `update_production_queue`).
  - `Train` while the building researches is refused. In the original the queued unit
    would be cancelled and refunded on the next update, so the result is the same.
- **Training speed (`TRIBE_Action_Make_Obj`).**
  - `work_done += building work_rate × dt` until it reaches the unit's
    `build_pts_required`, which is read on every update.
  - The building's work rate now counts: the Dock is 1.5 in the DAT, so boats train 1.5×
    faster. Tech changes to the rate also apply.
- **Population.** It is checked only when a unit starts training (`pop < limit` and house
  space > 0). A unit that has started always finishes. The count is now redone when it
  changes (a unit begins dying, a building completes, a unit is created or converted),
  rather than only at the end of the step, as the original changes attributes at once.
- **Unchanged and already faithful:**
  - `place_obj`: random sides, 3 rings of 60 tries. If no place is found the unit is
    refunded and lost.
  - A destroyed building drops its queue with no refund (`empty_production_queue`).
  - `Stop` on a building refunds the whole queue.
- **Kept as an engine check:** `Train` must name a unit trained at that building (the
  original queue command does not check, `@bug`).

## 2026-11-29 — gathering rates (item 8)

- **`attribute_type2` modifier (act_gath.cpp state 7).**
  - `give = work_val1 × work_rate × dt`, capped by what the target holds. The gatherer gets
    `give × attributes[attribute_type2]`, up to `capacity × modifier`; the target loses
    only `give`.
  - In the DAT only the gold miner (251) has one: attribute 47, which effect A01 raises by
    0.25. With it, a gold miner gathers 1.25× as fast and carries 12.5.
  - Before, Rust ignored the modifier (`WorkRate::modifier`, read per player from the
    task).
- **Measured in the simulation** (`tests/gather_rates.rs`: one villager, the drop site 1 or
  4 tiles from the resource, timed between drop-offs):

  | | drop site 1 tile away | drop site 4 tiles away | ceiling (`0.45 × 60`) |
  |---|---|---|---|
  | berries | 26.2/min | 21.1/min | 27.0/min |
  | gold | 26.6/min | 21.6/min | 27.0/min |
  | stone | 26.6/min | 21.6/min | 27.0/min |
  | gold with attribute 47 = 1.25 | 33.3/min | | |

  The cycle is `capacity / rate + 2 × distance / 1.1` (villager speed). The 3 extra tiles
  each way add about 5.3 s per trip (theory: 5.45 s).
- **Unchanged:**
  - Drop-off at `distance_to_object ≤ 1.0`, and the 3 s retry timer.
  - A partial load is carried home when the target runs out.
  - The full float amount is banked (`add_attribute_num`).
  - Woodcutting is covered in `gather_rules.rs`.

## 2026-11-29 — tech trees of the 16 civilizations (item 10)

Checked against the decomp. No change was needed; `tests/civ_tech_trees.rs` now covers
every civ.

- **Start (`TRIBE_World::new_game`).**
  - `TRIBE_Player_Tech` runs `check_for_new_tech` first. After the map is generated, the
    civ effect (`tribe_effect`) is applied, or effect 210 with "full tech tree".
  - Rust applies the effect before spawning the start objects. The result is the same,
    because the original rescales live objects' HP by the same ratio
    (`modify_tobj` → `RGE_Static_Object::modify`).
  - The lobby options "no trading" (effect 105) and "long combat" (effect 100) do not
    exist here.
- **Effect dispatch.**
  - The TRIBE pass runs first: only command 102 does anything (`tech_abling(id, 0)`; a
    done tech stays done).
  - Then commands 0–5 run. Command 6 has no case in the original and 101 is a no-op;
    Rust matches.
- **Every civ, all techs researched until nothing opens:**
  - every tech the civ effect does not turn off ends done;
  - the turned-off techs stay off, except tech 29, the zeroed row done by the first
    `check_for_new_tech` before the effect (the original `@bug`, kept);
  - units turned off by command 2 are never turned on.
- **Techs that stay closed** all have a prerequisite the civ turns off:
  - Babylonian and Yamato: Armored Elephants;
  - Hittite: Composite Bow (no Improved Bow);
  - Persian: Centurion and Irrigation (no Phalanx, Aristocracy or Plow).

  | civ | techs done | techs off | trainable units |
  |---|---|---|---|
  | Egyptian | 106 | 21 | 15 |
  | Greek | 107 | 20 | 11 |
  | Babylonian | 107 | 19 | 15 |
  | Assyrian | 103 | 24 | 14 |
  | Minoan | 105 | 22 | 13 |
  | Hittite | 105 | 22 | 15 |
  | Phoenician | 112 | 16 | 16 |
  | Sumerian | 104 | 23 | 14 |
  | Persian | 106 | 21 | 14 |
  | Shang | 108 | 19 | 16 |
  | Yamato | 101 | 25 | 12 |
  | Choson | 101 | 26 | 13 |
  | Roman | 110 | 17 | 13 |
  | Carthage | 107 | 20 | 16 |
  | Palmyra | 104 | 23 | 17 |
  | Macedonian | 98 | 29 | 13 |

## 2026-11-29 — untrain button, attack-move flares

- **Client.** A right click on a unit button removes one queued unit
  (`command_train(id, right_btn ? -1 : 1)` → `Command::Untrain`). The button shows how many
  are queued.
- **Train and research reasons.** The "queue is full" reason (cap 8) is gone. A building
  counts as busy only while it researches.
- **Attack-move (engine command).** Each time a unit goes for a new enemy, that is a new
  attack (`TRIBE_Combat_Object::attack`): a missile unit gives the target's owner a flare.
  Wildlife never makes one, since no animal has a missile.

## Game score (2026-12-02)

- `aoe_core::score` registers the standard-game point entries of `TRIBE_World::new_game`
  (`tworld.cpp:876-900`) and re-evaluates them once a second with the five rules of
  `RGE_Victory_Conditions` (`victory.cpp:1206-1339`), including the original quirks: `First`
  loops over Gaia too, `Highest` keeps its points on a tie, `HighOnce` compares the peak with
  the best current value any other player has had.
- The engine keeps no player attribute array for most inputs, so they are derived:
  - kills (20) = units killed + buildings destroyed; razings (43) = buildings destroyed;
    kills − losses (44) = kills − units lost, at least 0;
  - civilian (37) / military (40) population = live villagers / live military units (priests
    excluded); the original's DAT storage counts, and its conversion bug (`change_ownership`
    leaves the +1 on the old owner), are not reproduced;
  - technology count (21) = the DAT's attribute 21 when it is set, else techs done with a
    research time; age (6) = 1 (Stone) … 4 (Iron); temples (52) = completed temples;
  - gold earned (49) = gold delivered to drop sites; tribute sent (53) = all four resources.
  - Wonders (42) are always 0: the engine has no wonder.
