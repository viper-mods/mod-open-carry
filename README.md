# Open Carry (No Police for Carrying Guns)

Prevents store clerks and civilians from panicking or calling 911 when you peacefully carry or hold weapons in public or inside shops. Immediately restores normal AI and law enforcement reactions if you fire a weapon, aim at a ped/clerk, attack, cause explosions, or already have a legitimate wanted level.

A [VIper](https://github.com/viper-community/viper) mod for GTA VI. Install it from the mod store
in the VIper launcher.

## Building

```sh
rustup target add x86_64-pc-windows-msvc
cargo build --release --locked
```

The DLL is `target/x86_64-pc-windows-msvc/release/viper_open_carry.dll`.

## Releasing

Bump `version` in `Cargo.toml`, add a `## v<version>` section to `CHANGELOG.md`, and merge the
change into `main` through a pull request. GitHub Actions builds and attests the DLL, and the
VIper marketplace publishes it after its checks. See
[docs/mod-repos.md](https://github.com/viper-community/viper/blob/main/docs/mod-repos.md).

Don't edit `.github/` or `CODEOWNERS`: they come from the VIper template.

## License

GPL-3.0-or-later. See `LICENSE`.

## Credits

- **deidarazika** (`@davii02_`, [Discord](https://discord.com/users/734985859191013510)) — original mod request
