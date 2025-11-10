//! PicoClimate firmware with USB CDC support
//!
//! Streams sensor data (temperature, humidity, light) over USB CDC serial port
//! at 5-second intervals in CSV format.
#![no_std]
#![no_main]

mod error;
mod flash;

use core::fmt::Write;
use defmt::*;
use defmt_rtt as _;
use embedded_hal::delay::DelayNs;
use embedded_hal::digital::OutputPin;
use embedded_hal::spi::MODE_0;
use error::{ErrorReporter, FlashOperation, NullSignal};
use flash_store::{FlashStore, W25Q128Controller};
use heapless::String;
use panic_probe as _;
use rp235x_hal::clocks::init_clocks_and_plls;
use rp235x_hal::fugit::RateExtU32;
use rp235x_hal::{self as hal, entry};
use rp235x_hal::{Clock, pac};
use usb_device::prelude::*;
use usbd_serial::{SerialPort, USB_CLASS_CDC};
use veml7700::{Gain, IntegrationTime, Veml7700};
use w25q128_driver::W25Q128;

// Provide an alias for our BSP so we can switch targets quickly.
// Uncomment the BSP you included in Cargo.toml, the rest of the code does not need to change.
// use some_bsp;

/// Tell the Boot ROM about our application
#[unsafe(link_section = ".start_block")]
#[used]
pub static IMAGE_DEF: hal::block::ImageDef = hal::block::ImageDef::secure_exe();

const TARGET_GAIN: Gain = Gain::OneQuarter;
const TARGET_INTEGRATION: IntegrationTime = IntegrationTime::_100ms;

#[entry]
fn main() -> ! {
    info!("Program start");
    let mut error_reporter = ErrorReporter::new(NullSignal::default());
    let mut pac = pac::Peripherals::take().unwrap();
    let core = cortex_m::Peripherals::take().unwrap();
    let mut watchdog = hal::Watchdog::new(pac.WATCHDOG);
    let sio = hal::Sio::new(pac.SIO);

    // External high-speed crystal on the pico board is 12Mhz
    let external_xtal_freq_hz = 12_000_000u32;
    let clocks = init_clocks_and_plls(
        external_xtal_freq_hz,
        pac.XOSC,
        pac.CLOCKS,
        pac.PLL_SYS,
        pac.PLL_USB,
        &mut pac.RESETS,
        &mut watchdog,
    )
    .ok()
    .unwrap();

    // Configure Pico 2 Pins
    let pins = hal::gpio::Pins::new(
        pac.IO_BANK0,
        pac.PADS_BANK0,
        sio.gpio_bank0,
        &mut pac.RESETS,
    );

    // Configure the Delay system for the project.
    let flash_spi_sclk = pins.gpio18.into_function::<hal::gpio::FunctionSpi>();
    let flash_spi_mosi = pins.gpio19.into_function::<hal::gpio::FunctionSpi>();
    let flash_spi_miso = pins.gpio16.into_function::<hal::gpio::FunctionSpi>();
    let mut flash_cs = pins.gpio17.into_push_pull_output();
    let flash_spi =
        hal::Spi::<_, _, _, 8>::new(pac.SPI0, (flash_spi_mosi, flash_spi_miso, flash_spi_sclk))
            .init(
                &mut pac.RESETS,
                clocks.peripheral_clock.freq(),
                16_000_000u32.Hz(),
                MODE_0,
            );
    let _ = flash_cs.set_high();
    let flash_delay = FlashDelay::new(core.SYST, clocks.system_clock.freq().to_Hz());
    let flash_driver = W25Q128::new(flash_spi, flash_cs);
    let flash_controller = W25Q128Controller::new(flash_driver, flash_delay);
    let mut flash_store = FlashStore::new(flash_controller);
    let flash_geometry = flash::FlashGeometry::from(&flash_store);
    info!(
        "flash geometry capacity={} sector={} page={}",
        flash_geometry.capacity(),
        flash_geometry.sector_size(),
        flash_geometry.page_size()
    );
    const SCRATCH_BYTES_REQUESTED: usize = 6000;
    const SCRATCH_START_RAW: u32 = 0;
    let scratch_offset = flash_geometry.align_offset_down(SCRATCH_START_RAW);
    let scratch_length = flash_geometry.align_length_up(SCRATCH_BYTES_REQUESTED);
    if let Ok(scratch_range) =
        flash::SectorRange::new(&flash_geometry, scratch_offset, scratch_length)
    {
        debug!(
            "scratch range offset={} length={} (requested {}B)",
            scratch_range.offset(),
            scratch_range.length(),
            SCRATCH_BYTES_REQUESTED
        );
        let next_region = flash_geometry.align_offset_up(
            scratch_range
                .offset()
                .saturating_add(scratch_range.length() as u32),
        );
        debug!("next region begins at {}", next_region);
    } else {
        warn!("scratch range layout invalid; adjust sector alignment");
    }
    match flash_store.controller_mut().driver_mut().read_jedec_id() {
        Ok(id) => info!("W25Q128 JEDEC ID {:02X} {:02X} {:02X}", id[0], id[1], id[2]),
        Err(err) => error_reporter.report_flash_driver(FlashOperation::Identify, err),
    }

    // SD card integration sketch (see `crates/sd-card` crate):
    // - Create a struct implementing `sd_card::HardwareInterface` that wraps the
    //   RP235x SPI peripheral and the dedicated chip-select GPIO.
    // - Pass the implementation into `sd_card::SdCard::new(...)` with an
    //   appropriate `sd_card::SdCardConfig` and call `init()` during startup.
    // - Capture `sd_card::SdError` values and surface them via logging or USB to
    //   aid debugging when the card misbehaves.
    // Follow-up tasks:
    //   * Wire integration tests that exercise the mock interface from the
    //     firmware layer.
    //   * Decide whether SD access should be async; if so, wrap `SdCard` in an
    //     executor-aware task and gate SPI ownership appropriately.

    // onboard LED pin - just needed for showing functionality for now.
    let mut led_pin = pins.gpio25.into_push_pull_output();

    // Initialize I2C0 for VEML7700 sensor
    info!("Initializing I2C0...");
    let sda_pin = pins.gpio4.into_function::<hal::gpio::FunctionI2C>();
    let scl_pin = pins.gpio5.into_function::<hal::gpio::FunctionI2C>();

    // Initialize I2C - rp235x-hal I2C implements async traits
    let i2c = hal::I2C::i2c0_with_external_pull_up(
        pac.I2C0,
        sda_pin,
        scl_pin,
        100_000u32.Hz(),
        &mut pac.RESETS,
        clocks.system_clock.freq(),
    );

    // Initialize VEML7700 sensor
    info!("Initializing VEML7700 sensor...");
    let mut veml7700 = Veml7700::new(i2c);
    info!("VEML7700 sensor initialized");

    match veml7700.enable() {
        Ok(()) => {
            info!("VEML7700 sensor enabled");
            // Datasheet recommends waiting at least 4 ms after enabling before the first read
            flash_store.controller_mut().delay_mut().delay_ms(5);
        }
        Err(err) => {
            warn!("Failed to enable VEML7700 sensor: {:?}", Debug2Format(&err));
        }
    }

    if let Err(err) = veml7700.set_integration_time(TARGET_INTEGRATION) {
        warn!(
            "Failed to configure VEML7700 integration time {:?}: {:?}",
            Debug2Format(&TARGET_INTEGRATION),
            Debug2Format(&err)
        );
    } else {
        info!(
            "VEML7700 integration time set to {:?}",
            Debug2Format(&TARGET_INTEGRATION)
        );
    }

    if let Err(err) = veml7700.set_gain(TARGET_GAIN) {
        warn!(
            "Failed to configure VEML7700 gain {:?}: {:?}",
            Debug2Format(&TARGET_GAIN),
            Debug2Format(&err)
        );
    } else {
        info!("VEML7700 gain set to {:?}", Debug2Format(&TARGET_GAIN));
    }

    // Store last known light value for error fallback
    let mut last_light_lux: f32 = 0.0;

    // Initialize USB
    info!("Initializing USB...");
    let usb_bus = hal::usb::UsbBus::new(
        pac.USB,
        pac.USB_DPRAM,
        clocks.usb_clock,
        true,
        &mut pac.RESETS,
    );
    let usb_bus_allocator = usb_device::bus::UsbBusAllocator::new(usb_bus);

    // Create USB CDC Serial Port
    let mut serial = SerialPort::new(&usb_bus_allocator);

    // Create USB device
    let mut usb_dev = UsbDeviceBuilder::new(&usb_bus_allocator, UsbVidPid(0x16c0, 0x27dd))
        .device_class(USB_CLASS_CDC)
        .build();

    info!("USB initialized, waiting for connection...");

    // Sensor sampling state
    let mut loop_counter: u32 = 0;
    let mut sample_counter: u32 = 0;
    const LOOP_DELAY_MS: u32 = 1; // 1ms per loop iteration
    const SAMPLE_INTERVAL_MS: u32 = 5000; // 5 seconds
    const LOOPS_PER_SAMPLE: u32 = SAMPLE_INTERVAL_MS / LOOP_DELAY_MS; // 5000 loops = 5 seconds

    loop {
        // Poll USB device - must be called frequently
        usb_dev.poll(&mut [&mut serial]);

        // Check if USB is configured and ready
        if usb_dev.state() == UsbDeviceState::Configured {
            // Sample sensor data every 5 seconds
            if loop_counter % LOOPS_PER_SAMPLE == 0 {
                // Generate mock sensor data for temperature and humidity
                // TODO: Replace with real sensor readings
                let temperature_c = 22.5 + (sample_counter as f32 * 0.1) % 5.0;
                let humidity_percent = 60.0 + (sample_counter as f32 * 0.2) % 15.0;

                // Read actual light value from VEML7700 sensor, falling back to the last value on error
                let light_lux = match veml7700.read_lux() {
                    Ok(lux) => {
                        last_light_lux = lux;
                        lux
                    }
                    Err(err) => {
                        warn!("Failed to read VEML7700 lux: {:?}", Debug2Format(&err));
                        last_light_lux
                    }
                };

                let timestamp_ms = loop_counter * LOOP_DELAY_MS;

                // Format as CSV: timestamp_ms,temperature_c,humidity_percent,light_lux
                // Convert floats to integers (multiply by 10 for 1 decimal place)
                let temp_int = (temperature_c * 10.0) as u32;
                let hum_int = (humidity_percent * 10.0) as u32;
                let light_int = light_lux as u32;

                // Using heapless::String with core::fmt::Write for formatting
                let mut csv_buf = String::<128>::new();
                let _ = csv_buf.write_fmt(format_args!(
                    "{},{}.{},{}.{},{}\r\n",
                    timestamp_ms,
                    temp_int / 10,
                    temp_int % 10,
                    hum_int / 10,
                    hum_int % 10,
                    light_int
                ));

                // Write CSV line to USB serial
                let csv_bytes = csv_buf.as_bytes();
                if serial.write(csv_bytes).is_ok() {
                    info!("Sent sample");
                }

                sample_counter = sample_counter.wrapping_add(1);
            }
        }

        loop_counter = loop_counter.wrapping_add(1);

        // LED blinky - keep it simple and non-blocking
        // Toggle every 500ms, but check USB frequently
        static mut LED_STATE: bool = false;
        static mut LED_COUNTER: u32 = 0;
        unsafe {
            LED_COUNTER += 1;
            if LED_COUNTER >= 500 {
                LED_STATE = !LED_STATE;
                if LED_STATE {
                    let _ = led_pin.set_high();
                } else {
                    let _ = led_pin.set_low();
                }
                LED_COUNTER = 0;
            }
        }

        // Small delay to avoid busy-waiting
        // USB polling needs to happen frequently, but we can add a small delay
        flash_store
            .controller_mut()
            .delay_mut()
            .delay_ms(LOOP_DELAY_MS);
    }
}

/// Program metadata for `picotool info`
#[unsafe(link_section = ".bi_entries")]
#[used]
pub static PICOTOOL_ENTRIES: [rp235x_hal::binary_info::EntryAddr; 5] = [
    rp235x_hal::binary_info::rp_cargo_bin_name!(),
    rp235x_hal::binary_info::rp_cargo_version!(),
    rp235x_hal::binary_info::rp_program_description!(c"RP2350 Template"),
    rp235x_hal::binary_info::rp_cargo_homepage_url!(),
    rp235x_hal::binary_info::rp_program_build_attribute!(),
];

struct FlashDelay {
    inner: cortex_m::delay::Delay,
}

impl FlashDelay {
    fn new(syst: cortex_m::peripheral::SYST, sysclk_hz: u32) -> Self {
        Self {
            inner: cortex_m::delay::Delay::new(syst, sysclk_hz),
        }
    }

    fn delay_ms(&mut self, ms: u32) {
        self.inner.delay_ms(ms);
    }
}

impl DelayNs for FlashDelay {
    fn delay_ns(&mut self, ns: u32) {
        if ns == 0 {
            return;
        }
        let micros = (ns + 999) / 1_000;
        self.inner.delay_us(micros);
    }

    fn delay_us(&mut self, us: u32) {
        self.inner.delay_us(us);
    }

    fn delay_ms(&mut self, ms: u32) {
        self.inner.delay_ms(ms);
    }
}
