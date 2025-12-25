# Flow Clock

This is sample of [bevy_live_wallpaper](https://github.com/yadokani389/bevy_live_wallpaper).

![demo](https://raw.githubusercontent.com/yadokani389/flow-clock/main/media/demo.gif)

- **Run on Linux/BSD:**

```sh
cargo run --features=wayland,x11
# or
nix run github:yadokani389/flow-clock
```

- **Run on Windows:**

```sh
cargo run
```

## Configuration

- Copy `config.example.toml` to your config dir and tweak values:
  - Linux/BSD: `~/.config/komyaku-wallpaper/config.toml`
  - Windows: `~\AppData\Roaming\komyaku-wallpaper\config.toml`
