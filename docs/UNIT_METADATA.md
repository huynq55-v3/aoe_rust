# Metadata unit AoE1 (Rise of Rome) từ `empires.dat`

Sinh tự động bởi `cargo run --release --bin dump_units` từ `/home/serenity/AOE1/data2/empires.dat` (version `VER 3.7`).
Tên trường theo decomp (`m_s_obj.cpp`, `m_mo_obj.cpp`, `m_ac_obj.cpp`, `m_co_obj.cpp`, `m_mi_obj.cpp`, `tm_co_ob.cpp`, `task.cpp`).

## Cách đọc

- Số liệu lấy từ bảng unit của civ 1 (Egyptian). Unit chỉ có ở Gaia (civ 0) được bổ sung từ bảng Gaia.
- **Khác biệt giữa các civ không nằm trong bảng unit**: ở cuối file có so sánh, các bảng unit của mọi civ giống nhau. Bonus civ (tốc độ, tốc độ khai thác, HP, tầm nhìn...) được áp lúc bắt đầu game bằng effect của civ (`tworld.cpp` `effects->do_effect(tribe_effect)`), nằm ở phần tech/effect của DAT mà parser chưa đọc.
- `speed`: ô/giây của master. Tốc độ thực khi đi = `speed × speed_mult` của sprite đi bộ (`RGE_Moving_Object::maximumSpeed`), rồi nhân hệ số địa hình/dốc.
- `los`: tầm nhìn; game dùng `(int)los` và bảng hình dạng LOS (`visible.cpp`).
- `coll`: `radius_x × radius_y × radius_z` (nửa kích thước hộp va chạm). `radius_z > 0` thì unit chiếm obstruction map.
- `atk`/`arm`: cặp `class:value`. Class 3 = pierce, 4 = melee (`TRIBE_Combat_Object::get_pierce_armor/get_armor`). Armor class không có trong danh sách dùng `base_armor`.
- `reload`: `speed_of_attack` (giây). `hit%`: `base_hit_chance`. `fire@`: `fire_missile_at_frame`.
- Task `Gather`: tốc độ = `work_val1 × work_rate` đơn vị/giây (`act_gath.cpp` state 7), nhân modifier attribute thứ 2 nếu có; `work_range` là tầm làm việc.

## Dân (Civilian, class 4)

| id | tên | type | class | avail | hp | speed | ×walk | los | coll | atk | arm | base | range (min) | reload | hit% | missile | fire@ | blast | work_rate | search | carry | decay | cost | train s | từ | turn | terrain |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 83 | Man | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | 4:3 10:-150 | 12:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 4 | 0 | 5 | 50 Food, 1 PopHeadroom | 20 | 109 | 0 | 7 |
| 118 | Builder | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | - | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 1 | 4 | 10 | 10 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 119 | Fisherman | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.9 | 4:3 | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 0.6 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 120 | Forager | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.9 | 4:3 | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 0.45 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 122 | Hunter | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | 4:4 | 12:0 | 0 | 4 (0) | 1.5 | 80 | 100 | 5 | 0 | 0.45 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 123 | Lumberjack | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.9 | 4:3 | 12:0 | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 0.55 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 124 | Miner-Stone | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.9 | 4:3 | 12:0 | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 0.45 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 127 | Explorer | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | - | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 1 | 4 | 10 | 10 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 156 | Repair_Man | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | - | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 0.4 | 4 | 10 | 10 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 230 | Hero_Hersifon | 70 | Civilian (4) | 0 | 150 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | 4:9 10:-150 | 12:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 4 | 0 | 0 | 50 Food, 1 PopHeadroom | 60 | 109 | 0 | 7 |
| 231 | Hero_Corlis | 70 | Civilian (4) | 0 | 100 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | 4:6 10:-150 | 12:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 4 | 0 | 0 | 50 Food, 1 PopHeadroom | 60 | 109 | 0 | 7 |
| 251 | Miner-Gold | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.9 | 4:3 | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 0.45 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 259 | Farmer | 70 | Civilian (4) | 1 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.9 | - | 12:0 | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 0.45 | 4 | 10 | 5 | 50 Food, 1 PopHeadroom | 0 | -1 | 0 | 7 |
| 293 | Man2 | 70 | Civilian (4) | 0 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | 4:3 10:-150 | 12:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 4 | 0 | 5 | 50 Food, 1 PopHeadroom | 20 | 109 | 0 | 7 |

## Thú vật (class 9, 10)

| id | tên | type | class | avail | hp | speed | ×walk | los | coll | atk | arm | base | range (min) | reload | hit% | missile | fire@ | blast | work_rate | search | carry | decay | cost | train s | từ | turn | terrain |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Alligator | 70 | Predator (10) | 1 | 20 | 0.5 | 1 | 5 | 0.2×0.2×0.5 | 4:4 | - | 0 | 0 (0) | 2 | 60 | -1 | 0 | 0 | 1 | 5 | 100 | 1 | - | 0 | -1 | 0 | 7 |
| 48 | Elephant | 70 | Predator (10) | 1 | 45 | 1 | 1 | 4 | 0.5×0.5×2 | 4:10 10:0 | - | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 1 | 4 | 300 | 0.2 | - | 0 | -1 | 0 | 1 |
| 65 | Gazelle | 70 | HuntedAnimal (9) | 1 | 8 | 1.1 | 1 | 2 | 0.2×0.2×1 | 4:3 | 12:2 | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 1 | 2 | 150 | 0.3 | - | 0 | -1 | 0 | 1 |
| 89 | Lion_King | 70 | Predator (10) | 1 | 40 | 1.1 | 1 | 5 | 0.3×0.3×0.7 | 12:10 | - | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 4 | 4 | 100 | 0.1 | - | 0 | -1 | 0 | 1 |
| 90 | Elephant_King | 70 | Predator (10) | 1 | 60 | 1 | 1 | 4 | 0.5×0.5×2 | 4:15 10:0 | - | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 1 | 4 | 300 | 0.2 | - | 0 | -1 | 0 | 1 |
| 95 | Pigeon | 40 | Predator (10) | 1 | 4 | 1 | 1 | 0 | 0.1×0.1×0 | - | - | 0 | 0 (0) | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 0 | - | 0 | -1 | 1 | 0 |
| 96 | Pigeon_Big | 40 | Predator (10) | 1 | 4 | 1.5 | 1 | 10 | 0.2×0.2×0 | - | - | 0 | 0 (0) | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 0 | - | 0 | -1 | 1 | 0 |
| 126 | Lion | 70 | Predator (10) | 1 | 20 | 1.1 | 1 | 3 | 0.3×0.3×0.7 | 12:2 | - | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 4 | 3 | 100 | 1 | - | 0 | -1 | 0 | 1 |
| 157 | Horse | 70 | HuntedAnimal (9) | 1 | 20 | 2 | 1 | 5 | 0.48×0.48×0.5 | - | - | 0 | 0 (0) | 1 | 0 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | - | 0 | -1 | 0 | 1 |
| 362 | Alligator_King | 70 | Predator (10) | 1 | 100 | 1.5 | 1 | 8 | 0.2×0.2×0.5 | 12:25 | 3:3 | 0 | 0 (0) | 2 | 60 | -1 | 0 | 0 | 1 | 8 | 100 | 1 | - | 0 | -1 | 0 | 7 |
| 384 | Gazelle_King | 70 | HuntedAnimal (9) | 1 | 16 | 3 | 1 | 8 | 0.2×0.2×1 | 4:3 | 12:2 | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 1 | 8 | 400 | 0.3 | - | 0 | -1 | 0 | 1 |

## Quân và các unit khác

| id | tên | type | class | avail | hp | speed | ×walk | los | coll | atk | arm | base | range (min) | reload | hit% | missile | fire@ | blast | work_rate | search | carry | decay | cost | train s | từ | turn | terrain |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 4 | Soldier-Archer1 | 70 | Archer (0) | 0 | 35 | 1.2 | 1 | 7 | 0.3×0.3×1.8 | 3:3 | 1:-2 4:0 | 0 | 5 (0) | 1.4 | 100 | 9 | 5 | 0 | 1 | 7 | 0 | 10 | 40 Food, 20 Wood, 1 PopHeadroom | 30 | 87 | 0 | 7 |
| 5 | Soldier-Archer2 | 70 | Archer (0) | 0 | 40 | 1.2 | 1 | 8 | 0.3×0.3×1.8 | 3:4 | 1:-2 4:0 | 0 | 6 (0) | 1.4 | 100 | 9 | 5 | 0 | 1 | 8 | 0 | 10 | 40 Food, 20 Gold, 1 PopHeadroom | 30 | 87 | 0 | 7 |
| 6 | Soldier-Archer3 | 70 | Archer (0) | 0 | 45 | 1.2 | 1 | 9 | 0.3×0.3×1.8 | 3:5 | 1:-2 4:0 | 0 | 7 (0) | 1.4 | 100 | 9 | 5 | 0 | 1 | 9 | 0 | 10 | 40 Food, 20 Gold, 1 PopHeadroom | 30 | 87 | 0 | 7 |
| 10 | Artifact_Discovery1 | 70 | Artifact (1) | 1 | 1 | 0 | 1 | 4 | 0×0×1.5 | - | - | 100 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 4 | 0 | 0 | - | 0 | -1 | 0 | 4 |
| 11 | Soldier-Balista | 70 | SiegeWeapon (13) | 0 | 55 | 0.8 | 1 | 11 | 0.45×0.45×1.4 | 0:0 3:40 | 4:0 | 0 | 9 (3) | 3 | 100 | 204 | 6 | 0 | 1 | 12 | 0 | 0 | 80 Gold, 100 Wood, 1 PopHeadroom | 50 | 49 | 0 | 7 |
| 13 | Boat-Fishing1 | 70 | FishingBoat (21) | 0 | 45 | 1.4 | 1 | 6 | 0.5×0.5×1 | - | 4:0 | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 0.4 | 8 | 15 | 50 | 50 Wood, 1 PopHeadroom | 40 | 45 | 0 | 3 |
| 14 | Boat-Fishing2 | 70 | FishingBoat (21) | 0 | 75 | 2 | 1 | 6 | 0.5×0.5×1 | - | 4:0 | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 0.4 | 8 | 20 | 50 | 50 Wood, 1 PopHeadroom | 40 | 45 | 0 | 3 |
| 15 | Boat-Trade1 | 70 | TradeBoat (2) | 0 | 200 | 2 | 1 | 4 | 0.5×0.5×2 | - | 4:0 | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 3 | 4 | 20 | 20 | 100 Wood, 1 PopHeadroom | 50 | 45 | 0 | 3 |
| 16 | Boat-Trade2 | 70 | TradeBoat (2) | 0 | 250 | 2.5 | 1 | 4 | 0.5×0.5×2 | - | 4:0 | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 3 | 4 | 20 | 20 | 100 Wood, 1 PopHeadroom | 50 | 45 | 0 | 3 |
| 17 | Boat-Transport1 | 70 | TransportBoat (20) | 0 | 150 | 1.4 | 1 | 4 | 0.75×0.75×2 | - | 4:0 | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 4 | 4 | 50 | 150 Wood, 1 PopHeadroom | 75 | 45 | 0 | 3 |
| 18 | Boat-Transport2 | 70 | TransportBoat (20) | 0 | 200 | 1.75 | 1 | 5 | 0.75×0.75×3 | - | 4:0 | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 5 | 8 | 50 | 150 Wood, 1 PopHeadroom | 75 | 45 | 0 | 3 |
| 19 | Boat-War1 | 70 | WarBoat (22) | 0 | 120 | 1.75 | 1 | 7 | 0.75×0.75×2 | 3:5 | 4:0 | 0 | 5 (0) | 1.5 | 100 | 9 | 1 | 0 | 1 | 7 | 0 | 0 | 135 Wood, 1 PopHeadroom | 60 | 45 | 0 | 3 |
| 20 | Boat-War2 | 70 | WarBoat (22) | 0 | 160 | 1.75 | 1 | 9 | 0.75×0.75×2 | 3:8 | 4:0 | 0 | 6 (0) | 1.7 | 100 | 9 | 1 | 0 | 1 | 9 | 0 | 0 | 135 Wood, 1 PopHeadroom | 60 | 45 | 0 | 3 |
| 21 | Boat-War3 | 70 | WarBoat (22) | 0 | 200 | 1.75 | 1 | 10 | 0.75×0.75×3 | 3:12 | 4:0 | 0 | 7 (0) | 1.8 | 100 | 204 | 1 | 0 | 1 | 11 | 0 | 0 | 135 Wood, 1 PopHeadroom | 60 | 45 | 0 | 3 |
| 25 | Soldier-El_Archer | 70 | ElephantArcher (26) | 0 | 600 | 0.9 | 1 | 8 | 0.48×0.48×3 | 3:5 | 1:-2 4:0 | 0 | 7 (0) | 1.5 | 100 | 9 | 5 | 0 | 1 | 8 | 0 | 0 | 60 Gold, 180 Food, 1 PopHeadroom | 50 | 87 | 0 | 7 |
| 35 | Soldier-Catapult1 | 70 | SiegeWeapon (13) | 0 | 75 | 0.8 | 1 | 13 | 0.48×0.48×2 | 6:0 4:50 | 4:0 | 0 | 10 (2) | 5 | 100 | 34 | 2 | 0.5 | 1 | 11 | 0 | 0 | 80 Gold, 180 Wood, 1 PopHeadroom | 60 | 49 | 0 | 7 |
| 36 | Soldier-Catapult2 | 70 | SiegeWeapon (13) | 0 | 75 | 0.8 | 1 | 15 | 0.48×0.48×2 | 6:0 4:60 | 4:0 | 0 | 12 (2) | 5 | 100 | 34 | 2 | 1.5 | 1 | 13 | 0 | 0 | 80 Gold, 180 Wood, 1 PopHeadroom | 60 | 49 | 0 | 7 |
| 37 | Soldier-Cavalry1 | 70 | Cavalry (12) | 0 | 150 | 2 | 1 | 4 | 0.4×0.4×2.5 | 9:0 4:8 | 4:0 8:-8 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 80 Gold, 70 Food, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 38 | Soldier-Cavalry2 | 70 | Cavalry (12) | 0 | 150 | 2 | 1 | 4 | 0.4×0.4×2.5 | 9:0 4:10 | 4:1 8:-8 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 80 Gold, 70 Food, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 39 | Soldier-Cavalry3_Arch | 70 | HorseArcher (36) | 0 | 60 | 2.2 | 1 | 9 | 0.4×0.4×2.5 | 3:7 | 1:-2 4:0 8:-8 3:2 | 0 | 7 (0) | 1.5 | 100 | 9 | 7 | 0 | 1 | 9 | 0 | 0 | 70 Gold, 50 Food, 1 PopHeadroom | 40 | 87 | 0 | 7 |
| 40 | Soldier-Chariot1 | 70 | Chariot (35) | 0 | 100 | 2 | 1 | 4 | 0.48×0.48×2.5 | 7:0 4:7 | 4:0 8:-4 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 3 | 0 | 40 Food, 60 Wood, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 41 | Soldier-Chariot2 | 70 | ChariotArcher (23) | 0 | 70 | 2 | 1 | 9 | 0.48×0.48×2.5 | 7:0 3:4 | 1:-2 4:0 8:-4 | 0 | 7 (0) | 1.5 | 100 | 9 | 6 | 0 | 1 | 8 | 3 | 0 | 40 Food, 70 Wood, 1 PopHeadroom | 40 | 87 | 0 | 7 |
| 46 | Soldier-Elephant | 70 | WarElephant (24) | 0 | 600 | 0.9 | 1 | 5 | 0.48×0.48×3 | 4:15 | 4:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 2 | 1 | 4 | 0 | 0 | 40 Gold, 170 Food, 1 PopHeadroom | 50 | 101 | 0 | 7 |
| 58 | Hero-Perseus | 70 | Hero (25) | 0 | 100 | 1.2 | 1 | 11 | 0.25×0.25×1.8 | 3:10 | 4:3 | 0 | 9 (0) | 1.5 | 100 | 9 | 5 | 0 | 1 | 9 | 0 | 10 | 1 PopHeadroom | 60 | 87 | 0 | 7 |
| 60 | Lion_Trained | 70 | TrainedLion (29) | 0 | 20 | 1.1 | 1 | 4 | 0.3×0.3×0.7 | 12:3 | - | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 4 | 4 | 0 | 0.1 | - | 0 | -1 | 0 | 1 |
| 62 | Hero-Alexander | 70 | Cavalry (12) | 0 | 400 | 2 | 1 | 5 | 0.4×0.4×2.5 | 9:0 4:22 | 4:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 63 | Hero-Xerxes | 70 | Hero (25) | 0 | 200 | 1.3 | 1 | 5 | 0.35×0.35×1.8 | 4:20 | 7:-12 4:3 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 1 | 1 PopHeadroom | 60 | 12 | 0 | 7 |
| 73 | Soldier-Inf1 | 70 | Infantry (6) | 0 | 40 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:3 | 9:-5 4:0 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 50 Food, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 74 | Soldier-Inf2 | 70 | Infantry (6) | 0 | 50 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:5 | 9:-5 4:0 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 50 Food, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 75 | Soldier-Inf3 | 70 | Infantry (6) | 0 | 60 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:7 | 9:-5 4:1 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 35 Food, 15 Gold, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 76 | Soldier-Inf4 | 70 | Infantry (6) | 0 | 70 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:9 | 9:-5 4:1 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 35 Food, 15 Gold, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 77 | Soldier-Inf5 | 70 | Infantry (6) | 0 | 80 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:11 | 9:-5 4:2 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 35 Food, 15 Gold, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 78 | Hero-Tiberius | 70 | Hero (25) | 0 | 250 | 2 | 1 | 5 | 0.48×0.48×2.5 | 7:0 4:15 | 4:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 81 | Hero-Amon_Ra | 70 | Priest (18) | 0 | 150 | 1 | 1 | 14 | 0.3×0.3×1.8 | - | - | 0 | 12 (0) | 1.5 | 33 | -1 | 0 | 0 | 1 | 12 | 10 | 10 | 1 PopHeadroom | 60 | 104 | 0 | 7 |
| 93 | Soldier-Phal1 | 70 | Phalanx (28) | 0 | 120 | 0.9 | 1 | 4 | 0.3×0.3×1.8 | 4:17 | 4:5 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 40 Gold, 60 Food, 1 PopHeadroom | 36 | 0 | 0 | 7 |
| 94 | Soldier-Phal2 | 70 | Phalanx (28) | 0 | 120 | 0.9 | 1 | 4 | 0.3×0.3×1.8 | 4:20 | 4:7 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 40 Gold, 60 Food, 1 PopHeadroom | 36 | 0 | 0 | 7 |
| 108 | Artifact_War_Chest | 70 | Artifact (1) | 0 | 1 | 1 | 1 | 2 | 0.5×0.5×0.75 | - | - | 100 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 2 | 0 | 0 | - | 0 | -1 | 0 | 7 |
| 125 | Priest | 70 | Priest (18) | 0 | 25 | 0.8 | 1 | 12 | 0.3×0.3×1.8 | - | 7:-7 | 0 | 10 (0) | 1.5 | 33 | -1 | 0 | 0 | 1 | 10 | 10 | 1000 | 125 Gold, 1 PopHeadroom | 50 | 104 | 0 | 7 |
| 158 | Artifact_Ruins1 | 70 | Artifact (1) | 0 | 1 | 0 | 1 | 4 | 1.5×1.5×1.5 | - | - | 100 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 4 | 0 | 0 | - | 0 | -1 | 0 | 4 |
| 159 | Artifact1 | 70 | Artifact (1) | 0 | 1 | 1 | 1 | 2 | 0.35×0.35×0.75 | - | - | 100 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 2 | 0 | 0 | - | 0 | -1 | 0 | 7 |
| 163 | Artifact_Ruins2 | 70 | Artifact (1) | 0 | 1 | 0 | 1 | 4 | 1.5×1.5×1.5 | - | - | 100 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 4 | 0 | 0 | - | 0 | -1 | 0 | 4 |
| 227 | Hero_Jason | 70 | Hero (25) | 0 | 180 | 1.2 | 1 | 4 | 0.25×0.25×1.8 | 4:20 | 4:0 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 12 | 0 | 7 |
| 228 | Hero_Blind_Lame_Priest | 70 | Priest (18) | 0 | 25 | 0 | 1 | 0 | 0.3×0.3×1.8 | - | - | 0 | 2 (0) | 1.5 | 33 | -1 | 0 | 0 | 1 | 12 | 10 | 10 | 1 PopHeadroom | 60 | 104 | 0 | 7 |
| 229 | Hero_Demon | 70 | Infantry (6) | 0 | 180 | 2 | 1 | 5 | 0.4×0.4×2.5 | 4:20 | 4:0 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 100 Food, 1 PopHeadroom | 60 | -1 | 0 | 7 |
| 233 | Hero-Hector | 70 | Cavalry (12) | 0 | 350 | 2 | 1 | 5 | 0.4×0.4×2.5 | 9:0 4:25 | 4:2 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 234 | Hero_Spy | 70 | Archer (0) | 0 | 75 | 2 | 1 | 9 | 0.3×0.3×1.8 | 3:10 | 4:0 | 0 | 7 (0) | 1.4 | 100 | 9 | 5 | 0 | 1 | 9 | 0 | 10 | 40 Food, 20 Gold, 1 PopHeadroom | 30 | 87 | 0 | 0 |
| 235 | Hero_Catapult | 70 | SiegeWeapon (13) | 0 | 200 | 0.8 | 1 | 16 | 0.48×0.48×2 | 6:0 4:65 | 4:0 | 0 | 16 (2) | 5 | 100 | 34 | 2 | 5 | 1 | 13 | 0 | 0 | 80 Gold, 180 Wood, 1 PopHeadroom | 60 | 49 | 0 | 7 |
| 236 | Hero_Tower | 70 | Archer (0) | 0 | 200 | 0 | 1 | 10 | 1×1×3 | 3:30 | 0:0 6:-50 1:-7 3:-4 10:-40 | 0 | 15 (0) | 3 | 100 | 246 | 0 | 3 | 1 | 10 | 0 | 0 | 150 Stone | 80 | 118 | 0 | 7 |
| 237 | Hero_Horse_Archer | 70 | HorseArcher (36) | 0 | 60 | 2.2 | 1 | 9 | 0.4×0.4×2.5 | 3:8 | 4:0 3:2 | 0 | 7 (0) | 1.5 | 100 | 9 | 7 | 0 | 1 | 9 | 0 | 0 | 70 Gold, 50 Food, 1 PopHeadroom | 40 | 87 | 0 | 7 |
| 239 | Hero12 | 70 | Infantry (6) | 0 | 180 | 2 | 1 | 5 | 0.4×0.4×2.5 | 4:20 | 4:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 240 | Hero_Mercenary01 | 70 | Infantry (6) | 0 | 170 | 2 | 1 | 0 | 0.4×0.4×2.5 | 4:10 | 4:0 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 241 | Hero_Traitor_01 | 70 | Artifact (1) | 0 | 180 | 2 | 1 | 5 | 0.4×0.4×2.5 | 4:11 | 4:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 1 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 245 | Hero-Mor_Havoc | 70 | Priest (18) | 0 | 180 | 1 | 1 | 14 | 0.3×0.3×1.8 | - | - | 0 | 12 (0) | 1.5 | 33 | -1 | 0 | 0 | 1 | 12 | 10 | 10 | 1 PopHeadroom | 60 | 104 | 0 | 7 |
| 248 | Soldier_Nuker | 70 | Infantry (6) | 0 | 100 | 2 | 1 | 15 | 0.2×0.2×2 | 6:300 2:300 | - | 10 | 88 (4) | 9 | 100 | 249 | 0 | 2.5 | 1 | 0 | 0 | 10 | - | 0 | -1 | 0 | 7 |
| 250 | Boat-War4 | 70 | WarBoat (22) | 0 | 120 | 1.35 | 1 | 12 | 0.75×0.75×3 | 6:35 4:0 | 4:0 | 0 | 9 (0) | 5 | 100 | 368 | 1 | 1 | 1 | 13 | 0 | 0 | 135 Wood, 75 Gold, 1 PopHeadroom | 90 | 45 | 0 | 3 |
| 274 | Soldier_Laser | 70 | Infantry (6) | 0 | 100 | 2 | 1 | 15 | 0.2×0.2×2 | 2:15 | - | 10 | 15 (0) | 0.2 | 100 | 246 | 0 | 0 | 1 | 0 | 0 | 10 | - | 0 | -1 | 0 | 7 |
| 277 | Boat-War5 | 70 | WarBoat (22) | 0 | 200 | 1.35 | 1 | 13 | 0.75×0.75×3 | 6:35 4:0 | 4:0 | 0 | 10 (0) | 5 | 100 | 368 | 1 | 1.5 | 1 | 13 | 0 | 0 | 135 Wood, 75 Gold, 1 PopHeadroom | 90 | 45 | 0 | 3 |
| 279 | Soldier-Balista2 | 70 | SiegeWeapon (13) | 0 | 55 | 0.8 | 1 | 12 | 0.45×0.45×1.4 | 0:0 3:40 | 4:0 | 0 | 10 (3) | 1.5 | 100 | 204 | 6 | 0 | 1 | 12 | 0 | 0 | 80 Gold, 100 Wood, 1 PopHeadroom | 50 | 49 | 0 | 7 |
| 280 | Soldier-Catapult3 | 70 | SiegeWeapon (13) | 0 | 150 | 0.8 | 1 | 16 | 0.48×0.48×2 | 6:0 4:60 | 4:0 | 0 | 13 (2) | 5 | 100 | 34 | 2 | 1.5 | 1 | 13 | 0 | 0 | 80 Gold, 180 Wood, 1 PopHeadroom | 60 | 49 | 0 | 7 |
| 281 | Soldier-Cavalry4 | 70 | HorseArcher (36) | 0 | 90 | 2.5 | 1 | 9 | 0.4×0.4×2.5 | 3:8 | 4:0 8:-8 3:2 | 0 | 7 (0) | 1.5 | 100 | 9 | 7 | 0 | 1 | 9 | 0 | 0 | 70 Gold, 50 Food, 1 PopHeadroom | 40 | 87 | 0 | 7 |
| 282 | Soldier-Inf6 | 70 | Infantry (6) | 0 | 160 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:13 | 9:-5 4:2 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 35 Food, 15 Gold, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 283 | Soldier-Cavalry3 | 70 | Cavalry (12) | 0 | 180 | 2 | 1 | 4 | 0.4×0.4×2.5 | 9:0 4:12 | 4:3 8:-8 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 80 Gold, 70 Food, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 291 | Soldier-Phal3 | 70 | Phalanx (28) | 0 | 160 | 0.9 | 1 | 4 | 0.3×0.3×1.8 | 4:30 | 4:8 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 40 Gold, 60 Food, 1 PopHeadroom | 36 | 0 | 0 | 7 |
| 292 | Raft | 70 | TransportBoat (20) | 0 | 40 | 1.5 | 1 | 4 | 0.5×0.5×2 | - | - | 0 | 0 (0) | 0 | 0 | -1 | 0 | 0 | 1 | 4 | 4 | 50 | 40 Wood, 1 PopHeadroom | 40 | 45 | 0 | 3 |
| 297 | Hero_Juggernaut | 70 | WarBoat (22) | 0 | 200 | 1.4 | 1 | 13 | 0.75×0.75×3 | 6:40 4:0 | 4:0 | 0 | 10 (0) | 5 | 100 | 368 | 1 | 1.5 | 1 | 13 | 0 | 0 | 135 Wood, 75 Gold, 1 PopHeadroom | 75 | 45 | 0 | 0 |
| 298 | Hero_Medusa | 70 | Infantry (6) | 0 | 25 | 1.1 | 1 | 4 | 0.2×0.2×1.7 | 4:3 10:-150 | 12:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 4 | 0 | 5 | 50 Food, 1 PopHeadroom | 20 | 109 | 0 | 7 |
| 299 | Soldier-Scout | 70 | Cavalry (12) | 0 | 60 | 2 | 1 | 8 | 0.4×0.4×2.4 | 4:3 | 4:0 8:-8 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 100 Food, 1 PopHeadroom | 30 | 101 | 0 | 7 |
| 337 | Space_Ship | 70 | SiegeWeapon (13) | 0 | 500 | 5 | 1 | 14 | 1×1×1 | 3:50 | - | 0 | 14 (0) | 1 | 100 | 205 | 1 | 0 | 1 | 12 | 0 | 0 | 80 Gold, 100 Wood | 50 | -1 | 0.1 | 0 |
| 338 | Soldier-Camel | 70 | Cavalry (12) | 0 | 125 | 2 | 1 | 4 | 0.4×0.4×2.4 | 4:6 8:0 | 4:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 70 Food, 60 Gold, 1 PopHeadroom | 30 | 101 | 0 | 7 |
| 339 | Soldier-Hvy_Chariot | 70 | Chariot (35) | 0 | 120 | 2 | 1 | 4 | 0.48×0.48×2.5 | 7:0 4:9 | 4:2 8:-4 3:0 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 2 | 1 | 5 | 3 | 0 | 40 Food, 60 Wood, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 345 | Soldier-Armor_Elephant | 70 | WarElephant (24) | 0 | 600 | 0.9 | 1 | 5 | 0.48×0.48×3 | 6:-100 4:18 10:0 | 4:2 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 2 | 1 | 4 | 0 | 0 | 40 Gold, 170 Food, 1 PopHeadroom | 50 | 101 | 0 | 7 |
| 347 | Soldier-Slinger | 70 | Slinger (39) | 0 | 25 | 1.2 | 1 | 5 | 0.3×0.3×1.8 | 1:0 3:2 | 4:0 3:2 | 0 | 4 (0) | 1.5 | 100 | 361 | 5 | 0 | 1 | 7 | 0 | 10 | 40 Food, 10 Stone, 1 PopHeadroom | 24 | 12 | 0 | 7 |
| 360 | Boat-War6 | 70 | WarBoat (22) | 0 | 200 | 2 | 1 | 8 | 0.75×0.75×2 | 4:24 | 0:-5 6:-10 4:0 | 0 | 1 (0) | 1 | 100 | -1 | 0 | 0 | 1 | 7 | 0 | 0 | 115 Wood, 40 Gold, 1 PopHeadroom | 45 | 45 | 0 | 3 |
| 372 | Winsett's_Z | 70 | Infantry (6) | 0 | 500 | 8 | 1 | 17 | 0.45×0.45×1.4 | 6:300 2:300 | - | 10 | 15 (2) | 3 | 100 | 373 | 1 | 2.5 | 1 | 15 | 0 | 0 | - | 0 | -1 | 0.05 | 7 |
| 375 | Hero_Hannibal | 70 | WarElephant (24) | 0 | 600 | 1.2 | 1 | 7 | 0.48×0.48×3 | 6:-80 4:20 10:0 | 4:4 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 2.5 | 1 | 4 | 0 | 0 | 40 Gold, 170 Food, 1 PopHeadroom | 50 | 101 | 0 | 7 |
| 376 | Hero_Caesar | 70 | Cavalry (12) | 0 | 350 | 2.5 | 1 | 10 | 0.4×0.4×2.5 | 9:0 4:15 | 4:5 8:-8 3:2 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 80 Gold, 70 Food, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 377 | Hero_Cleopatra | 70 | WarBoat (22) | 0 | 500 | 2 | 1 | 13 | 0.75×0.75×3 | 6:0 4:60 | - | 0 | 10 (0) | 3 | 100 | 368 | 1 | 1.5 | 1 | 13 | 0 | 0 | 135 Wood, 75 Gold, 1 PopHeadroom | 90 | 45 | 0 | 3 |
| 378 | Hero_Mark_Antony | 70 | Infantry (6) | 0 | 300 | 1.2 | 1 | 4 | 0.3×0.3×1.8 | 4:20 8:0 | 4:6 3:6 | 0 | 0 (0) | 1 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 10 | 35 Food, 15 Gold, 1 PopHeadroom | 26 | 12 | 0 | 7 |
| 379 | Hero_Scipio | 70 | Cavalry (12) | 0 | 250 | 2.5 | 1 | 10 | 0.4×0.4×2.5 | 9:0 4:12 | 4:2 8:-5 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 80 Gold, 70 Food, 1 PopHeadroom | 40 | 101 | 0 | 7 |
| 381 | Hero_Vercingetorix | 70 | Cavalry (12) | 0 | 350 | 2 | 1 | 5 | 0.4×0.4×2.5 | 9:0 4:25 | 4:2 8:-8 3:1 | 0 | 0 (0) | 1.5 | 100 | -1 | 0 | 0 | 1 | 5 | 0 | 0 | 1 PopHeadroom | 60 | 101 | 0 | 7 |
| 382 | Hero_Archimedes | 70 | Hero (25) | 0 | 25 | 1 | 1 | 4 | 0.3×0.3×1.8 | - | -1:0 | 0 | 0 (0) | 1.5 | 0 | -1 | 0 | 0 | 1 | 4 | 10 | 10 | 1 PopHeadroom | 60 | -1 | 0 | 7 |
| 386 | Soldier_Mech | 70 | Infantry (6) | 0 | 100 | 2 | 1 | 15 | 0.2×0.2×2 | 2:20 | - | 10 | 15 (0) | 0.8 | 100 | 388 | 0 | 0 | 1 | 0 | 0 | 10 | - | 0 | -1 | 0 | 7 |
| 394 | Saint_Francis | 70 | Infantry (6) | 0 | 25 | 0.8 | 1 | 12 | 0.3×0.3×1.8 | 6:200 | - | 0 | 10 (0) | 1.5 | 100 | 395 | 0 | 0.5 | 1 | 10 | 10 | 1000 | - | 0 | 104 | 0 | 7 |
| 396 | Dragon | 40 | ? (38) | 1 | 999 | 4 | 1 | 0 | 0.1×0.1×0 | - | - | 0 | 0 (0) | 0 | 0 | 0 | 0 | 0 | 1 | 0 | 0 | 0 | - | 0 | -1 | 1 | 0 |
| 397 | Winsett's_Mom's_Z | 70 | Infantry (6) | 0 | 500 | 8 | 1 | 17 | 0.45×0.45×1.4 | 6:60 2:60 | - | 10 | 15 (0) | 1 | 100 | 373 | 1 | 1 | 1 | 15 | 0 | 0 | - | 0 | -1 | 0.05 | 7 |
| 398 | Winsett's_baby | 70 | Infantry (6) | 0 | 500 | 3 | 1 | 17 | 0.2×0.2×1.4 | 3:50 | - | 10 | 15 (0) | 1 | 100 | -1 | 1 | 0 | 1 | 15 | 0 | 0 | - | 0 | -1 | 0.05 | 7 |

## Công trình (type 80)

`build_pts` = `build_pts_required`: số điểm xây cần. Mỗi villager xây cộng `work_val1 × work_rate` = 1 điểm/giây (`TRIBE_Action_Build` state 7), nhiều người cộng dồn. Foundation bắt đầu 1 HP, HP tăng theo tỉ lệ điểm xây (`TRIBE_Building_Object::build`).

| id | tên | class | avail | hp | los | coll | arm | atk | range | cost | build_pts | từ | pop (attr 4) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 0 | Academy | Building (3) | 0 | 350 | 6 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 200 Wood, 1 attr30 | 60 | 118 | -0 |
| 12 | Barracks1 | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 125 Wood, 1 attr30 | 30 | 118 | -0 |
| 45 | Dock_1 | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 100 Wood, 1 attr30 | 50 | 118 | -0 |
| 49 | Siege_Workshop | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 200 Wood, 1 attr30 | 60 | 118 | -0 |
| 50 | Farm | Building (3) | 0 | 50 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 75 Wood, 1 attr30 | 30 | 118 | -0 |
| 51 | Fence-Wood | Building (3) | 0 | 40 | 2 | 0×0 | - | - | 0 | - | 0 | 118 | -0 |
| 68 | Granary | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 120 Wood, 1 attr30 | 30 | 118 | -0 |
| 69 | Guard_Tower | Building (3) | 0 | 200 | 10 | 1×1 | 0:0 6:-50 1:-7 3:4 10:-40 | 3:6 | 7 | 150 Stone | 80 | 118 | -0 |
| 70 | House | Building (3) | 1 | 75 | 3 | 1×1 | 6:-140 4:0 | - | 0 | 30 Wood, 1 attr30 | 20 | 118 | 4 |
| 71 | Town_Center2 | Building (3) | 0 | 600 | 7 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 200 Wood, 1 attr30 | 60 | 118 | 4 |
| 72 | Wall_Small | Wall (27) | 0 | 200 | 3 | 0.5×0.5 | 0:0 6:-140 1:-7 3:3 10:-80 | - | 0 | 5 Stone | 7 | 118 | -0 |
| 79 | Watch_Tower | Building (3) | 0 | 100 | 8 | 1×1 | 0:0 6:-50 1:-7 3:3 10:-40 | 3:3 | 5 | 150 Stone | 80 | 118 | -0 |
| 82 | Government_Center | Building (3) | 0 | 350 | 6 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 175 Wood, 1 attr30 | 60 | 118 | -0 |
| 84 | Market1 | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 150 Wood, 1 attr30 | 40 | 118 | -0 |
| 86 | Stable1 | Building (3) | 0 | 350 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 150 Wood, 1 attr30 | 40 | 118 | -0 |
| 87 | Range1 | Building (3) | 0 | 350 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 150 Wood, 1 attr30 | 40 | 118 | -0 |
| 101 | Stable | Building (3) | 0 | 350 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 150 Wood, 1 attr30 | 40 | 118 | -0 |
| 103 | Storage_Pit1 | Building (3) | 0 | 350 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 120 Wood, 1 attr30 | 30 | 118 | -0 |
| 104 | Temple1 | Building (3) | 0 | 350 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 200 Wood, 1 attr30 | 60 | 118 | -0 |
| 105 | Storage_Pit2 | Building (3) | 0 | 350 | 4 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 120 Wood, 1 attr30 | 30 | 118 | -0 |
| 109 | Town_Center1 | Building (3) | 0 | 600 | 7 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 200 Wood, 1 attr30 | 60 | 118 | 4 |
| 110 | Trade_Wkshop | Building (3) | 0 | 75 | 4 | 1×1 | 6:-140 4:0 | - | 0 | 75 Wood, 1 attr30 | 30 | 118 | -0 |
| 116 | Market2 | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 150 Wood, 1 attr30 | 40 | 118 | -0 |
| 117 | Wall_Med | Wall (27) | 0 | 300 | 3 | 0.5×0.5 | 0:0 6:-140 1:-7 3:4 10:-80 | - | 0 | 5 Stone | 7 | 118 | -0 |
| 132 | Barracks2 | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 125 Wood, 1 attr30 | 30 | 118 | -0 |
| 133 | Dock_2 | Building (3) | 0 | 350 | 5 | 1.5×1.5 | 6:-140 4:0 | - | 0 | 100 Wood, 1 attr30 | 50 | 118 | -0 |
| 154 | House1 | Building (3) | 0 | 75 | 3 | 1×1 | 6:-140 4:0 | - | 0 | 30 Wood, 1 attr30 | 20 | 118 | 4 |
| 155 | Wall_Large | Wall (27) | 0 | 400 | 3 | 0.5×0.5 | 0:0 6:-140 1:-7 3:4 10:-80 | - | 0 | 5 Stone | 7 | 118 | -0 |
| 199 | Sentry_Tower | Building (3) | 0 | 150 | 9 | 1×1 | 0:0 6:-50 1:-7 3:4 10:-40 | 3:4 | 6 | 150 Stone | 80 | 118 | -0 |
| 276 | Wonder | Building (3) | 0 | 500 | 4 | 2.5×2.5 | 6:-140 4:0 | - | 0 | 1000 Gold, 1000 Stone, 1000 Wood | 8000 | 118 | -0 |
| 278 | Guard_Tower2 | Building (3) | 0 | 200 | 10 | 1×1 | 0:0 6:-50 1:-7 3:4 10:-40 | 3:20 | 7 | 150 Stone | 80 | 118 | -0 |
| 301 | Fence-Stone | Building (3) | 0 | 40 | 2 | 0×0 | - | - | 0 | - | 0 | 118 | -0 |
| 380 | Hero_Zenobia's_Tower | Building (3) | 0 | 1000 | 11 | 1×1 | 6:-50 1:-7 3:4 10:-40 | 3:40 | 10 | 150 Stone | 80 | 118 | -0 |
| 383 | Mirror_Tower | Building (3) | 0 | 400 | 17 | 1×1 | 0:0 6:-50 1:-7 3:-4 10:-40 | 2:100 | 17 | 150 Stone | 80 | 118 | -0 |

## Task của từng unit

Cột `unit` là master **mục tiêu** cụ thể của task (vd 102 = mỏ đá), `-1` thì task áp theo class. Villager chuyển sang master tương ứng (Forager, Lumberjack...) khi nhận task. Attribute: đọc / modifier / trả về / phụ.

### Alligator (1) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 1 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Archer1 (4) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Archer2 (5) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Archer3 (6) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Artifact_Discovery1 (10) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| DiscoveryArtifact | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 1 |

### Soldier-Balista (11) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-Fishing1 (13) — work_rate 0.4, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | Fish (5) | -1 | -1 | Food(cá, attr17) / - / Food / - | 1 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Food(cá, attr17) 0.400/s từ class Fish

### Boat-Fishing2 (14) — work_rate 0.4, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | Fish (5) | -1 | -1 | Food(cá, attr17) / - / Food / - | 1 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Food(cá, attr17) 0.400/s từ class Fish

### Boat-Trade1 (15) — work_rate 3, drop_site 45 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Trade | - | 45 | -1 | attr9 / - / Gold / - | 50 | 0 | 0 | 1 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-Trade2 (16) — work_rate 3, drop_site 45 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Trade | - | 45 | -1 | attr9 / - / Gold / - | 100 | 0 | 0 | 1 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-Transport1 (17) — work_rate 1, drop_site 45 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Transport | - | -1 | 2 | - / - / - / - | 0 | 0 | 0 | 1 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-Transport2 (18) — work_rate 1, drop_site 45 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Transport | - | -1 | 2 | - / - / - / - | 0 | 0 | 0 | 1 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-War1 (19) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-War2 (20) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-War3 (21) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-El_Archer (25) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Catapult1 (35) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Catapult2 (36) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Cavalry1 (37) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Cavalry2 (38) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Cavalry3_Arch (39) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Chariot1 (40) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Chariot2 (41) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Elephant (46) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Elephant (48) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 1 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero-Perseus (58) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Lion_Trained (60) — work_rate 4, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action11 | - | 65 | -1 | Food / - / - / - | 0 | 0 | 0 | 0 |
| action6 | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero-Alexander (62) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero-Xerxes (63) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Gazelle (65) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 1 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Inf1 (73) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Inf2 (74) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Inf3 (75) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Inf4 (76) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Inf5 (77) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero-Tiberius (78) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero-Amon_Ra (81) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Convert | - | -1 | -1 | - / - / - / - | 0.3 | 3 | 0 | 0 |
| Heal | - | -1 | -1 | - / - / - / - | 10 | 0 | 0 | 0 |
| Explore(109) | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Man (83) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Lion_King (89) — work_rate 4, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action11 | - | 65 | -1 | Food / - / - / - | 0 | 0 | 0 | 0 |
| action6 | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Elephant_King (90) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 1 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Phal1 (93) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Phal2 (94) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Pigeon (95) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Bird | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 1 |

### Pigeon_Big (96) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Bird | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 1 |

### Artifact_War_Chest (108) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Artifact | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Builder (118) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Build | - | -1 | -1 | - / - / - / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Fisherman (119) — work_rate 0.6, drop_site 103 / 109, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | Fish (5) | -1 | -1 | Food(cá, attr17) / - / Food / - | 1 | 0 | 0.6 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Food(cá, attr17) 0.600/s từ class Fish

### Forager (120) — work_rate 0.45, drop_site 109 / 68, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | Forage (7) | -1 | -1 | Food(hái/ruộng, attr16) / - / Food / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Food(hái/ruộng, attr16) 0.450/s từ class Forage

### Hunter (122) — work_rate 0.45, drop_site 109 / 103, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Hunt | HuntedAnimal (9) | -1 | -1 | Food(thịt, attr15) / - / Food / - | 1 | 0 | 0 | 0 |
| Hunt | Predator (10) | -1 | -1 | Food(thịt, attr15) / - / Food / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Food(thịt, attr15) 0.450/s từ class HuntedAnimal; Food(thịt, attr15) 0.450/s từ class Predator

### Lumberjack (123) — work_rate 0.55, drop_site 109 / 103, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Hunt | Tree (15) | -1 | -1 | Wood / - / - / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Wood 0.550/s từ class Tree

### Miner-Stone (124) — work_rate 0.45, drop_site 109 / 103, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | - | 102 | -1 | Stone / - / - / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Stone 0.450/s từ Mine-Stone (102)

### Priest (125) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Heal | - | -1 | -1 | - / - / - / - | 3 | 0 | 0 | 0 |
| Convert | - | -1 | -1 | - / - / - / - | 0.3 | 3 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Lion (126) — work_rate 4, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action11 | - | 65 | -1 | Food / - / - / - | 1 | 10 | 0 | 0 |
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Explorer (127) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |

### Repair_Man (156) — work_rate 0.4, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Repair | - | -1 | -1 | - / - / - / - | 0.75 | 0 | 0 | 0 |
| Repair | FishingBoat (21) | -1 | -1 | - / - / - / - | 5 | 0 | 0 | 0 |
| Repair | TradeBoat (2) | -1 | -1 | - / - / - / - | 5 | 0 | 0 | 0 |
| Repair | TransportBoat (20) | -1 | -1 | - / - / - / - | 5 | 0 | 0 | 0 |
| Repair | WarBoat (22) | -1 | -1 | - / - / - / - | 5 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Horse (157) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 0 |

### Artifact_Ruins1 (158) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Artifact | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Artifact1 (159) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Artifact | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Artifact_Ruins2 (163) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Artifact | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Jason (227) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Blind_Lame_Priest (228) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Convert | - | -1 | -1 | - / - / - / - | 0.3 | 3 | 0 | 0 |
| Heal | - | -1 | -1 | - / - / - / - | 10 | 0 | 0 | 0 |
| Explore(109) | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Demon (229) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Catapult (235) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Tower (236) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Horse_Archer (237) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero12 (239) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Mercenary01 (240) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Traitor_01 (241) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Artifact | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero-Mor_Havoc (245) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Convert | - | -1 | -1 | - / - / - / - | 0.3 | 3 | 0 | 0 |
| Heal | - | -1 | -1 | - / - / - / - | 10 | 0 | 0 | 0 |
| Explore(109) | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier_Nuker (248) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-War4 (250) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Miner-Gold (251) — work_rate 0.45, drop_site 109 / 103, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | - | 66 | -1 | Gold / attr47 / - / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Gold 0.450/s từ Mine-Gold (66)

### Farmer (259) — work_rate 0.45, drop_site 109 / 68, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Gather | - | 50 | -1 | Food(hái/ruộng, attr16) / - / Food / - | 1 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

Tốc độ khai thác cơ bản (work_val1 × work_rate, chưa có tech/civ bonus): Food(hái/ruộng, attr16) 0.450/s từ Farm (50)

### Soldier_Laser (274) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-War5 (277) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Balista2 (279) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Catapult3 (280) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Cavalry4 (281) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Inf6 (282) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Cavalry3 (283) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Phal3 (291) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Raft (292) — work_rate 1, drop_site 45 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Transport | - | -1 | 2 | - / - / - / - | 0 | 0 | 0 | 1 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Man2 (293) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Juggernaut (297) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Medusa (298) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Scout (299) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Space_Ship (337) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Camel (338) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Hvy_Chariot (339) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Armor_Elephant (345) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier-Slinger (347) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Boat-War6 (360) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Alligator_King (362) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 1 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Winsett's_Z (372) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Hannibal (375) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Caesar (376) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Cleopatra (377) — work_rate 1, drop_site 45 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Mark_Antony (378) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Scipio (379) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Vercingetorix (381) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Hero_Archimedes (382) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Gazelle_King (384) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| action6 | - | -1 | -1 | - / - / - / - | 20 | 10 | 0 | 1 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Soldier_Mech (386) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Saint_Francis (394) — work_rate 1, drop_site 109 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Dragon (396) — work_rate 1, drop_site -1 / -1, default_task 0

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Bird | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 1 |

### Winsett's_Mom's_Z (397) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

### Winsett's_baby (398) — work_rate 1, drop_site -1 / -1, default_task -1

| action | mục tiêu class | unit | terrain | attribute | work_val1 | work_val2 | work_range | default |
|---|---|---|---|---|---|---|---|---|
| Graze | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |
| Enter | TransportBoat (20) | -1 | -1 | - / - / - / - | 0 | 0 | 1 | 0 |
| Explore(109) | - | -1 | -1 | - / - / - / - | 0 | 0 | 0 | 0 |

## Missile

| id | tên | speed | coll | atk | range | blast | missile_type | targetting | hit_info | die_info | ballistics |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 0 | Academy | 0 | 1.5×1.5×1.5 | - | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| 9 | Missle-Arrow | 8 | 0.1×0.1×0 | 3:4 | 20 | 0 | 0 | 0 | 0 | 0 | 0.05 |
| 34 | Missle-Catapult_Stone | 2.7 | 0.01×0.01×0 | 6:30 | 25 | 0 | 0 | 0 | 0 | 0 | 0.5 |
| 100 | Missle-Spear | 6 | 0.1×0.1×0 | 4:10 | 20 | 0 | 0 | 1 | 0 | 0 | 0.1 |
| 204 | Missle-Bolt | 4.5 | 0.1×0.1×0 | 0:0 3:10 | 20 | 0 | 0 | 0 | 0 | 0 | 0.1 |
| 205 | Missle-Bolt-Fire | 4.5 | 0.1×0.1×0 | 0:0 3:10 | 20 | 0 | 0 | 0 | 0 | 0 | 0.1 |
| 246 | Missile-Laser | 40 | 0.1×0.1×0 | - | 20 | 0 | 0 | 0 | 0 | 0 | 0 |
| 249 | Missile-Nuke | 6 | 0.1×0.1×0 | 2:1000 | 92 | 0 | 0 | 0 | 0 | 0 | 0.1 |
| 361 | Missile-Sling_Bullet | 8 | 0.01×0.01×0 | 1:0 3:2 | 25 | 0 | 0 | 0 | 0 | 0 | 0.25 |
| 368 | Missle-Boat_Stone | 2.7 | 0.1×0.1×0 | 6:35 | 15 | 0 | 0 | 0 | 0 | 0 | 0.4 |
| 373 | Z_Rocket | 20 | 0.1×0.1×0 | 2:1000 | 20 | 0 | 0 | 0 | 0 | 0 | 0.1 |
| 388 | Missile-mech_gun | 40 | 0.1×0.1×0 | - | 20 | 0 | 3 | 0 | 0 | 0 | 0 |
| 395 | Lightning_Bolt | 40 | 0.1×0.1×0 | - | 20 | 0 | 3 | 0 | 0 | 0 | 0 |

## Object sinh ra khi chết (xác, ...)

| unit | → id | tên | tài nguyên giữ | thối (attribute_rot)/s |
|---|---|---|---|---|
| Alligator (1) | 85 | Dead_Alligator | 300 attr12 | 1 |
| Soldier-Archer1 (4) | 207 | Dead_Arch_1 | 300 attr12 | 1 |
| Soldier-Archer2 (5) | 208 | Dead_Arch_2 | 300 attr12 | 1 |
| Soldier-Archer3 (6) | 219 | Dead_Long_Bow | 300 attr12 | 1 |
| Soldier-Balista (11) | 211 | Dead_Balista | 300 attr12 | 1 |
| Soldier-El_Archer (25) | 336 | Dead_Elarch | 400 attr12 | 1 |
| Soldier-Catapult1 (35) | 212 | Dead_Catapult | 300 attr12 | 1 |
| Soldier-Catapult2 (36) | 342 | Dead_Cat2 | 300 attr12 | 1 |
| Soldier-Cavalry1 (37) | 217 | Dead_L_cavalry | 300 attr12 | 1 |
| Soldier-Cavalry2 (38) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Soldier-Cavalry3_Arch (39) | 303 | Dead_A_Cavalry | 300 attr12 | 1 |
| Soldier-Chariot1 (40) | 213 | Dead_Chariot | 300 attr12 | 1 |
| Soldier-Chariot2 (41) | 261 | Dead_Chariot_2 | 300 attr12 | 1 |
| Soldier-Elephant (46) | 224 | Dead_War_Ele | 300 attr12 | 1 |
| Elephant (48) | 335 | Dead_Elephant | 400 attr12 | 1 |
| Hero-Perseus (58) | 219 | Dead_Long_Bow | 300 attr12 | 1 |
| Lion_Trained (60) | 369 | Dead_Lion | 300 attr12 | 1 |
| Hero-Alexander (62) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero-Xerxes (63) | 210 | Dead_B_Swd | 300 attr12 | 1 |
| Gazelle (65) | 262 | Dead_Gazelle | 300 attr12 | 1 |
| Soldier-Inf1 (73) | 209 | Dead_Axeman | 300 attr12 | 1 |
| Soldier-Inf2 (74) | 223 | Dead_S_Swd | 300 attr12 | 1 |
| Soldier-Inf3 (75) | 210 | Dead_B_Swd | 300 attr12 | 1 |
| Soldier-Inf4 (76) | 216 | Dead_L_Swd | 300 attr12 | 1 |
| Soldier-Inf5 (77) | 215 | Dead_Infantry | 300 attr12 | 1 |
| Hero-Tiberius (78) | 213 | Dead_Chariot | 300 attr12 | 1 |
| Hero-Amon_Ra (81) | 222 | Dead_Priest | 300 attr12 | 1 |
| Man (83) | 43 | Dead_Man | 300 attr12 | 1 |
| Lion_King (89) | 369 | Dead_Lion | 300 attr12 | 1 |
| Elephant_King (90) | 335 | Dead_Elephant | 400 attr12 | 1 |
| Soldier-Phal1 (93) | 221 | Dead_Phalnx | 300 attr12 | 1 |
| Soldier-Phal2 (94) | 218 | Dead_Legion | 300 attr12 | 1 |
| Builder (118) | 256 | Dead_Builder | 300 attr12 | 1 |
| Fisherman (119) | 253 | Dead_Fisher | 300 attr12 | 1 |
| Forager (120) | 258 | Dead_Forager | 300 attr12 | 1 |
| Hunter (122) | 255 | Dead_Hunter | 300 attr12 | 1 |
| Lumberjack (123) | 252 | Dead_Lumber | 300 attr12 | 1 |
| Miner-Stone (124) | 254 | Dead_Miner | 300 attr12 | 1 |
| Priest (125) | 222 | Dead_Priest | 300 attr12 | 1 |
| Lion (126) | 369 | Dead_Lion | 300 attr12 | 1 |
| Explorer (127) | 43 | Dead_Man | 300 attr12 | 1 |
| Repair_Man (156) | 256 | Dead_Builder | 300 attr12 | 1 |
| Horse (157) | 369 | Dead_Lion | 300 attr12 | 1 |
| Hero_Jason (227) | 223 | Dead_S_Swd | 300 attr12 | 1 |
| Hero_Blind_Lame_Priest (228) | 222 | Dead_Priest | 300 attr12 | 1 |
| Hero_Demon (229) | 222 | Dead_Priest | 300 attr12 | 1 |
| Hero_Hersifon (230) | 43 | Dead_Man | 300 attr12 | 1 |
| Hero_Corlis (231) | 43 | Dead_Man | 300 attr12 | 1 |
| Hero-Hector (233) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero_Spy (234) | 219 | Dead_Long_Bow | 300 attr12 | 1 |
| Hero_Catapult (235) | 342 | Dead_Cat2 | 300 attr12 | 1 |
| Hero_Tower (236) | 327 | Smoke_Battlex2 | 60 attr12 | 1 |
| Hero_Horse_Archer (237) | 36 | Soldier-Catapult2 | -1 PopHeadroom, 1 Population, 1 attr19 | 0 |
| Hero12 (239) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero_Mercenary01 (240) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero_Traitor_01 (241) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero-Mor_Havoc (245) | 222 | Dead_Priest | 300 attr12 | 1 |
| Miner-Gold (251) | 254 | Dead_Miner | 300 attr12 | 1 |
| Farmer (259) | 257 | Dead_Farmer | 300 attr12 | 1 |
| Soldier-Balista2 (279) | 211 | Dead_Balista | 300 attr12 | 1 |
| Soldier-Catapult3 (280) | 342 | Dead_Cat2 | 300 attr12 | 1 |
| Soldier-Cavalry4 (281) | 303 | Dead_A_Cavalry | 300 attr12 | 1 |
| Soldier-Inf6 (282) | 215 | Dead_Infantry | 300 attr12 | 1 |
| Soldier-Cavalry3 (283) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Soldier-Phal3 (291) | 218 | Dead_Legion | 300 attr12 | 1 |
| Man2 (293) | 43 | Dead_Man | 300 attr12 | 1 |
| Hero_Medusa (298) | 237 | Hero_Horse_Archer | -1 PopHeadroom, 1 Population, 1 attr19 | 0 |
| Soldier-Scout (299) | 341 | Dead_Scout | 300 attr12 | 1 |
| Soldier-Camel (338) | 374 | Dead_camel | 300 attr12 | 1 |
| Soldier-Hvy_Chariot (339) | 389 | Dead_H_Chariot | 300 attr12 | 1 |
| Soldier-Armor_Elephant (345) | 390 | Dead_Armored_Elephant | 300 attr12 | 1 |
| Soldier-Slinger (347) | 363 | Dead_slinger | 300 attr12 | 1 |
| Alligator_King (362) | 85 | Dead_Alligator | 300 attr12 | 1 |
| Hero_Hannibal (375) | 390 | Dead_Armored_Elephant | 300 attr12 | 1 |
| Hero_Caesar (376) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero_Mark_Antony (378) | 210 | Dead_B_Swd | 300 attr12 | 1 |
| Hero_Scipio (379) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero_Vercingetorix (381) | 214 | Dead_H_Cavalry | 300 attr12 | 1 |
| Hero_Archimedes (382) | 222 | Dead_Priest | 300 attr12 | 1 |
| Gazelle_King (384) | 262 | Dead_Gazelle | 300 attr12 | 1 |
| Soldier_Mech (386) | 387 | Dead_Mech | 300 attr12 | 1 |
| Saint_Francis (394) | 222 | Dead_Priest | 300 attr12 | 1 |
| Winsett's_baby (398) | 399 | Dead_baby_z | 300 attr12 | 1 |

## So sánh giữa các civ

Bảng unit của 16 civ (Egyptian, Greek, Babylonian, Assyrian, Minoan, Hittite, Phoenician, Sumerian, Persian, Shang, Yamato, Choson, Roman, Carthage, Palmyra, Macedonian) **giống hệt nhau** ở mọi trường so sánh (hp, los, speed, va chạm, tầm, reload, attack, armor, cost, train time, work_rate, search_radius, sức chở, task). Mọi khác biệt giữa civ đến từ effect.

## Bonus civ (effect `tribe_effect`)

Áp lúc bắt đầu game (`TRIBE_World::new_game`, `tworld.cpp:798`). Effect này gồm cả việc **tắt** tech/unit mà civ không có (cây tech).

### Egyptian — effect 83 `A01`

- Priest (125): range += 3
- Priest (125): los += 3
- Miner-Gold (251): resource_amount += 2
- Miner-Gold (251): work_rate += 0.2
- Soldier-Chariot1 (40): hp ×= 1.33
- Soldier-Chariot2 (41): hp ×= 1.33
- Soldier-Hvy_Chariot (339): hp ×= 1.33
- Saint_Francis (394): range += 3
- Saint_Francis (394): los += 3
- không có tech: Horse Archer, Heavy Cavalry, Cavalry, Heavy Catapult, Balista, Coinage, Siege Craft, Bronze Shield, Phalanx, Long Sword, Broad Sword, Massive Catapult, Helepolis, Advanced Horse Archer, Legion, Cataphracts, Centurion, Naval Ram, Tower Shield, Armored Elephants, Iron Shield

### Greek — effect 84 `A01`

- class Phalanx (28): speed += 0.3
- class WarBoat (22): speed += 0.3
- không có tech: Improved bow, Chariot Archer, Horse Archer, Elephant Archer, Broad Sword, Chariot, War Elephant, Legion, Monotheism, Jihad, Advanced Horse Archer, Metalurgy, Cataphracts, Naval Ram, Camel, Armored Elephants, Heavy Chariots, Martyrdom, Composit bow, Long Sword

### Babylonian — effect 82 `A01`

- player attr35 += 0.75
- Miner-Stone (124): work_rate += 0.2
- Miner-Stone (124): resource_amount += 3
- class Wall (27): hp ×= 2
- Watch_Tower (79): hp ×= 2
- Guard_Tower2 (278): hp ×= 2
- Sentry_Tower (199): hp ×= 2
- Guard_Tower (69): hp ×= 2
- không có tech: Heavy Cavalry, War Elephant, Balista, Elephant Archer, Metalurgy, Trireme, Heavy Transport, Trireme with Catapult, Chain Mail - Cavalry, Chain Mail - Archers, Chain Mail - Soldiers, Phalanx, Juggernaught, Helepolis, Advanced Horse Archer, Cataphracts, Centurion, Iron Shield, Tower Shield

### Assyrian — effect 81 `A01`

- Soldier-Cavalry3_Arch (39): reload = 1.1
- Soldier-Chariot2 (41): reload = 1.1
- class Archer (0): reload = 1.1
- class Civilian (4): speed += 0.2
- Soldier-Cavalry4 (281): reload = 1.1
- không có tech: Alchemy, Architecture, Bronze Shield, Trireme with Catapult, Heavy Transport, Elephant Archer, Improved bow, Phalanx, War Elephant, Engineering, Composit bow, Nobility, Aristocracy, Juggernaught, Advanced Horse Archer, Centurion, Chain Mail - Soldiers, Chain Mail - Archers, Chain Mail - Cavalry, Slinger, Iron Shield, Tower Shield, Armored Elephants, Heavy Chariots

### Minoan — effect 86 `A01`

- class WarBoat (22): cost ×= 0.7
- class TradeBoat (2): cost ×= 0.7
- class FishingBoat (21): cost ×= 0.7
- class TransportBoat (20): cost ×= 0.7
- Soldier-Archer3 (6): range += 2
- Soldier-Archer3 (6): los += 2
- player attr36 += 60
- không có tech: Monotheism, Fanaticism, Armored Elephants, Astrology, Jihad, Heavy Cavalry, Heavy Chariots, Guard Tower, Horse Archer, Elephant Archer, Chariot Archer, Chariot, Fortifications, War Elephant, Afterlife, Mysticism, Catapult Tower, Advanced Horse Archer, Legion, Cataphracts, Naval Ram, Martyrdom

### Hittite — effect 85 `A01`

- class SiegeWeapon (13): hp ×= 2
- class Archer (0): attack += class 3 +1
- class ChariotArcher (23): attack += class 3 +1
- class HorseArcher (36): attack += class 3 +1
- class ElephantArcher (26): attack += class 3 +1
- Boat-War2 (20): range += 4
- Boat-War2 (20): los += 4
- Boat-War1 (19): los += 4
- Boat-War1 (19): range += 4
- không có tech: Trireme with Catapult, Heavy Transport, Improved bow, Jihad, Balista, Helepolis, Long Sword, Juggernaught, Cataphracts, Heavy Cavalry, Afterlife, Monotheism, Fanaticism, Mysticism, Polytheism, Fishing Ship, Afterlife, Legion, Trireme, Slinger, Medicine, Martyrdom

### Phoenician — effect 88 `A01`

- Soldier-Elephant (46): cost ×= 0.75
- Soldier-El_Archer (25): cost ×= 0.75
- Soldier-Armor_Elephant (345): cost ×= 0.75
- Boat-War4 (250): reload = 2.9
- Lumberjack (123): work_rate += 0.2
- Lumberjack (123): resource_amount += 3
- Boat-War5 (277): reload = 2.9
- không có tech: Architecture, Balista, Siege Craft, Heavy Catapult, Chain Mail - Soldiers, Chain Mail - Archers, Chain Mail - Cavalry, Metalurgy, Heavy Cavalry, Horse Archer, , Massive Catapult, Helepolis, Advanced Horse Archer, Cataphracts, Naval Ram

### Sumerian — effect 90 `A01`

- player attr36 += 250
- class Civilian (4): hp += 15
- class SiegeWeapon (13): reload = 3.5
- không có tech: Craftmanship, Juggernaught, Improved bow, Coinage, Cataphracts, Heavy Transport, Trireme with Catapult, Legion, Composit bow, Elephant Archer, Balista, Cavalry, Jihad, Heavy Cavalry, Iron Shield, Afterlife, Monotheism, Fanaticism, Metalurgy, Astrology, Tower Shield, Armored Elephants, Helepolis

### Persian — effect 87 `A01`

- Hunter (122): work_rate += 0.3
- Hunter (122): resource_amount += 3
- Soldier-El_Archer (25): speed += 0.5
- Boat-War3 (21): reload = 1.3
- Soldier-Elephant (46): speed += 0.5
- Soldier-Armor_Elephant (345): speed += 0.5
- không có tech: Plow, Artisanship, Phalanx, Academy, Chariot, Chariot Archer, Stable+Bronze Age->Academy, Balista, Craftmanship, Siege Craft, Balistics, Artisanship, , Coinage, Catapult Tower, Massive Catapult, Helepolis, Wheel, Aristocracy, Naval Ram, Heavy Chariots

### Shang — effect 89 `A01`

- class Civilian (4): cost = 35
- class Wall (27): hp ×= 2
- không có tech: War Elephant, Siege Craft, Engineering, Elephant Archer, Alchemy, Trireme, Heavy Transport, Trireme with Catapult, Coinage, Phalanx, Aristocracy, Long Sword, Balistics, Catapult Tower, Juggernaught, Massive Catapult, Legion, Centurion, Armored Elephants

### Yamato — effect 92 `A01`

- Soldier-Cavalry1 (37): cost ×= 0.75
- Soldier-Cavalry2 (38): cost ×= 0.75
- Soldier-Cavalry3 (283): cost ×= 0.75
- Soldier-Scout (299): cost ×= 0.75
- Soldier-Cavalry3_Arch (39): cost ×= 0.75
- Soldier-Cavalry4 (281): cost ×= 0.75
- class TradeBoat (2): hp ×= 1.3
- class TransportBoat (20): hp ×= 1.3
- class WarBoat (22): hp ×= 1.3
- class FishingBoat (21): hp ×= 1.33
- class Civilian (4): speed += 0.2
- không có tech: Mysticism, Monotheism, Fanaticism, Balista, Astrology, Jihad, Legion, Long Sword, Guard Tower, Fortifications, Heavy Catapult, Chariot Archer, Elephant Archer, Broad Sword, Chariot, Catapult Tower, Massive Catapult, Helepolis, Naval Ram, Medicine, Martyrdom, Tower Shield, Heavy Chariots, War Elephant, Camel

### Choson — effect 91 `A01`

- Priest (125): cost ×= 0.68
- Guard_Tower (69): range += 2
- Guard_Tower (69): los += 2
- Sentry_Tower (199): los += 2
- Sentry_Tower (199): range += 2
- Watch_Tower (79): range += 2
- Watch_Tower (79): los += 2
- Guard_Tower2 (278): range += 2
- Guard_Tower2 (278): los += 2
- Soldier-Inf5 (77): hp += 80
- Soldier-Inf6 (282): hp += 80
- Saint_Francis (394): cost ×= 0.68
- không có tech: Chariot Archer, Composit bow, Engineering, Elephant Archer, Chariot, War Elephant, Phalanx, Massive Catapult, Aristocracy, Trireme with Catapult, Nobility, Alchemy, Heavy Transport, Heavy Catapult, Juggernaught, Camel, Centurion, Chain Mail - Soldiers, Chain Mail - Archers, Chain Mail - Cavalry, Advanced Horse Archer, Iron Shield, Naval Ram, Tower Shield, Armored Elephants, Heavy Chariots

### Roman — effect 208 `A01`

- Watch_Tower (79): cost ×= 0.5
- Sentry_Tower (199): cost ×= 0.5
- Academy (0): cost ×= 0.85
- Barracks1 (12): cost ×= 0.85
- Barracks2 (132): cost ×= 0.85
- Range1 (87): cost ×= 0.85
- Siege_Workshop (49): cost ×= 0.85
- Stable (101): cost ×= 0.85
- Stable1 (86): cost ×= 0.85
- Temple1 (104): cost ×= 0.85
- Dock_1 (45): cost ×= 0.85
- Dock_2 (133): cost ×= 0.85
- Government_Center (82): cost ×= 0.85
- Farm (50): cost ×= 0.85
- Granary (68): cost ×= 0.85
- House (70): cost ×= 0.85
- House1 (154): cost ×= 0.85
- Market1 (84): cost ×= 0.85
- Market2 (116): cost ×= 0.85
- Storage_Pit1 (103): cost ×= 0.85
- Storage_Pit2 (105): cost ×= 0.85
- Town_Center2 (71): cost ×= 0.85
- Town_Center1 (109): cost ×= 0.85
- Soldier-Inf3 (75): reload = 1
- Soldier-Inf4 (76): reload = 1
- Soldier-Inf5 (77): reload = 1
- Soldier-Inf6 (282): reload = 1
- không có tech: Naval Ram, Guard Tower, Afterlife, Astrology, Alchemy, Irrigation, War Elephant, Heavy Cavalry, Chariot Archer, Horse Archer, Elephant Archer, Composit bow, Catapult Tower, Cataphracts, Armored Elephants, Camel, Advanced Horse Archer

### Carthage — effect 205 `A01`

- Boat-Transport2 (18): speed += 0.75
- Boat-War6 (360): attack += class 4 +6
- class Phalanx (28): hp ×= 1.25
- class WarElephant (24): hp ×= 1.25
- class ElephantArcher (26): hp ×= 1.25
- Boat-Transport1 (17): speed += 0.35
- không có tech: Massive Catapult, Fortifications, Monotheism, Fanaticism, Astrology, Siege Craft, Chain Mail - Soldiers, Chain Mail - Archers, Chain Mail - Cavalry, Metalurgy, Chariot Archer, Chariot, Heavy Catapult, Composit bow, Cataphracts, Heavy Chariots, Trireme with Catapult, Juggernaught, Advanced Horse Archer, Legion

### Palmyra — effect 207 `A01`

- player attr46 = 0
- class Civilian (4): cost ×= 1.5
- Forager (120): work_rate += 0.2
- Fisherman (119): work_rate += 0.2
- Hunter (122): work_rate += 0.2
- class Civilian (4): base_armor += 1
- Lumberjack (123): work_rate += 0.2
- Miner-Gold (251): work_rate += 0.2
- Miner-Stone (124): work_rate += 0.2
- Soldier-Camel (338): speed ×= 1.25
- Farm (50): work_rate += 0.2
- không có tech: Heavy Transport, Trireme with Catapult, Monotheism, Mysticism, Polytheism, Plow, Coinage, Irrigation, Juggernaught, Medicine, Aristocracy, Long Sword, Elephant Archer, Cataphracts, Helepolis, Engineering, Centurion, Legion, Martyrdom, Logistics, Tower Shield, Metalurgy, Craftmanship

### Macedonian — effect 206 `A01`

- class Phalanx (28): armor += class 3 +2
- class Hero (25): los += 2
- class TrainedLion (29): los += 2
- class WarElephant (24): los += 2
- class Infantry (6): los += 2
- class Cavalry (12): los += 2
- class Phalanx (28): los += 2
- class Civilian (4): los += 2
- class FishingBoat (21): los += 2
- class TradeBoat (2): los += 2
- class TransportBoat (20): los += 2
- class SiegeWeapon (13): cost ×= 0.5
- không có tech: Fortifications, Temple, Mysticism, Astrology, Polytheism, Wheel, Siege Craft, Craftmanship, Nobility, Engineering, Long Sword, Naval Ram, Chariot Archer, Chariot, Camel, Elephant Archer, Medicine, Martyrdom, Afterlife, Monotheism, Fanaticism, Jihad, Helepolis, Massive Catapult, Legion, Juggernaught, Market+Bronze Age->Temple, Heavy Chariots, Heavy Catapult

## Tech

| id | tên | nơi nghiên cứu | thời gian | giá | cần tech | effect |
|---|---|---|---|---|---|---|
| 0 | Dock | - | 2 | - |  (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 1 | Light Transport | Dock_1 (45) | 0 | - | 101,0 (cần 2) | 1: bật Boat-Transport1 (17) |
| 2 | Catapult Tower | Granary (68) | 150 | 1800 Food, 750 Stone | 15,106,103 (cần 3) | 120: player attr21 += 1; nâng cấp Watch_Tower (79) → Guard_Tower2 (278) |
| 3 | Small War Ship | Dock_1 (45) | 0 | - | 101,0 (cần 2) | 3: bật Boat-War1 (19) |
| 4 | Fishing Ship | Dock_1 (45) | 30 | 50 Food, 100 Wood | 0,102 (cần 2) | 4: nâng cấp Boat-Fishing1 (13) → Boat-Fishing2 (14); player attr21 += 1 |
| 5 | Medium War Ship | Dock_1 (45) | 75 | 150 Food, 75 Wood | 0,102 (cần 2) | 5: nâng cấp Boat-War1 (19) → Boat-War2 (20); player attr21 += 1 |
| 6 | Merchant Ship | Dock_1 (45) | 60 | 200 Food, 75 Wood | 0,102 (cần 2) | 6: nâng cấp Boat-Trade1 (15) → Boat-Trade2 (16); player attr21 += 1 |
| 7 | Trireme | Dock_1 (45) | 100 | 250 Food, 100 Wood | 5,103 (cần 2) | 7: nâng cấp Boat-War1 (19) → Boat-War3 (21); player attr21 += 1 |
| 8 | Heavy Transport | Dock_1 (45) | 75 | 150 Food, 125 Wood | 0,103 (cần 2) | 8: player attr21 += 1; nâng cấp Boat-Transport1 (17) → Boat-Transport2 (18) |
| 9 | Trireme with Catapult | Dock_1 (45) | 100 | 300 Food, 100 Wood | 7,103 (cần 2) | 9: bật Boat-War4 (250); player attr21 += 1 |
| 10 | Granary | - | 2 | - |  (cần 0) | 10:  |
| 11 | Stone Wall | Granary (68) | 10 | 50 Food | 10,101 (cần 2) | 11: bật Wall_Small (72); player attr21 += 1 |
| 12 | Sentry Tower | Granary (68) | 30 | 120 Food, 50 Stone | 102,16 (cần 2) | 16: nâng cấp Watch_Tower (79) → Sentry_Tower (199); player attr21 += 1 |
| 13 | Medium Wall | Granary (68) | 60 | 180 Food, 100 Stone | 11,102 (cần 2) | 13: nâng cấp Wall_Small (72) → Wall_Med (117); player attr21 += 1 |
| 14 | Fortifications | Granary (68) | 75 | 300 Food, 175 Stone | 13,103 (cần 2) | 14: nâng cấp Wall_Small (72) → Wall_Large (155); player attr21 += 1; nâng cấp Wall_Med (117) → Wall_Large (155) |
| 15 | Guard Tower | Granary (68) | 75 | 300 Food, 100 Stone | 12,103 (cần 2) | 15: nâng cấp Watch_Tower (79) → Guard_Tower (69); player attr21 += 1 |
| 16 | Watch Tower | Granary (68) | 10 | 50 Food | 10,101 (cần 2) | 12: bật Watch_Tower (79); player attr21 += 1 |
| 17 | Temple | - | 2 | - |  (cần 0) | 17: bật Priest (125) |
| 18 | Afterlife | Temple1 (104) | 75 | 275 Gold | 17,103 (cần 2) | 18: Priest (125): range += 3; Priest (125): los += 3; player attr21 += 1; Saint_Francis (394): range += 3; Saint_Francis (394): los += 3 |
| 19 | Monotheism | Temple1 (104) | 75 | 350 Gold | 17,103 (cần 2) | 19: player attr28 = 1; player attr21 += 1; player attr27 = 1 |
| 20 | Fanaticism | Temple1 (104) | 60 | 150 Gold | 17,103 (cần 2) | 20: player attr35 += 1.5; player attr21 += 1 |
| 21 | Mysticism | Temple1 (104) | 50 | 120 Gold | 17,102 (cần 2) | 21: Priest (125): hp ×= 2; player attr21 += 1; Saint_Francis (394): hp ×= 2 |
| 22 | Astrology | Temple1 (104) | 50 | 150 Gold | 17,102 (cần 2) | 22: Priest (125): work_rate += 0.3; player attr21 += 1; Saint_Francis (394): work_rate += 0.3 |
| 23 | Jihad | Temple1 (104) | 60 | 120 Gold | 17,103 (cần 2) | 23: Man (83): attack += class 4 +7; class Civilian (4): resource_amount += -8; class Civilian (4): hp += 40; player attr21 += 1; class Civilian (4): speed += 0.3 |
| 24 | Polytheism | Temple1 (104) | 50 | 120 Gold | 17,102 (cần 2) | 24: Priest (125): speed ×= 1.4; player attr21 += 1; Saint_Francis (394): speed ×= 1.4 |
| 25 | Juggernaught | Dock_1 (45) | 180 | 2000 Food, 900 Wood | 9,35,103 (cần 3) | 121: player attr21 += 1; nâng cấp Boat-War4 (250) → Boat-War5 (277) |
| 26 | Market | - | 2 | - |  (cần 0) | 26: Government_Center (82): attr-1 += 0; bật Farm (50) |
| 27 | Helepolis | Siege_Workshop (49) | 150 | 1500 Food, 1000 Wood | 58,110,103 (cần 3) | 125: player attr21 += 1; nâng cấp Soldier-Balista (11) → Soldier-Balista2 (279) |
| 28 | Wheel | Market1 (84) | 75 | 175 Food, 75 Wood | 26,102 (cần 2) | 28: class Civilian (4): speed += 0.7; player attr21 += 1 |
| 29 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 30 | Coinage | Market1 (84) | 60 | 200 Food, 100 Gold | 108,103 (cần 2) | 30: player attr47 += 0.25; player attr21 += 1; player attr46 = 0 |
| 31 | Plow | Market1 (84) | 75 | 250 Food, 75 Wood | 81,102 (cần 2) | 31: player attr36 += 75; player attr21 += 1 |
| 32 | Artisanship | Market1 (84) | 80 | 170 Food, 150 Wood | 107,102 (cần 2) | 32: player attr21 += 1; Soldier-Archer1 (4): range += 1; Soldier-Archer2 (5): range += 1; Soldier-Archer3 (6): range += 1; class ElephantArcher (26): range += 1; class HorseArcher (36): range += 1; class ChariotArcher (23): range += 1; Soldier-Archer1 (4): los += 1; Soldier-Archer2 (5): los += 1; Soldier-Archer3 (6): los += 1; class ? (-1): los += 1; class ? (-1): los += 1; class ? (-1): los += 1; Lumberjack (123): resource_amount += 2; Lumberjack (123): work_rate += 0.2; Watch_Tower (79): los += 1; Sentry_Tower (199): range += 1; Sentry_Tower (199): los += 1; Guard_Tower (69): range += 1; Guard_Tower (69): los += 1; Watch_Tower (79): range += 1; Guard_Tower2 (278): range += 1; Guard_Tower2 (278): los += 1; Boat-War1 (19): range += 1; Boat-War2 (20): range += 1; Boat-War3 (21): range += 1; Boat-War1 (19): los += 1; Boat-War2 (20): los += 1; Boat-War3 (21): los += 1 |
| 33 | Government | - | 2 | - |  (cần 0) | 33:  |
| 34 | Nobility | Government_Center (82) | 70 | 175 Food, 120 Gold | 33,102 (cần 2) | 34: class Cavalry (12): hp ×= 1.15; class Chariot (35): hp ×= 1.15; class HorseArcher (36): hp ×= 1.15; class ChariotArcher (23): hp ×= 1.15; player attr21 += 1 |
| 35 | Engineering | Government_Center (82) | 70 | 200 Food, 100 Wood | 33,103 (cần 2) | 35: class SiegeWeapon (13): range += 2; class SiegeWeapon (13): los += 2; Boat-War5 (277): range += 2; Boat-War5 (277): los += 2; Boat-War4 (250): range += 2; Boat-War4 (250): los += 2; player attr21 += 1 |
| 36 | Massive Catapult | Siege_Workshop (49) | 150 | 1800 Food, 900 Wood | 54,111,103 (cần 3) | 122: player attr21 += 1; nâng cấp Soldier-Catapult1 (35) → Soldier-Catapult3 (280) |
| 37 | Alchemy | Government_Center (82) | 100 | 250 Food, 200 Gold | 33,103 (cần 2) | 37: class Archer (0): attack += class 3 +1; Soldier-Catapult1 (35): attack += class 4 +1; nâng cấp Missle-Arrow (9) → Missle-Arrow-Fire (206); nâng cấp Missle-Bolt (204) → Missle-Bolt-Fire (205); nâng cấp Missle-Catapult_Stone (34) → Missle-Catapult_Stone_F (329); Soldier-Chariot2 (41): attack += class 3 +1; Soldier-Cavalry3_Arch (39): attack += class 3 +1; Sentry_Tower (199): attack += class 3 +1; Soldier-El_Archer (25): attack += class 3 +1; player attr21 += 1; Soldier-Balista (11): attack += class 3 +1; class WarBoat (22): attack += class 3 +1; Soldier-Cavalry4 (281): attack += class 3 +1; Soldier-Balista2 (279): attack += class 3 +1; Soldier-Slinger (347): attack += class 3 +1; Soldier-Catapult2 (36): attack += class 4 +1; Soldier-Catapult3 (280): attack += class 4 +1; Soldier-Balista (11): attack += class 3 +1; Soldier-Balista2 (279): attack += class 3 +1; Boat-War4 (250): attack += class 6 +1; Boat-War5 (277): attack += class 6 +1; Watch_Tower (79): attack += class 3 +1; Guard_Tower (69): attack += class 3 +1; Guard_Tower2 (278): attack += class 3 +1; Boat-War6 (360): attack += class 4 +6 |
| 38 | Advanced Horse Archer | Range1 (87) | 150 | 1750 Food, 800 Gold | 60,49,103 (cần 3) | 124: player attr21 += 1; nâng cấp Soldier-Cavalry3_Arch (39) → Soldier-Cavalry4 (281) |
| 39 | Storage Pit | - | 2 | - |  (cần 0) | 39:  |
| 40 | Leather Armor - Soldiers | Storage_Pit1 (103) | 30 | 75 Food | 39,101 (cần 2) | 40: player attr21 += 1; class Infantry (6): armor += class 4 +2; class Phalanx (28): armor += class 4 +2 |
| 41 | Leather Armor - Archers | Storage_Pit1 (103) | 30 | 100 Food | 39,101 (cần 2) | 41: player attr21 += 1; Soldier-Archer1 (4): armor += class 4 +2; class HorseArcher (36): armor += class 4 +2; class ChariotArcher (23): armor += class 4 +2; class ElephantArcher (26): armor += class 4 +2; Soldier-Archer2 (5): armor += class 4 +2; Soldier-Archer3 (6): armor += class 4 +2 |
| 42 | Leather Armor Mounted | Storage_Pit1 (103) | 30 | 125 Food | 39,101 (cần 2) | 42: player attr21 += 1; class Cavalry (12): armor += class 4 +2; class Chariot (35): armor += class 4 +2; class WarElephant (24): armor += class 4 +2 |
| 43 | Scale Armor - Soldiers | Storage_Pit1 (103) | 60 | 100 Food, 50 Gold | 40,102 (cần 2) | 43: player attr21 += 1; class Phalanx (28): armor += class 4 +2; class Infantry (6): armor += class 4 +2 |
| 44 | Scale Armor - Archers | Storage_Pit1 (103) | 60 | 125 Food, 50 Gold | 41,102 (cần 2) | 44: player attr21 += 1; Soldier-Archer1 (4): armor += class 4 +2; class ChariotArcher (23): armor += class 4 +2; class HorseArcher (36): armor += class 4 +2; class ElephantArcher (26): armor += class 4 +2; Soldier-Archer2 (5): armor += class 4 +2; Soldier-Archer3 (6): armor += class 4 +2 |
| 45 | Scale Armor - Cavalry | Storage_Pit1 (103) | 60 | 150 Food, 50 Gold | 42,102 (cần 2) | 45: player attr21 += 1; class Cavalry (12): armor += class 4 +2; class Chariot (35): armor += class 4 +2; class WarElephant (24): armor += class 4 +2 |
| 46 | Tool Working | Storage_Pit1 (103) | 40 | 100 Food | 101,39 (cần 2) | 46: player attr21 += 1; class Chariot (35): attack += class 4 +2; class WarElephant (24): attack += class 4 +0; class Infantry (6): attack += class 4 +2; class Cavalry (12): attack += class 4 +2; class Phalanx (28): attack += class 4 +2 |
| 47 | Bronze Shield | Storage_Pit1 (103) | 50 | 150 Food, 180 Gold | 102,39 (cần 2) | 47: player attr21 += 1; class Infantry (6): armor += class 3 +1; class Phalanx (28): armor += class 3 +1; class Slinger (39): armor += class 3 +1 |
| 48 | Chain Mail - Soldiers | Storage_Pit1 (103) | 75 | 125 Food, 100 Gold | 43,103 (cần 2) | 48: player attr21 += 1; class Infantry (6): armor += class 4 +2; class Phalanx (28): armor += class 4 +2 |
| 49 | Chain Mail - Archers | Storage_Pit1 (103) | 75 | 150 Food, 100 Gold | 44,103 (cần 2) | 49: player attr21 += 1; Soldier-Archer1 (4): armor += class 4 +2; Soldier-Archer2 (5): armor += class 4 +2; Soldier-Archer3 (6): armor += class 4 +2; class ChariotArcher (23): armor += class 4 +2; class ElephantArcher (26): armor += class 4 +2; class HorseArcher (36): armor += class 4 +2 |
| 50 | Chain Mail - Cavalry | Storage_Pit1 (103) | 75 | 175 Food, 100 Gold | 45,103 (cần 2) | 50: player attr21 += 1; class Chariot (35): armor += class 4 +2; class Cavalry (12): armor += class 4 +2; class WarElephant (24): armor += class 4 +2 |
| 51 | Metal Working | Storage_Pit1 (103) | 75 | 200 Food, 120 Gold | 46,102 (cần 2) | 51: player attr21 += 1; class Chariot (35): attack += class 4 +2; class WarElephant (24): attack += class 4 +0; class Infantry (6): attack += class 4 +2; class Cavalry (12): attack += class 4 +2; class Phalanx (28): attack += class 4 +2 |
| 52 | Metalurgy | Storage_Pit1 (103) | 100 | 300 Food, 180 Gold | 51,103 (cần 2) | 52: player attr21 += 1; class Infantry (6): attack += class 4 +3; class Phalanx (28): attack += class 4 +3; class Cavalry (12): attack += class 4 +3; class Chariot (35): attack += class 4 +3; class WarElephant (24): attack += class 4 +0 |
| 53 | Siege Workshop | - | 2 | - |  (cần 0) | 53: bật Soldier-Catapult1 (35) |
| 54 | Heavy Catapult | Siege_Workshop (49) | 100 | 300 Food, 250 Wood | 53,103 (cần 2) | 54: nâng cấp Soldier-Catapult1 (35) → Soldier-Catapult2 (36); player attr21 += 1 |
| 55 | Archery Range | - | 2 | - |  (cần 0) | 55: bật Soldier-Archer1 (4) |
| 56 | Improved bow | Range1 (87) | 60 | 140 Food, 80 Wood | 55,102 (cần 2) | 56: bật Soldier-Archer2 (5); player attr21 += 1 |
| 57 | Composit bow | Range1 (87) | 100 | 180 Food, 100 Wood | 56,102 (cần 2) | 57: nâng cấp Soldier-Archer2 (5) → Soldier-Archer3 (6); player attr21 += 1 |
| 58 | Balista | Siege_Workshop (49) | 0 | - | 53,103 (cần 2) | 58: bật Soldier-Balista (11) |
| 59 | Chariot Archer | Range1 (87) | 0 | - | 55,102,28 (cần 3) | 59: bật Soldier-Chariot2 (41) |
| 60 | Horse Archer | Range1 (87) | 0 | - | 55,103 (cần 2) | 60: bật Soldier-Cavalry3_Arch (39) |
| 61 | Elephant Archer | Range1 (87) | 0 | - | 55,103 (cần 2) | 61: bật Soldier-El_Archer (25) |
| 62 | Barracks | - | 2 | - |  (cần 0) | 62: bật Soldier-Inf1 (73) |
| 63 | Axe | Barracks1 (12) | 40 | 100 Food | 62,101 (cần 2) | 63: nâng cấp Soldier-Inf1 (73) → Soldier-Inf2 (74); player attr21 += 1 |
| 64 | Short Sword | Barracks1 (12) | 50 | 120 Food, 50 Gold | 63,102 (cần 2) | 64: bật Soldier-Inf3 (75); player attr21 += 1 |
| 65 | Broad Sword | Barracks1 (12) | 80 | 140 Food, 50 Gold | 64,102 (cần 2) | 65: nâng cấp Soldier-Inf3 (75) → Soldier-Inf4 (76); player attr21 += 1 |
| 66 | Long Sword | Barracks1 (12) | 90 | 160 Food, 50 Gold | 65,103 (cần 2) | 66: nâng cấp Soldier-Inf3 (75) → Soldier-Inf5 (77); player attr21 += 1 |
| 67 | Stable | - | 2 | - |  (cần 0) | 67: bật Soldier-Scout (299) |
| 68 | Chariot | Stable (101) | 0 | - | 67,102,28 (cần 3) | 68: bật Soldier-Chariot1 (40) |
| 69 | Cavalry | Stable (101) | 0 | - | 67,102 (cần 2) | 69: bật Soldier-Cavalry1 (37) |
| 70 | War Elephant | Stable (101) | 0 | - | 67,103 (cần 2) | 70: bật Soldier-Elephant (46) |
| 71 | Heavy Cavalry | Stable (101) | 90 | 350 Food, 125 Gold | 67,103 (cần 2) | 71: nâng cấp Soldier-Cavalry1 (37) → Soldier-Cavalry2 (38); player attr21 += 1 |
| 72 | Academy | - | 2 | - |  (cần 0) | 72: bật Soldier-Phal1 (93) |
| 73 | Phalanx | Academy (0) | 90 | 300 Food, 100 Gold | 72,103 (cần 2) | 73: nâng cấp Soldier-Phal1 (93) → Soldier-Phal2 (94) |
| 74 | A01, B01, F01, I01 ->Tool Age | - | 0 | - | 0,10,39,62 (cần 2) | - |
| 75 | D01, H01, J01 -> Bronze Age | - | 0 | - | 26,55,67 (cần 2) | - |
| 76 | B3, C1,D1 -> Iron Age | - | 0 | - | 17,33,53,72 (cần 2) | - |
| 77 | Legion | Barracks1 (12) | 150 | 1400 Food, 600 Gold | 66,20,103 (cần 3) | 123: player attr21 += 1; nâng cấp Soldier-Inf3 (75) → Soldier-Inf6 (282) |
| 78 | Cataphracts | Stable (101) | 150 | 2000 Food, 850 Gold | 71,52,103 (cần 3) | 126: player attr21 += 1; nâng cấp Soldier-Cavalry1 (37) → Soldier-Cavalry3 (283) |
| 79 | Centurion | Academy (0) | 150 | 1800 Food, 700 Gold | 73,113,103 (cần 3) | 25: player attr21 += 1; nâng cấp Soldier-Phal1 (93) → Soldier-Phal3 (291) |
| 80 | Irrigation | Market1 (84) | 100 | 300 Food, 100 Wood | 31,103 (cần 2) | 38: player attr36 += 75; player attr21 += 1 |
| 81 | Domestication | Market1 (84) | 40 | 200 Food, 50 Wood | 26,101 (cần 2) | 36: player attr36 += 75; player attr21 += 1 |
| 82 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 83 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 84 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 85 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 86 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 87 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 88 | TC -> Granary | - | 0 | - | 105 (cần 1) | 103: bật Granary (68) |
| 89 | TC -> Storage Pit | - | 0 | - | 105 (cần 1) | 104: bật Storage_Pit1 (103) |
| 90 | TC -> Dock | - | 0 | - | 105 (cần 1) | 102: bật Dock_1 (45) |
| 91 | TC -> Barracks | - | 0 | - | 105 (cần 1) | 101: bật Barracks1 (12) |
| 92 | Stable+Bronze Age->Academy | - | 0 | - | 102,67 (cần 2) | 74: bật Academy (0) |
| 93 | Market+Bronze Age->Govt | - | 0 | - | 102,26 (cần 2) | 76: bật Government_Center (82) |
| 94 | Granary+Tool Age->Market | - | 0 | - | 101,10 (cần 2) | 77: bật Market1 (84) |
| 95 | Barracks+Tool Age->Range | - | 0 | - | 101,62 (cần 2) | 75: bật Range1 (87) |
| 96 | Range+Bronze Age->Siege Wkshp | - | 0 | - | 102,55 (cần 2) | 78: bật Siege_Workshop (49) |
| 97 | Barracks+Tool Age->Stable | - | 0 | - | 101,62 (cần 2) | 79: bật Stable (101) |
| 98 | Market+Bronze Age->Temple | - | 0 | - | 102,26 (cần 2) | 80: bật Temple1 (104) |
| 99 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 100 | Stone Age | - | 0 | - |  (cần 0) | 94: player attr6 = 1; Town_Center1 (109): attr17 = 1; bật Man (83); bật House (70); player attr30 += 8 |
| 101 | Tool Age | Town_Center1 (109) | 120 | 500 Food | 74,100 (cần 2) | 95: player attr6 = 2; Town_Center1 (109): attr17 = 2; nâng cấp House (70) → House1 (154); player attr21 += 1; player attr30 += 8; Soldier-Scout (299): los += 2 |
| 102 | Bronze Age | Town_Center1 (109) | 140 | 800 Food | 75,101 (cần 2) | 96: player attr6 = 3; nâng cấp Dock_1 (45) → Dock_2 (133); nâng cấp Market1 (84) → Market2 (116); nâng cấp Town_Center1 (109) → Town_Center2 (71); nâng cấp Barracks1 (12) → Barracks2 (132); House (70): attr17 = 1; nâng cấp Storage_Pit1 (103) → Storage_Pit2 (105); nâng cấp Stable (101) → Stable1 (86); player attr21 += 1; player attr30 += 8; Soldier-Scout (299): los += 2 |
| 103 | Iron Age | Town_Center1 (109) | 160 | 1000 Food, 800 Gold | 76,102 (cần 2) | 97: player attr6 = 4; Town_Center1 (109): attr17 = 2; Temple1 (104): attr17 = 1; Range1 (87): attr17 = 1; Government_Center (82): attr17 = 1; Dock_1 (45): attr17 = 1; Market1 (84): attr17 = 1; Storage_Pit1 (103): attr17 = 1; Range1 (87): attr17 = 1; House (70): attr17 = 2; player attr21 += 1; Barracks1 (12): attr17 = 1; Granary (68): attr17 = 1; player attr30 += 8; Soldier-Scout (299): los += 2; nâng cấp Man (83) → Man2 (293) |
| 104 |  | Academy (0) | 0 | - | 0,0,0,0 (cần 0) | 0: bật Boat-Fishing1 (13); bật Boat-Trade1 (15) |
| 105 | Granary, Storage Pit, Barracks | - | 0 | - |  (cần 0) | 99:  |
| 106 | Balistics | Government_Center (82) | 60 | 200 Food, 50 Gold | 33,103 (cần 2) | 117: Missle-Arrow (9): targetting = 1; Missle-Bolt (204): targetting = 1; Missle-Bolt-Fire (205): targetting = 1; Missle-Arrow-Fire (206): targetting = 1; Missile-Nuke (249): targetting = 1; Missle-Boat_Stone (368): targetting = 1; player attr21 += 1; Missile-Sling_Bullet (361): targetting = 1; Missle-Catapult_Stone (34): targetting = 1; Missle-Catapult_Stone_F (329): targetting = 1 |
| 107 | Wood Working | Market1 (84) | 60 | 120 Food, 75 Wood | 26,101 (cần 2) | 106: Lumberjack (123): resource_amount += 2; Lumberjack (123): work_rate += 0.2; Soldier-Archer1 (4): range += 1; Soldier-Archer1 (4): los += 1; Soldier-Archer2 (5): range += 1; Soldier-Archer2 (5): los += 1; Soldier-Archer3 (6): range += 1; Soldier-Archer3 (6): los += 1; class HorseArcher (36): range += 1; class HorseArcher (36): los += 1; class ChariotArcher (23): range += 1; class ChariotArcher (23): los += 1; class ElephantArcher (26): range += 1; class ElephantArcher (26): los += 1; Watch_Tower (79): los += 1; Watch_Tower (79): range += 1; Sentry_Tower (199): range += 1; Sentry_Tower (199): los += 1; Guard_Tower (69): range += 1; Guard_Tower (69): los += 1; Guard_Tower2 (278): los += 1; Guard_Tower2 (278): range += 1; Boat-War1 (19): range += 1; Boat-War2 (20): range += 1; Boat-War3 (21): range += 1; Boat-War1 (19): los += 1; Boat-War2 (20): los += 1; Boat-War3 (21): los += 1; player attr21 += 1 |
| 108 | Gold Mining | Market1 (84) | 50 | 120 Food, 100 Wood | 26,101 (cần 2) | 107: Miner-Gold (251): resource_amount += 3; Miner-Gold (251): work_rate += 0.3; player attr21 += 1 |
| 109 | Stone Mining | Market1 (84) | 30 | 100 Food, 50 Stone | 26,101 (cần 2) | 108: Miner-Stone (124): resource_amount += 3; Miner-Stone (124): work_rate += 0.3; player attr21 += 1; Soldier-Slinger (347): range += 1; Soldier-Slinger (347): attack += class 3 +1; Soldier-Slinger (347): los += 1 |
| 110 | Craftmanship | Market1 (84) | 100 | 240 Food, 200 Wood | 32,103 (cần 2) | 109: player attr21 += 1; Soldier-Archer1 (4): range += 1; class HorseArcher (36): range += 1; class ChariotArcher (23): range += 1; class ElephantArcher (26): range += 1; class HorseArcher (36): los += 1; class ChariotArcher (23): los += 1; class ElephantArcher (26): los += 1; Soldier-Archer2 (5): range += 1; Soldier-Archer2 (5): los += 1; Soldier-Archer3 (6): range += 1; Soldier-Archer3 (6): los += 1; Soldier-Archer1 (4): los += 1; Lumberjack (123): resource_amount += 2; Lumberjack (123): work_rate += 0.2; Sentry_Tower (199): los += 1; Sentry_Tower (199): range += 1; Guard_Tower (69): los += 1; Guard_Tower (69): range += 1; Watch_Tower (79): range += 1; Watch_Tower (79): los += 1; Guard_Tower2 (278): los += 1; Guard_Tower2 (278): range += 1; Boat-War1 (19): range += 1; Boat-War2 (20): range += 1; Boat-War3 (21): range += 1; Boat-War1 (19): los += 1; Boat-War2 (20): los += 1; Boat-War3 (21): los += 1 |
| 111 | Siege Craft | Market1 (84) | 60 | 190 Food, 100 Stone | 109,103 (cần 2) | 110: class Civilian (4): attack += class 10 -106; Miner-Stone (124): resource_amount += 3; Miner-Stone (124): work_rate += 0.3; player attr21 += 1; Soldier-Slinger (347): attack += class 3 +1; Soldier-Slinger (347): range += 1; Soldier-Slinger (347): los += 1 |
| 112 | Architecture | Government_Center (82) | 50 | 150 Food, 175 Wood | 33,102 (cần 2) | 111: Builder (118): work_rate ×= 1.5; player attr21 += 1; class Building (3): hp ×= 1.2; class Wall (27): hp ×= 1.2; class ? (-1): attr-1 ×= 0 |
| 113 | Aristocracy | Government_Center (82) | 60 | 175 Food, 150 Gold | 33,103 (cần 2) | 112: player attr21 += 1; class Phalanx (28): speed += 0.25 |
| 114 | Writing | Government_Center (82) | 60 | 200 Food, 75 Gold | 33,102 (cần 2) | 113: player attr50 += 1; player attr21 += 1 |
| 115 | shadow gb->tc | - | 0 | - | 33 (cần 1) | 118: bật Town_Center1 (109) |
| 116 | shadow gb->wonder | - | 0 | - | 103 (cần 1) | 119: bật Wonder (276) |
| 117 | Iron Shield | Storage_Pit1 (103) | 75 | 200 Food, 320 Gold | 103,47 (cần 2) | 115: player attr21 += 1; class Infantry (6): armor += class 3 +1; class Phalanx (28): armor += class 3 +1; class Slinger (39): armor += class 3 +1 |
| 118 | Naval Ram | - | 0 | - | 0,103,5 (cần 3) | 202: bật Boat-War6 (360) |
| 119 | Medicine | Temple1 (104) | 50 | 150 Gold | 17,103 (cần 2) | 211: player attr21 += 1; player attr56 = 3; player attr56 = 3 |
| 120 | Martyrdom | Temple1 (104) | 100 | 600 Gold | 17,103 (cần 2) | 212: player attr21 += 1; player attr57 = 1 |
| 121 | Logistics | Government_Center (82) | 60 | 180 Food, 100 Gold | 33,102 (cần 2) | 200: player attr21 += 1; class Infantry (6): pop/cost(101) = -0.5; class Slinger (39): pop/cost(101) = -0.5 |
| 122 | Tower Shield | Storage_Pit1 (103) | 100 | 250 Food, 400 Gold | 103,47,117 (cần 3) | 213: player attr21 += 1; class Infantry (6): armor += class 3 +1; class Slinger (39): armor += class 3 +1; class Phalanx (28): armor += class 3 +1 |
| 123 | Slinger | - | 0 | - | 101 (cần 1) | 201: bật Soldier-Slinger (347) |
| 124 | Camel | - | 0 | - | 102 (cần 1) | 209: bật Soldier-Camel (338) |
| 125 | Armored Elephants | Stable (101) | 150 | 1000 Food, 1200 Gold | 67,70,103,117 (cần 4) | 203: player attr21 += 1; nâng cấp Soldier-Elephant (46) → Soldier-Armor_Elephant (345) |
| 126 | Heavy Chariots | Stable (101) | 150 | 800 Gold, 1200 Wood | 67,68,103,34 (cần 4) | 204: player attr21 += 1; nâng cấp Soldier-Chariot1 (40) → Soldier-Hvy_Chariot (339) |
