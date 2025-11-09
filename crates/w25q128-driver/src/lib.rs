#![no_std]

use core::cmp::min;

use embedded_hal::delay::DelayNs;
use embedded_hal::digital::OutputPin;
use embedded_hal::spi::SpiBus;

/// Total capacity of the flash in bytes (128 Mbit)
pub const FLASH_SIZE_BYTES: usize = 16 * 1024 * 1024;
/// Page size reported by the datasheet.
pub const PAGE_SIZE: usize = 256;
/// Smallest erasable unit (4 KiB sectors).
pub const SECTOR_SIZE: usize = 4 * 1024;

const CMD_READ_DATA: u8 = 0x03;
const CMD_PAGE_PROGRAM: u8 = 0x02;
const CMD_SECTOR_ERASE: u8 = 0x20;
const CMD_CHIP_ERASE: u8 = 0xC7;
const CMD_WRITE_ENABLE: u8 = 0x06;
const CMD_WRITE_DISABLE: u8 = 0x04;
const CMD_READ_STATUS1: u8 = 0x05;
const CMD_READ_STATUS2: u8 = 0x35;
const CMD_JEDEC_ID: u8 = 0x9F;
const STATUS_BUSY: u8 = 0x01;

/// Driver for the Winbond W25Q128 SPI NOR flash.
pub struct W25Q128<SPI, CS> {
    spi: SPI,
    cs: CS,
}

impl<SPI, CS> W25Q128<SPI, CS>
where
    SPI: SpiBus<u8>,
    CS: OutputPin,
{
    /// Create a new driver from a SPI bus and chip select output.
    pub fn new(spi: SPI, cs: CS) -> Self {
        Self { spi, cs }
    }

    /// Releases the underlying resources.
    pub fn free(self) -> (SPI, CS) {
        (self.spi, self.cs)
    }

    /// Returns the JEDEC identifier (manufacturer, memory type, capacity).
    pub fn read_jedec_id(&mut self) -> Result<[u8; 3], FlashError<SPI::Error, CS::Error>> {
        let mut id = [0u8; 3];
        self.with_cs(|spi| {
            spi.write(&[CMD_JEDEC_ID])?;
            spi.read(&mut id)?;
            Ok(())
        })?;
        Ok(id)
    }

    /// Reads status register 1.
    pub fn read_status1(&mut self) -> Result<u8, FlashError<SPI::Error, CS::Error>> {
        let mut status = [0u8; 1];
        self.with_cs(|spi| {
            spi.write(&[CMD_READ_STATUS1])?;
            spi.read(&mut status)?;
            Ok(())
        })?;
        Ok(status[0])
    }

    /// Reads status register 2.
    pub fn read_status2(&mut self) -> Result<u8, FlashError<SPI::Error, CS::Error>> {
        let mut status = [0u8; 1];
        self.with_cs(|spi| {
            spi.write(&[CMD_READ_STATUS2])?;
            spi.read(&mut status)?;
            Ok(())
        })?;
        Ok(status[0])
    }

    /// Returns `true` if the flash is idle and can accept new commands.
    pub fn is_ready(&mut self) -> Result<bool, FlashError<SPI::Error, CS::Error>> {
        let status = self.read_status1()?;
        Ok((status & STATUS_BUSY) == 0)
    }

    /// Issues a write-enable command so that the next write/erase can start.
    pub fn write_enable(&mut self) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        self.command(&[CMD_WRITE_ENABLE])
    }

    /// Issues a write-disable command, clearing the WEL bit.
    pub fn write_disable(&mut self) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        self.command(&[CMD_WRITE_DISABLE])
    }

    /// Blocks until the flash leaves the busy state or the poll limit is reached.
    ///
    /// `poll_interval_us` specifies the delay inserted between each poll.
    pub fn wait_while_busy<D: DelayNs>(
        &mut self,
        delay: &mut D,
        poll_interval_us: u32,
        max_polls: u32,
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        for _ in 0..max_polls {
            if self.is_ready()? {
                return Ok(());
            }
            delay.delay_us(poll_interval_us);
        }
        Err(FlashError::BusyTimeout)
    }

    /// Reads data starting at `address` into `buf`. Supports arbitrary lengths.
    pub fn read(
        &mut self,
        address: u32,
        buf: &mut [u8],
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        if buf.is_empty() {
            return Ok(());
        }
        self.check_range(address, buf.len())?;

        self.with_cs(|spi| {
            let prefix = build_addressed_command(CMD_READ_DATA, address);
            spi.write(&prefix)?;
            spi.read(buf)?;
            Ok(())
        })
    }

    /// Performs a page program (up to 256 bytes, must not cross a page boundary).
    pub fn page_program(
        &mut self,
        address: u32,
        data: &[u8],
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        if data.is_empty() || data.len() > PAGE_SIZE {
            return Err(FlashError::InvalidLength);
        }
        if (address as usize % PAGE_SIZE) + data.len() > PAGE_SIZE {
            return Err(FlashError::PageBoundaryCrossed);
        }
        self.check_range(address, data.len())?;

        self.with_cs(|spi| {
            let prefix = build_addressed_command(CMD_PAGE_PROGRAM, address);
            spi.write(&prefix)?;
            spi.write(data)?;
            Ok(())
        })
    }

    /// Writes `data` starting at `address`, automatically handling page boundaries.
    ///
    /// This method is blocking and will poll the busy flag after each page using `delay`.
    pub fn write(
        &mut self,
        mut address: u32,
        data: &[u8],
        delay: &mut impl DelayNs,
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        if data.is_empty() {
            return Ok(());
        }
        self.check_range(address, data.len())?;

        let mut offset = 0usize;
        while offset < data.len() {
            let page_offset = (address as usize) % PAGE_SIZE;
            let remaining_in_page = PAGE_SIZE - page_offset;
            let remaining_total = data.len() - offset;
            let chunk = min(remaining_in_page, remaining_total);

            self.write_enable()?;
            self.page_program(address, &data[offset..offset + chunk])?;
            self.wait_while_busy(delay, 100, 10_000)?;

            address = address
                .checked_add(chunk as u32)
                .ok_or(FlashError::AddressOutOfRange)?;
            offset += chunk;
        }
        Ok(())
    }

    /// Erases the 4 KiB sector that contains `address`.
    pub fn erase_sector(
        &mut self,
        address: u32,
        delay: &mut impl DelayNs,
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        let sector_start = address & !(SECTOR_SIZE as u32 - 1);
        self.check_range(sector_start, SECTOR_SIZE)?;

        self.write_enable()?;
        self.command(&build_addressed_command(CMD_SECTOR_ERASE, sector_start))?;
        self.wait_while_busy(delay, 2_000, 30_000)
    }

    /// Erases the entire chip. This can take several seconds to complete.
    pub fn erase_chip(
        &mut self,
        delay: &mut impl DelayNs,
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        self.write_enable()?;
        self.command(&[CMD_CHIP_ERASE])?;
        self.wait_while_busy(delay, 10_000, 120_000)
    }

    fn command(&mut self, bytes: &[u8]) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        self.with_cs(|spi| {
            spi.write(bytes)?;
            Ok(())
        })
    }

    fn with_cs<R, F>(&mut self, f: F) -> Result<R, FlashError<SPI::Error, CS::Error>>
    where
        F: FnOnce(&mut SPI) -> Result<R, SPI::Error>,
    {
        self.cs.set_low().map_err(FlashError::Pin)?;
        let result = f(&mut self.spi).map_err(FlashError::Spi);
        let release = self.cs.set_high().map_err(FlashError::Pin);
        release?;
        result
    }

    fn check_range(
        &self,
        address: u32,
        length: usize,
    ) -> Result<(), FlashError<SPI::Error, CS::Error>> {
        let end = address as usize + length;
        if end > FLASH_SIZE_BYTES {
            Err(FlashError::AddressOutOfRange)
        } else {
            Ok(())
        }
    }
}

/// Error type for flash interactions.
#[derive(Debug)]
pub enum FlashError<SpiError, PinError> {
    /// SPI communication failure.
    Spi(SpiError),
    /// Chip-select control failure.
    Pin(PinError),
    /// Provided length is not valid for the requested operation.
    InvalidLength,
    /// Attempted to write across a page boundary in a single page-program operation.
    PageBoundaryCrossed,
    /// Address or range exceeds the flash capacity.
    AddressOutOfRange,
    /// Busy bit stayed set for too long.
    BusyTimeout,
}

fn build_addressed_command(command: u8, address: u32) -> [u8; 4] {
    [
        command,
        ((address >> 16) & 0xFF) as u8,
        ((address >> 8) & 0xFF) as u8,
        (address & 0xFF) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate alloc;
    use alloc::vec;
    use alloc::vec::Vec;
    use embedded_hal_mock::eh1::spi::{Mock as SpiMock, Transaction as SpiTransaction};

    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    enum CsAction {
        Low,
        High,
    }

    struct CsMock {
        expected: &'static [CsAction],
        index: usize,
    }

    impl CsMock {
        fn new(expected: &'static [CsAction]) -> Self {
            Self { expected, index: 0 }
        }

        fn assert_finished(&self) {
            assert_eq!(self.index, self.expected.len());
        }
    }

    impl embedded_hal::digital::ErrorType for CsMock {
        type Error = core::convert::Infallible;
    }

    impl OutputPin for CsMock {
        fn set_low(&mut self) -> Result<(), Self::Error> {
            match self.expected.get(self.index) {
                Some(CsAction::Low) => {}
                Some(CsAction::High) => panic!("expected CS high, saw low"),
                None => panic!("no more CS transitions expected, saw low"),
            }
            self.index += 1;
            Ok(())
        }

        fn set_high(&mut self) -> Result<(), Self::Error> {
            match self.expected.get(self.index) {
                Some(CsAction::High) => {}
                Some(CsAction::Low) => panic!("expected CS low, saw high"),
                None => panic!("no more CS transitions expected, saw high"),
            }
            self.index += 1;
            Ok(())
        }
    }

    struct DummyDelay;

    impl DelayNs for DummyDelay {
        fn delay_ns(&mut self, _ns: u32) {}

        fn delay_us(&mut self, _us: u32) {}

        fn delay_ms(&mut self, _ms: u32) {}
    }

    #[test]
    fn read_jedec_id_works() {
        let spi_expectations = [
            SpiTransaction::write(CMD_JEDEC_ID),
            SpiTransaction::read_vec(vec![0xEF, 0x40, 0x18]),
        ];
        let spi = SpiMock::new(&spi_expectations);
        const EXPECTED: &[CsAction] = &[CsAction::Low, CsAction::High];
        let cs = CsMock::new(EXPECTED);
        let mut flash = W25Q128::new(spi, cs);

        let id = flash.read_jedec_id().unwrap();
        assert_eq!(id, [0xEF, 0x40, 0x18]);

        let (mut spi, cs) = flash.free();
        spi.done();
        cs.assert_finished();
    }

    #[test]
    fn page_program_checks_boundaries() {
        let spi = SpiMock::new(&[]);
        let cs = CsMock::new(&[]);
        let mut flash = W25Q128::new(spi, cs);

        let err = flash.page_program(0, &[]).unwrap_err();
        assert!(matches!(err, FlashError::InvalidLength));

        let data = [0u8; PAGE_SIZE + 1];
        let err = flash.page_program(0, &data).unwrap_err();
        assert!(matches!(err, FlashError::InvalidLength));

        let data = [0u8; 16];
        let err = flash.page_program(PAGE_SIZE as u32 - 8, &data).unwrap_err();
        assert!(matches!(err, FlashError::PageBoundaryCrossed));

        let (mut spi, cs) = flash.free();
        spi.done();
        cs.assert_finished();
    }

    #[test]
    fn write_splits_pages() {
        let start = (PAGE_SIZE - 128) as u32;
        let next_page = start + 128;
        let mut spi_commands = Vec::new();
        // write_enable + page program for first page
        spi_commands.push(SpiTransaction::write(CMD_WRITE_ENABLE));
        spi_commands.push(SpiTransaction::write_vec(vec![
            CMD_PAGE_PROGRAM,
            0x00,
            ((start >> 8) & 0xFF) as u8,
            (start & 0xFF) as u8,
        ]));
        spi_commands.push(SpiTransaction::write_vec(vec![0xAA; 128]));
        // read status (busy -> ready)
        spi_commands.push(SpiTransaction::write(CMD_READ_STATUS1));
        spi_commands.push(SpiTransaction::read(STATUS_BUSY));
        spi_commands.push(SpiTransaction::write(CMD_READ_STATUS1));
        spi_commands.push(SpiTransaction::read(0));

        // Next page
        spi_commands.push(SpiTransaction::write(CMD_WRITE_ENABLE));
        spi_commands.push(SpiTransaction::write_vec(vec![
            CMD_PAGE_PROGRAM,
            ((next_page >> 16) & 0xFF) as u8,
            ((next_page >> 8) & 0xFF) as u8,
            (next_page & 0xFF) as u8,
        ]));
        spi_commands.push(SpiTransaction::write_vec(vec![0xBB; 128]));
        spi_commands.push(SpiTransaction::write(CMD_READ_STATUS1));
        spi_commands.push(SpiTransaction::read(0));

        let spi = SpiMock::new(&spi_commands);
        const EXPECTED: &[CsAction] = &[
            CsAction::Low,
            CsAction::High,
            CsAction::Low,
            CsAction::High,
            CsAction::Low,
            CsAction::High,
            CsAction::Low,
            CsAction::High,
            CsAction::Low,
            CsAction::High,
            CsAction::Low,
            CsAction::High,
            CsAction::Low,
            CsAction::High,
        ];
        let cs = CsMock::new(EXPECTED);
        let mut flash = W25Q128::new(spi, cs);
        let mut delay = DummyDelay;

        let mut data = [0u8; 256];
        data[..128].fill(0xAA);
        data[128..].fill(0xBB);
        flash.write(start, &data, &mut delay).unwrap();

        let (mut spi, cs) = flash.free();
        spi.done();
        cs.assert_finished();
    }
}
