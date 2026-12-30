# token-autopsy

[English](README.md) | 繁體中文

**看清楚 AI coding agent 的 token 花到哪裡去，以及有沒有換到實際進度。**

[![ci](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml/badge.svg)](https://github.com/Ian684/token-autopsy/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/token-autopsy.svg)](https://crates.io/crates/token-autopsy)

```sh
cargo install token-autopsy       # 或從 Releases 下載執行檔（Linux、macOS、Windows）
token-autopsy demo                # 合成資料，不讀你的任何檔案
token-autopsy dashboard --demo    # 在瀏覽器打開 Web Studio
```

![Demo：profiler、浪費偵測、行為圖、Arena 與分享卡（合成資料）](docs/images/demo.gif)

**[線上 demo](https://ian684.github.io/token-autopsy/)**：用合成資料的唯讀 Web Studio，不用安裝。

## 30 秒看懂

- **問題：** Claude Code 和 Codex 做一個任務常常要花幾十萬 token。log 不會告訴你哪些 token 是浪費的，也不會告訴你換到了多少進度。
- **它做什麼：** 讀取本機的 session log，提供：
  - 每一層都加總得起來的 token 火焰圖；
  - 附證據與反證的浪費偵測；
  - 用你凍結的測試衡量進度；
  - 檢驗指示修改效果的 A/B 實驗。
- **難在哪裡：**
  - **帳務：** 各家欄位互相重疊（快取讀取、推理是輸出的子集合、累計計數器），總數仍然要對得起來。
  - **浪費規則：** 只有中間什麼都沒變時才算重複，用加鹽指紋判斷，不儲存任何 prompt 或工具輸出。
  - **實驗：** 次數不夠、沒有預先登記品質門檻、或驗收沒通過時，一律不宣稱改善。
- **怎麼驗證：** 作者自己的真實 log（見下表）、42 個合成情境、golden fixtures，以及三個作業系統上的 CI。
- **技術：** Rust、React。不需要 API key、帳號或網路。

## 真實資料上的結果

| 問題 | 結果 | 細節 |
|---|---|---|
| token 總數對不對？ | **和 ccusage 20.1.2 在每個可比較的欄位都相同**：Codex 47 天、Claude Code 14 天。 | [E1](benchmarks/results/E1-ccusage-2026-11-27.md) |
| 浪費偵測準不準？ | 「工具輸出過大」在中信心時**精確率 0.71** [0.47, 0.87]（n=17）。規則修正到 0.2 版後，剩下的 4 筆重複與失敗類發現全部確認是浪費；這 4 筆不是 held-out 資料。 | [標註](docs/research/LABELS-2026-11-29.md) |
| 會不會漏抓？ | 符合條件的 16 個 session 裡 **0 個**有漏抓 [0.00, 0.19]；之後 1 個 held-out session 也沒有。 | [召回](docs/research/LABELS-2026-11-29.md) |
| 建議真的能省 token 嗎？ | **在小任務上沒有看到節省。** 用 Claude Code 做了兩次 live A/B，每組 10 次，所有 run 都通過驗收。T03：加了規則的 token 中位數少 19.5%，但 95% 信賴區間包含 0，而且差距來自受限權限下被拒絕的工具呼叫。T11 用正常權限：−1.3%，信賴區間 −2 萬到 +1.7 萬 token。所以不宣稱節省。 | [T03](docs/research/AB-T03-2026-11-30.md)、[T11](docs/research/AB-T11-2026-11-30.md) |

**誠實說明：**
- 標註由一位 AI 輔助的標註者完成。
- 測試任務和規則是同一個作者寫的。
- 實驗工具曾經把每組只有 1 次的試跑判成「已驗證改善」。這個 bug 已經抓到並修好：現在每組至少要 5 次、而且要有通過驗收的 run，才可能得到這個判定。

## 分析你自己的 session

```sh
token-autopsy scan --agent claude --allow   # Codex 改用 --agent codex
token-autopsy dashboard
```

第一次掃描某個資料夾需要加 `--allow`，工具對該資料夾只讀不寫。從原始碼安裝與移除請看 [docs/release/INSTALL.md](docs/release/INSTALL.md)。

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
| Gemini CLI JSONL log（`--agent gemini`） | 僅合成資料驗證；尚未在真實 log 上交叉比對 |
| OpenCode JSONL log（`--agent opencode`） | 僅合成資料驗證；尚未在真實 log 上交叉比對 |
| Aider JSONL log（`--agent aider`） | 僅合成資料驗證；尚未在真實 log 上交叉比對 |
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
- `token-autopsy scan --agent codex|claude|gemini|opencode|aider`：以唯讀方式匯入本機 log。第一次掃描某資料夾需要 `--allow`。匯入是增量的：重跑不會重複計算，複製、截斷或寫到一半的檔案都能處理。
- `token-autopsy watch [--agent codex|claude|gemini|opencode|aider] [--interval 2] [--guard] [--min-cache-share 0.30] [--min-requests-for-cache 4] [--max-tokens N] [--max-cost-usd USD] [--fail-on-alert]`：持續匯入已用 `scan` 允許過的資料夾中的新行，並印出變化，Ctrl-C 停止。加上 `--guard` 後，會針對浪費發現、暖機後的快取讀取比例驟降、token 預算與 API 牌價成本上限發出不重複的警示；`--fail-on-alert` 會在觸發警示時回傳非零結束碼，方便腳本或 CI 使用。`token-autopsy dashboard --watch` 在 **Live Monitor** 頁面做同樣的事，顯示活躍與閒置的 session、不打斷工作的浪費提示，並有暫停鍵。
- `token-autopsy scan --agent air --path DIR`：匯入任何來源產生的標準 **AIR JSONL**。`token-autopsy-sdk` crate 提供 schema、轉換器 trait、writer，以及用真實匯入器驗證的 checker；見 [docs/adapters/air-jsonl.md](docs/adapters/air-jsonl.md)。
- `token-autopsy sessions` / `usage` / `projects` / `doctor`，都支援 `--json`。專案是依工作目錄的加鹽指紋分組，所以不會儲存路徑。本機 API 規格在 [crates/server/openapi.json](crates/server/openapi.json)。
- `token-autopsy data purge|rebuild|retention`：刪除 Token Autopsy 自己的資料（依日期、agent、session 或全部），一定先預覽，加 `--yes` 才真的刪；從頭重新匯入；只保留最近 N 天。你的 log 檔永遠不會被動到。
- `token-autopsy flamegraph [--session ID] [--metric total|input|input-uncached|cache-read|cache-write|output] [--format svg|text|json]`：token 火焰圖，session → turn → subagent → request。輸出前會檢查加總守恆，無法歸因的 request 會明確列出。可以試 `token-autopsy flamegraph --demo --format text`。
- `token-autopsy timeline [--session ID]`：session 時間範圍、工具實際耗時（平行的工具會合併計算，單純加總另外列出）、沒有結果的呼叫，以及閒置空檔。
- `token-autopsy usage --cost [--since DAY] [--until DAY] [--prices FILE]`：以 API 牌價估算的費用。用精確的十進位運算。未知的模型、速度、區域或 cache TTL 拆分顯示為 **N/A**，絕不猜測。內建價格只有驗證過的 Claude 價格（見 [pricing/](pricing/README.md)）。
- `token-autopsy report [--format html|json] [--out FILE]`：一個離線檔案，不含 script 與外部資源。session、turn、subagent 的 ID 預設會換成化名（`--no-redact` 可關閉）。
- `token-autopsy wrapped [--period week|month|all] [--format text|json|svg|png --out FILE]`：期間摘要與分享卡，只含彙總數字（沒有 prompt、路徑或 session ID）。可以試 `token-autopsy wrapped --demo --format png --out card.png`。`report --format csv` 輸出每個 session 一列的 CSV，儲存格經過防公式注入處理。
- `token-autopsy diagnose [--session ID] [--min-confidence low|medium|high]`：浪費發現 R01–R06（重複讀檔與重複指令、失敗迴圈、編輯來回改、context 膨脹、連續失敗）。每條發現都附證據、反證與信心依據。規則只在中間什麼都沒變時才算重複（沒有 compaction、沒有相關寫入、加鹽的結果指紋相同），資料不足時就不下判斷。在 42 個**合成**情境上精確率 1.00，只數次數的基準線是 0.26。這些情境和規則是同一個作者寫的（[細節](benchmarks/results/E2-E5-synthetic.md)）；真實資料上的標註結果見[真實資料上的結果](#真實資料上的結果)。
- `token-autopsy graph [--session ID] [--format text|json|dot]`：工具呼叫、request、檔案版本與錯誤群組構成的行為圖。每條邊都標明是觀察到的還是推論的，並附證據。也會列出**狀態循環**，也就是 session 回到之前出現過的狀態，例如改了、撤銷、又改回去（[原理](docs/algorithms/behavior-graph.md)）。
- `token-autopsy progress …`：對照你寫的驗收規格（凍結、有版本）計算進度。顯示上下界，並把 agent 自己跑的測試、你信任的 runner（`--yes`，不經 shell）和手動標記分開。會偵測退步、回報達到驗收所需的 token，並找出 R08 停滯。沒有規格就沒有百分比（[原理](docs/algorithms/progress.md)）。
- `token-autopsy prompt audit AGENTS.md`：唯讀檢查指令檔的大小、重複內容與可能的衝突（R07）。
- `token-autopsy optimize plan|apply|rollback|experiment --file AGENTS.md`：從你的浪費發現推導出的規則式指令 patch（不用模型、不用 API key）。安全與測試相關規則受保護。`plan --out-diff FILE` 可輸出最佳 Pareto patch 組合的獨立 unified diff。patch 可套用在副本上，或直接套用並可安全回滾。每個 patch 都附一個 Arena 實驗，用來確認它是否真的有用（[原理](docs/algorithms/optimizer.md)）。
- `token-autopsy benchmark plan|run|compare MANIFEST`：Agent Arena。在同一個凍結任務上比較不同策略：有種子的交錯排程、所有 run 都算進成功率分母、中位數與 IQR、bootstrap 信賴區間。免費的 **replay** runner 量測已錄下的軌跡，結論最多只到觀察到的趨勢。`token-autopsy benchmark demo` 幾秒內重播一個內附的合成實驗。要做真正的比較：先用 `benchmark register` 凍結 manifest。接著跑你自己的 agent，可以手動跑，也可以用選用的 `benchmark live … --yes`，它會依計畫每次在全新的工作資料夾啟動你的 agent CLI。`benchmark verify` 在每個工作資料夾重跑凍結的檢查，最後用 `benchmark import runs.json` 從掃描進來的 log 量測那些 session。不需要 API key；除非你對 `live` 加上 `--yes`，否則不會啟動任何模型（[原理](docs/algorithms/experiments.md)）。

![Demo 火焰圖（合成資料）](docs/images/demo-flamegraph.svg)

![Wrapped 分享卡（合成 demo 資料）](docs/images/demo-wrapped.png)

## 交叉比對

在作者自己的 log 上，Codex（47 天，含壓縮與封存的 session）與 Claude Code（14 天）的每日總量，每個可比較欄位都與 [ccusage](https://github.com/ccusage/ccusage) 20.1.2 相同。方法以及這次比對抓出的三個 bug 寫在 [benchmarks/results/E1-ccusage-2026-11-27.md](benchmarks/results/E1-ccusage-2026-11-27.md)。

## 平行呼叫如何計算

同時送出三次讀檔，在第一個結果回來前不會被判為重複讀取。若結果回來後又讀了兩次相同且未變動的內容，只有後兩次會列入估算。失敗重試也會在上下文壓縮或超出時間與事件範圍後重新計算。詳見[偵測規則](docs/algorithms/waste-rules.md)。

## 比較各模型費用

在專案根目錄執行以下指令，即可用內附的虛構費率產生離線報告。

```sh
token-autopsy report --demo --prices pricing/demo.json --out cost-demo.html
```

範例的 28 筆請求中有 24 筆可估價，其餘 4 筆缺少用量、模型名稱或價格。比較小計前，請先查看報告或 `usage --cost` 列出的估價比例。輸入欄只計未快取的部分，快取寫入合併兩種保存期限的金額。各欄獨立四捨五入。

JSON 的 `cost.model_breakdown` 列出所有模型、請求數、無法估價的原因與美元明細。如果某個模型完全無法估價，該列的 `usd` 為 null。原有的 `by_model` 仍只計入可估價的請求。

## 計算規則

- token 拆成互斥的幾部分：未快取輸入、cache read、cache write、輸出。reasoning 視為輸出的**子集**，不會另外加上去。
- 缺少的欄位是 **Unknown**，不是 0。總量顯示為 `已知值 + N 筆 unknown`。
- 重複寫入的 log、每個 content block 各寫一次的重複、串流更新，都依 request key 去重。
- Codex 的 `token_count` 若缺少有效的累計總數，且累計輸入與輸出不齊全，會改用整行紀錄的雜湊值去重，並標記 `no_cumulative_fingerprint`。完全相同的行仍會合併，但同一筆用量若以不同時間戳重送，可能重複計算。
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

## 其他作品

[Confsequence](https://github.com/Ian684/Confsequence)：在 Docker Compose、dotenv、Dockerfile 和 Python/Pydantic 之間追蹤設定值的來源，並在離線狀態下找出、驗證反例與修正。

## 授權

Apache-2.0
