# CasterWall-Plugins

## Build from source

Install Node.js 24 or later and stable Rust. From the repository root, run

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

## License

The plugin source and SDK use the [MIT License](LICENSE). Copyright (c) 2026 HannyaStudio.
