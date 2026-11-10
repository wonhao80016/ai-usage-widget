# Tauri v2 + WorkerW 釘桌面／always-on-top 切換：可行性查證

日期：2026-09-15
查證方式：WebSearch + WebFetch + GitHub REST API（唯讀），全程未派 subagent。

## 結論先行

- **可行，且有現成、仍在維護的先例**：`meslzy/tauri-plugin-wallpaper`（Tauri v2 插件，46 星，最後更新 2026-08-28）已經實作「釘到 WorkerW 背景層」與「pin=always-on-top」兩種模式，並提供 `attach()`/`detach()`/`pin()`/`unpin()` 四個可獨立呼叫的 API——即 D1=(c) 要求的雙模式切換。
- **最大風險不是「能不能做」，是「這條路缺乏戰場驗證」**：作者自己在 README 明寫「如果你做的不是玩具專案，建議自己在 app 裡直接寫平台邏輯，不要依賴這個 library」；repo 的自動化測試完全沒有覆蓋 attach→detach 的往返轉換；`WorkerWindowNotFound` 這種與 Windows 版本相關的 panic 在 issue #2 真實發生過。
- **點擊穿透是整個視窗層級的開關**（`set_ignore_cursor_events`），Tauri 官方確認**沒有內建局部穿透**（討論 #11507、feature request #6164 仍是 open，三年沒有實作）。局部可點擊需要自己做滑鼠座標輪詢＋動態切換，或像 wallpaper 插件一樣完全繞過 ignore_cursor_events、改用 raw input 轉發。
- **HWND 銜接點已查到具體原始碼**：`tauri::Window::hwnd()` 內部直接回傳 `windows::Win32::Foundation::HWND`，與 `windows` crate 是同一個型別，不需要轉換——這是整條 FFI 路徑裡摩擦力最低的一段。
- **Tauri v2 透明視窗在 Windows 上有多個仍開放的已知 bug**（陰影殘留、視窗邊框、白閃、拖曳時 ghost titlebar），需要在原型階段就撞一次以評估是否可接受。

**風險等級：中（Medium）**。技術路徑已被至少一個仍維護的第三方插件與其原始碼完整走過一遍，接縫（HWND 型別、SetParent 還原）查有實據；但缺乏大規模生產驗證、缺自動化回歸測試、且作者本人不建議在非玩具專案直接依賴該插件，代表使用者若採用 Tauri，大機率要**自己重寫**這段 Rust FFI（可抄該插件原始碼當範本），並自行承擔前述未測試的邊界情況。

---

## 1. 有沒有人用 Tauri 做過 WorkerW 釘桌面？

**已驗證事實**：有，且不只一個獨立先例。

| 專案 | 型態 | 星數 | 最後更新 | 做法 |
|---|---|---|---|---|
| [meslzy/tauri-plugin-wallpaper](https://github.com/meslzy/tauri-plugin-wallpaper) | 通用 Tauri v2 插件 | 46 | 2026-08-28 | WorkerW 技術，見下方原始碼 |
| [meslzy/electron-as-wallpaper](https://github.com/meslzy/electron-as-wallpaper) | 同作者的 Electron 版本（先做這個，再移植成 Tauri 插件） | 95 | 2025-01-03 | 同一套 WorkerW／input forwarding 邏輯的原型 |
| [oneincase/WallpaperEM](https://github.com/oneincase/WallpaperEM) | Tauri 2 + Rust + React 19 壁紙引擎（Steam Workshop 下載器） | 2 | 2026-09-13 | 描述為使用 Tauri 2，獨立實作 |
| [ZainGill45/TauriWallpaperChanger](https://github.com/ZainGill45/TauriWallpaperChanger) | Tauri + Rust 桌布切換工具 | 未查星數 | — | 搜尋結果中提及支援多螢幕輪替桌布 |
| [shadyueh/living-wallpaper](https://github.com/shadyueh/living-wallpaper) | 非 Tauri（原生），用 WorkerW injection 播放動態桌布 | — | — | 對照組，證明 WorkerW 技術在 Rust/C++ 生態普遍被使用 |

`tauri-plugin-wallpaper` 是唯一一個我實際讀過原始碼、確認做法與 API 設計完整可用的專案，以下第 2、4 點的證據都來自它。

**推測**：其餘專案（WallpaperEM、TauriWallpaperChanger）大機率是自行呼叫 `windows` crate 或依賴上述插件，但我沒有逐一讀它們的原始碼，不下定論。

來源：
- https://github.com/meslzy/tauri-plugin-wallpaper
- https://github.com/meslzy/electron-as-wallpaper
- https://github.com/oneincase/WallpaperEM
- https://github.com/ZainGill45/TauriWallpaperChanger
- https://github.com/shadyueh/living-wallpaper

---

## 2. `windows` crate 實際呼叫方式 ＋ HWND 銜接點

**已驗證事實**（直接讀到 `tauri-plugin-wallpaper` 與 `tauri` 本體原始碼）。

### 2.1 從 Tauri 取得 HWND

`tauri` 本體（`crates/tauri/src/window/mod.rs`，dev branch）：

```rust
use windows::Win32::Foundation::HWND;
// ...
pub fn hwnd(&self) -> crate::Result<HWND> {
  self.window.dispatcher.window_handle()
    .map_err(Into::into)
    .and_then(|handle| {
      if let raw_window_handle::RawWindowHandle::Win32(h) = handle.as_raw() {
        Ok(HWND(h.hwnd.get() as _))
      } else {
        Err(crate::Error::InvalidWindowHandle)
      }
    })
}
```

關鍵結論：`WebviewWindow::hwnd()`／`Window::hwnd()` 回傳 `tauri::Result<windows::Win32::Foundation::HWND>`——**跟 `windows` crate 是同一個型別，不需要 transmute 或轉換**。插件端直接這樣用：

```rust
let hwnd = webview_window.hwnd()?;
unsafe { WindowsAndMessaging::SetParent(hwnd, Some(worker_w))?; }
```

（來源：`src/platform/windows/attacher.rs`、`detacher.rs`）

### 2.2 找到 WorkerW（`FindWindowExA` + `SendMessageTimeoutA` + `EnumWindows`）

插件的做法（`attacher.rs`，摘錄，經 WebFetch 讀取原始碼後整理）：

```rust
// 1. 找 Progman 底下的 SHELLDLL_DefView，確認桌面殼層存在
WindowsAndMessaging::FindWindowExA(Some(progman), Some(HWND::default()), s!("SHELLDLL_DefView"), None)

// 2. 送 0x052C 訊息強迫 Progman 生出 WorkerW（Windows 內部未公開行為）
WindowsAndMessaging::SendMessageTimeoutA(progman_hwnd, 0x052C, WPARAM(0xD), LPARAM(0x1),
  WindowsAndMessaging::SMTO_NORMAL, 1000, None);

// 3. Windows 11 24H2+ 相容性：改用 EnumWindows 掃出正確的 WorkerW
WindowsAndMessaging::EnumWindows(Some(enum_window), LPARAM(&mut worker_w as *mut HWND as isize));

// 4. 把自己的視窗 SetParent 進 WorkerW
WindowsAndMessaging::SetParent(hwnd, Some(worker_w))?;
```

注意第 3 步明確是為了因應 **Windows 11 24H2 改變了 WorkerW 的建立時機/結構**而加的相容分支——這是一個具體的、已知會隨 Windows 版本漂移的地雷，插件維護者已經踩過並修過。

來源：
- https://raw.githubusercontent.com/meslzy/tauri-plugin-wallpaper/main/src/platform/windows/attacher.rs（經 WebFetch 讀取）
- https://raw.githubusercontent.com/tauri-apps/tauri/dev/crates/tauri/src/window/mod.rs（第 1681-1694 行，經 curl 直接讀取確認）

### 2.3 已知失效案例

- `tauri-plugin-wallpaper` issue #2「WorkerWindowNotFound」：Tauri v2 beta + Windows 11，`attach_window()` 在 setup 階段呼叫時 panic，作者本人指派處理，7 則討論後由回報者關閉（未確認具體修法內容）。https://github.com/meslzy/tauri-plugin-wallpaper/issues/2
- `tauri-apps/tauri` issue #13046：呼叫 `window.hwnd().unwrap()` 對子視窗（`new WebviewWindow()` 建立的）會出錯，2025-03-21 開單，關聯 PR #15508。對照上面第 2.1 節的原始碼，成因**有依據的推論**：`hwnd()` 依賴 `raw_window_handle` 拿到 `RawWindowHandle::Win32`，若視窗在原生 handle 就緒前被呼叫，或 dispatcher 尚未完成初始化，會回傳 `InvalidWindowHandle` 錯誤——這條因果我已讀過原始碼確認邏輯本身，但沒有讀到 issue 完整討論串驗證是否正是這個成因。https://github.com/tauri-apps/tauri/issues/13046

---

## 3. 點擊穿透的實際限制

**已驗證事實**：`set_ignore_cursor_events`／`setIgnoreCursorEvents` 是**整個視窗的開關**，Tauri 官方沒有內建局部穿透。

- Tauri 官方討論 [#11507](https://github.com/orgs/tauri-apps/discussions/11507)：使用者想做「視窗可接收部分事件、其餘轉發給底下視窗」，Tauri 維護者 **FabianLars** 明確回覆「尚不支援」，並指向 feature request。
- Feature request [#6164](https://github.com/tauri-apps/tauri/issues/6164)（2023-01-28 開單，**至今仍 open，無 assignee、無 PR**）：要求比照 Electron 的 `setIgnoreMouseEvents({ forward: true })` 加上 forward 選項。三年多沒有實作，代表短期內不會有官方局部穿透。
- Bug [#11461](https://github.com/tauri-apps/tauri/issues/11461)：`setIgnoreCursorEvents()` 在某些情況下不生效——整體穿透功能本身也還有已知 bug，非只是缺局部功能。

**社群實際做法**（來自搜尋結果整理，非單一權威來源）：
1. 前端監聽 `mousemove`，比對游標座標是否落在 widget 的可見範圍內，動態呼叫 `setIgnoreCursorEvents(true/false)` 切換整個視窗的穿透狀態——這是目前最常見的 workaround，缺點是有一幀延遲、且視窗仍是「單一矩形」，複雜形狀的 widget（例如你的儀表板若非純矩形）需要额外算 hit-test。
2. `tauri-plugin-wallpaper` 完全繞開 `set_ignore_cursor_events`，改用 **raw input 監聽 + `PostMessageA` 轉發**（見 `src/platform/windows/input.rs`）：註冊全域 raw input sink，把滑鼠/鍵盤事件用座標判斷後手動轉發到目標視窗的 WebView2 子視窗（`Chrome_WidgetWin_1`）。這個做法能做到「桌面有真實焦點時才轉發」等細膩控制，但複雜度遠高於方案 1，且該檔案本身有近 300 行、屬於這條路線裡摩擦力最高的部分。

**推論**：若儀表板 widget 是簡單矩形（多數桌面小工具都是），方案 1（座標輪詢＋整窗開關）足夠且實作成本低（前端幾十行 JS）；只有在你需要「桌面有焦點時 widget 本身也要能被鍵盤操作」這種進階需求時，才需要像插件一樣做 raw input 轉發。

來源：
- https://github.com/orgs/tauri-apps/discussions/11507
- https://github.com/tauri-apps/tauri/issues/6164
- https://github.com/tauri-apps/tauri/issues/11461
- https://raw.githubusercontent.com/meslzy/tauri-plugin-wallpaper/main/src/platform/windows/input.rs（經 WebFetch 讀取全文）

---

## 4. 模式切換可行性（D1=(c) 關鍵問題）

**已驗證事實**：`tauri-plugin-wallpaper` 的 `detach()` 實作確實呼叫 `SetParent(hwnd, None)` 還原：

```rust
// src/platform/windows/detacher.rs（全文，經 WebFetch 逐行讀取）
use windows::Win32::Graphics::Dwm::DWMWCP_DEFAULT;
use windows::Win32::UI::WindowsAndMessaging;

pub fn detach<R: tauri::Runtime>(webview_window: &tauri::WebviewWindow<R>) -> crate::Result<()> {
    let hwnd = webview_window.hwnd()?;
    unsafe { WindowsAndMessaging::SetParent(hwnd, None)?; }
    super::corners::set_corner_preference(hwnd, DWMWCP_DEFAULT);
    super::reattach::note_detached(webview_window.label());
    super::input::unregister_target(hwnd.0 as isize);
    Ok(())
}
```

`pin()`（`pinner.rs`，全文已讀）走完全獨立的路徑——不依賴 attach/detach 狀態，用標準 `SetWindowPos(hwnd, HWND_TOPMOST, ...)` 加上 subclass `WM_WINDOWPOSCHANGING` 來抵抗「顯示桌面」把視窗移到 (-32000,-32000)。`unpinner.rs` 我沒有逐行讀，但 API 對稱存在（`unpin()`）。

**這代表 D1=(c) 的兩個模式在這個插件的設計裡是正交的**：`attach`/`detach` 管「在不在 WorkerW 底下」，`pin`/`unpin` 管「是否 always-on-top」。你可以：
- `attach()` → 釘桌面模式
- `detach()` 還原成一般視窗，再 `pin()` → always-on-top 模式
兩者互不干擾，這正是使用者要的「切換」語意。

**有依據的推論，非完全驗證**：
- README 與原始碼**都沒有**明寫「SetParent 還原後視窗是否會有 DPI 錯亂、事件失效」等副作用——沒查到不代表不存在，只代表沒有文件化的已知問題。
- `tests/plugin.rs`（全文已讀）**沒有**任何測試涵蓋 attach→detach 或 detach→pin 的往返轉換，只測了 `detach` 對不存在 label 回錯誤、以及初始狀態預設值。也就是說**這條關鍵路徑沒有自動化回歸測試**，可靠性依賴手動測試與少量真實使用者回饋（46 星、0 個未解決 issue，但 issue 總數本來就少，樣本不足以下「已充分驗證」的結論）。
- `corners.rs` 的存在（還原 `DWMWCP_DEFAULT` 圓角）暗示作者確實處理過「SetParent 還原後視覺殘留」這類細節，屬於正面訊號，但我沒有讀該檔案全文確認具體修的是什麼問題。

**查不到**：找不到任何 GitHub issue、討論串明確描述「SetParent 還原失敗」「切換後視窗消失」這類真實災情報告——但這可能只是因為使用者基數小（46 星），沒被踩到，不是被驗證過沒問題。

來源：
- https://raw.githubusercontent.com/meslzy/tauri-plugin-wallpaper/main/src/platform/windows/detacher.rs
- https://raw.githubusercontent.com/meslzy/tauri-plugin-wallpaper/main/src/platform/windows/pinner.rs
- https://raw.githubusercontent.com/meslzy/tauri-plugin-wallpaper/main/tests/plugin.rs

---

## 5. Tauri v2 透明視窗在 Windows 的已知問題

**已驗證事實**：以下 issue 均可在 `tauri-apps/tauri` repo 搜到，多數狀態為仍開放（我未逐一確認每個的最新 open/closed 狀態，僅列出搜尋當下顯示的標題與主題）：

| Issue | 問題 |
|---|---|
| [#8308](https://github.com/tauri-apps/tauri/issues/8308) | v1→v2 行為不一致：v1 在 Windows 上 `transparent: true` 正常，v2 不透明 |
| [#8133](https://github.com/tauri-apps/tauri/issues/8133) | 透明視窗需要先觸發一次 resize 才會真的透明 |
| [#12450](https://github.com/tauri-apps/tauri/issues/12450) | `WebviewWindowBuilder::transparent` 不生效，背景顯示純白 |
| [#14515](https://github.com/tauri-apps/tauri/issues/14515) | 隱藏建立的透明視窗顯示時會白閃一下 |
| [#14764](https://github.com/tauri-apps/tauri/issues/14764) | 拖曳或切換焦點時出現「幽靈標題列背景」，與 WebView2 focus 時的預設背景有關 |
| [#9287](https://github.com/tauri-apps/tauri/issues/9287) | 背景看似透明但仍殘留邊框，影響圓角實作 |
| [#4881](https://github.com/tauri-apps/tauri/issues/4881) | Windows 上的透明度問題（較舊，2022） |

**推論**：這些 issue 分散在 2022–2026 年，代表透明視窗在 Windows 上是 Tauri 團隊持續在修但沒有根治的老問題（WebView2 本身對透明背景的支援不完整是根因之一）。對你的儀表板而言，實際影響取決於 UI 設計——如果 widget 本身有明確背景色（非全透明），觸發到的機率會比全透明疊加層低很多，但**焦點切換時的 ghost titlebar（#14764）**特別值得在原型階段優先驗證，因為 always-on-top widget 天生容易被使用者頻繁點擊觸發焦點切換。

來源：上表逐項連結。

---

## 6. 對照組：Electron 的現成方案維護狀態

**已驗證事實**：

| Repo | 星數 | 最後 commit | Open issues | 備註 |
|---|---|---|---|---|
| [robinwassen/electron-wallpaper](https://github.com/robinwassen/electron-wallpaper)（原始/主流版本） | 150 | **2020-04-07**（超過 6 年沒更新） | 7 | 未 archive，但實質已停滯 |
| [cjsewell/electron-wallpaper](https://github.com/cjsewell/electron-wallpaper)（fork） | 3 | 2020-04-07 | 0 | 停滯的 fork，比原版更不活躍 |
| [meslzy/electron-as-wallpaper](https://github.com/meslzy/electron-as-wallpaper)（同一作者的現代替代品） | 95 | 2025-01-03 | 6 | 這個才是目前實際「還活著」的 Electron 選項 |

`robinwassen/electron-wallpaper` 的 open issues 直接證實它已經跟不上現代 Electron/Node：
- 「Recompile it for current node/electron version」（要求為新版重編譯原生模組）
- 「NAPI Update」（要求遷移到 Node-API 以避免 ABI 綁死特定 Node 版本）
- 「Add detach API」（**原版从未支援模式切換回一般視窗，你要的 D1=(c) 語意在這個「現成」方案里根本不存在**）
- 「Add macOS support」「Add support for multiple screens」

**結論**：使用者原本設想的「Electron 有現成輪子」優勢，若指的是 `electron-wallpaper`（150 星、最常見的搜尋結果），**這個優勢基本不成立**——它是 native addon（node-gyp／N-API），6 年沒更新，很可能在現行 Electron/Node ABI 下要先自己修好編譯才能用，而且連「切回一般視窗」這個你需要的核心功能都沒做。真正可用的 Electron 對照組是同一位作者（meslzy）維護的 `electron-as-wallpaper`（95 星，2025-01 最後更新，本身也還是要自己接 IPC／視窗管理），維護活躍度與新鮮度上，跟他維護的 Tauri 插件基本同一水位——這代表「Electron vs Tauri 誰的現成輪子更好」這個問題上，兩邊最好的選項剛好出自同一人、同一套設計思路，Electron 並沒有明顯的成熟度優勢。

來源：
- https://github.com/robinwassen/electron-wallpaper
- https://github.com/cjsewell/electron-wallpaper
- https://github.com/meslzy/electron-as-wallpaper

---

## 事實／推論／查不到 總表

**已驗證事實**：
- `tauri-plugin-wallpaper` 存在且維護活躍（2026-08-28 最後 push），實作 attach/detach/pin/unpin 四個獨立 API。
- `tauri::Window::hwnd()` 回傳 `windows::Win32::Foundation::HWND`，與 `windows` crate 型別相同，原始碼第 1681-1694 行已讀取確認。
- `detach()` 使用 `SetParent(hwnd, None)`，`pin()` 使用獨立的 `SetWindowPos(HWND_TOPMOST)` + WNDPROC subclass，兩者正交。
- Tauri 官方（維護者 FabianLars）確認 `set_ignore_cursor_events` 無局部穿透，相關 feature request #6164 開了三年多未實作。
- `robinwassen/electron-wallpaper` 最後更新 2020-04-07，且從未支援「detach 回一般視窗」。
- Tauri v2 在 Windows 上有至少 7 個關於透明視窗的已知 issue，橫跨 2022–2026。

**有依據的推論**：
- Windows 11 24H2 相容分支（`attacher.rs` 裡的 `EnumWindows` fallback）暗示 WorkerW 建立方式曾隨 Windows 版本改變，未來版本仍可能再變。
- issue #13046 的 `hwnd()` 失敗，成因可能是呼叫時機早於原生 handle 就緒，但未讀到完整討論串證實。
- 局部點擊穿透用「座標輪詢＋整窗開關」對矩形 widget 應該夠用。

**查不到**：
- SetParent 還原（detach）後是否有 DPI 錯亂、事件失效的真實災情報告——沒有自動化測試覆蓋，也沒搜到相關 issue，樣本量不足以下結論。
- issue #13046 與 #2 的完整討論串內容與最終修法（WebFetch 對這兩個頁面回傳不完整，可能是 GitHub 頁面需要 JS 渲染評論區）。
