# 需要你親手做的事（2026-11-29）

程式、文件、資料和工具都已經準備好。下面這些需要真人判斷、你的帳號或模型額度，開發 Agent 不能代做。

先做 1 和 2。兩個加起來大約一小時，不花模型額度。做完之後 README 就能寫出「在真實資料上量到的精確率」。

所有指令都在專案根目錄 `E:\Codex\agentdoctor` 執行。如果 `token-autopsy` 不在 PATH 上，改用 `.\target\release\token-autopsy.exe`。

---

## 0. 前置（一次，約 2 分鐘）

先把你的 log 匯入。只會讀取，不會修改 log：

```powershell
token-autopsy scan --agent claude --allow
token-autopsy scan --agent codex --allow
```

---

## 1. 標註浪費發現（約 30 分鐘）→ 真實精確率

> **2026-11-29 已完成第一批。** 30 筆標註由 AI 判斷、你確認，不是你獨立判斷的人工標註。結果和依此做的修正見 [docs/research/LABELS-2026-11-29.md](../research/LABELS-2026-11-29.md)。下一步是幾週後**用新的 session 再抽一批**，作為沒參與調整的驗證資料。

```powershell
token-autopsy diagnose --sample 30 --blind
```

- 會依「規則 × 信心」分層抽出 30 條還沒標註的發現。`--blind` 會藏起信心和嚴重度，避免影響你的判斷。
- 每一條都有 ID。看不懂證據時，用下面的指令看它背後的原始 log 行：
  ```powershell
  token-autopsy diagnose --explain ID --blind
  ```
  原始行只顯示在畫面上，不會存起來。
- 判斷標準：這段 token 是不是真的花在沒有進展的重複動作上？
  - 是 → `accept`
  - 不是（合理重讀、檔案其實改過、在等外部結果…）→ `reject`
  - 判斷不了 → `ignore`

```powershell
token-autopsy diagnose --mark ID=accept
token-autopsy diagnose --mark ID=reject
```

全部標完後看結果，會列出每條規則的精確率和 Wilson 95% 區間：

```powershell
token-autopsy diagnose --labels-report
```

把這個輸出貼給我（只有數字，沒有內容），我會寫進 `benchmarks/results/` 和 README。

## 2. 召回檢查（約 20 分鐘）→ 有沒有漏抓

```powershell
token-autopsy diagnose --recall-sample 10
```

- 抽出 10 個「沒有任何發現」的 session。你可以在 Web Studio（`token-autopsy dashboard` → Sessions）看它們的時間軸。
- 判斷標準：裡面有沒有明顯的浪費，例如同一個檔案沒改卻一直讀、同一個錯誤一直重跑？

```powershell
token-autopsy diagnose --review SESSION_ID=none
token-autopsy diagnose --review SESSION_ID=R01,R03
```

`none` 表示沒漏抓。若有漏抓，填上漏掉的是哪幾條規則。做完把 `--labels-report` 的輸出貼給我。

## 3. 手動 live A/B 實驗（數小時，會花模型額度）→ 證明某個改法真的省 token

工具不會自己啟動模型，所以要由你手動跑。12 個任務和全部工具都在 `benchmarks/tasks/`，說明在 [benchmarks/tasks/README.md](../../benchmarks/tasks/README.md)。

建議從一個任務開始，例如 T03：

```powershell
python benchmarks/tasks/tools/new_experiment.py T03-csv-quotes --agent claude-code --model 你用的模型 --repeats 10
```

它會產生 `benchmarks/tasks/experiments/T03-csv-quotes-ab/`，裡面的 `STEPS.md` 有逐步指令。重點如下：

1. **先登記，再跑**（順序反了，結果最多只能算「觀察到的趨勢」）：
   ```powershell
   token-autopsy benchmark register benchmarks/tasks/experiments/T03-csv-quotes-ab/manifest.json
   ```
2. `token-autopsy benchmark plan …` 會列出交錯順序，例如 A1 B1 A2 B2 B3 A3 …。照這個順序跑。
3. 每一次 run 都這樣做：
   - 先建立乾淨的工作區，再把印出的提示詞貼進一個**新的** agent session：
     ```powershell
     python benchmarks/tasks/tools/prepare.py benchmarks/tasks/experiments/T03-csv-quotes-ab --arm A --run 1 --dest C:\ta-runs
     ```
   - 讓它自己做完，不要插手。
   - 記下 session ID，加進 `runs.json`。
4. 20 次都跑完後：
   ```powershell
   token-autopsy scan --agent claude
   token-autopsy benchmark import benchmarks/tasks/experiments/T03-csv-quotes-ab/runs.json
   token-autopsy benchmark compare benchmarks/tasks/experiments/T03-csv-quotes-ab/manifest.json
   ```

**想自動跑也可以（選用）**：`benchmark live` 會依同樣的順序自動啟動你的 agent CLI，每次都用全新的工作區副本、移除 API key 等環境變數、有時間上限，在工作資料夾建立 `STOP` 檔案就會取消。跑完後它會自動配對 session，寫出 `live-runs.json`。不加 `--yes` 只會顯示計畫。例：

```powershell
token-autopsy benchmark live benchmarks/tasks/experiments/T03-csv-quotes-ab/manifest.json --task-repo benchmarks/tasks/T03-csv-quotes/repo --workdir C:	a-runs --timeout-s 900 -- claude -p
```

注意這不是沙盒：agent 以你的帳號權限執行，請只在你接受無人看管的權限設定下使用。Windows 上如果 `claude` 是 `.cmd`，要寫完整路徑。這個模式只用假 agent 測過，第一次用請先加 `--max-runs 1` 試跑。

跑失敗或中途放棄的 run 也要算進去：不要寫進 `runs.json`，它會自動記為 cancelled，仍然算在成功率的分母裡。

## 4. 發布到 crates.io（約 10 分鐘，選做）

> **2026-11-29 已完成：** 9 個 crate 都已發布 0.1.0。以下保留作為之後發新版的參考。

dry run 已經通過：9 個 crate 都能打包並各自建置，什麼都沒有上傳。

真正上傳**無法撤回**：版本只能 yank，不能刪除或重新上傳同一個版本號。所以要由你決定。

1. 到 https://crates.io 用 GitHub 登入，在 Account Settings → API Tokens 建立 token（scope 選 publish-new、publish-update）。
2. 在終端機執行下面的指令，貼上 token。token 只會存在你的電腦，不要傳給我。
   ```powershell
   cargo login
   ```
3. 執行（或告訴我「發布 crates.io」，我來執行）：
   ```powershell
   powershell -File scripts/publish-crates.ps1 -Publish
   ```

發布後，`cargo install token-autopsy` 就能安裝，README 可以加上這行。

## 5. 正式商標查詢（約 15 分鐘，選做，商業使用前才需要）

> **2026-11-29 決定不做。** 網路搜尋的結果記錄在 NAMING.md，以下保留作為參考。

網路搜尋沒找到「token autopsy」商標。需要注意的是 Autopsy® 是已註冊的數位鑑識軟體商標，細節見 [docs/release/NAMING.md](../release/NAMING.md)。

官方資料庫是互動式網頁，要你自己查：

- 台灣 TIPO：https://twtmsearch.tipo.gov.tw （第 9、42 類）
- 美國 USPTO：https://tmsearch.uspto.gov
- WIPO：https://branddb.wipo.int

---

| 項目 | 時間 | 花費 | 產出 |
|---|---|---|---|
| 1 標註 | 30 分 | 無 | 真實精確率（每條規則） |
| 2 召回 | 20 分 | 無 | 漏抓率 |
| 3 live A/B | 數小時 | 模型額度 | 第一個可宣稱的實測節省（或「沒差」，也是結果） |
| 4 crates.io | 10 分 | 無 | `cargo install` 可用 |
| 5 商標 | – | – | 決定不做 |
