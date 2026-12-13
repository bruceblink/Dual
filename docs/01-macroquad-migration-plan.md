# Dual Macroquad 迁移开发计划

## 术语表与命名约定

| 规范名称 | English / Acronym | 本计划中的职责边界 | 不代表什么 |
| --- | --- | --- | --- |
| Java 基线客户端 | Java baseline client | 当前 Java 21 + Processing 客户端，用于行为对照、回滚和迁移期间的功能参考。 | 不代表迁移后的长期客户端。 |
| Rust 客户端 | Rust client | 使用 Rust + Macroquad 实现的 Windows 优先桌面游戏客户端。 | 不包含 Relay 服务端。 |
| Rust Relay | Rust Relay | 使用 Rust + Tokio 实现的 TCP 房间和固定帧转发服务。 | 不维护比赛权威状态。 |
| 确定性模拟器 | deterministic simulation / `dual-sim` | 不依赖窗口、渲染和网络的规则层，接收输入并产生状态快照。 | 不负责绘制、音频、窗口或 TCP。 |
| 协议 crate | protocol crate / `dual-protocol` | Rust 与 Java 之间的报文常量、编码、解码和校验规则。 | 不负责房间或玩法状态。 |
| 行为等价 | behavior parity | 相同种子和相同输入序列下，Rust 规则结果与 Java 基线保持约定一致。 | 不要求源码结构或绘制实现相同。 |
| 本地版发布 | local release | Rust 客户端覆盖演示、人机、本地双人、暂停、设置、两张场地和比赛流程后的首个发布阶段。 | 不表示联机迁移已经完成。 |

正文、代码目录和验收记录统一使用以上名称。`Dual`、Macroquad、Tokio、Processing、TCP、Relay 等固定名称保留标准拼写。

## 1. 目标与范围

本计划把当前 Java 21 + Processing 的 `Dual` 客户端逐步迁移为 Rust + Macroquad 客户端，并同时建立 Rust Relay。迁移期间保留 Java 客户端和 Java Relay 作为行为对照和回滚基线，先完成 Rust 本地版，再完成跨实现联机互操作，最后由单独的发布决定切换默认客户端。自 2026-12-12 起，`feature/macroquad-migration` 是唯一后续开发基准；不再在旧 Java 实现中扩展新功能。

目标结果：

- Rust 客户端不依赖 JVM，生成 Windows 原生可执行文件和安装包。
- Rust 规则层不依赖窗口、渲染和网络，能够独立测试和录制回放。
- Rust 客户端保留当前 60 FPS、1280×720 逻辑竞技场、16:9 缩放、演示、人机、本地双人、中央掩体、暂停、设置、比分、再战和反馈表现。
- Rust 客户端实现当前固定网络协议，并先与 Java Relay 互操作，再与 Rust Relay 互操作。
- Java 实现作为迁移期间的对照和回滚基线，不在 Rust 联机验收完成前删除。

明确不在本轮范围内：

- 不实现通用 Processing API 或 Java/Rust FFI。
- 不改变现有网络报文格式来适配 Rust。
- 不在迁移完成前重做玩法数值、战斗规则或产品定位。
- 不把 gpui-kit 作为游戏渲染层；本计划使用 Macroquad 实现游戏窗口和绘制。

## 2. 当前基线

当前仓库为 Java/Gradle 多模块项目：

- 客户端使用 Java 21、Processing 4.5.0 和 JUnit 5。
- Relay 位于 `server/`，使用 Java TCP Socket 转发固定帧。
- 当前客户端约 6,207 行主源码，约 29 个文件直接依赖 Processing 或 `App` 绘制调用。
- 当前协议包括输入、共享种子握手、握手确认、断线、回合结果和再战请求。
- 分支阶段 0 必须运行 `./gradlew test` 和 `./gradlew build` 并保存结果。

Java 基线的产品和规则文档继续有效：

- `GAME_DESIGN.md` 规定玩法和数值意图。
- `GAMEPLAY_IMPLEMENTATION_GUIDE.md` 规定输入和规则实现边界。
- `DEVELOPMENT_PLAN.md` 记录 Java 基线中的桌面试玩和发布条件。

Rust 迁移版本必须重新完成相同范围的桌面验收；headless 结果不能替代真实窗口证据。

## 3. 分支、目录与提交边界

### 3.1 分支

- 唯一后续开发基准：`origin/feature/macroquad-migration` 的最新提交。
- 开发分支：`feature/macroquad-migration`。不得自动以旧 Java 默认分支覆盖迁移分支。
- 每个阶段通过验证后立即推送到 `origin/feature/macroquad-migration`。
- 不直接修改默认分支或发布标签；最终切换须以阶段 6 验收为前提。
- Java 客户端和 Relay 在 Rust 联机验收和切换评估完成前不得删除。

### 3.2 Rust 工作区

```text
rust/
├── Cargo.toml
├── Cargo.lock
├── crates/
│   ├── dual-protocol/
│   ├── dual-sim/
│   ├── dual-client/
│   └── dual-relay/
├── fixtures/
│   ├── protocol/
│   └── replay/
└── docker-compose.integration.yml
```

`dual-client` 依赖 `dual-protocol` 和 `dual-sim`；`dual-relay` 依赖 `dual-protocol` 及网络运行时；`dual-sim` 不依赖 Macroquad、Tokio 或窗口库。

每个独立可验收切片单独提交，标题使用英文 Conventional Commit。切片必须通过适用的自动化门禁，不得包含无关修改；真实窗口尚未验证时可提交通过自动化测试的切片，但不得将整个阶段标为完成或发布。

## 4. 目标架构

### 4.1 `dual-protocol`

固定以下线格式，字节顺序和长度必须与 Java 实现一致：

- `TYPE_INPUT`：`[type][flags][uint16 aimAngle]`，总长 4 字节。
- `TYPE_START`：`[type][int32 seed]`。
- `TYPE_START_ACK`：单字节。
- `TYPE_DISCONNECT`：单字节。
- `TYPE_ROUND_RESULT`：`[type][round][winner][playerOneWins][playerTwoWins][matchComplete]`，总长 6 字节。
- `TYPE_REMATCH_REQUEST`：`[type][round][matchReset]`，总长 3 字节。

输入 flags 保持 bit 0–5 的移动和武器按键、bit 6 的 `HAS_AIM`，bit 7 必须为 0。没有有效瞄准时角度字段必须为 0；有效角度使用无符号 16 位整圈量化。

公开接口至少包括：

```rust
pub fn encode_input_frame(input: InputFrame) -> [u8; 4];
pub fn decode_input_frame(frame: &[u8]) -> Result<InputFrame, ProtocolError>;
pub fn encode_round_result(result: RoundResult) -> [u8; 6];
pub fn decode_round_result(frame: &[u8]) -> Result<RoundResult, ProtocolError>;
pub fn encode_rematch_request(request: RematchRequest) -> [u8; 3];
pub fn decode_rematch_request(frame: &[u8]) -> Result<RematchRequest, ProtocolError>;
```

使用 Java fixture 建立 byte-for-byte golden vector，覆盖正常帧、边界角度、未知 flags、错误长度、无 `HAS_AIM` 却带角度、重复结果和非法枚举值。

### 4.2 `dual-sim`

规则层使用固定帧推进和显式输入意图：

```rust
pub struct Simulation;
pub struct SimulationConfig;
pub struct PlayerInput;
pub struct PlayerState;
pub struct ArrowState;
pub struct FrameSnapshot;
pub struct MatchScore;

impl Simulation {
    pub fn new(config: SimulationConfig, seed: u64) -> Self;
    pub fn step(&mut self, inputs: [PlayerInput; 2]);
    pub fn snapshot(&self) -> FrameSnapshot;
    pub fn reset_round(&mut self);
    pub fn round_result(&self) -> Option<RoundResult>;
}
```

规则层必须保持 60 FPS、1280×720、Open 与 Central Cover、短弓、长弓、击退、破绽、蓄力、自动锁定、手动瞄准、拦截、战术事件、比分、先胜三回合、回合重置和三档 AI。AI、真人和网络玩家只能生成 `PlayerInput`，不能直接修改模拟状态。

### 4.3 `dual-client`

Macroquad 客户端负责窗口、输入、渲染、音频和网络适配：

- 默认窗口 1920×1080，可缩放；逻辑画布固定 1280×720，保持 16:9 留白。
- 固定步长模拟和渲染解耦；渲染只读取 `FrameSnapshot` 和事件。
- 失焦时清除两名本地玩家输入，并按当前规则暂停。
- TCP 接收放到后台线程或异步任务，主循环不得阻塞等待网络。
- 先实现演示、人机、本地双人、暂停、设置和结果页，再接入联机大厅。
- 使用 `assets/` 或嵌入式资源保存字体、图标和音效；资源缺失必须产生明确启动错误。

渲染模块按场地、玩家、箭矢、粒子、HUD、菜单和结果层拆分，不能修改模拟器的比分、碰撞或武器状态。

### 4.4 `dual-relay`

Rust Relay 使用 Tokio 实现 Java Relay 的行为：两人房间、5 秒握手超时、TCP_NODELAY、共享 seed、固定帧转发、断线通知、非法或截断帧关闭房间。Relay 不解析或修改玩法结果，不保存比赛权威状态。

## 5. 分阶段实施

### 阶段 0：基线冻结

创建 `feature/macroquad-migration`，运行 Java 测试和构建，保存协议字节向量、共享 seed 行为、固定输入序列、关键帧快照、最终比分和当前 Windows app-image 桌面行为。

完成条件：基线命令通过，fixture 已保存，原始 Java 文件未被修改。

### 阶段 1：Rust 工作区和协议

建立 Cargo workspace 和锁文件，实现 `dual-protocol` 的类型、编码、解码和错误边界；用 Java fixture 做 golden vector；确认 Java 回归通过。

完成条件：Rust fmt、Clippy、workspace tests 和 Java 回归通过；提交 `feat: add rust protocol workspace` 并推送。

### 阶段 2：确定性规则层

按常量/场地、输入/移动、箭矢/碰撞、武器状态、比分/回合、事件、AI/本地双人顺序实现 `dual-sim`。每一步添加规则测试，并用固定 seed 和回放输入比较 Java/Rust 的关键帧和最终结果。

完成条件：关键 Java 规则场景在 Rust 通过，至少一组完整比赛回放一致；提交 `feat: add deterministic rust simulation` 并推送。

### 阶段 3：Macroquad 本地客户端

实现固定步长循环、画布变换、键鼠输入、失焦清理、暂停、场地、玩家、箭矢、粒子、HUD、反馈、演示、模式选择、人机、本地双人、设置、音量和再战。

完成条件：Windows 真实窗口完成演示、人机先胜三回合、本地双人、中央掩体、暂停、设置、失焦恢复和再战；提交 `feat: add macroquad local client` 并推送。

### 阶段 4：Rust 本地版发布

构建 MSVC release 可执行文件和 WiX 3 安装包；安装包不得包含 JRE、JDK 或 `runtime/`；在无 `java.exe`、无 `JAVA_HOME` 的干净 Windows 环境验证安装、启动、升级和卸载。Java 客户端继续作为回滚基线。

完成条件：本地模式真实窗口验收和无 JVM 启动通过；提交 `chore: package rust windows client` 并推送。

### 阶段 5：Rust Relay 和联机

依次验证 Rust 客户端 ↔ Java Relay、Java 客户端 ↔ Rust Relay、Rust 客户端 ↔ Rust Relay；覆盖 seed、输入、结果、再战、延迟、断线、超时、重复和截断帧；使用本机 Docker 完成集成测试并记录镜像、端口、启动和清理状态。

完成条件：三种互操作组合和真实双客户端试玩通过；提交 `feat: add rust relay` 并推送。

### 阶段 6：最终切换评估

确认本地和联机真实窗口验收、固定输入回放、协议互操作、无 JVM 安装包、Computer Use 证据和 Java 回滚包全部齐全，再提交切换评估。此阶段不自动删除 Java 客户端、Java Relay 或迁移 fixture。

## 6. 验证和完成定义

Rust 每次提交前，从 `rust/` 根目录运行：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Java 回归从仓库根目录运行：

```powershell
./gradlew test
./gradlew build
```

本机 Docker 集成测试使用：

```powershell
docker compose -f rust/docker-compose.integration.yml up --build -d
cargo test --workspace
docker compose -f rust/docker-compose.integration.yml down --volumes --remove-orphans
```

Docker 不可用时集成测试标记为未完成，不用 mock 或静态 fixture 冒充通过。Computer Use 优先用于真实窗口流程；不可用时必须记录替代证据和未覆盖的窗口行为。

本迁移只有在 Rust 客户端覆盖本地和联机功能、Rust Relay 完成三种组合互操作、规则/协议/集成/Windows 安装/真实窗口证据齐全且无 JVM 安装包在干净 Windows 工作后才算完成。部分阶段必须明确标记为未完成项。

## 7. 风险与回滚

- 固定 Macroquad 和锁文件，升级单独提交并重新验证。
- Java/Rust 差异定位到第一处不同帧，不放宽断言掩盖差异。
- 固定步长设置最大补偿帧数，避免窗口卡顿无限追帧。
- 网络读取不在渲染线程执行；关键结果帧不能静默丢弃。
- 启动时检查必需资源，缺失时输出明确错误。
- Rust 发布失败时回退到 Java 客户端和 Java Relay，保留迁移分支的阶段提交。

## 8. 实施状态

### 2026-10-02

- 阶段 1 已提交并推送：Rust 协议 crate 覆盖固定帧编码、解码和 Java 格式字节向量。
- 阶段 2 已实现确定性规则基础，包括固定帧、移动、短弓、长弓、掩体、碰撞、比分、再战和三档 seeded AI。Java/Rust 固定输入回放比较仍未完成，因此阶段 2 尚未验收完成。
- 阶段 3 当前工作树包含 Macroquad 客户端基础：等比画布映射、固定步长、键鼠瞄准、AI 和本地双人输入、两种场地、暂停、失焦清理、比分与再战。演示、设置/音量、音效和完整视觉反馈仍未实现。
- Computer Use 在重置后重新初始化并盘点应用，返回的应用列表为空；运行时未提供 `computer.launch_app` 和 `listWindows`，无法绑定或截取 Macroquad 窗口。系统进程检查曾返回窗口标题 `Dual` 和 `Responding=True`，但这不能证明真实画面或鼠标/键盘流程通过。此次仅有 viewport、输入边沿和焦点事件单元测试等 headless 证据。
- Rust 验证命令：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 和 `cargo build --workspace` 均通过。协议、规则和客户端共 31 个单元测试通过。
- Docker 集成测试不适用：当前切片没有外部服务。Java Gradle 回归未在此次 Rust 切片中运行。

阶段 2 和阶段 3 保持未完成状态，直到固定输入回放及本地窗口流程按本计划完成验收。

### 2026-10-03

- 阶段 3 新增设置覆盖层：使用鼠标或 `O` 打开，以 `+`/`-` 或按钮调整 100%、50%、静音三档音量，以 `M` 或按钮静音，使用 `Escape` 或 Back 按钮返回；设置期间及关闭菜单的输入帧冻结模拟。
- `dual-sim` 在长弓首次蓄满时产生单帧 `LongbowChargeReady` 事件；客户端用独立后台音频线程尝试播放 80ms、880Hz 提示音，音量随设置变化。音频设备初始化失败时记录错误并保持静音运行。真实设备上的可听输出尚未单独验证。
- Windows 真实窗口通过 Computer Use 验证演示画面、鼠标打开设置、音量从 100% 调至 50% 和静音、返回原回合结果页。此次只验收设置交互；人机完整三回合、本地双人、暂停/恢复、两张场地和失焦恢复仍未全部完成。针对回合提示与音量文字重叠问题，设置层改用不透明遮罩。
- Rust 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 和 `cargo build --workspace` 均通过；协议、规则和客户端共 37 个单元测试通过。
- Docker 集成测试不适用：此切片没有外部服务。Java Gradle 回归未运行：未修改 Java 基线。

阶段 3 仍未完成；剩余本地窗口流程、完整反馈与真实音频输出验收保持待办。

### 2026-10-03（续）

- 阶段 2 已通过 Java/Rust 固定输入回放验收，共 538 帧：移动（180）、三回合长弓比赛（111）、短弓命中/第三次受压/弹药恢复（120）、双向箭矢拦截（7）、中央掩体吸收箭矢（12）、玩家与中央掩体碰撞（60）、短弓压力到长弓 `FINISH`（36）和蓄力 `DISRUPT`（12）。每帧对照两名玩家状态（包括短弓弹药恢复计时）、存活箭矢、玩法事件、比分与回合结果。
- 移动回放比较浮点位模式；战斗回放的位置、速度和角度使用 0.001 逻辑像素容差，以适配 Processing 三角函数查表与 Rust 浮点三角函数差异。输入帧、事件帧、玩家阶段、弹药/计时状态、箭矢数量、比分和胜负结果仍逐帧精确比较。
- 差异回放曾定位到短弓速度更新时间顺序：Java 在本帧移动时使用当前速度，移动后才衰减速度；Rust 已按相同顺序更新。`dual-sim` 现提供 90 帧战术窗口以及 `PRESSURE`、`OPENING`、`DISRUPT`、`FINISH` 和 `INTERCEPT` 事件。
- 阶段 2 完成。Rust 格式、严格 Clippy、workspace 测试、客户端 Release 构建及 Java Gradle 测试均通过。
- 阶段 3 仍未完成：还需 Macroquad 粒子与完整命中/结算反馈、演示与本地模式的完整真实窗口流程、暂停/恢复和失焦验收，以及真实音频输出验收。当前 workspace 还没有 `dual-relay` crate，阶段 5 尚未开始。

### 2026-10-03（本地客户端反馈续）

- `dual-client` 加入与 Java `StartGameState` 一致的 3、2、1 回合倒计时。倒计时期间冻结模拟和攻击输入；暂停或设置打开时冻结倒计时时钟。
- 对局 HUD 新增双方短弓弹药/恢复进度、受压计数和长弓蓄力进度；双人本地和演示模式显示双方状态，人机模式显示本地玩家状态。
- 战术提示现在显示 `PRESSURE`、`OPENING`、`DISRUPT`、`FINISH` 和 `INTERCEPT`，按事件淡出，并在结算页保留 `FINISH`。
- `dual-sim` 的只读 `FrameSnapshot` 新增逐回合统计：双方短弓和长弓发射/命中、蓄力打断、箭矢拦截和有效模拟帧。回合重置会清空统计，不影响比分或战斗规则。
- 演示模式在回合结算后保留三秒再自动开新局；失焦不再暂停演示，人机和本地双人模式仍自动暂停。
- Rust 格式检查、严格 Clippy 和工作区测试通过：客户端 24 项、模拟器 29 项、协议 5 项及 Java 回放 3 项，共 61 项。Release 构建通过。
- Computer Use 使用唯一最新 Release 实例 `rust/target/macroquad-single-ui-20261003/release/dual-client.exe` 验证窗口启动、演示运行、双方战斗 HUD，以及结算页的命中报告、有效时长、拦截数和 `FINISH` 提示；桌面进程检查确认验收期间只有该实例。截图时倒计时已结束，因此倒计时的 3、2、1 中间帧由单元测试验证。其余模式、暂停/恢复、失焦和真实音频验收仍待完成。
- 本次未修改 Java 基线，因此未运行 Gradle 回归；本地玩法切片没有外部服务，Docker 集成测试不适用。

阶段 3 仍未完成：完整人机三档、本地双人、暂停/恢复、两张场地、失焦恢复及真实音频输出还需逐项完成桌面验收；结果页视觉细节和 Windows 无 JVM 安装包也尚未验收。阶段 4 尚未开始，Rust Relay 尚未建立。

### 2026-10-03（设置界面复验）

- 使用唯一运行实例 `rust/target/macroquad-single-ui-20261003/release/dual-client.exe` 复验设置窗口；Windows 进程检查仅发现 PID 34048，路径与该最新 Release 构建一致。
- 真实窗口鼠标验收通过：音量 `100% → 50% → 100%`、静音按钮 `100% ↔ Muted`，以及 Back 返回正在运行的演示对局。
- `M` 快捷键未能验收：Computer Use 输入 `m` 后被 Windows 中文输入法显示为候选输入，设置页音量未变化；按 Escape 清除候选后继续完成鼠标验收。该结果不判定为应用快捷键故障，需在英文输入模式下补测。
- 本次只进行可恢复的设置交互，没有重启或重新编译客户端；验收结束时仍只保留该一个最新构建实例运行。

### 2026-12-12（输入行为对齐与 Rust 自动化门禁）

- 以 `a3a018c44275c2e8f666e2ef61305c25e82bd893` 为本轮基线；唯一后续开发路线调整为 Rust + Macroquad 客户端和 Rust + Tokio Relay。
- Macroquad 鼠标输入只接受逻辑竞技场内的攻击按下和新瞄准目标；离开竞技场释放鼠标蓄力，重新进入时必须重新按下。留白区域保留最近一次有效瞄准点。补齐玩家一方向键移动和玩家二 TFGH 数字瞄准，阻止设置关闭同帧触发 R 重置。
- 新增 4 项客户端回归测试。Sprite Linux x86_64 环境（Rust 1.99.1）执行格式检查、严格 Clippy、锁文件约束的 workspace 测试和 Release 构建均通过：客户端 28、协议 5、模拟器 29、Java 回放 3，共 65 项测试。
- 添加 `.github/workflows/macroquad-ci.yml`，覆盖迁移分支相关 Rust 代码推送与 PR 的格式、lint、测试和 Release 构建。GitHub Actions 实际运行结果须另行核验。
- 阶段 3 保持未完成；本次未进行真实窗口、物理音频设备和完整人机/本地双人验收。阶段 4 原生发布与阶段 5 Rust Relay/联机仍待实现。旧 Java 发布工作流未修改。

### 2026-12-12（M2 输入生命周期与回合结算）

- 上一切片的 Macroquad CI（运行 48973832365）全部通过，M1 自动化基础设施验收完成。
- 客户端隔离暂停、失焦、设置、倒计时和回合结算期间的键盘状态；恢复时仍按住的键须先释放，再重新按下。暂停切换帧清空累积时间及攻击边沿；暂停期间不接受模式、场地或 R 重置命令。失焦当帧不处理这些模式命令。手动重置在模拟推进前处理。
- 固定步长循环在产生回合结果后立即停止补帧，不再重复消费终局事件。结算页保留已结束的回合编号；演示使用 AI 1 / AI 2 标识；暂停与设置覆盖层位于结算及战术提示之上。
- 新增 5 项客户端自动化回归，其中完整模拟先胜三回合及再战的测试检查回合编号。Sprite Linux x86_64（Rust 1.99.1）格式检查、严格 Clippy、锁文件约束的工作区测试（33 客户端、5 协议、29 模拟器、3 Java 回放，共 70 项）和 Release 构建通过。
- 此切片不修改确定性模拟器、协议、战斗数值或旧 Java 实现。长弓仍采用规则层原有的释放语义：此前已蓄满的长弓收到释放输入仍会发射；未引入额外取消蓄力规则。
- M2 仍未完成：当前 Sprite 无真实窗口及物理音频设备，暂停/恢复、焦点事件、覆盖层视觉和双人键盘实际交互须桌面复验。远端新提交的 CI 结果须单独核对。

### 2026-12-12（M2 模式选择、比赛会话与 Linux 虚拟窗口验收）

- 上一切片的 Macroquad CI（运行 48974694869）全部通过。
- 新增 `match_flow.rs`：`LocalMatch` 统一持有比赛选择、确定性模拟器与 AI 输入生产者，集中处理新比赛、回合重置/推进、演示自动重启。下一回合保留比分和 AI 随机序列，整场再战重建比赛。演示使用标准 AI 难度，自动重启时以确定性递增 seed 避免反复播放完全相同的对战；原有 Java 回放 fixture 和规则不变。
- 新增 `mode_menu.rs`：`MODES / TAB` 按钮与 Tab 打开模式选择，独立选择三档 AI、本地双人、演示、开放场和中央掩体；草稿选择仅在 START / Enter 后应用，BACK / Escape 或 Tab 返回原比赛。菜单期间及开关同帧冻结模拟、倒计时和战术反馈，并隔离战斗输入。原快捷键继续有效。修复演示和双人模式的战术反馈角色标签。
- Sprite Linux x86_64（Rust 1.99.1）Rustfmt、严格 Clippy、锁文件约束的 workspace 测试和 Release 构建通过：客户端 39、协议 5、模拟器 29、Java 回放 3，共 76 项，新增 6 项自动化测试。
- 使用 Xvfb 1920×1080×24、Mesa 软件渲染、xdotool、Pillow 截图验收实际 Linux Release 窗口（1280×720）。已人工检查截图：菜单默认选择、选择本地双人/中央掩体、取消恢复原演示、重新打开恢复原选择、确认进入本地双人/中央掩体、倒计时结束、暂停打开菜单并取消仍处于暂停；开放场本地双人中长弓命中后 1:0 → 2:0 → 3:0，第三回合结算显示 MATCH COMPLETE，再战回到 ROUND 1 / 0:0。验收截图与复跑说明见 [Linux 虚拟窗口验收](acceptance/macroquad/2026-12-12.md)。
- M2 尚未完成：虚拟窗口不替代 macOS/Windows 实机、物理音频、真实系统焦点切换、人机三档完整对局及双人同时操作验收；当前环境音频设备缺失，客户端正确降级为静音。M3 架构拆分已开始但不提前标为验收完成。

### 2026-12-12（M2 长弓战斗反馈与音频管线）

- 上一切片的 Macroquad CI（运行 48976087829）全部通过。
- 新增 aim_feedback.rs，使用模拟器快照、原有 520 逻辑像素锁定范围和同一掩体圆形路径检测，绘制可见目标锁定环、遮挡准星、有限预瞄线、蓄力进度环、战术机会和破绽状态反馈。预瞄止于墙面或竞技场边界。发射粒子使用快照瞄准角，不再按出生阵营硬编码方向。
- 音频新增 8 类事件提示（短弓、长弓、蓄满、命中、拦截、掩体、打断、致命），保留 Java 880 Hz / 80 ms 蓄力提示。新增提示为本轮原创合成音，不含外部音频资产。每个模拟帧最多选择一个优先级最高的提示；命令队列容量 4、播放源上限 2、命令过期阈值 150 ms。静音、暂停、设置、模式菜单和手动重置边界废弃旧命令。音频线程不阻塞游戏主循环。
- Rustfmt、严格 Clippy、锁文件约束的 workspace 测试及 Release 构建通过：客户端 46、协议 5、模拟器 29、Java 回放 3，共 83 项（新增 7 项）。
- 通过 Linux Xvfb 窗口目视核查开放场蓄力/蓄满、掩体遮挡和手动瞄准。通过独立 PulseAudio 虚拟设备采集实际 PCM，正常音量峰值 23040、RMS 2968.69，静音峰值 0、RMS 0.00。详见 [战斗反馈与虚拟音频验收](acceptance/macroquad/2026-12-12-feedback.md)。
- M2 尚未完成：致命轨迹与定格、命中停顿、三档人机完整对局、双人同时输入、真实系统焦点、macOS/Windows 及物理音频待验收。当前软件音频验证不替代真实设备。未改变模拟规则、数值、网络协议或 Java 历史基线。

### 2026-12-12（M2 致命命中、定格与结算过渡）

- 上一切片的 Macroquad CI（运行 48978042036）全部通过。
- 规则层新增只读 LethalHitSnapshot，长弓各组件保留原始发射位置；实际碰撞确认前记录命中位置、目标位置和双方身份。每个攻击方最多一条命中快照，双杀保留双方信息且原胜负规则不变。终局保留数据，重置清除。未改变原离散碰撞算法、规则数值、事件类型或网络协议。
- 新增客户端 combat_feedback.rs，独立表现时钟采用 Java 基线的 12/60 秒致命定格、18/60 秒结果轨迹淡出、4/60 秒拦截停顿与 3/60 秒蓄力打断停顿。多个停顿取最长，致命优先；停止期间不推进模拟、不累计补帧，暂停与菜单冻结表现时钟。定格结束后才展示已由模拟器确认的比分与结果；普通击杀标记 LETHAL HIT，仅对应获胜方的确认战术事件标记 FINISH。
- 粒子在定格与结果页按表现时间独立衰减，不重复消费模拟事件；有意命中停顿期间保留短弓输入边沿，恢复后仅投递一次，暂停/重置仍清空输入。
- 最终 Rustfmt、严格 Clippy、workspace tests、Release 构建全部通过：客户端 51、协议 5、模拟器 30、Java 回放 3，共 89 项，新增 6 项自动化测试。Linux Xvfb 实际窗口捕获并核查致命定格、比分更新、淡出和下一回合。此前模式选择/三回合和虚拟 PCM 回归脚本也成功运行。详见 [致命轨迹与结算过渡验收](acceptance/macroquad/2026-12-12-lethal.md)。
- M2 继续验收：拦截/打断停顿真实窗口时序、三档人机完整对局、双人同时输入、真实系统焦点、macOS/Windows 实机、物理音频及联机表现同步仍有待覆盖。不提前标记 M2/M3 完成。

### 2026-12-13（M2 双人输入与焦点验证，M3 输入模块拆分）

- 上一切片的 Macroquad CI（运行 48985847669）全部通过。
- 新增 local_input.rs，集中窗口事件、可信键盘状态、两名本地玩家的键位映射、鼠标及短弓边沿缓冲；失焦清空按键，忽略恢复后的孤立自动重复事件，并阻止失焦期间的界面命令。主循环只采样并消费 PlayerInput，保留既有战斗规则和协议。
- 新增三项输入回归测试及一项完整 AI 比赛矩阵测试。三档 AI × 两种竞技场，共六场、20 回合完整先胜三回合比赛通过；使用确定性控制器代替人工输入，核查比分、终局冻结、回合推进与再战，不能视为人工人机试玩或难度平衡验收。
- 在 Linux Xvfb 实际 Release 窗口用 xdotool、独立 xmessage 窗口及截图像素断言，验证两名玩家同时反向移动、同时短弓发射（各消耗一支弹药）、失焦自动暂停、暂停画面稳定、恢复后旧键不移动及重新按键后双人正常移动。
- Rustfmt、严格 Clippy、锁文件约束 workspace tests 与 Release build 全部通过：客户端 55、协议 5、模拟器 30、Java 回放 3，共 93 项。复跑脚本和截图见 [双人输入、焦点恢复与 AI 比赛验收](acceptance/macroquad/2026-12-13-input.md)。
- M2/M3 仍未整体验收完成：macOS/Windows 实机、物理音频、人工三档人机试玩、拦截/打断真实窗口时序以及其他窗口系统焦点语义仍须验证。未修改默认分支、Java 基线或联机协议。

### 2026-12-13（M3-1 固定步长、视口与快照渲染拆分）

- 基线 71bc5dac9240db344c6bf21f37d945f1f6e096a0，Macroquad CI 49041573835 全部通过。M2 核心本地功能已实现，未完成实机门禁继续保留。
- 新增 frame_clock.rs、renderer.rs、viewport.rs；主循环由 1227 行减至 391 行。渲染器仅接收快照和只读表现状态，不接收 Simulation。调度器独立管理 60 Hz 固定步长、八步追帧上限、暂停/命中停顿/终局的时间债务清理，保持原本地规则时序。
- 自动化门禁全通过：客户端 58、协议 5、模拟器 30、Java 回放 3，共 96 项。四套 Linux Release 窗口回归脚本成功运行；输入像素与虚拟 PCM 断言通过，关键模式、结算、致命过渡和预瞄截图已人工抽查。详见 [M3-1 验收记录](acceptance/macroquad/2026-12-13-m3.md)。
- 本次采用独立分支及 PR，目标为 feature/macroquad-migration；CI 通过前不合并。M3 下一步收敛比赛运行时、覆盖层状态和统一重置路径，为 M4 联机接入提供输入/模拟/表现边界。

### 2026-12-13（M3-2 客户端运行时与命令边界）

- 基线 1c31810eda2e6973d182c2acf50754ad9cf5bd08；PR #2 及合并后 Macroquad CI 49042630323 通过。
- 新增 runtime.rs 与 window_ui.rs；ClientRuntime 集中持有比赛生命周期、互斥设置/模式覆盖层、独立暂停、输入与表现时钟，所有重置共享统一清理路径；窗口只负责采样、推进、读取只读渲染视图。main.rs 从 391 行缩减到 70 行。
- RuntimeAudio 输出端口支持无设备测试；命令消费使用与战斗输入一致的可信物理帧，并在运行时再次验证命令权限。保留确定性模拟、比赛规则与协议。
- 本地 102 项 Rust 测试、Rustfmt、严格 Clippy、Release build 全部通过；四套 Linux 窗口脚本及像素/PCM 断言通过，关键截图已人工抽查。见 [M3-2 验收](acceptance/macroquad/2026-12-13-m32.md)。
- 独立 PR 目标仍为 feature/macroquad-migration；通过远端 CI 后合并。下一步明确本地与网络会话输入/帧结果边界，随后进入 M4。M2 剩余实机验收继续保留。
