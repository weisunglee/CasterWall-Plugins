# 設定 Streamer.bot 忠誠點數兌換

[English](SETUP.md) · [觀眾說明](README.zh-TW.md)

CasterWall 和 Streamer.bot 需要在同一台電腦上執行。

## 1. 新增外掛

在 CasterWall 開啟「設定 → 外掛」，從清單安裝「Streamer.bot 忠誠點數兌換」。也可以[下載檔案](https://github.com/weisunglee/CasterWall-Plugins/blob/main/README.zh-TW.md#下載外掛)，再按「新增外掛」。如果畫面提示重新啟動，請重新啟動 CasterWall。

## 2. 準備 Streamer.bot

1. [下載 Streamer.bot](https://streamer.bot/downloads) 並解壓縮 ZIP。在 Windows 上執行 `Streamer.bot.exe`。
2. 用你頻道的帳號登入 Twitch。
3. 開啟 **Servers/Clients → WebSocket Server**，啟用 **Auto Start**，再按 **Start Server**。**Address** 維持 `127.0.0.1`，**Endpoint** 維持 `/`。

## 3. 連線 CasterWall

在「設定 → 外掛」選取「Streamer.bot 忠誠點數兌換」。

- 「連接埠」須和 Streamer.bot 相同，預設是 8080。
- Streamer.bot 開啟 **Authentication** 時才需要填「密碼」。
- 開啟「連線到 Streamer.bot」，狀態會變成「已連線」。

## 4. 在 Twitch 建立獎勵

為想開放的每項操作建立一個自訂獎勵，名稱照[獎勵一覽](README.zh-TW.md#獎勵一覽)填寫。需要輸入文字的獎勵，請開啟「需要觀眾輸入文字」。不必在 Streamer.bot 建立動作。

獎勵名稱須和外掛設定裡的名稱相同，英文大小寫和前後空白不影響。預設名稱的繁體中文和英文都能用。想停用某個獎勵，把設定裡的名稱清空即可。

## 5. 試試看

從 Streamer.bot 送出「顯示格號」的測試兌換，直播牆會顯示格號 3 秒。

如果沒有反應，請看「設定 → 外掛」裡的狀態。「已連線」後面會寫出上一次兌換沒有執行的原因，例如名稱不符合任何獎勵，或沒有輸入文字。如果只顯示「已連線」，請看[沒有反應？](README.zh-TW.md#沒有反應)。
