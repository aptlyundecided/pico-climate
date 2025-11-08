# Project Commands

## Compile Firmware (without flashing)

```pwsh
cargo build --bin firmware -p rp235x-project-template --target thumbv8m.main-none-eabihf
```

## Build and Flash Firmware to Chip

```pwsh
cargo run -p rp235x-project-template --target thumbv8m.main-none-eabihf
```

## Check Project Health

```pwsh
cargo check --workspace
```

## Watch Sensors Crate with Bacon

```pwsh
bacon test
```

