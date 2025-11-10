#![no_std]

use core::cmp::min;

use embedded_hal::delay::DelayNs;

use w25q128_driver::{FLASH_SIZE_BYTES, FlashError, PAGE_SIZE, SECTOR_SIZE, W25Q128};

/// High-level API for working with flash devices through a controller.
pub struct FlashStore<C> {
    controller: C,
}

impl<C> FlashStore<C>
where
    C: FlashController,
{
    /// Creates a new `FlashStore`.
    pub fn new(controller: C) -> Self {
        Self { controller }
    }

    /// Returns a mutable reference to the underlying controller.
    pub fn controller_mut(&mut self) -> &mut C {
        &mut self.controller
    }

    /// Returns an immutable reference to the underlying controller.
    pub fn controller(&self) -> &C {
        &self.controller
    }

    /// Consumes the store and returns the controller.
    pub fn into_inner(self) -> C {
        self.controller
    }

    /// Total capacity exposed by the controller.
    pub fn capacity(&self) -> usize {
        self.controller.capacity()
    }

    /// Reads data starting at `address` into `buf`.
    pub fn read(&mut self, address: u32, buf: &mut [u8]) -> Result<(), FlashStoreError<C::Error>> {
        self.validate_range(address, buf.len())?;
        self.controller
            .read(address, buf)
            .map_err(FlashStoreError::Flash)
    }

    /// Writes `data` at `address`.
    pub fn write(&mut self, address: u32, data: &[u8]) -> Result<(), FlashStoreError<C::Error>> {
        if data.is_empty() {
            return Ok(());
        }
        self.validate_range(address, data.len())?;
        self.controller
            .write(address, data)
            .map_err(FlashStoreError::Flash)
    }

    /// Erases flash range `[address, address + length)` in sector-sized chunks.
    pub fn erase_range(
        &mut self,
        address: u32,
        length: usize,
    ) -> Result<(), FlashStoreError<C::Error>> {
        let sector = self.controller.sector_size();
        if sector == 0 {
            return Err(FlashStoreError::InvalidAlignment);
        }
        if address as usize % sector != 0 || length % sector != 0 {
            return Err(FlashStoreError::InvalidAlignment);
        }
        self.validate_range(address, length)?;
        let end = address as usize + length;
        let mut offset = address;
        while (offset as usize) < end {
            self.controller
                .erase_sector(offset)
                .map_err(FlashStoreError::Flash)?;
            offset = offset
                .checked_add(sector as u32)
                .ok_or(FlashStoreError::OutOfBounds)?;
        }
        Ok(())
    }

    /// Returns an iterator-like helper that reads the device in fixed-size chunks.
    pub fn chunk_reader(
        &mut self,
        chunk_size: usize,
    ) -> Result<ChunkReader<'_, C>, FlashStoreError<C::Error>> {
        if chunk_size == 0 {
            return Err(FlashStoreError::ChunkSizeZero);
        }
        let capacity = self.capacity();
        Ok(ChunkReader {
            controller: &mut self.controller,
            chunk_size,
            capacity,
            next_offset: 0,
        })
    }

    fn validate_range(&self, address: u32, len: usize) -> Result<(), FlashStoreError<C::Error>> {
        let end = address as usize + len;
        if end > self.capacity() {
            Err(FlashStoreError::OutOfBounds)
        } else {
            Ok(())
        }
    }

    /// Iterates over the device in chunks, invoking `on_chunk` for each populated slice.
    ///
    /// This helper guarantees that partial chunks (for example, when the provided buffer is
    /// smaller than `chunk_size` or the final chunk at the end of the device) are surfaced with
    /// their actual length so callers cannot accidentally drop trailing data.
    ///
    /// The provided `buf` is reused for every read; the slice passed to `on_chunk` is valid only
    /// for the duration of the call.
    pub fn stream_chunks<F>(
        &mut self,
        chunk_size: usize,
        buf: &mut [u8],
        mut on_chunk: F,
    ) -> Result<(), FlashStoreError<C::Error>>
    where
        F: FnMut(&[u8]),
    {
        if buf.is_empty() {
            return Err(FlashStoreError::BufferTooSmall);
        }
        let mut reader = self.chunk_reader(chunk_size)?;
        loop {
            let read = reader.next(buf)?;
            if read == 0 {
                break;
            }
            on_chunk(&buf[..read]);
        }
        Ok(())
    }
}

/// Iterator-style helper that reads through flash sequentially.
pub struct ChunkReader<'a, C: FlashController> {
    controller: &'a mut C,
    chunk_size: usize,
    capacity: usize,
    next_offset: usize,
}

impl<'a, C> ChunkReader<'a, C>
where
    C: FlashController,
{
    /// Reads the next chunk into `buf`. Returns the number of bytes written.
    pub fn next(&mut self, buf: &mut [u8]) -> Result<usize, FlashStoreError<C::Error>> {
        if self.next_offset >= self.capacity {
            return Ok(0);
        }
        if buf.is_empty() {
            return Err(FlashStoreError::BufferTooSmall);
        }
        let remaining = self.capacity - self.next_offset;
        let to_read = min(self.chunk_size, min(remaining, buf.len()));
        self.controller
            .read(self.next_offset as u32, &mut buf[..to_read])
            .map_err(FlashStoreError::Flash)?;
        self.next_offset += to_read;
        Ok(to_read)
    }
}

/// Errors surfaced by the `FlashStore` abstraction.
#[derive(Debug, PartialEq, Eq)]
pub enum FlashStoreError<E> {
    /// Underlying flash operation failed.
    Flash(E),
    /// Provided address/length exceeds the capacity.
    OutOfBounds,
    /// Provided buffer is too small for the requested chunk.
    BufferTooSmall,
    /// Operation requires alignment but inputs were not aligned.
    InvalidAlignment,
    /// Chunk size cannot be zero.
    ChunkSizeZero,
}

/// Abstraction implemented by flash-specific controllers that provide blocking semantics.
pub trait FlashController {
    /// Error type returned by operations.
    type Error;

    /// Returns total capacity in bytes.
    fn capacity(&self) -> usize;
    /// Returns the page size in bytes.
    fn page_size(&self) -> usize;
    /// Returns the sector size in bytes.
    fn sector_size(&self) -> usize;

    /// Reads into `buf` starting at `address`.
    fn read(&mut self, address: u32, buf: &mut [u8]) -> Result<(), Self::Error>;
    /// Writes `data` starting at `address`.
    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error>;
    /// Erases the sector that covers `address`.
    fn erase_sector(&mut self, address: u32) -> Result<(), Self::Error>;
}

/// Blocking controller for the Winbond W25Q128 device.
pub struct W25Q128Controller<SPI, CS, DELAY> {
    driver: W25Q128<SPI, CS>,
    delay: DELAY,
}

impl<SPI, CS, DELAY> W25Q128Controller<SPI, CS, DELAY> {
    /// Creates a new controller from a low-level driver and delay provider.
    pub fn new(driver: W25Q128<SPI, CS>, delay: DELAY) -> Self {
        Self { driver, delay }
    }

    /// Releases the underlying driver and delay provider.
    pub fn into_parts(self) -> (W25Q128<SPI, CS>, DELAY) {
        (self.driver, self.delay)
    }

    /// Mutable access to the low-level driver.
    pub fn driver_mut(&mut self) -> &mut W25Q128<SPI, CS> {
        &mut self.driver
    }

    /// Mutable access to the delay provider.
    pub fn delay_mut(&mut self) -> &mut DELAY {
        &mut self.delay
    }
}

impl<SPI, CS, DELAY> FlashController for W25Q128Controller<SPI, CS, DELAY>
where
    SPI: embedded_hal::spi::SpiBus<u8>,
    CS: embedded_hal::digital::OutputPin,
    DELAY: DelayNs,
{
    type Error = FlashError<SPI::Error, CS::Error>;

    fn capacity(&self) -> usize {
        FLASH_SIZE_BYTES
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE
    }

    fn sector_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn read(&mut self, address: u32, buf: &mut [u8]) -> Result<(), Self::Error> {
        self.driver.read(address, buf)
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error> {
        self.driver.write(address, data, &mut self.delay)
    }

    fn erase_sector(&mut self, address: u32) -> Result<(), Self::Error> {
        self.driver.erase_sector(address, &mut self.delay)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use alloc::vec::Vec;

    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    enum MockError {
        OutOfBounds,
        Misaligned,
    }

    struct MockFlash {
        storage: Vec<u8>,
        page: usize,
        sector: usize,
    }

    impl MockFlash {
        fn new(capacity: usize, page: usize, sector: usize) -> Self {
            Self {
                storage: vec![0xFF; capacity],
                page,
                sector,
            }
        }

        fn fill(&mut self, value: u8) {
            for byte in &mut self.storage {
                *byte = value;
            }
        }

        fn set_pattern<F>(&mut self, mut pattern: F)
        where
            F: FnMut(usize) -> u8,
        {
            for (idx, byte) in self.storage.iter_mut().enumerate() {
                *byte = pattern(idx);
            }
        }

        fn slice(&self, range: core::ops::Range<usize>) -> &[u8] {
            &self.storage[range]
        }
    }

    impl FlashController for MockFlash {
        type Error = MockError;

        fn capacity(&self) -> usize {
            self.storage.len()
        }

        fn page_size(&self) -> usize {
            self.page
        }

        fn sector_size(&self) -> usize {
            self.sector
        }

        fn read(&mut self, address: u32, buf: &mut [u8]) -> Result<(), Self::Error> {
            let start = address as usize;
            let end = start + buf.len();
            if end > self.storage.len() {
                return Err(MockError::OutOfBounds);
            }
            buf.copy_from_slice(&self.storage[start..end]);
            Ok(())
        }

        fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error> {
            let start = address as usize;
            let end = start + data.len();
            if end > self.storage.len() {
                return Err(MockError::OutOfBounds);
            }
            self.storage[start..end].copy_from_slice(data);
            Ok(())
        }

        fn erase_sector(&mut self, address: u32) -> Result<(), Self::Error> {
            let start = address as usize;
            if start % self.sector != 0 {
                return Err(MockError::Misaligned);
            }
            let end = start + self.sector;
            if end > self.storage.len() {
                return Err(MockError::OutOfBounds);
            }
            for byte in &mut self.storage[start..end] {
                *byte = 0xFF;
            }
            Ok(())
        }
    }

    #[test]
    fn chunk_reader_streams_entire_device() {
        let mut controller = MockFlash::new(512, 256, 128);
        controller.set_pattern(|idx| idx as u8);

        let mut store = FlashStore::new(controller);
        let mut reader = store.chunk_reader(128).unwrap();
        let mut buffer = [0u8; 128];

        let mut collected = Vec::new();
        while let Ok(read) = reader.next(&mut buffer) {
            if read == 0 {
                break;
            }
            collected.extend_from_slice(&buffer[..read]);
        }

        // reader should reach the end
        assert_eq!(collected.len(), 512);
        for (idx, byte) in collected.into_iter().enumerate() {
            assert_eq!(byte, idx as u8);
        }
    }

    #[test]
    fn stream_chunks_handles_small_working_buffer() {
        let mut controller = MockFlash::new(512, 256, 128);
        controller.set_pattern(|idx| idx as u8);

        let mut store = FlashStore::new(controller);
        let mut buffer = [0u8; 64];
        let mut collected = Vec::new();

        store
            .stream_chunks(128, &mut buffer, |chunk| collected.extend_from_slice(chunk))
            .unwrap();

        assert_eq!(collected.len(), 512);
        for (idx, byte) in collected.into_iter().enumerate() {
            assert_eq!(byte, idx as u8);
        }
    }

    #[test]
    fn erase_range_checks_alignment() {
        let controller = MockFlash::new(512, 256, 128);
        let mut store = FlashStore::new(controller);

        let err = store.erase_range(4, 128).unwrap_err();
        assert!(matches!(err, FlashStoreError::InvalidAlignment));

        let err = store.erase_range(0, 64).unwrap_err();
        assert!(matches!(err, FlashStoreError::InvalidAlignment));
    }

    #[test]
    fn erase_range_works() {
        let mut controller = MockFlash::new(512, 256, 128);
        controller.fill(0x00);
        let mut store = FlashStore::new(controller);
        store.erase_range(128, 256).unwrap();

        let controller = store.into_inner();
        let erased = vec![0xFF; 256];
        let untouched = vec![0x00; 128];
        assert_eq!(controller.slice(128..384), erased.as_slice());
        assert_eq!(controller.slice(0..128), untouched.as_slice());
        assert_eq!(controller.slice(384..512), untouched.as_slice());
    }

    #[test]
    fn write_validates_bounds() {
        let controller = MockFlash::new(512, 256, 128);
        let mut store = FlashStore::new(controller);
        let data = vec![0xAA; 200];
        let err = store.write(400, &data).unwrap_err();
        assert!(matches!(err, FlashStoreError::OutOfBounds));
    }

    #[test]
    fn read_write_round_trip() {
        let controller = MockFlash::new(512, 256, 128);
        let mut store = FlashStore::new(controller);
        let payload = vec![0x5A; 64];
        store.write(128, &payload).unwrap();
        let mut buffer = vec![0x00; 64];
        store.read(128, &mut buffer).unwrap();
        assert_eq!(buffer, payload);
    }
}
