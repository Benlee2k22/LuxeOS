use alloc::rc::Rc;

use acpi::aml::AmlError;
use acpi::aml::op_region::{OpRegion, RegionHandler, RegionSpace};

use crate::Hardware;

/// The small processor of a laptop that knows its battery.
pub struct Controller<H> {
    hardware: Rc<H>,
}

/// Two ports lead to it, the same in practically all computers.
const DATA: u16 = 0x62;
const COMMAND: u16 = 0x66;
const READ: u32 = 0x80;
const WRITE: u32 = 0x81;
/// Bits of its state.
const HAS_ANSWER: u32 = 1;
const IS_BUSY: u32 = 1 << 1;

impl<H: Hardware> Controller<H> {
    pub fn new(hardware: Rc<H>) -> Self {
        Self { hardware }
    }

    fn wait(&self, bit: u32, wanted: u32) -> Result<(), AmlError> {
        const LONGEST: u64 = 100_000;
        let start = self.hardware.time();
        while self.hardware.read_port(COMMAND, 1) & bit != wanted {
            if self.hardware.time().saturating_sub(start) > LONGEST {
                return Err(AmlError::NoHandlerForRegionAccess(RegionSpace::EmbeddedControl));
            }
            self.hardware.sleep(50);
        }
        Ok(())
    }

    fn send(&self, port: u16, value: u32) -> Result<(), AmlError> {
        self.wait(IS_BUSY, 0)?;
        self.hardware.write_port(port, 1, value);
        Ok(())
    }

    /// It has 256 values of one byte.
    fn place(region: &OpRegion, index: usize) -> Result<u32, AmlError> {
        let place = region.base.saturating_add(index as u64);
        u8::try_from(place).map(u32::from).map_err(|_| AmlError::IndexOutOfBounds)
    }

    fn read<const N: usize>(&self, region: &OpRegion) -> Result<[u8; N], AmlError> {
        let mut bytes = [0; N];
        for (index, byte) in bytes.iter_mut().enumerate() {
            self.send(COMMAND, READ)?;
            self.send(DATA, Self::place(region, index)?)?;
            self.wait(HAS_ANSWER, HAS_ANSWER)?;
            *byte = self.hardware.read_port(DATA, 1) as u8;
        }
        Ok(bytes)
    }

    fn write(&self, region: &OpRegion, bytes: &[u8]) -> Result<(), AmlError> {
        for (index, byte) in bytes.iter().enumerate() {
            self.send(COMMAND, WRITE)?;
            self.send(DATA, Self::place(region, index)?)?;
            self.send(DATA, (*byte).into())?;
        }
        Ok(())
    }
}

impl<H: Hardware> RegionHandler for Controller<H> {
    fn read_u8(&self, region: &OpRegion) -> Result<u8, AmlError> {
        self.read(region).map(u8::from_le_bytes)
    }
    fn read_u16(&self, region: &OpRegion) -> Result<u16, AmlError> {
        self.read(region).map(u16::from_le_bytes)
    }
    fn read_u32(&self, region: &OpRegion) -> Result<u32, AmlError> {
        self.read(region).map(u32::from_le_bytes)
    }
    fn read_u64(&self, region: &OpRegion) -> Result<u64, AmlError> {
        self.read(region).map(u64::from_le_bytes)
    }

    fn write_u8(&self, region: &OpRegion, value: u8) -> Result<(), AmlError> {
        self.write(region, &value.to_le_bytes())
    }
    fn write_u16(&self, region: &OpRegion, value: u16) -> Result<(), AmlError> {
        self.write(region, &value.to_le_bytes())
    }
    fn write_u32(&self, region: &OpRegion, value: u32) -> Result<(), AmlError> {
        self.write(region, &value.to_le_bytes())
    }
    fn write_u64(&self, region: &OpRegion, value: u64) -> Result<(), AmlError> {
        self.write(region, &value.to_le_bytes())
    }
}
