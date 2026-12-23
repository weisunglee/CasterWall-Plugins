<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall Plugins</h1>

[English](README.md) · 繁體中文

[下載 CasterWall](https://github.com/weisunglee/CasterWall-Releases/releases/latest) · [主程式原始碼](https://github.com/weisunglee/CasterWall-Releases/tree/main/source) · [官方網站](https://casterwall.hannya.studio)

## 下載外掛

使用 CasterWall 0.7.2 以上版本時，可在「設定 → 外掛」從[已簽署的目錄](plugins-v2.json)安裝或更新。手動安裝時，請下載下列檔案，按「新增外掛」，檢視權限後重新啟動 CasterWall。

| 外掛 | 下載 |
| --- | --- |
| 廣告過濾 | [adfilter-1.0.3.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-adfilter-1.0.3/adfilter-1.0.3.cwplugin) |
| 自動發話 | [autochat-1.0.1.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-autochat-1.0.1/autochat-1.0.1.cwplugin) |
| 追隨開台自動加入 | [autojoin-1.1.0.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-autojoin-1.1.0/autojoin-1.1.0.cwplugin) |
| 忠誠點數 | [points-1.0.6.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-points-1.0.6/points-1.0.6.cwplugin) |
| Streamer.bot 忠誠點數兌換 | [streamerbot-1.0.6.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-streamerbot-1.0.6/streamerbot-1.0.6.cwplugin) |

每個[發布版本](https://github.com/weisunglee/CasterWall-Plugins/releases)都有獨立的 `plugin-<id>-<version>` 標籤。[原始碼](source/)可能包含較新的開發內容。部分外掛只提供二進位檔。

## 從原始碼建置

安裝 Node.js 24 以上版本與穩定版 Rust，從儲存庫根目錄執行以下命令。

```sh
rustup target add wasm32-unknown-unknown
cd source
set -e
for dir in plugins/*; do
  id=${dir##*/}
  cargo build --locked --release --target wasm32-unknown-unknown --manifest-path "$dir/Cargo.toml" --target-dir target
  node scripts/pack-plugin.mjs "$dir" "target/wasm32-unknown-unknown/release/$id.wasm" "$id.cwplugin"
done
```

## 授權條款

外掛原始碼與 SDK 採用 [MIT 授權條款](LICENSE)。Copyright (c) 2026 HannyaStudio.

CasterWall 名稱與圖示適用[品牌使用條款](https://github.com/weisunglee/CasterWall-Releases/blob/main/TRADEMARKS.md)。
