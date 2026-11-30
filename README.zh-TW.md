# token-autopsy

[English](README.md) | 繁體中文

**看清楚 AI coding agent 的 token 花到哪裡去，以及有沒有換到實際進度。**

一個在本機執行的 **Claude Code** 與 **Codex CLI** session 分析工具：
- token 火焰圖，每一層的加總都對得起來；
- 浪費偵測，每一條都附證據；
- 用你自己的驗收測試衡量進度；
- A/B 實驗，不會誇大結論。

不需要 API key、不需要帳號、沒有遙測。只讀你的 log，資料不會離開你的電腦。

[![ci](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml/badge.svg)](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml)
**狀態：v0.1.1，1.0 之前的版本。** Linux x86_64、macOS arm64、Windows x86_64 的執行檔放在 [Releases](https://github.com/Ian684/token-autopsy/releases)，附 SHA256SUMS；執行檔沒有程式碼簽章。有 Rust 工具鏈的話，可以用 `cargo install token-autopsy` 從 crates.io 安裝。也可以從原始碼建置，CI 在三個作業系統上都通過。

![Demo：profiler、浪費偵測、行為圖、Arena 與分享卡（合成資料）](docs/images/demo.gif)

GIF 是用 `scripts/demo-gif/` 在 demo 資料上錄製真實執行檔的畫面。

## 一分鐘試用（合成資料，不讀你的任何檔案）

```sh
git clone https://github.com/Ian684/token-autopsy.git && cd token-autopsy
cargo run --release -p token-autopsy -- demo
cargo run --release -p token-autopsy -- dashboard --demo
```

要用 Web Studio，先建置一次：`cd apps/web && pnpm install && pnpm build`。沒建置的話，`dashboard` 只提供 API。安裝與移除請看 [docs/release/INSTALL.md](docs/release/INSTALL.md)。

分析你自己的 session：

```sh
token-autopsy scan --agent claude --allow
token-autopsy dashboard
```

Codex 請用 `--agent codex`。第一次掃描某個資料夾需要加 `--allow`；工具對該資料夾只讀不寫。

## 跟其他工具哪裡不同

和 [ccusage](https://github.com/ccusage/ccusage) 20.1.2 比較，這是在真實 log 上交叉比對過的工具。另外也在合成資料上跑過 CodeBurn 與 agentburn，並讀了 AgentPProf 論文；它們重疊得更多（浪費偵測、設定修正），比較寫在 [docs/research/RELATED_WORK.md](docs/research/RELATED_WORK.md)：

| | token-autopsy | ccusage 20.1.2（實際觀察） |
|---|---|---|
| 每日 token 總量（Claude Code、Codex） | 有，每個可比較欄位都**與 ccusage 相同**（[E1](benchmarks/results/E1-ccusage-2026-11-27.md)） | 有 |
| 歸因 | session → turn → subagent → request 的守恆樹，輸出前會檢查加總 | 未觀察到 |
| 缺值 | 記為 **unknown**，絕不顯示成 0 | 未觀察到 |
| 浪費 | 規則式發現（重複讀檔、失敗迴圈、編輯來回改…），附證據、反證、信心程度、本機標註與召回檢查 | 未觀察到 |
| 進度 | 對照你凍結的驗收規格計算 token：上下界、退步、第一次通過所需時間 | 未觀察到 |
| 指令修改 | 規則式 patch 候選，加上 A/B Arena；replay 的結論最多只到「觀察到的趨勢」 | 未觀察到 |
| 網路 | 沒有，執行檔裡也沒有網路 client（有測試把關） | 預設開啟遙測（`DO_NOT_TRACK=1` 可關閉），除非加 `--offline` 否則會線上抓價格 |

## 支援範圍

| 來源 | 狀態 |
|---|---|
| Claude Code log（`~/.claude/projects`） | 支援，有 golden test |
| Codex CLI log（`sessions`、`archived_sessions`、`.jsonl.zst`） | 支援，有 golden test，並與 ccusage 交叉比對 |
| 其他 agent | 透過標準 **AIR JSONL** 與 SDK（[docs/adapters/air-jsonl.md](docs/adapters/air-jsonl.md)） |

## Web Studio

```sh
token-autopsy dashboard --demo   # 合成資料
token-autopsy dashboard          # 你掃描進來的資料
```

`dashboard` 會印出像 `http://127.0.0.1:PORT/#token=…` 的連結。頁面包括：
- Overview（總覽）；
- Live Monitor（即時監看）；
- Sessions（重播、父 session 與 subagent session）；
- Behavior Graph（行為圖）；
- Token Profiler（token、成本、推估時間、依任務分組）；
- Waste Inspector（浪費檢查）；
- Progress Inspector（進度檢查）；
- Prompt Doctor（指令檔健檢）；
- Agent Arena（A/B 競技場）；
- Optimization Lab（最佳化實驗室）；
- Reports & Wrapped（報表與年度回顧卡）；
- Settings & Data Health（設定與資料健康度）。

介面有英文與繁體中文、淺色與深色主題，手機寬度也能用。

安全性：
- 只聽 loopback。每次 API 呼叫都要帶一組新產生的隨機 token；token 放在 URL fragment，瀏覽器不會把它送到伺服器。
- 會檢查 Host 與 Origin，不送 CORS header。設定嚴格的 CSP，沒有外部資源，UI 直接內嵌在執行檔裡。

## 指令

- `token-autopsy demo`：在記憶體中分析內附的**合成** log，不讀你的資料。
- `token-autopsy scan --agent codex|claude`：以唯讀方式匯入本機 log。第一次掃描某資料夾需要 `--allow`。匯入是增量的：重跑不會重複計算，複製、截斷或寫到一半的檔案都能處理。
- `token-autopsy watch [--agent codex|claude] [--interval 2]`：持續匯入已用 `scan` 允許過的資料夾中的新行，並印出變化，Ctrl-C 停止。`token-autopsy dashboard --watch` 在 **Live Monitor** 頁面做同樣的事，顯示活躍與閒置的 session、不打斷工作的浪費提示，並有暫停鍵。
- `token-autopsy scan --agent air --path DIR`：匯入任何來源產生的標準 **AIR JSONL**。`token-autopsy-sdk` crate 提供 schema、轉換器 trait、writer，以及用真實匯入器驗證的 checker；見 [docs/adapters/air-jsonl.md](docs/adapters/air-jsonl.md)。
- `token-autopsy sessions` / `usage` / `projects` / `doctor`，都支援 `--json`。專案是依工作目錄的加鹽指紋分組，所以不會儲存路徑。本機 API 規格在 [crates/server/openapi.json](crates/server/openapi.json)。
- `token-autopsy data purge|rebuild|retention`：刪除 Token Autopsy 自己的資料（依日期、agent、session 或全部），一定先預覽，加 `--yes` 才真的刪；從頭重新匯入；只保留最近 N 天。你的 log 檔永遠不會被動到。
- `token-autopsy flamegraph [--session ID] [--metric total|input|input-uncached|cache-read|cache-write|output] [--format svg|text|json]`：token 火焰圖，session → turn → subagent → request。輸出前會檢查加總守恆，無法歸因的 request 會明確列出。可以試 `token-autopsy flamegraph --demo --format text`。
- `token-autopsy timeline [--session ID]`：session 時間範圍、工具實際耗時（平行的工具會合併計算，單純加總另外列出）、沒有結果的呼叫，以及閒置空檔。
- `token-autopsy usage --cost [--since DAY] [--until DAY] [--prices FILE]`：以 API 牌價估算的費用。用精確的十進位運算。未知的模型、速度、區域或 cache TTL 拆分顯示為 **N/A**，絕不猜測。內建價格只有驗證過的 Claude 價格（見 [pricing/](pricing/README.md)）。
- `token-autopsy report [--format html|json] [--out FILE]`：一個離線檔案，不含 script 與外部資源。session、turn、subagent 的 ID 預設會換成化名（`--no-redact` 可關閉）。
- `token-autopsy wrapped [--period week|month|all] [--format text|json|svg|png --out FILE]`：期間摘要與分享卡，只含彙總數字（沒有 prompt、路徑或 session ID）。可以試 `token-autopsy wrapped --demo --format png --out card.png`。`report --format csv` 輸出每個 session 一列的 CSV，儲存格經過防公式注入處理。
- `token-autopsy diagnose [--session ID] [--min-confidence low|medium|high]`：浪費發現 R01–R06（重複讀檔與重複指令、失敗迴圈、編輯來回改、context 膨脹、連續失敗）。每條發現都附證據、反證與信心依據。規則只在中間什麼都沒變時才算重複（沒有 compaction、沒有相關寫入、加鹽的結果指紋相同），資料不足時就不下判斷。在 42 個**合成**情境上精確率 1.00，只數次數的基準線是 0.26。這些情境和規則是同一個作者寫的，所以真實世界的準確度還沒測（[細節](benchmarks/results/E2-E5-synthetic.md)）。
- `token-autopsy graph [--session ID] [--format text|json|dot]`：工具呼叫、request、檔案版本與錯誤群組構成的行為圖。每條邊都標明是觀察到的還是推論的，並附證據。也會列出**狀態循環**，也就是 session 回到之前出現過的狀態，例如改了、撤銷、又改回去（[原理](docs/algorithms/behavior-graph.md)）。
- `token-autopsy progress …`：對照你寫的驗收規格（凍結、有版本）計算進度。顯示上下界，並把 agent 自己跑的測試、你信任的 runner（`--yes`，不經 shell）和手動標記分開。會偵測退步、回報達到驗收所需的 token，並找出 R08 停滯。沒有規格就沒有百分比（[原理](docs/algorithms/progress.md)）。
- `token-autopsy prompt audit AGENTS.md`：唯讀檢查指令檔的大小、重複內容與可能的衝突（R07）。
- `token-autopsy optimize plan|apply|rollback|experiment --file AGENTS.md`：從你的浪費發現推導出的規則式指令 patch（不用模型、不用 API key）。安全與測試相關規則受保護。patch 可套用在副本上，或直接套用並可安全回滾。每個 patch 都附一個 Arena 實驗，用來確認它是否真的有用（[原理](docs/algorithms/optimizer.md)）。
- `token-autopsy benchmark plan|run|compare MANIFEST`：Agent Arena。在同一個凍結任務上比較不同策略：有種子的交錯排程、所有 run 都算進成功率分母、中位數與 IQR、bootstrap 信賴區間。免費的 **replay** runner 量測已錄下的軌跡，結論最多只到觀察到的趨勢。`token-autopsy benchmark demo` 幾秒內重播一個內附的合成實驗。要做真正的比較：`benchmark register` 凍結 manifest，你自己手動跑 agent，再用 `benchmark import runs.json` 從掃描進來的 log 量測那些 session。Token Autopsy 從不啟動模型，也不需要 API key（[原理](docs/algorithms/experiments.md)）。

![Demo 火焰圖（合成資料）](docs/images/demo-flamegraph.svg)

![Wrapped 分享卡（合成 demo 資料）](docs/images/demo-wrapped.png)

## 交叉比對

在作者自己的 log 上，Codex（47 天，含壓縮與封存的 session）與 Claude Code（14 天）的每日總量，每個可比較欄位都與 [ccusage](https://github.com/ccusage/ccusage) 20.1.2 相同。方法以及這次比對抓出的三個 bug 寫在 [benchmarks/results/E1-ccusage-2026-11-27.md](benchmarks/results/E1-ccusage-2026-11-27.md)。

## 計算規則

- token 拆成互斥的幾部分：未快取輸入、cache read、cache write、輸出。reasoning 視為輸出的**子集**，不會另外加上去。
- 缺少的欄位是 **Unknown**，不是 0。總量顯示為 `已知值 + N 筆 unknown`。
- 重複寫入的 log、每個 content block 各寫一次的重複、串流更新，都依 request key 去重。
- 各家的 log 格式不是穩定 API。見 [docs/adapters/observed-formats-2026-11.md](docs/adapters/observed-formats-2026-11.md)。

## 隱私

只在本機。沒有網路請求、沒有遙測、沒有帳號。資料庫只存 token 數量與事件的中繼資料，例如工具名稱和時間戳記。**不會**存 prompt、工具參數、工具輸出或 reasoning 文字，有測試把關。

## 建置

```sh
cargo build --release -p token-autopsy
./target/release/token-autopsy demo
```

從原始碼安裝與移除：[docs/release/INSTALL.md](docs/release/INSTALL.md)。Web Studio 要先建置，會內嵌進執行檔：`cd apps/web && pnpm install && pnpm build`。沒建置的話 `dashboard` 仍然提供 API。

檢查：`scripts/check.sh` 或 `scripts/check.ps1`（web：frozen-lockfile 安裝、型別檢查、測試、建置；Rust：fmt、clippy `-D warnings`、測試）。

## 授權

Apache-2.0
