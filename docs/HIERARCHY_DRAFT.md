# Bản nháp: cả ván chơi là một cây kỹ năng nhiều tầng (2026-11-30)

Bản nháp để người dùng duyệt. Khi chốt, nội dung sẽ thay §3.3 (ai điều khiển đơn vị nào), §4.3 (interface macro) và §7 (lộ trình) trong `RL_DESIGN.md`.

## 1. Ý tưởng

- **Bây giờ** RL_DESIGN có 2 tầng: macro ra lệnh, các kỹ năng micro (săn hươu, giao tranh) làm việc cụ thể.
- **Đề xuất:** cả ván là một cây kỹ năng nhiều tầng.
  - Mỗi nút là một kỹ năng có tham số, ví dụ `LênĐời(2)`.
  - Nút cha chọn kỹ năng con nào chạy, với tham số gì, giao cho nó đơn vị và tài nguyên nào.
  - Nút con chạy cho tới khi xong hoặc bị ngắt, rồi trả kết quả về cho cha.
- **Mọi nút dùng chung một khuôn (§2).** Nhờ vậy, một nút có thể là script, bộ lập kế hoạch bằng mô phỏng (như săn hươu) hay mạng RL, mà cha không cần biết.
- **Số tầng không giới hạn** (người dùng chốt 2026-11-30). Về lý thuyết cây sâu bao nhiêu cũng được; thực tế làm tới đâu tính tới đó. Các "tầng" dưới đây chỉ là ví dụ, không phải luật.
- **Kỹ năng nào cũng gọi được kỹ năng con,** kể cả kỹ năng thấp nhất. Ví dụ `SănHươu` gọi `ĐánhTrảThú` khi dân bị cắn.
- **Một kỹ năng dùng được ở bất kỳ tầng nào,** không nhất thiết là tầng ngay trên nó. Ví dụ `TrinhSát` được `KếHoạchVán`, `ThứcĂn` và `TấnCông` cùng gọi. Vì vậy các kỹ năng làm thành một đồ thị "ai được gọi ai", còn mỗi lần chạy là một cây.

Ví dụ một cây khi chạy:

```
KếHoạchVán(chiến lược)                                  tầng 3: cả ván
├── LênĐời(2)                                           tầng 2: mục tiêu
│   ├── ThứcĂn(mức food/phút)                           tầng 2: mục tiêu con
│   │   ├── TrinhSát(đơn vị, vùng)                      tầng 1: kỹ năng
│   │   ├── SănHươu(dân, con) → ĐánhTrảThú(dân)        tầng 1: bộ lập kế hoạch hiện tại
│   │   ├── SănVoi(≈5 dân, con) / CâuVoi(1 dân, BS)     tầng 1
│   │   └── HáiQuả(dân, bụi)                            tầng 1
│   ├── Gỗ(mức) → ChặtGỗ(dân, rừng), XâyBS(chỗ)
│   ├── Xây(loại, chỗ, dân)                             tầng 1
│   └── NghiênCứu(công nghệ)                            tầng 1
├── QuânĐội(thành phần, số lượng)
├── PhòngThủ(vùng) → GiaoTranh(nhóm quân)               tầng 1: micro hiện tại
└── TấnCông(vùng)  → TrinhSát(vùng), GiaoTranh(...)
```

- **Dưới cùng** là lệnh engine (`Command`), đi qua mask dùng chung (§3.4).

## 2. Khuôn chung của một kỹ năng

| phần | nội dung |
|---|---|
| tham số | do cha đặt, ví dụ `LênĐời(2)` hay `SănHươu(dân 3, con 17)` |
| nguồn lực | các đơn vị được giao; tài nguyên lấy từ kho chung |
| con | danh sách kỹ năng con được phép gọi, ở bất kỳ tầng nào; cộng lệnh engine |
| quan sát | chỉ qua fog: bản đồ niềm tin chung (§5), cộng phần riêng của kỹ năng |
| nhịp | mỗi nút quyết định theo nhịp riêng: tầng 1 khoảng 1 s; tầng cao hơn khi có con trả về hoặc có sự kiện |
| kết thúc | `Xong` / `KhôngĐược` (kèm lý do) / `Hủy` (bị cha ngắt) |
| trả về | số liệu (thịt đã nộp, thời gian, ô khám phá, ...) và **V**: ước lượng giá trị còn lại nếu chạy tiếp |
| sự kiện lên | báo cha những việc ngoài phạm vi của mình, ví dụ thấy quân địch |

Bản Rust phác thảo:

```rust
trait Skill {
    type Params;
    /// Một nhịp: ra lệnh engine, hoặc gọi/ngắt con; trả trạng thái.
    fn step(&mut self, ctx: &mut Ctx, belief: &Belief) -> Status;
    /// Cha giành lại đơn vị: dừng gọn, trả lại đơn vị.
    fn cancel(&mut self, ctx: &mut Ctx);
    /// Ước lượng giá trị còn lại (cha dùng để chia nguồn lực).
    fn value(&self, belief: &Belief) -> f32;
}
enum Status { Running, Done(Report), Failed(Reason, Report), Event(Event) }
```

## 3. Chia nguồn lực

- **Mỗi đơn vị có đúng một chủ**, là một nút trong cây. Ý tưởng `control.rs` ở §3.3 giữ nguyên, chỉ thay "Macro/Micro" bằng đường đi tới nút trong cây.
  - Cha giao đơn vị cho con; con trả lại khi kết thúc.
  - Cha giành lại được bất cứ lúc nào. Khi đó con nhận `cancel` và phải dừng gọn: ví dụ dân đang mang thịt thì nộp nốt.
- **Tài nguyên: các kỹ năng dùng chung một kho** (người dùng chốt 2026-11-30), không chia ngân sách. Mask của engine chặn việc tiêu quá số đang có. Khi hai kỹ năng cùng cần, nút cha chung gần nhất quyết định ai tiêu trước.
- **Đơn vị rảnh:** đơn vị không có chủ thuộc về nút gốc, để nút gốc giao việc lại.

## 4. Ngắt và sự kiện

| sự kiện | ai xử lý |
|---|---|
| dân bị sư tử hay thú hoang cắn | ngay trong kỹ năng đang giữ dân: nó gọi kỹ năng con `ĐánhTrảThú`; nếu không thắng nổi thì báo lên |
| thấy quân địch gần đơn vị của mình | báo lên tới nút có quyền với vùng đó, thường là `PhòngThủ` |
| mục tiêu biến mất (hươu khuất, nhà bị phá) | kỹ năng tự kết thúc `KhôngĐược`, kèm lý do |
| cha đổi kế hoạch | cha `cancel` các con không còn cần |

- Giống §3.3 hiện tại, nhưng tổng quát cho nhiều tầng: lệnh đang chạy của cha được lưu lại, và ra lại khi con trả quyền.

## 5. Bản đồ niềm tin và hai kiểu thăm dò

**Hai kiểu thăm dò** (theo người dùng):
1. **Mở fog:** chuyển ô từ chưa khám phá sang đã khám phá, để biết địa hình tĩnh (đất, nước, rừng, mỏ, đàn thú lúc thấy).
2. **Nhìn sáng:** có đơn vị đứng ở đó, ô đang được thấy, nên thông tin là mới nhất, kể cả nhà và quân địch.

**Engine đã có "ký ức" cho ô bị fog che** (`world/sight.rs`, theo `RGE_Doppleganger_Object` của bản gốc):
- Khi người chơi thôi không thấy một công trình, engine giữ một "bóng" (ghost) của nó đúng như lúc thấy lần cuối.
- Bóng chỉ mất khi ô đó được nhìn sáng lại.
- Vì vậy, nhà địch xây sau lần thấy cuối sẽ không hiện, còn nhà đã bị phá vẫn hiện bóng. Đúng như người dùng nói: mở fog không giúp thấy nhà mới của địch.

**Đề xuất: một bản đồ niềm tin dùng chung cho cả cây** (`Belief`), cập nhật mỗi nhịp, chỉ từ những gì người chơi được thấy:
- **Mỗi ô:** trạng thái fog, và **lần cuối nhìn sáng** (tick).
- **Mỗi đối tượng đã thấy** (hươu, voi, bụi quả, mỏ, nhà địch, quân địch): vị trí lần cuối thấy, lần cuối thấy lúc nào, còn bao nhiêu tài nguyên.
  - Nhà địch lấy từ bóng của engine.
- **Độ cũ** của một ô hay đối tượng = bây giờ − lần cuối thấy. Kỹ năng nào cũng đọc được.

**Kỹ năng `TrinhSát(đơn vị, vùng)`**, dùng được với mọi đơn vị di chuyển được (dân, ngựa trinh sát, artifact chiếm được). Cha dùng thông tin vào việc gì là việc của cha: tìm hươu, voi, bụi quả, hay xem nhà địch.

- **Chỉ có hai mức thưởng** (người dùng chốt 2026-11-30):
  1. **Mở fog:** ô từ chưa khám phá thành được thấy. Mức thưởng cao.
  2. **Nhìn sáng lại ô đã mở:** ô đã khám phá nhưng đang bị fog che, nay được thấy lại. Mức thưởng thấp hơn.
- Không tính độ cũ. Bản đồ niềm tin vẫn lưu lần cuối thấy để các kỹ năng khác đọc, nhưng trinh sát không dùng nó để tính thưởng.
- **Chống ăn gian** (đề xuất): trong một lần gọi `TrinhSát`, mỗi ô chỉ được thưởng một lần. Nếu không, đơn vị có thể đi ra đi vào mép tầm nhìn để ăn thưởng mức 2 mãi.
- **Tỉ lệ giữa hai mức** sẽ chọn khi làm env, bắt đầu từ mức 1 = 0,01 mỗi ô như M1a hiện tại.
- Kết thúc khi hết thời gian cha cho, khi đơn vị chết, hoặc khi cha ngắt. Trả về số ô mở fog, số ô nhìn sáng lại, và các đối tượng mới thấy.

## 6. Cài đặt và cách học

- **Mỗi nút** chọn cách cài phù hợp:
  - script, nếu luật đủ rõ (xây, nghiên cứu);
  - bộ lập kế hoạch bằng mô phỏng trên bản sao của thế giới, nếu cần tính trước vài bước (săn hươu; câu voi có lẽ cũng vậy);
  - RL, nếu cần đánh đổi khó viết thành luật (trinh sát, giao tranh, các tầng trên).
- **Học từ dưới lên:**
  - Tầng 1 học hoặc viết trước, trên env riêng (như M1a, M1b).
  - Khi học tầng trên, tầng dưới được cố định.
  - Hành động của tầng trên là (kỹ năng con, tham số, đơn vị). Phần thưởng của tầng trên là mục tiêu của chính nó, ví dụ `LênĐời(2)` thì thưởng theo thời gian lên đời.
- **Script làm thầy cho mọi tầng** (học bắt chước trước, PPO sau), như kế hoạch BC hiện tại ở §4.3.
- **Bài học từ M1b vẫn đúng:** hành động phải lặp lại nhiều lần mới có lợi thì nên gói thành một kỹ năng con kéo dài. Với cây nhiều tầng, chuyện này có sẵn.

## 7. Mạng cho cây kỹ năng (người dùng đồng ý 2026-11-30)

**Ý chính:** một mạng cho mọi kỹ năng. Phần đọc trạng thái ván dùng chung; phần ra quyết định thay đổi theo kỹ năng đang chạy và tham số của nó. "Gọi kỹ năng con" chỉ là một loại hành động. Lệnh engine cũng là kỹ năng, chỉ khác là không có con.

### 7.1 Cây khi chạy và lúc nào mạng được gọi

- Một bộ điều phối giữ cây các kỹ năng đang chạy. Mỗi kỹ năng đang chạy có tham số, các đơn vị nó giữ, và danh sách con đang chạy.
- Các con chạy song song. Ví dụ `LênĐời(2)` cho trinh sát, làm thức ăn và xây nhà cùng lúc, không phải xong cái này mới tới cái kia.
- Mạng của một kỹ năng chỉ được gọi khi có chuyện cần quyết định:
  - một con trả về (xong, không được, hoặc báo sự kiện);
  - có đơn vị rảnh;
  - tài nguyên vừa đủ cho một việc;
  - hoặc định kỳ, ví dụ mỗi 5 s.
- Mỗi lần được gọi, mạng ra một hành động, và được gọi tiếp cho tới khi chọn "chờ". Đây là vòng lặp chọn việc trong danh sách cần làm.

### 7.2 Hành động: một động từ cộng tham số

Các đầu ra nối tiếp nhau, mỗi đầu dựa trên lựa chọn của đầu trước:
1. **Động từ:** gọi một kỹ năng con trong danh sách được phép; hủy một con đang chạy; chờ; kết thúc.
   - Có mask: chỉ những con được phép, và chỉ khi đủ điều kiện. Ví dụ `NghiênCứu(Đời 2)` bị chặn tới khi có 500 food và đủ 2 nhà.
2. **Giao đơn vị:** chấm điểm từng đơn vị của mình và chọn trực tiếp những đơn vị giao cho con.
3. **Chỗ hoặc mục tiêu:** một ô trên bản đồ thô (chỗ xây), hoặc một đối tượng đã thấy (một đàn hươu).
4. **Số lượng:** ví dụ số dân cho `ThứcĂn`.

Kỹ năng thấp dùng đúng khuôn này. Động từ của nó là lệnh engine, cộng những con nó được gọi, ví dụ `SănHươu` gọi `ĐánhTrảThú`.

### 7.3 Quan sát

- **Trạng thái ván, dùng chung:**
  - các đơn vị và đối tượng đã thấy, đọc bằng attention;
  - bản đồ niềm tin (§5) dạng lưới thô: fog, đi được, nguồn thức ăn đã biết;
  - kho tài nguyên, đời, thời gian.
- **Phần riêng:** mã của kỹ năng đang chạy, cộng tham số của nó.
- **Các con đang chạy:** loại, tham số, số đơn vị, đã chạy bao lâu, và V con tự báo. Cũng đọc bằng attention, để cha thấy con nào đang ổn, con nào đang kẹt.

### 7.4 Một mạng chung, không phải mỗi kỹ năng một mạng

- Vì một kỹ năng dùng được ở bất kỳ tầng nào, kỹ năng nào cũng cần hiểu cùng một trạng thái ván. Học một lần có lợi hơn học lại cho từng kỹ năng.
- Thêm kỹ năng mới chỉ cần thêm một mã kỹ năng và một dòng trong danh sách "ai được gọi ai".
- Lúc chạy, mọi kỹ năng đang cần quyết định, ở mọi env, được gom thành một lần suy luận. CPU là nút thắt (RL_DESIGN §2), nên điều này quan trọng.
- Kỹ năng đang làm tốt bằng script hoặc bằng mô phỏng thì cứ giữ vậy, ví dụ `SănHươu`. Với cha, nó chỉ là một con nhận tham số và trả kết quả.

### 7.5 Học

- **Phần thưởng của cha** là mục tiêu của chính nó. Ví dụ `LênĐời(2)` bị trừ theo thời gian cho tới khi lên đời.
- **Cách tính phần thưởng cho cha:** cha quyết định thưa và mỗi con chạy dài, nên phần thưởng được cộng dồn suốt lúc con chạy. Mức chiết khấu tính theo số giây đã trôi qua, không theo số lần quyết định.
- **Học từ dưới lên:** khi học cha thì các con cố định, để cha không học trên một mục tiêu luôn thay đổi.
- **Script làm thầy trước.** Ví dụ script cho `LênĐời`: một danh sách điều kiện (500 food, 2 nhà); mỗi lần quyết định thì chọn điều kiện chưa đạt rẻ nhất và giao việc cho nó. Mạng học bắt chước script trước, rồi PPO.

### 7.6 Ví dụ `LênĐời(2)` khi chạy

1. Dân rảnh → `TrinhSát(dân 1)`.
2. Còn 3 dân → `ThứcĂn(3 dân)`. Bên trong, `ThứcĂn` gọi `SănHươu` hoặc `HáiQuả` tùy nguồn thức ăn đã biết.
3. Đủ gỗ → `Xây(BS, gần rừng)`.
4. `TrinhSát` báo thấy đàn hươu → cha có thể giao thêm dân cho `ThứcĂn`.
5. Đủ 2 nhà và 500 food → mask mở `NghiênCứu(Đời 2)` → cha gọi nó → xong thì `LênĐời` trả `Xong`.

## 8. Ánh xạ với những gì đã có

| đã có | vị trí trong cây |
|---|---|
| săn hươu (`hunt_group`, bộ lập kế hoạch) | tầng 1, `SănHươu`; ba lần gọi tách nhau thì như "macro giả" của env |
| M1a trinh sát (`villager_scout`) | tầng 1, `TrinhSát`; đổi phần thưởng như §5 |
| micro giao tranh (§4.1) | tầng 1, `GiaoTranh` |
| macro mạng neural (§4.3) | tách ra thành các nút tầng 2 và 3 |
| script macro có tham số (§4.2) | thầy cho tầng 2 và 3 |

**Việc đã chốt nằm ở các kỹ năng thấp:** `TrinhSát`, `ĐánhTrảThú` (sư tử), `SănVoi` và `CâuVoi`.

## 9. Người dùng đã chốt (2026-11-30)

1. Số tầng không giới hạn; làm tới đâu tính tới đó.
2. Kỹ năng thấp được gọi kỹ năng con, ví dụ `SănHươu` gọi `ĐánhTrảThú`.
3. Một kỹ năng dùng được ở bất kỳ tầng nào.
4. Trinh sát có hai mức thưởng: mở fog (cao) và nhìn sáng lại ô đã mở (thấp).
5. Tài nguyên dùng chung một kho.
6. Mạng cho cây kỹ năng như §7: phần đọc trạng thái dùng chung, phần quyết định theo kỹ năng; gọi con là một loại hành động.

Còn mở: mỗi ô chỉ thưởng một lần trong một lần gọi `TrinhSát` (§5), và tỉ lệ giữa hai mức thưởng.
