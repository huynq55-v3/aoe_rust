# Logic game AoE1 (Rise of Rome) và vị trí trong mã nguồn `~/aoe1-decomp`

Tài liệu này mô tả logic mô phỏng của AoE1/RoR theo bản decomp (beta 17/07/1998), và với mỗi phần
logic thì chỉ ra **file và hàm** chứa nó. Mục đích là dùng làm bản đồ khi port sang engine Rust
cho RL. Phần đối chiếu với engine Rust nằm ở [`LOGIC_DISCREPANCIES.md`](LOGIC_DISCREPANCIES.md).

Mọi đường dẫn dưới đây đều tính từ `~/aoe1-decomp/`. Header tương ứng nằm ở `include/<tên>.h`.

## 0. Quy ước

- **RGE_*** là lớp của Genie Engine, dùng chung cho mọi game trên engine này. **TRIBE_*** và
  **Tribe*** là lớp riêng của AoE, ghi đè hoặc mở rộng lớp RGE.
- **Master object** (`RGE_Master_*`) là "prototype" của một loại unit, đọc từ `empires.dat`. Mỗi
  player giữ bản sao riêng trong `player->master_objects[id]`, vì tech và civ sửa trên bản sao đó.
  **Object** (`RGE_*_Object`) là instance cụ thể trên bản đồ.
- **Attribute của player** là mảng `float attributes[]` (`include/player.h:5-62`). Tài nguyên có chỉ
  số 0 = Food, 1 = Wood, 2 = Stone, 3 = Gold. Ngoài ra có 4 = Population headroom, 6 = Current age,
  11 = Population, 32 = Population limit, 33 = Food maintenance, v.v.
- **Object group** (class) định nghĩa ở `include/m_s_obj.h:22-55`: 0 = Archer, 3 = Building,
  4 = Civilian, 6 = Infantry, 9 = Hunted animal, 10 = Predator, 12 = Cavalry, 15 = Tree, ...
- **Object state** gồm `UNBUILT`, `ACTIVE`, `DYING`, `DEATH_ANIMATION`, `DEAD`, `UNDEAD`,
  `PENDING_REMOVAL`, `READY_TO_REMOVE` (`include/stat_obj.h`).
- **Hằng số** nằm ở `src/game_globals.cpp`, khai báo ở `include/game_globals.h`, với tên dạng
  `g_<module>_<ý nghĩa>`.

---

## 1. Vòng lặp mô phỏng

| Logic | File | Hàm |
|---|---|---|
| Một bước mô phỏng của thế giới | `src/world.cpp` | `RGE_Game_World::update()` (dòng 1206) |
| Đồng bộ mạng, chọn `cycle` | `src/com_hand.cpp`, `com_sync.cpp`, `com_spd.cpp` | `TCommunications_Handler::DoCycle` |
| Thực thi lệnh trong hàng đợi | `src/Command.cpp`, `src/tcommand.cpp` | `RGE_Command::do_commands`, `do_command_*` |
| Update một player | `src/player.cpp`, `src/tplayer.cpp` | `RGE_Player::update` (870), `TRIBE_Player::update` (352), `TRIBE_Gaia::update` (3968) |
| Duyệt object của player | `src/obj_list.cpp` | `RGE_Object_List::update` (226) |
| Kiểm tra kết thúc game | `src/world.cpp`, `src/tworld.cpp` | `RGE_Game_World::check_game_state` (1377), `TRIBE_World::check_game_state` |
| Tốc độ game | `src/world.cpp` | `set_game_speed` (875) |

**Trình tự trong `RGE_Game_World::update()`:**
1. `cycle = com_hand->DoCycle(world_time)`. Bằng 0 thì bỏ qua frame.
2. `debug_srand(random_seed)` để khôi phục RNG tất định.
3. `elapsed = min(now - old_time, 100 ms)`. Ở multiplayer thì `elapsed = cycle`.
4. `world_time += (unsigned long)(elapsed * game_speed)`.
   `world_time_delta_seconds = delta * 0.001`.
5. Nếu delta khác 0: `commands->do_commands()` → `scenario->update()` → với i = 0..N:
   `players[i]->update()` → doppelganger update và check → `player_turn = (player_turn+1) % N` →
   `check_game_state()`.
6. Lưu `random_seed = rand()` cho frame sau.

**`TRIBE_Player::update()`** (`tplayer.cpp:352`):
- Mỗi giây game: ghi history, cập nhật % khám phá, trade goods, và **kiểm tra bị loại** (còn object
  ACTIVE "hợp lệ" hay không, xem mục 10).
- `RGE_Player::update()` → `objects->update()` (mọi object của player), `victory_conditions->update()`.
- Trừ food maintenance (`attributes[33] * pop * dt / 60`).
- Update AI máy (`playerAI->update`) theo ngân sách thời gian (`selectNextComputerPlayer`).

---

## 2. Mô hình object

### 2.1 Cây kế thừa

```
RGE_Static_Object           stat_obj.cpp    (vị trí, hp, state, resource held, LOS, chết, khoảng cách)
└─ RGE_Animated_Object      ani_obj.cpp     (sprite, animation, death animation)
   ├─ RGE_Doppleganger_Object dpl_obj.cpp   (bản sao ghi nhớ trong sương mù)
   └─ RGE_Moving_Object     move_obj.cpp    (vận tốc, quay, path, doMove)
      └─ RGE_Action_Object  act_obj.cpp     (action list, task, default task)
         └─ RGE_Combat_Object com_obj.cpp   (attack, damage, armor, attack timer, unit AI)
            ├─ RGE_Missile_Object misl_obj.cpp
            └─ TRIBE_Combat_Object t_c_obj.cpp (min damage, elevation bonus, carcass, pop counter)
               └─ TRIBE_Building_Object t_b_obj.cpp (xây, production queue, repair cost)
TRIBE_Tree_Object           t_tre_ob.cpp    (cây là Static_Object)
```

Master object (prototype) có cây tương ứng: `m_s_obj.cpp` (Static), `m_an_obj.cpp`, `m_mo_obj.cpp`,
`m_ac_obj.cpp`, `m_co_obj.cpp`, `m_mi_obj.cpp`, `m_dg_obj.cpp`, `tm_co_ob.cpp`, `tm_b_obj.cpp`,
`tm_tre_o.cpp`. Mỗi file có `setup(infile)` đọc đúng các trường của loại đó từ DAT.

### 2.2 Chuỗi update của một object (mỗi frame)

`TRIBE_Combat_Object::update` (priest hồi faith) →
`RGE_Combat_Object::update` (`com_obj.cpp:425`): giảm `attack_timer`, rồi →
`RGE_Action_Object::update` (`act_obj.cpp:372`) →
`RGE_Animated_Object::update` (`ani_obj.cpp:44`) →
`RGE_Static_Object::update` (`stat_obj.cpp:1166`): ở ACTIVE/UNBUILT nếu `hp < 1` thì sang **DYING**.
Ở DYING/DEAD, nếu còn tài nguyên thì **thối** theo `attribute_rot`, hết thì PENDING_REMOVAL và
`spawn_death_obj()`.
Quay lại Animated: DYING chuyển sang DEATH_ANIMATION hoặc DEAD, và
`sprite_list->update(dt)` (**frame animation tiến theo thời gian**).
Quay lại Action_Object: chưa có action thì `set_task(default_task)`, có thì `actions->update()`.
Quay lại Combat: cập nhật Visible Unit Manager, bắt artifact, và **unit AI chỉ chạy khi
`is_player_turn(owner)`**.

### 2.3 Trạng thái chết và dọn dẹp

| Logic | File | Hàm |
|---|---|---|
| Chuyển state, trả và lấy lại attribute (pop, headroom) | `src/stat_obj.cpp` | `set_object_state` (1926), `give/take_attribute_to/from_owner` (445/458) |
| Kill ngay | `src/stat_obj.cpp`, `src/t_c_obj.cpp` | `die_die_die` (1856) |
| Spawn object khi chết (gốc cây, xác) | `src/stat_obj.cpp`, `move_obj.cpp` | `spawn_death_obj` (1329) |
| Doppelganger khi chết | `src/stat_obj.cpp` | `create_doppleganger_when_dying` (1902), `remove_visible_resource` (1866) |
| Đếm pop civilian và military | `src/t_c_obj.cpp` | `setup` (68), destructor (39) |

---

## 3. Action và task

### 3.1 Khung action

| Logic | File | Hàm hoặc lớp |
|---|---|---|
| Lớp action cơ sở (state, target, timer, sub-actions) | `src/action.cpp` | `RGE_Action` |
| Stack action của object | `src/act_list.cpp`, `src/tact_lst.cpp` | `RGE_Action_List::update/add_action/remove_action`, `TRIBE_Action_List` |
| Task trong DAT (action_type, work_val, work_range, sprite) | `src/task.cpp` | `RGE_Task` |
| Chọn task theo mục tiêu (click phải) | `src/task_lst.cpp`, `src/ttsk_lst.cpp` | `RGE_Task_List::get_task`, `TRIBE_Task_List` |
| Đổi master khi đổi task (villager → lumberjack...) | `src/act_obj.cpp` | `RGE_Action_Object::transform`, `set_task` (≈170, 479) |
| Nhận lệnh "làm việc" hoặc "đi tới" | `src/act_obj.cpp`, `com_obj.cpp` | `do_command`, `work`, `move_to`, `RGE_Combat_Object::moveTo/attack/gather/hunt` |

Giá trị trả về của `update()`: `RGE_ACTION_UPDATE_CONTINUE`, `REMOVE`, `COMPLETED`, `FAILED`,
`TARGET_LOST`, `TARGET_INVALID` (`include/action.h`).

### 3.2 Các action cụ thể

| Action | File | Nội dung chính |
|---|---|---|
| Di chuyển | `src/act_move.cpp` | `RGE_Action_Move_To`: tới object hoặc điểm với `range`, gọi `findPath`/`doMove` của Moving_Object |
| Tấn công | `src/act_atak.cpp` | `RGE_Action_Attack`: state 4 = move, 6 = `ready_to_attack`, 7 = fight sprite, `do_attack` tại `fire_missile_at_frame`. Xem mục 4. |
| Bay của missile | `src/act_misl.cpp` | `RGE_Action_Missile`: tính hướng và đón đầu, đạn đạo, va chạm, `missile_hit_info` |
| Thu hoạch | `src/act_gath.cpp` | `RGE_Action_Gather`: state 4 = đi tới nguồn, 6 = quay, 7 = làm, 8 = mang về drop site. Xem mục 5. |
| Săn | `src/tact_hnt.cpp` | `TRIBE_Action_Hunt`: dùng `RGE_Action_Attack` để giết, rồi gather xác |
| Xây | `src/tact_bld.cpp` | `TRIBE_Action_Build`: `work = work_val1*work_rate*dt` → `Building::build()` |
| Sửa | `src/tact_rep.cpp` | `TRIBE_Action_Repair` → `Building::heal()` (tốn tiền) |
| Train unit | `src/tact_mob.cpp` | `TRIBE_Action_Make_Obj`: `work_done += work_rate*dt` tới `build_pts_required`, `place_obj` |
| Nghiên cứu | `src/tact_tek.cpp` | `TRIBE_Action_Make_Tech` → `TRIBE_Player_Tech::research` |
| Convert, heal | `src/tact_cnv.cpp`, `src/tact_hea.cpp` | Priest |
| Trade | `src/tact_trd.cpp` | Thuyền buôn |
| Wonder, artifact, ruins | `src/tact_wnd.cpp`, `tact_art.cpp`, `tact_dar.cpp` | Điều kiện thắng đặc biệt |
| Explore, enter, transport, bird | `src/act_expl.cpp`, `act_entr.cpp`, `act_tran.cpp`, `act_bird.cpp` | Do thám, vào nhà hoặc tàu, chở, chim |
| Make (generic) | `src/act_make.cpp` | `RGE_Action_Make` |

---

## 4. Combat

| Logic | File | Hàm |
|---|---|---|
| Kiểm tra sẵn sàng đánh (quay, tầm, visible, min range, timer) | `src/act_atak.cpp` | `RGE_Action_Attack::ready_to_attack` |
| Tung đòn tại frame | `src/act_atak.cpp` | `RGE_Action_Attack::update` (state 7), `do_attack` |
| Bắn missile hoặc đánh trực tiếp | `src/com_obj.cpp` | `RGE_Combat_Object::attack(target)` (195), `attack(x,y,z)` (237) |
| Pháo sáng khi bị bắn | `src/t_c_obj.cpp` | `TRIBE_Combat_Object::attack` (`MASTER_OBJECT_FLARE`) |
| Tỉ lệ trúng và gọi damage | `src/com_obj.cpp`, `src/t_c_obj.cpp` | `RGE_Combat_Object::do_attack` (268), `TRIBE_Combat_Object::do_attack` (300) |
| Sát thương lan | `src/com_obj.cpp` | `area_attack` (117) |
| **Công thức sát thương** | `src/com_obj.cpp` | `calculateDamage` (305) |
| Trừ HP và notify bị tấn công | `src/com_obj.cpp` | `RGE_Combat_Object::damage` (292) |
| Min damage 1, thịt thú về 0, tăng kill | `src/t_c_obj.cpp` | `TRIBE_Combat_Object::damage` (212), `produceWhenKilledBy` (676) |
| Min damage cho building (0.1 với archer/tower) | `src/t_b_obj.cpp` | `TRIBE_Building_Object::damage` (769) |
| Bonus độ cao (×1.5 bắn từ cao, ×0.6666 đánh lên dốc) | `src/t_c_obj.cpp` | `calc_attack_modifier` (288) |
| Attack timer | `src/com_obj.cpp` | `can_attack` (359), `reset_attack_timer` (366), giảm trong `update` (425) |
| Hiển thị armor, attack, range | `src/com_obj.cpp`, `t_c_obj.cpp` | `get_armor`, `get_weapon`, `get_pierce_armor` |
| Tầm, rate of fire, damage capability (cho AI) | `src/com_obj.cpp` | `weaponRange` (907), `rateOfFire` (854), `inAttackRange` (890), `damageCapability` |
| Missile object | `src/misl_obj.cpp`, `src/m_mi_obj.cpp` | `init_missile`, `missile_move`, `make_object_collision_list` |

**Công thức** (`calculateDamage` + `TRIBE_Combat_Object::damage`):
```
mult = (defense_terrain_bonus >= 0) ? terrains[defense_terrain_bonus][tile.terrain_type] : 1
total = Σ_weapon max(0, (w.value − armor_for(w.type)) * mult * attack_modifier)
        với armor_for(t) = giá trị armor có type == t, nếu không có thì = base_armor
attack_modifier = calc_attack_modifier(target)    ; 1.5 / 0.6666 / 1.0
hit nếu rand()*100/0x7FFF <= base_hit_chance
hp_mới = hp − total ; nếu (hp_cũ − hp_mới) < 1 thì hp_mới = hp_cũ − 1   (building bị archer/tower bắn: 0.1)
```
**Tầm:** `distance_to_object` (khoảng cách hộp, `stat_obj.cpp:2299`)
`<= sqrt(rx²+ry²) + range + 0.3`. Nếu `weapon_range == 0` thì range = 0.4 (`act_atak.cpp`, ctor).
**Tầm bay tối đa của missile:** `sqrt(rx²+ry²) + weapon_range + 6`.

---

## 5. Kinh tế

| Logic | File | Hàm |
|---|---|---|
| Thu hoạch, sức chở, modifier theo tech | `src/act_gath.cpp` | `RGE_Action_Gather::update` state 7 (332) |
| Tìm drop site gần nhất (theo `drop_site`, `backup_drop_site`) | `src/act_gath.cpp`, `src/obj_list.cpp` | `set_state(8)` (170), `RGE_Object_List::find_by_master_ids` |
| Cộng tài nguyên khi trả hàng | `src/act_gath.cpp` | state 8 → `owner->add_attribute_num` (422) |
| Nguồn hết thì tiếp tục hay dừng (farm) | `src/t_c_obj.cpp` | `keepGatheringWhenObjectIsOut` (665) |
| Cùng zone với drop site | `src/t_c_obj.cpp` | `useSameZoneDropsite` (685) |
| Lượng tài nguyên giữ, giới hạn | `src/stat_obj.cpp` | `set_attribute`, `set_attribute_amount` (2205, 2210) |
| Thối xác, hết thì xoá | `src/stat_obj.cpp` | `RGE_Static_Object::update` (1166) |
| Cây | `src/t_tre_ob.cpp`, `tm_tre_o.cpp` | `TRIBE_Tree_Object`. Lumberjack đánh cây bằng attack, cây chết sinh gốc cây chứa gỗ. |
| Farm | `src/tact_bld.cpp`, `t_b_obj.cpp` | Xây xong thì builder chuyển sang farm (bug timer −1 có ghi chú) |
| Trả tiền, kiểm tra tiền, hoàn tiền (gold replacement, pop) | `src/tplayer.cpp` | `check_obj_cost` (1031), `pay_obj_cost` (1078), `reimburse_obj_cost` |
| Tribute, chợ | `src/tcommand.cpp`, `src/tplayer.cpp` | `do_command_give_attribute` (453), `do_command_trade_attribute` (489) |
| Ghi nhận thống kê gather | `src/player.cpp` | `trackUnitGather` |
| Tài nguyên khởi đầu (Low/Med/High/DM) | `src/tworld.cpp` | `TRIBE_World::new_game` (≈806-840) |
| Food maintenance | `src/tplayer.cpp` | `TRIBE_Player::update` (399) |

**Công thức thu hoạch** (`act_gath.cpp:350-374`):
```
give      = task.work_val1 * master.work_rate * dt      (≤ target.attribute_amount_held)
modifier  = (task.attribute_type2 == -1) ? 1 : player.attributes[task.attribute_type2]
max_hold  = master.attribute_max_amount * modifier
villager += give * modifier   (cắt ở max_hold) ; nguồn −= give
đầy hoặc nguồn hết thì sang state 8 (trả hàng)
```

---

## 6. Sản xuất, xây dựng, dân số, tech

| Logic | File | Hàm |
|---|---|---|
| Lệnh train, queue | `src/tcommand.cpp` | `do_command_make` (104), `do_command_queue` (530) |
| Thêm, xoá, tiến production queue (một loại unit mỗi queue) | `src/t_b_obj.cpp` | `add_to_production_queue` (800), `remove_from_production_queue`, `advance_production_queue` (921), `update_production_queue` (960) |
| Chặn vì pop limit hoặc headroom | `src/t_b_obj.cpp` | `update_production_queue` (980-1010) |
| Train và đặt unit mới | `src/tact_mob.cpp` | `TRIBE_Action_Make_Obj::update`, `place_obj` |
| Lệnh xây, kiểm tra vị trí, trả tiền | `src/tcommand.cpp` | `do_command_build` (175), `do_command_build_wall` (239), `do_command_cancel_build` (435) |
| **Quy tắc đặt building** | `src/m_s_obj.cpp` | `RGE_Master_Static_Object::check_placement` (843), `alignment` |
| Khởi tạo building (hp = 1, UNBUILT) | `src/t_b_obj.cpp` | `TRIBE_Building_Object::setup` (143) |
| Tiến độ xây | `src/t_b_obj.cpp` | `build` (700), `get_construction_progress` (745) |
| Xây xong: cấp attribute (headroom) | `src/t_b_obj.cpp` | `set_object_state(ACTIVE)` (231), `give_building_attribute_to_owner` (190) |
| Sửa và chi phí sửa | `src/t_b_obj.cpp`, `tact_rep.cpp` | `heal` (215), `TRIBE_Action_Repair` |
| Pop limit (single-player = 50) | `src/tribegam.cpp` | `TRIBE_Game::popLimit` (3736) |
| Gán pop limit và các attribute đầu game | `src/tworld.cpp` | `TRIBE_World::new_game` (≈850-900) |
| Cây tech, trạng thái tech, chi phí, nghiên cứu, rev | `src/tech.cpp` | `TRIBE_Player_Tech::start_research` (423), `research` (284), `do_tech` (267), `check_for_new_tech` (476), `rev_tech` (585) |
| Áp effect (sửa master, attribute, enable/disable) | `src/effects.cpp`, `src/teffects.cpp` | `RGE_Effects::do_effect`, `TRIBE_Effects` |
| Effect của civ (tech tree và bonus) lúc bắt đầu | `src/tworld.cpp` | `effects->do_effect(tribe_effect)` (≈793-800) |
| Lệnh nghiên cứu | `src/tcommand.cpp` | `do_command_research` (140) |
| Bắt đầu ở đời cao hơn | `src/tworld.cpp` | `rev_tech(TOOL/BRONZE/IRON_AGE_TECH)` (≈843) |

**Production queue** (`update_production_queue`): queue chưa có action thì xét
`POP >= POP_LIMIT` (chờ) và `HEADROOM > 0` (tạo `Make_Obj` đã trả trước). Action xong thì
`advance_production_queue`. Tiền trả lúc enqueue với `ignore_pop = 1`.

**Đặt unit vừa train** (`place_obj`): bán kính = r_building + r_unit − 0.01. Thử ngẫu nhiên 4 cạnh,
mỗi vòng 60 lần (40 lần đầu chỉ ở cạnh 0/1), 3 vòng nới rộng. Thất bại thì hoàn tiền.

---

## 7. Di chuyển và tìm đường

| Logic | File | Hàm |
|---|---|---|
| Tìm path ban đầu, giới hạn số lần tìm mỗi player | `src/move_obj.cpp` | `RGE_Moving_Object::findPath` (557) |
| Đi theo path, đến tầm action, tìm lại từng đoạn | `src/move_obj.cpp` | `doMove` (651) |
| Bước di chuyển: tốc độ, quay theo facet, va chạm thì chờ | `src/move_obj.cpp` | `doTrivialMove` (1069), `boundAngle` (2092), `turn_towards` (368) |
| Tốc độ tối đa (`speed * sprite.base_speed`) | `src/move_obj.cpp` | `maximumSpeed` (1927) |
| Kiểm tra có đi tới được không | `src/move_obj.cpp` | `canPath*` (1415-1697), `canLinePath` (1747) |
| A* theo ô | `src/pathsys.cpp` | `PathingSystem::findTilePath` (210) |
| Kiểm tra ô đi được (terrain table + obstruction 1/4 ô) | `src/pathsys.cpp` | `PathingSystem::passable` (1029) |
| Obstruction map | `src/pathsys.cpp`, `stat_obj.cpp` | `increment/decrementObstruction`, `addToObstructionMap` (2708), `removeFromObstructionMap` (2745) |
| Cấu trúc path và waypoint | `src/Path.cpp` | `Path` |
| Vùng liên thông (zone) | `src/zone_map.cpp` | `RGE_Zone_Map` |
| Pathing group (unit cùng nhóm không chặn nhau) | `src/stat_obj.cpp` | `addToPathingGroup` (3250) |
| Lệnh di chuyển nhóm (giữ offset nếu khung ≤ 8 ô) | `src/Command.cpp` | `do_command_move` (322) |
| Waypoint và formation | `src/Command.cpp` | `do_command_add_waypoint` (685), `do_command_formation` (492) |
| Né (AI) | `src/aiuaimod.cpp` | `evasiveMoveTo`, `intelligentEvasiveMoveTo`, `runAwayFromAttackers` |

**Va chạm:** unit có `radius_z > 0` chiếm obstruction. Khi bước kế tiếp không `passable`, unit đặt
`speed = 0` và chờ `collisionAvoidanceDistance` ngẫu nhiên (`rand()%6`). Lần sau vẫn kẹt thì
teleport về tâm ô và thử lại. Không có đẩy hay trượt.

---

## 8. Unit AI (hành vi tự động của từng unit)

| Logic | File | Hàm |
|---|---|---|
| Vòng update của unit AI (notify, order, idle timer) | `src/aiuaimod.cpp` | `UnitAIModule::update` (409) |
| Xử lý sự kiện (bị đánh, action xong hoặc lỗi...) | `src/aiuaimod.cpp` | `processNotify` (2756) |
| Chọn mục tiêu tốt nhất | `src/aiuaimod.cpp` | `bestUnitToAttack` (1177), `mostDangerousEnemy`, `weakestEnemy`, `closestAttacker`, `closestObject` |
| Quét xung quanh (AI máy) | `src/aiuaimod.cpp` | `lookAround` (2451), `search` (1115) |
| Gọi đồng đội giúp | `src/aiuaimod.cpp` | `askForHelp` |
| Order (attack, move, gather, hunt, build...) | `src/aiuaimod.cpp` | `order`, `processOrder`, `attackObject`, `moveTo`, `huntObject`... |
| Gán module AI theo object group | `src/t_c_obj.cpp` | `TRIBE_Combat_Object::initUnitAI` (≈692) |
| Lính: tự tìm địch (1500 ms), archer AI lùi sau mỗi phát | `src/taiuaimd.cpp` | `TribeSoldierUnitAIModule::processIdle` (1852), `processNotify` (1688) |
| Villager: bị thú đánh thì đánh lại, bị người đánh thì chạy | `src/taiuaimd.cpp` | `TribeCivilianUnitAIModule::processNotify` (568), `processMisc` (875) |
| Gazelle: chạy khi có unit gần (4000 ms) | `src/taiuaimd.cpp` | `TribeHuntedAnimalUnitAIModule` (10-95) |
| Elephant: chỉ đánh trả | `src/taiuaimd.cpp` | `TribeElephantUnitAIModule` (180-230) |
| Lion: quét 6000 ms, tầm 2×LOS, nghỉ 25 s sau khi giết | `src/taiuaimd.cpp` | `TribeLionUnitAIModule` (263-357) |
| Predator khác | `src/taiuaimd.cpp` | `TribePreditorUnitAIModule` (146) |
| Ranged | `src/taiuaimd.cpp` | `TribeRangedUnitAIModule`, `...2` (358, 400) |
| Priest, tàu, artifact, building, tower | `src/taiuaimd.cpp` | `TribePriest...`, `TribeTradeShip...`, `TribeTransportShip...`, `TribeFishingShip...`, `TribeArtifact...`, `TribeBuilding...`, `TribeTower...` |
| Luật combat của AI | `src/taicrule.cpp` | `CombatRuleSystem` |

**Lịch chạy:** `idleTimer += accum_delta`. Khi vượt `adjustedIdleTimeout` và unit không có action
hay target thì `processIdle(1)`. Unit AI chỉ chạy **khi tới lượt player** (`is_player_turn`).

---

## 9. Tầm nhìn và sương mù

| Logic | File | Hàm |
|---|---|---|
| Bản đồ visible và explored từng player, bảng hình LOS | `src/visible.cpp` | `RGE_Visible_Map` (`explore_terrain`, `explore_terrain_sq`, `get_visible`, `percentExplored`), `Edge_Offsets_N*`, `LOSTBL` |
| Bản đồ hợp nhất (bit theo player) | `src/visible.cpp` | `RGE_Unified_Visible_Map`, `unified_map_offsets` |
| Mở và đóng LOS của object | `src/stat_obj.cpp` | `explore_terrain` (2114), `unexplore_terrain` (2138), `get_los_table` (2105) |
| Đơn vị và tài nguyên mà player thấy (cho AI) | `src/vis_unit.cpp` | `Visible_Unit_Manager`, `Visible_Resource_Manager` |
| Doppelganger (ghi nhớ building và resource trong sương) | `src/dpl_obj.cpp`, `m_dg_obj.cpp`, `stat_obj.cpp` | `RGE_Doppleganger_Object`, `create_doppleganger_when_dying` |
| Shared LOS đồng minh | `src/world.cpp`, `tplayer.cpp` | `update_mutual_allies`, `PLAYER_ATTRIBUTE_ALLIED_LOS` |
| Bản đồ ảnh hưởng (AI) | `src/infmap.cpp` | `InfluenceMap` |

---

## 10. Thắng và thua

| Logic | File | Hàm |
|---|---|---|
| Bị loại: không còn object ACTIVE hợp lệ (kiểm tra mỗi giây) | `src/tplayer.cpp` | `TRIBE_Player::update` (≈381-394) |
| Điều kiện thắng theo player (conquest, attribute, object...) | `src/victory.cpp` | `RGE_Victory_Conditions::update` (320), `check_for_victory` (250), `update_for_object` (339), `add_points_*` |
| Điều kiện riêng của AoE | `src/tvictory.cpp` | `TRIBE_Victory_Conditions` |
| Xét toàn cục, allied victory | `src/world.cpp` | `check_game_state` (1377), `RGE_Player::check_victory` (`player.cpp:1090`) |
| Điểm, countdown (wonder, relic), score | `src/tworld.cpp` | `TRIBE_World::check_game_state`, đăng ký điểm trong `new_game` |
| Đầu hàng | `src/Command.cpp` | `do_command_resign` (660) |
| Scenario trigger | `src/scenario.cpp`, `src/tscenaro.cpp` | `RGE_Scenario::update`, `T_Scenario` |

Các group **không** giữ player sống: 0x0B, FLAG (0x1E), WALL (0x1B), ARTIFACT (1),
FISHING_BOAT (0x15), TRANSPORT_BOAT (0x14), TRADE_BOAT (2), DOPPLEGANGER (0x25). Object phải ở state
**ACTIVE**, nên foundation (UNBUILT) không tính.

---

## 11. Bản đồ và terrain

| Logic | File | Hàm hoặc lớp |
|---|---|---|
| Lưu tile (terrain, elevation, tile_type, border, list object) | `src/map.cpp`, `src/tmap.cpp` | `RGE_Map`, `TRIBE_Map` |
| Bảng terrain (passability và hệ số theo terrain cho từng loại unit) | `src/world.cpp` | `data_load_terrain_tables` (284), `world->terrains[][]` |
| Sinh map ngẫu nhiên: điều phối | `src/rmm_base.cpp`, `rmm_cntr.cpp` | `RGE_Random_Map_Module`, `RGE_RMM_Controller` |
| Đọc script map | `src/rmm_dbct.cpp`, `rmm_tdbc.cpp` | `RGE_RMM_Database_Controller`, `TRIBE_RMM_Database_Controller` |
| Đất, độ cao, terrain, vách, nước nông | `src/rmm_land.cpp`, `rmm_elev.cpp`, `rmm_terr.cpp`, `rmm_clif.cpp`, `rmm_shal.cpp` | `*_Generator` |
| Đặt object (TC, villager, thú, mỏ...) | `src/rmm_obj.cpp`, `rmm_cntr.cpp` | `RGE_RMM_Object_Generator`, `add_object_module` (218) |
| Noise | `src/fractal.cpp` | `PointMaker` |
| Tạo game mới | `src/world.cpp`, `src/tworld.cpp` | `new_game` (964), `new_random_game` (1143), `new_scenario` (1096) |
| Khởi tạo player và vị trí bắt đầu | `src/tplayer.cpp` | ≈1180-1230 (`check_placement` của TC và villager) |

---

## 12. Player, civ, ngoại giao

| Logic | File | Hàm |
|---|---|---|
| Player chung (attribute, quan hệ, object list, visible) | `src/player.cpp` | `RGE_Player` |
| Player của AoE (tech tree, cost, history, AI, train và research registry) | `src/tplayer.cpp` | `TRIBE_Player` |
| Gaia (nature tick) | `src/tplayer.cpp` | `TRIBE_Gaia::update` (3968) |
| Master player (civ template) | `src/mst_play.cpp`, `tmplayer.cpp` | `RGE_Master_Player`, `TRIBE_Master_Player` |
| Quan hệ ngoại giao, allied victory | `src/tcommand.cpp`, `player.cpp` | `do_command_game` (365), `set_relation`, `isAlly`, `isEnemy` |
| Lịch sử và thống kê | `src/t_histry.cpp` | `TRIBE_History_Info` |

---

## 13. AI máy (player AI)

| Module | File |
|---|---|
| Khung module và message | `src/aimodule.cpp` |
| Main decision | `src/aimdmod.cpp`, `src/taimdmd.cpp` |
| Build (build list) | `src/aibldmod.cpp`, `aiblditm.cpp`, `src/taibldmd.cpp` |
| Construction (đặt building) | `src/aiconmod.cpp`, `aiconitm.cpp`, `src/taiconmd.cpp` |
| Information (ghi nhớ thế giới) | `src/aiinfmod.cpp`, `src/taiinfmd.cpp` |
| Resource | `src/airesmod.cpp`, `airesitm.cpp`, `src/tairesmd.cpp` |
| Research | `src/airchmod.cpp`, `aitchitm.cpp` |
| Strategy (victory rules) | `src/aistrmod.cpp`, `src/taistrmd.cpp` |
| Tactical (nhóm quân, tấn công, phòng thủ) | `src/aitacmod.cpp`, `src/taitacmd.cpp` |
| Diplomacy, emotional, trade | `src/aidipmod.cpp`, `aiemomod.cpp`, `aitrdmod.cpp` |
| Playbook (đội hình và chiến thuật nhóm) | `src/aipbook.cpp`, `src/taipbook.cpp` |
| Cấu trúc item | `src/aibitm.cpp`, `aibobj.cpp` |

---

## 14. Nạp dữ liệu (DAT)

| Logic | File | Hàm |
|---|---|---|
| Nạp toàn bộ world data | `src/world.cpp` | `data_load*` (259-511), `init` (636) |
| Terrain tables, color, sound, sprite | `src/world.cpp`, `sprite.cpp` | `data_load_terrain_tables`, `data_load_sprites`, `RGE_Sprite` (frame_num, facet_num, base_speed) |
| Master object theo loại | `src/m_s_obj.cpp` … `src/tm_b_obj.cpp` | `setup(infile)` của từng master |
| Task list | `src/task_lst.cpp`, `task.cpp` | `RGE_Task_List::load` |
| Tech | `src/tech.cpp` | `TRIBE_Tech` |
| Effect | `src/effects.cpp`, `teffects.cpp` | `RGE_Effects` |
| Player và civ | `src/player.cpp`, `mst_play.cpp` | `data_load_players`, `load_master_object` |
| Hằng số engine | `src/game_globals.cpp` | `g_*` |

Thứ tự trường khi đọc nằm ngay trong các hàm `setup(int infile, ...)` của từng lớp master. Nên
đối chiếu chúng khi mở rộng `crates/aoe-assets/src/dat.rs`.

---

## 15. Hằng số quan trọng (`src/game_globals.cpp`)

| Hằng | Giá trị | Dùng ở |
|---|---|---|
| `g_attack_radius_distance_adjustment` | −0.3 | Cộng 0.3 vào tầm đánh (`act_atak.cpp`) |
| `g_combat_missile_range_adjustment` | −6.0 | Missile bay xa thêm 6 ô (`com_obj.cpp`) |
| `g_gather_dropoff_distance_threshold` | 1.0 | Khoảng cách trả hàng (`act_gath.cpp`) |
| `g_command_group_extent_limit` | 8.0 | Giữ đội hình khi move nhóm (`Command.cpp`) |
| `g_ai_evasive_distance_scale` | 3.0 | Quãng chạy né = speed × 3 (`taiuaimd.cpp`) |
| `g_soldier_evasive_distance_threshold` | 1.0 | Archer AI lùi (`taiuaimd.cpp`) |
| `g_make_obj_radius_adjustment` | −0.01 | Bán kính đặt unit train (`tact_mob.cpp`) |
| `g_building_minimum_damage` | 1.0 | Min damage lên building (cận chiến) |
| `g_building_small_damage_amount` | 0.1 | Min damage lên building (archer, tower) |
| `g_combat_one_threshold` | 1.0 | Min damage, ngưỡng chết |

Idle timeout của unit AI (ms): Soldier 1500, Gazelle 4000, Lion 6000 (sau khi giết thì 25000),
Artifact 5000 (`taiuaimd.cpp`, constructor).

---

## 16. Công cụ kiểm chứng trong repo decomp

- Replay harness: `workflow/README.md` (mục "The replay harness"), thư mục `tests/`.
- So một hàm với bản gốc: `python tools/check_function.py --va <địa_chỉ>`.
- Log action theo thời gian: biến `actionFile` (`fprintf "t%ld uID=..."` trong `act_obj.cpp`,
  `move_obj.cpp`). Bật lên để lấy trace chuẩn rồi so với engine Rust.
