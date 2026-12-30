<p align="center"><img src=".github/assets/casterwall-icon.png" width="128" alt="CasterWall"></p>

<h1 align="center">CasterWall Plugins</h1>

English · [繁體中文](README.zh-TW.md)

[Download CasterWall](https://github.com/weisunglee/CasterWall-Releases/releases/latest) · [App source](https://github.com/weisunglee/CasterWall-Releases/tree/main/source) · [Website](https://casterwall.hannya.studio/en)

## Download plugins

Open **Settings → Plugins** to install or update from the [signed catalog](plugins-v2.json). For manual installation, download a file below, choose **Add plugin**, review its permissions, and confirm. Restart CasterWall if the plugin shows **Applies after restart**.

| Plugin | Download |
| --- | --- |
| Ad filter | [adfilter-1.0.4.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-adfilter-1.0.4/adfilter-1.0.4.cwplugin) |
| Auto chat | [autochat-1.0.2.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-autochat-1.0.2/autochat-1.0.2.cwplugin) |
| Auto join live follows | [autojoin-1.1.1.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-autojoin-1.1.1/autojoin-1.1.1.cwplugin) |
| Channel points | [points-1.0.7.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-points-1.0.7/points-1.0.7.cwplugin) |
| Streamer.bot rewards | [streamerbot-1.0.8.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-streamerbot-1.0.8/streamerbot-1.0.8.cwplugin) |
| YouTube player | [youtube-0.1.11.cwplugin](https://github.com/weisunglee/CasterWall-Plugins/releases/download/plugin-youtube-0.1.11/youtube-0.1.11.cwplugin) |

Streamers and viewers: see the [guide to the Streamer.bot rewards](source/plugins/streamerbot/README.md), with an image for your Twitch panel.

Each [release](https://github.com/weisunglee/CasterWall-Plugins/releases) has a `plugin-<id>-<version>` tag. The [source tree](source/) may include newer work.

## Build from source

Install Python 3.9 or later, Node.js 24 or later, and stable Rust. From the repository root, run

```sh
rustup target add wasm32-unknown-unknown
cd source
set -e
for dir in plugins/*; do
  id=${dir##*/}
  python3 scripts/build_release.py cargo build --locked --release --target wasm32-unknown-unknown --manifest-path "$dir/Cargo.toml" --target-dir target
  node scripts/pack-plugin.mjs "$dir" "target/wasm32-unknown-unknown/release/$id.wasm" "$id.cwplugin"
done
```

## License

The plugin source and SDK use the [MIT License](LICENSE). Copyright (c) 2026 HannyaStudio.

The CasterWall name and icon are subject to the [branding terms](https://github.com/weisunglee/CasterWall-Releases/blob/main/TRADEMARKS.md).
