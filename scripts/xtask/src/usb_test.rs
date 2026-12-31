//! Starts Luxe OS from a USB stick on a machine that has nothing but USB, and
//! plugs things in and out while it runs.

use std::path::Path;
use std::time::Duration;

use luxe_block::{Partition, SECTOR};
use luxe_fat32::{FormatOptions, Volume, format};

use crate::boot_test::{
    Actions, Hand, READY, boot, is_empty_desktop, move_a_window, press, see, type_text,
    wait_for_text, wait_for_text_after,
};
use crate::qemu::Machine;
use crate::qmp::Qmp;
use crate::{First, Result, build_image, output};

/// Makes a stick like those that other computers use, with an old partition table.
fn create_stick() -> Result<Vec<u8>> {
    const START: usize = 2048;
    const SECTORS: usize = 80_000;
    let mut disk = vec![0; (START + SECTORS) * SECTOR];
    let entry = &mut disk[446..462];
    entry[4] = 0x0c;
    entry[8..12].copy_from_slice(&(START as u32).to_le_bytes());
    entry[12..16].copy_from_slice(&(SECTORS as u32).to_le_bytes());
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);
    let part = Partition::new(&mut disk, START as u64, SECTORS as u64).ok_or("no space")?;
    let options = FormatOptions { label: "OTHER", id: 7, cluster: 1, start: START as u32 };
    let fill = |mut part: Partition<&mut Vec<u8>>| {
        format(&mut part, &options)?;
        let mut volume = Volume::mount(part)?;
        volume.create_folder("Holiday")?;
        let note = volume.open("Holiday/note.txt", true)?;
        volume.write(note, 0, b"from another computer\n")?;
        volume.close(note);
        volume.flush()
    };
    fill(part).map_err(|e| format!("cannot make a stick: {e:?}"))?;
    Ok(disk)
}

fn arguments(text: &str) -> Vec<String> {
    text.split(' ').map(str::to_owned).collect()
}

/// Types a command until its answer has appeared after this moment.
fn ask(qmp: &mut Qmp, log: &Path, command: &str, answer: &str) -> Result<()> {
    let start = std::fs::read(log)?.len();
    type_text(qmp, command)?;
    type_text(qmp, "\n")?;
    wait_for_text_after(log, start, answer)
}

pub fn run() -> Result<()> {
    let image = build_image(&["input-test"], First::Terminal)?;
    let stick = output()?.join("other-stick.img");
    let before = create_stick()?;
    std::fs::write(&stick, &before)?;
    let drive = format!(
        " -blockdev raw,node-name=other,file.driver=file,file.filename={}",
        stick.display()
    );

    // A new computer: no PS/2, and the only disk is the stick with Luxe OS.
    let extra = "-device qemu-xhci,id=usb,p2=8,p3=8 -device usb-hub,bus=usb.0,port=1 \
         -device usb-kbd,id=keys,bus=usb.0,port=1.2 -device usb-hub,bus=usb.0,port=1.3 \
         -device usb-mouse,bus=usb.0,port=1.3.1";
    let machine = Machine {
        chipset: "q35,i8042=off",
        disk: "usb-storage,bus=usb.0,port=3",
        extra: arguments(&(extra.to_owned() + &drive)),
        ..Default::default()
    };
    let actions: Actions = &|qmp, log| {
        wait_for_text(log, "usb: mouse, ")?;
        ask(qmp, log, "write a.txt on a stick", "screen: Saved a.txt")?;
        for _ in 0..3 {
            let start = std::fs::read(log)?.len();
            qmp.plug_in("usb-storage,id=guest,drive=other,bus=usb.0,port=4")?;
            wait_for_text_after(log, start, "shows its files in /usb")?;
            ask(qmp, log, "show /usb/holiday/note.txt", "screen: from another computer")?;
            // Nothing but this folder and its name must be there.
            ask(qmp, log, "list /usb > names.txt", "(list): Some(Finished(0))")?;
            ask(qmp, log, "count names.txt", "screen: 1 lines")?;
            ask(qmp, log, "write /usb/a.txt x", "screen: Cannot write /usb/a.txt: it cannot be")?;
            let start = std::fs::read(log)?.len();
            qmp.pull_out("guest")?;
            wait_for_text_after(log, start, "was pulled out")?;
            ask(qmp, log, "list /usb", "it does not exist")?;
        }
        // The keyboard moves to another port.
        qmp.pull_out("keys")?;
        std::thread::sleep(Duration::from_secs(1));
        qmp.plug_in("usb-kbd,id=keys,bus=usb.0,port=2")?;
        std::thread::sleep(Duration::from_secs(1));
        ask(qmp, log, "show a.txt", "screen: on a stick")?;
        ask(qmp, log, "desktop", "screen: The desktop is open")?;
        see(qmp, "the desktop from a stick", is_empty_desktop)?;
        move_a_window(qmp, log, &mut Hand { x: 640, y: 400 })
    };
    let report = boot("usb-stick", &machine, &image, READY, actions)?;
    for text in ["BOOT COMPLETE: 15 of 15", "ok: Disk: USB disk", "keyboard and mouse over USB"] {
        if !report.log.contains(text) {
            return Err(format!("usb-stick: '{text}' is missing\n\n{}", report.log).into());
        }
    }
    println!("passed: usb-stick");

    // An old chipset, where the controller cannot send interrupts.
    let extra = "-device nec-usb-xhci,id=usb,msi=off,msix=off -device usb-kbd,bus=usb.0 \
         -device usb-tablet,bus=usb.0 -device usb-storage,bus=usb.0,drive=other";
    let machine = Machine {
        chipset: "pc,i8042=off",
        cpus: 1,
        extra: arguments(&(extra.to_owned() + &drive)),
        ..Default::default()
    };
    let actions: Actions = &|qmp, log| {
        wait_for_text(log, "shows its files in /usb")?;
        ask(qmp, log, "show /usb/holiday/note.txt", "screen: from another computer")?;
        ask(qmp, log, "desktop", "screen: The desktop is open")?;
        see(qmp, "the desktop", is_empty_desktop)?;
        press(qmp, &["f10", "down", "ret"])?;
        // The cross of the window, twice in case the first came too early.
        std::thread::sleep(Duration::from_secs(1));
        let (x, y) = (1067 * 32768 / 1280, 90 * 32768 / 800);
        for is_down in [true, false] {
            qmp.touch(x, y, is_down)?;
            std::thread::sleep(Duration::from_millis(100));
        }
        wait_for_text(log, "(files): Some(Finished(0))")
    };
    boot("usb-old", &machine, &image, READY, actions)?;
    println!("passed: usb-old");

    if std::fs::read(&stick)? != before {
        return Err("usb: the stick of the other computer was changed".into());
    }
    std::fs::remove_file(&stick)?;
    Ok(())
}
