# W25Q128 Integration De-Risking Plan

This playbook documents the anticipated challenges when integrating the Winbond W25Q128 flash via `flash-store` and the concrete actions to address them ahead of Monday’s bring-up session.

## Checklist Overview

- [x] SPI bus bring-up validated with the actual HAL implementation.
- [ ] Delay provider confirmed to satisfy `DelayNs`.
- [ ] Ownership and concurrency strategy for `FlashStore` decided.
- [ ] Application-level error handling mapped out.
- [ ] Buffer sizing strategy established for chunked reads/writes.
- [ ] Storage layout ensures erase-aligned ranges.
- [ ] Shared peripheral/concurrency risks mitigated.
- [ ] Platform configuration (features, timing) confirmed.

## Risk Items and Mitigation Strategies

### 1. SPI Bus Bring-Up

- **Risk**: The MCU HAL might not expose `embedded_hal::spi::SpiBus<u8>` directly; CPOL/CPHA or chip-select wiring may differ from defaults.
- **Mitigation**:
  - Inventory available SPI traits in the HAL (`SpiBus`, `SpiBusFlush`, etc.) and identify any wrapper needed.
  - Prototype CS toggling logic with a logic analyzer or LED stub before soldering.
  - Document the exact SPI mode (Mode 0 for W25Q128) and max frequency usable at 3.3 V; enforce via HAL configuration.
- **Verification Step**: Build a minimal `main.rs` that issues the JEDEC ID command and print/log the ID before integrating `FlashStore`.
- **Status Update**: Reviewed `rp235x-hal` v0.3.0 documentation—`hal::spi::Spi` implements `embedded_hal::spi::SpiBus<u8>` and `SpiDevice` out of the box, so no adapter layer is required. Chip-select GPIOs can be converted via `into_push_pull_output()` which satisfies `OutputPin`.

### 2. Delay Provider Availability

- **Risk**: `W25Q128Controller` requires a `DelayNs`; some HALs provide only millisecond delays or demand `&mut` ownership that conflicts with other code.
- **Mitigation**:
  - Identify which timer or systick delay type meets `DelayNs`.
  - If only blocking delays exist, wrap them in a struct implementing `DelayNs` (e.g., convert microseconds to nanoseconds).
  - Ensure the delay object’s lifetime matches the SPI controller’s lifetime to avoid borrow checker issues.
- **Verification Step**: Write a small test harness to invoke `delay.delay_ns(1_000)` and verify it compiles and doesn’t conflict with existing tasks.
- **Status Update**: This piece was handled, library verified, delay piece ownership modified.

### 3. Ownership Model for `FlashStore`

- **Risk**: `FlashStore` owns the controller and expects exclusive `&mut` access; multitasking frameworks might require shared ownership.
- **Mitigation**:
  - Decide early whether the flash will be accessed from a single task/thread.
  - For RTIC/embassy, plan resource access (mutex, channel) so only one borrower mutates the store at a time.
  - Document the lifetime/ownership diagram in your integration notebook.
- **Verification Step**: Sketch `main.rs` scaffolding that constructs `FlashStore` once and shares references according to the plan; ensure it type-checks.
- **Status Update**: Current firmware instantiates `FlashStore` as a stack-local `let mut` and only borrows it via short-lived `controller_mut()` calls, so Rust enforces a single mutable owner; no concurrent mutation path exists yet.

### 4. Error Handling Path

- **Risk**: `FlashStoreError<FlashError<...>>` can be verbose; without a plan, logging or propagating errors becomes noisy.
- **Mitigation**:
  - Define an application-level error enum or wrapper that normalizes flash errors (e.g., `enum AppError { Flash(FlashStoreError<_>), ... }`).
  - Decide whether to log via RTT/semihosting or to expose LEDs when critical flash errors occur.
  - Draft helper functions (`log_flash_error`) to reduce boilerplate.
- **Verification Step**: Implement the conversion logic now and compile it alongside a stub `main.rs`.
- **Status Update**: Implemented `firmware/src/error.rs` providing `AppError`, `ErrorReporter`, and structured severity mapping; `main.rs` now routes flash failures through the reporter so logs stay concise and future LED signaling can hook in without further API churn.

### 5. Buffer Management for Chunked Access

- **Risk**: `ChunkReader::next` reads up to `min(chunk_size, buf.len())`; passing undersized buffers will result in partial reads that must be looped.
- **Mitigation**:
  - Determine maximum buffer size available in RAM for flash transfers and codify it as a constant.
  - Create utility functions that abstract the looping so application code does not forget to aggregate partial reads.
  - Consider using statically allocated buffers if running in `no_std` without allocator.
- **Verification Step**: Write a unit test (or integration test) exercising chunked reads with smaller buffers to confirm logic works as expected.
- **Status Update**: Added `FlashStore::stream_chunks` to centralize chunk iteration and introduced a test covering undersized buffers, ensuring partial reads are handled without data loss.

### 6. Erase Alignment Discipline

- **Risk**: `erase_range` enforces sector alignment; higher-level storage routines must align their regions or face runtime errors.
- **Mitigation**:
  - Define sector/page constants in `main.rs` (pulled from `flash_store.controller().sector_size()` at init).
  - Build helper functions that round addresses/lengths to sector boundaries before calling erase/write.
  - Document the storage layout (e.g., configuration region, firmware image slots) with explicit addresses.
  - Add unit tests covering alignment math and runtime guards that fail fast on misconfiguration.
- **Verification Step**: Create a small in-app test that attempts an intentionally misaligned erase and confirm you handle the returned `InvalidAlignment` cleanly.
- **Status Update**: Landed `firmware/src/flash.rs` with `FlashGeometry`/`SectorRange` helpers, alignment rounding utilities, and unit tests. Firmware now logs geometry, derives scratch ranges through the helpers, and validates alignment before attempting an erase, so off-by-one layouts surface at boot instead of mid-operation.

### 7. Shared Peripheral / Concurrency Risks

- **Risk**: If SPI is shared with other sensors or drivers, contention or interrupt-driven CS toggles can corrupt flash operations.
- **Mitigation**:
  - Audit the board for SPI-sharing components; plan a bus mutex or guard around flash operations.
  - Disable conflicting interrupts during flash writes/erase if the HAL cannot guarantee atomic transactions.
  - Schedule flash operations during low-activity windows if using an RTOS.
- **Verification Step**: Simulate contention (e.g., queue back-to-back flash requests while another task uses SPI) in a test build to ensure the guard works.
- **Status Update**: MVP design dedicates the SPI channel to the flash; no other peripherals share the bus, so this risk is closed. Revisit if future revisions introduce shared access.

### 8. Platform Configuration and Feature Flags

- **Risk**: Missing feature flags or incorrect clock setup delay the first successful build/communication.
- **Mitigation**:
  - Review `Cargo.toml` for feature gates required by the HAL and `flash-store`; enable them now.
  - Confirm MCU clock frequencies and required startup delays match the flash datasheet (especially power-up time before first command).
  - Prepare a board bring-up script to set pin muxing for SPI pins before flash usage.
- **Verification Step**: Run `cargo check` with the planned features enabled; ensure the build completes without missing-trait errors.
- **Status Update**: Deferred for the MVP. We understand the configuration could drift if we retarget another board, but this firmware is a POC aimed solely at the current RP2350 hardware, so we’re deliberately accepting the risk for now.

## Action Plan for Monday Morning

1. Revisit each checklist item, ticking them off as the mitigation code/tests are put in place.
2. Start the session with the JEDEC ID probe to validate SPI and delay behavior.
3. Integrate the finalized `FlashStore` scaffolding into `main.rs` and run smoke tests:
   - Read manufacturer/device ID.
   - Write/erase/read a known pattern in a scratch sector.
4. If all items are green, proceed with higher-level storage logic; otherwise loop through the mitigation steps captured above before moving forward.

By front-loading these preparations, Monday’s hardware session should focus on execution rather than discovery.

