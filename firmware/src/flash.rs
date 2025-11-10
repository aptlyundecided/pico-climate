//! Flash geometry helpers for enforcing sector-aligned operations.
//!
//! The W25Q128 flash enforces erases on sector-sized boundaries. These helpers wrap the raw
//! numeric values exposed by `flash_store` into explicit types so higher layers cannot
//! accidentally issue misaligned requests.

use flash_store::{FlashController, FlashStore};

/// Captures the page, sector, and capacity information for a flash device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlashGeometry {
    capacity: usize,
    page_size: usize,
    sector_size: usize,
}

impl FlashGeometry {
    /// Creates a new geometry description.
    ///
    /// # Panics
    ///
    /// Panics if either `page_size` or `sector_size` is zero because the underlying flash
    /// controller must report concrete values.
    pub const fn new(capacity: usize, page_size: usize, sector_size: usize) -> Self {
        assert!(page_size > 0, "page size must be non-zero");
        assert!(sector_size > 0, "sector size must be non-zero");
        Self {
            capacity,
            page_size,
            sector_size,
        }
    }

    /// Returns the total number of bytes addressable in the flash.
    pub const fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the size of a program page.
    pub const fn page_size(&self) -> usize {
        self.page_size
    }

    /// Returns the size of an erase sector.
    pub const fn sector_size(&self) -> usize {
        self.sector_size
    }

    /// Returns `true` when `offset` lands on a sector boundary.
    pub fn is_sector_aligned_offset(&self, offset: u32) -> bool {
        offset as usize % self.sector_size == 0
    }

    /// Returns `true` when `length` is a whole number of sectors.
    pub fn is_sector_aligned_length(&self, length: usize) -> bool {
        length % self.sector_size == 0
    }

    /// Rounds `offset` down to the previous sector boundary.
    pub fn align_offset_down(&self, offset: u32) -> u32 {
        let sector = self.sector_size as u32;
        offset / sector * sector
    }

    /// Rounds `offset` up to the next sector boundary.
    pub fn align_offset_up(&self, offset: u32) -> u32 {
        let sector = self.sector_size as u32;
        if offset % sector == 0 {
            offset
        } else {
            (offset / sector + 1) * sector
        }
    }

    /// Rounds `length` up to the next sector multiple.
    pub fn align_length_up(&self, length: usize) -> usize {
        if length % self.sector_size == 0 {
            length
        } else {
            ((length / self.sector_size) + 1) * self.sector_size
        }
    }

    /// Verifies that the provided range stays within the flash capacity.
    pub fn validate_bounds(&self, offset: u32, length: usize) -> Result<(), SectorRangeError> {
        let end = offset as usize + length;
        if end > self.capacity {
            return Err(SectorRangeError::OutOfBounds);
        }
        Ok(())
    }

    /// Ensures both offset and length are sector aligned.
    pub fn ensure_sector_aligned(
        &self,
        offset: u32,
        length: usize,
    ) -> Result<(), SectorRangeError> {
        if !self.is_sector_aligned_offset(offset) {
            return Err(SectorRangeError::MisalignedOffset);
        }
        if !self.is_sector_aligned_length(length) {
            return Err(SectorRangeError::MisalignedLength);
        }
        self.validate_bounds(offset, length)
    }
}

impl<C> From<&FlashStore<C>> for FlashGeometry
where
    C: FlashController,
{
    fn from(store: &FlashStore<C>) -> Self {
        Self::new(
            store.capacity(),
            store.controller().page_size(),
            store.controller().sector_size(),
        )
    }
}

/// Error returned when a sector range violates alignment or bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorRangeError {
    MisalignedOffset,
    MisalignedLength,
    OutOfBounds,
}

/// Describes an erase/write range guaranteed to be sector aligned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectorRange {
    offset: u32,
    length: usize,
}

impl SectorRange {
    /// Creates a range after ensuring sector alignment and bounds.
    pub fn new(
        geometry: &FlashGeometry,
        offset: u32,
        length: usize,
    ) -> Result<Self, SectorRangeError> {
        geometry.ensure_sector_aligned(offset, length)?;
        Ok(Self { offset, length })
    }

    /// Returns the starting byte offset of the range.
    pub const fn offset(&self) -> u32 {
        self.offset
    }

    /// Returns the total length in bytes of the range.
    pub const fn length(&self) -> usize {
        self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_alignment_violations() {
        let geometry = FlashGeometry::new(1024 * 1024, 256, 4096);

        assert!(geometry.ensure_sector_aligned(0, 4096).is_ok());
        assert_eq!(
            geometry.ensure_sector_aligned(1, 4096),
            Err(SectorRangeError::MisalignedOffset)
        );
        assert_eq!(
            geometry.ensure_sector_aligned(0, 1024),
            Err(SectorRangeError::MisalignedLength)
        );
        assert_eq!(
            geometry.ensure_sector_aligned(1024 * 1024 - 4096, 8192),
            Err(SectorRangeError::OutOfBounds)
        );
    }

    #[test]
    fn aligns_offsets_and_lengths() {
        let geometry = FlashGeometry::new(1024 * 1024, 256, 4096);

        assert_eq!(geometry.align_offset_down(0x1003), 0x1000);
        assert_eq!(geometry.align_offset_up(0x1000), 0x1000);
        assert_eq!(geometry.align_offset_up(0x1001), 0x2000);
        assert_eq!(geometry.align_length_up(4096), 4096);
        assert_eq!(geometry.align_length_up(4097), 8192);
    }

    #[test]
    fn builds_sector_range() {
        let geometry = FlashGeometry::new(1024 * 1024, 256, 4096);
        let range = SectorRange::new(&geometry, 0x2000, 8192).unwrap();
        assert_eq!(range.offset(), 0x2000);
        assert_eq!(range.length(), 8192);
    }
}
