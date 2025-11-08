use clap::Parser;
use serialport::SerialPortType;
use std::io::{self, Write};
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(name = "host-receiver")]
#[command(about = "Receives CSV sensor data from USB CDC serial port", long_about = None)]
struct Args {
    /// Serial port name (optional - will auto-detect if not provided)
    #[arg(short, long)]
    port: Option<String>,

    /// Baud rate (default: 115200)
    #[arg(short, long, default_value_t = 115200)]
    baud: u32,
}

fn format_port_info(port: &serialport::SerialPortInfo) -> String {
    let mut info = format!("  Port: {}", port.port_name);

    match &port.port_type {
        SerialPortType::UsbPort(usb_info) => {
            info.push_str(&format!("\n    VID: {:04X}", usb_info.vid));
            info.push_str(&format!("\n    PID: {:04X}", usb_info.pid));
            if let Some(ref serial) = usb_info.serial_number {
                info.push_str(&format!("\n    Serial: {}", serial));
            }
            if let Some(ref manufacturer) = usb_info.manufacturer {
                info.push_str(&format!("\n    Manufacturer: {}", manufacturer));
            }
            if let Some(ref product) = usb_info.product {
                info.push_str(&format!("\n    Product: {}", product));
            }
        }
        SerialPortType::BluetoothPort => {
            info.push_str("\n    Type: Bluetooth");
        }
        SerialPortType::PciPort => {
            info.push_str("\n    Type: PCI");
        }
        SerialPortType::Unknown => {
            info.push_str("\n    Type: Unknown");
        }
    }

    info
}

fn list_ports() -> Result<Vec<serialport::SerialPortInfo>, serialport::Error> {
    serialport::available_ports()
}

fn select_port(
    ports: &[serialport::SerialPortInfo],
) -> Result<&serialport::SerialPortInfo, String> {
    match ports.len() {
        0 => Err("No serial ports found. Please connect your device.".to_string()),
        1 => {
            println!("Found 1 serial port:");
            println!("{}", format_port_info(&ports[0]));
            println!("\nAuto-selecting this port...");
            Ok(&ports[0])
        }
        _ => {
            println!("Found {} serial ports:\n", ports.len());
            for (idx, port) in ports.iter().enumerate() {
                println!("[{}] {}", idx + 1, format_port_info(port));
                println!();
            }

            print!("Select a port (1-{}): ", ports.len());
            io::stdout().flush().unwrap();

            let mut input = String::new();
            io::stdin()
                .read_line(&mut input)
                .map_err(|e| format!("Failed to read input: {}", e))?;

            let selection: usize = input
                .trim()
                .parse()
                .map_err(|_| format!("Invalid selection: '{}'", input.trim()))?;

            if selection < 1 || selection > ports.len() {
                return Err(format!("Selection out of range: {}", selection));
            }

            Ok(&ports[selection - 1])
        }
    }
}

fn parse_csv_line(line: &str) -> Option<(u32, f32, f32, u32)> {
    let parts: Vec<&str> = line.trim().split(',').collect();
    if parts.len() != 4 {
        return None;
    }

    let timestamp_ms = parts[0].parse().ok()?;

    // Parse temperature (e.g., "22.5" -> 22.5)
    let temp_str = parts[1];
    let temperature = temp_str.parse().ok()?;

    // Parse humidity (e.g., "60.0" -> 60.0)
    let hum_str = parts[2];
    let humidity = hum_str.parse().ok()?;

    // Parse light (integer)
    let light = parts[3].parse().ok()?;

    Some((timestamp_ms, temperature, humidity, light))
}

fn format_csv_line(timestamp_ms: u32, temperature: f32, humidity: f32, light: u32) -> String {
    format!(
        "[{:>8}ms] Temperature: {:>6.1}°C, Humidity: {:>5.1}%, Light: {:>4} lux",
        timestamp_ms, temperature, humidity, light
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    // List available ports
    let ports = list_ports()?;

    // Select port
    let selected_port = if let Some(ref port_name) = args.port {
        ports
            .iter()
            .find(|p| p.port_name == *port_name)
            .ok_or_else(|| format!("Port '{}' not found", port_name))?
    } else {
        select_port(&ports)?
    };

    println!(
        "\nConnecting to {} at {} baud...",
        selected_port.port_name, args.baud
    );
    println!("Waiting for data... (Press Ctrl+C to exit)\n");

    // Open serial port
    let mut port = serialport::new(&selected_port.port_name, args.baud)
        .timeout(Duration::from_millis(100))
        .open()
        .map_err(|e| format!("Failed to open port: {}", e))?;

    // Read lines from serial port
    let mut buffer = String::new();
    let mut read_buf = [0u8; 1024];

    loop {
        match port.read(&mut read_buf) {
            Ok(bytes_read) => {
                if bytes_read == 0 {
                    continue;
                }

                // Convert bytes to string and append to buffer
                match String::from_utf8(read_buf[..bytes_read].to_vec()) {
                    Ok(chunk) => {
                        buffer.push_str(&chunk);

                        // Process complete lines
                        while let Some(newline_pos) = buffer.find('\n') {
                            let line = buffer[..newline_pos].trim_end_matches('\r').to_string();
                            buffer.drain(..=newline_pos);

                            if !line.is_empty() {
                                // Try to parse and format nicely, otherwise just print raw
                                if let Some((timestamp_ms, temperature, humidity, light)) =
                                    parse_csv_line(&line)
                                {
                                    println!(
                                        "{}",
                                        format_csv_line(timestamp_ms, temperature, humidity, light)
                                    );
                                } else {
                                    println!("Raw: {}", line);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Error converting bytes to string: {}", e);
                        buffer.clear();
                    }
                }
            }
            Err(e) => {
                if e.kind() == io::ErrorKind::TimedOut {
                    // Timeout is expected, just continue
                    continue;
                } else {
                    eprintln!("Error reading from port: {}", e);
                    break;
                }
            }
        }
    }

    Ok(())
}
