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
