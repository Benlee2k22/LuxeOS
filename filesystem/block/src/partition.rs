use crate::{BlockDevice, Result, check_range};

/// A part of a device that acts like a device of its own.
pub struct Partition<D> {
    device: D,
    start: u64,
    sectors: u64,
}

impl<D: BlockDevice> Partition<D> {
    /// Returns `None` if the device is smaller than that.
    pub fn new(device: D, start: u64, sectors: u64) -> Option<Self> {
        let fits = start.checked_add(sectors).is_some_and(|end| end <= device.sectors());
        fits.then_some(Self { device, start, sectors })
    }
}

impl<D: BlockDevice> BlockDevice for Partition<D> {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, first: u64, into: &mut [u8]) -> Result<()> {
        check_range(self.sectors, first, into.len())?;
        self.device.read(self.start + first, into)
    }

    fn write(&mut self, first: u64, from: &[u8]) -> Result<()> {
        check_range(self.sectors, first, from.len())?;
        self.device.write(self.start + first, from)
    }

    fn flush(&mut self) -> Result<()> {
        self.device.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiskError, SECTOR};

    #[test]
    fn a_partition_cannot_reach_its_neighbours() {
        let disk = vec![0u8; 10 * SECTOR];
        assert!(Partition::new(disk.clone(), 8, 3).is_none());
        assert!(Partition::new(disk.clone(), u64::MAX, 3).is_none());
        let mut p = Partition::new(disk, 4, 3).unwrap();
        p.write(2, &[7; SECTOR]).unwrap();
        assert_eq!(p.write(2, &[7; 2 * SECTOR]), Err(DiskError::OutOfRange));
        assert_eq!(p.read(u64::MAX, &mut [0; SECTOR]), Err(DiskError::OutOfRange));
        assert_eq!(p.read(0, &mut [0; 100]), Err(DiskError::OutOfRange));
        assert_eq!(p.device.iter().filter(|&&b| b == 7).count(), SECTOR);
        assert_eq!(p.device[6 * SECTOR], 7);
    }
}
