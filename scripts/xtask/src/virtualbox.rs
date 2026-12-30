//! Creates a VirtualBox disk and a ready-made machine that uses it.
//!
//! The disk always has the same identifier, so VirtualBox accepts a rebuilt
//! disk without any change to the machine.

use std::path::{Path, PathBuf};

use crate::{Result, output};

const BLOCK: usize = 1024 * 1024;
const ZERO_BLOCK: u32 = 0xffff_fffe;
const DISK_ID: &str = "4c555845-4f53-4000-8000-000000000001";
const MACHINE_ID: &str = "4c555845-4f53-4000-8000-000000000002";

/// Writes `luxe-os.vdi`, and `luxe-os.vbox` unless it exists already, because
/// VirtualBox keeps the user's settings in that file.
pub fn create(image: &Path) -> Result<PathBuf> {
    let folder = output()?.join("virtualbox");
    std::fs::create_dir_all(&folder)?;
    let disk = folder.join("luxe-os.vdi");
    std::fs::write(&disk, vdi(&std::fs::read(image)?)).map_err(|e| {
        format!("cannot write {}: {e}. Turn the virtual machine off first", disk.display())
    })?;
    let machine = folder.join("luxe-os.vbox");
    if !machine.exists() {
        std::fs::write(&machine, settings(&folder.join("serial.log")))?;
    }
    println!("Created {}", disk.display());
    println!("Open {} in VirtualBox to start Luxe OS", machine.display());
    Ok(disk)
}

/// Converts a raw disk to VirtualBox's own format. Empty blocks take no space.
fn vdi(raw: &[u8]) -> Vec<u8> {
    let count = raw.len().div_ceil(BLOCK);
    let mut map = Vec::new();
    let mut data = Vec::new();
    for block in raw.chunks(BLOCK) {
        if block.iter().all(|&byte| byte == 0) {
            map.extend(ZERO_BLOCK.to_le_bytes());
        } else {
            map.extend(((data.len() / BLOCK) as u32).to_le_bytes());
            data.extend(block);
            data.resize(data.len().next_multiple_of(BLOCK), 0);
        }
    }

    let map_at = 512;
    let data_at = (map_at + map.len()).next_multiple_of(BLOCK);
    let mut file = vec![0; data_at];
    let title = b"<<< Oracle VM VirtualBox Disk Image >>>\n";
    file[..title.len()].copy_from_slice(title);
    for (at, value) in [
        (0x40, 0xbeda_107f), // Signature.
        (0x44, 0x0001_0001), // Format version 1.1.
        (0x48, 0x190),       // Header size.
        (0x4c, 1),           // Grows on demand.
        (0x154, map_at as u32),
        (0x158, data_at as u32),
        (0x168, 512), // Sector size.
        (0x1d4, 512), // The same again. VirtualBox refuses the disk without it.
        (0x178, BLOCK as u32),
        (0x180, count as u32),
        (0x184, (data.len() / BLOCK) as u32),
    ] {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    file[0x170..0x178].copy_from_slice(&(raw.len() as u64).to_le_bytes());
    file[0x188..0x198].copy_from_slice(&uuid_bytes(DISK_ID));
    // Changes on every write in VirtualBox. It only has to be set.
    file[0x198..0x1a8].copy_from_slice(&uuid_bytes(DISK_ID));
    file[map_at..map_at + map.len()].copy_from_slice(&map);
    file.extend(data);
    file
}

/// The first three groups are stored with their lowest byte first.
fn uuid_bytes(text: &str) -> [u8; 16] {
    let digits: String = text.chars().filter(|&c| c != '-').collect();
    let value = u128::from_str_radix(&digits, 16).expect("valid built-in identifier");
    let mut bytes = value.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// A machine in the settings format of VirtualBox 6.1, which every later
/// version reads and upgrades.
///
/// The log needs its full path. VirtualBox would look for a relative one in
/// its own program folder.
fn settings(log: &Path) -> String {
    let log = log.display().to_string().replace('&', "&amp;").replace('"', "&quot;");
    format!(
        r#"<?xml version="1.0"?>
<VirtualBox xmlns="http://www.virtualbox.org/" version="1.16-windows">
  <Machine uuid="{{{MACHINE_ID}}}" name="Luxe OS" OSType="Other_64" snapshotFolder="Snapshots" lastStateChange="2026-01-01T00:00:00Z">
    <MediaRegistry>
      <HardDisks>
        <HardDisk uuid="{{{DISK_ID}}}" location="luxe-os.vdi" format="VDI" type="Normal"/>
      </HardDisks>
    </MediaRegistry>
    <Hardware>
      <CPU count="2">
        <PAE enabled="true"/>
        <LongMode enabled="true"/>
      </CPU>
      <Memory RAMSize="512"/>
      <Firmware type="EFI"/>
      <HID Pointing="USBTablet"/>
      <Boot>
        <Order position="1" device="HardDisk"/>
        <Order position="2" device="None"/>
        <Order position="3" device="None"/>
        <Order position="4" device="None"/>
      </Boot>
      <Display controller="VBoxVGA" VRAMSize="64"/>
      <BIOS>
        <IOAPIC enabled="true"/>
      </BIOS>
      <USB>
        <Controllers>
          <Controller name="OHCI" type="OHCI"/>
        </Controllers>
      </USB>
      <Network>
        <Adapter slot="0" enabled="false"/>
      </Network>
      <UART>
        <Port slot="0" enabled="true" IOBase="0x3f8" IRQ="4" path="{log}" hostMode="RawFile"/>
      </UART>
      <AudioAdapter enabled="false"/>
    </Hardware>
    <StorageControllers>
      <StorageController name="SATA" type="AHCI" PortCount="1" useHostIOCache="false" Bootable="true">
        <AttachedDevice type="HardDisk" hotpluggable="false" port="0" device="0">
          <Image uuid="{{{DISK_ID}}}"/>
        </AttachedDevice>
      </StorageController>
    </StorageControllers>
  </Machine>
</VirtualBox>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_blocks_are_left_out() {
        let mut raw = vec![0; 3 * BLOCK];
        raw[2 * BLOCK + 5] = 7;
        let file = vdi(&raw);
        assert_eq!(file.len(), 2 * BLOCK);
        assert_eq!(file[BLOCK + 5], 7);
        let map = &file[512..524];
        assert_eq!(map[..4], ZERO_BLOCK.to_le_bytes());
        assert_eq!(map[8..], [0; 4]);
    }

    /// The checks VirtualBox makes when it opens a disk. QEMU makes fewer.
    #[test]
    fn header_passes_the_checks_of_virtualbox() {
        let file = vdi(&vec![1; 2 * BLOCK]);
        let at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let header_end = 0x48 + at(0x48);
        assert_eq!(header_end, 0x1d8);
        assert_eq!((at(0x168), at(0x1d4)), (512, 512));
        assert!(at(0x154) >= header_end);
        assert!(at(0x158) >= at(0x154) + at(0x180) * 4);
        assert!(at(0x178).is_power_of_two());
        assert_eq!(at(0x180) * at(0x178), at(0x170));
        assert!(at(0x184) <= at(0x180));
        assert!(file[0x188..0x198].iter().any(|&b| b != 0));
        assert!(file[0x198..0x1a8].iter().any(|&b| b != 0));
    }

    #[test]
    fn identifiers_use_the_mixed_byte_order() {
        let bytes = uuid_bytes("00112233-4455-6677-8899-aabbccddeeff");
        assert_eq!(bytes[..8], [0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66]);
        assert_eq!(bytes[8..], [0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
    }
}
