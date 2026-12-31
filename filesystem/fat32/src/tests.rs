use std::collections::BTreeMap;
use std::process::Command;

use super::*;

const SECTORS: usize = 70_000;

fn new_volume() -> Volume<Vec<u8>> {
    let mut disk = vec![0xa5; SECTORS * SECTOR as usize];
    format(&mut disk, &FormatOptions { label: "TEST", id: 1, cluster: 1, start: 0 }).unwrap();
    Volume::mount(disk).unwrap()
}

/// Lets an independent program look for mistakes, where it is installed.
fn check_with_fsck(volume: Volume<Vec<u8>>, name: &str) {
    let path = std::env::temp_dir().join(format!("luxe-fat32-{name}-{}.img", std::process::id()));
    std::fs::write(&path, volume.into_inner()).unwrap();
    if let Ok(output) = Command::new("fsck.fat").arg("-n").arg(&path).output() {
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success() && text.lines().count() == 2, "fsck.fat: {text}");
    } else {
        eprintln!("fsck.fat is not installed, so part of this test is skipped");
    }
    std::fs::remove_file(path).unwrap();
}

fn write_file(volume: &mut Volume<Vec<u8>>, path: &str, data: &[u8]) -> Result<()> {
    let id = volume.open(path, true)?;
    let result = volume.set_size(id, 0).and_then(|()| volume.write(id, 0, data));
    volume.close(id);
    result
}

fn read_file(volume: &mut Volume<Vec<u8>>, path: &str) -> Result<Vec<u8>> {
    let id = volume.open(path, false)?;
    let mut data = vec![0; volume.info(id)?.size as usize];
    let result = volume.read(id, 0, &mut data);
    volume.close(id);
    result.map(|_| data)
}

fn names(volume: &mut Volume<Vec<u8>>, path: &str) -> Vec<String> {
    let id = volume.open(path, false).unwrap();
    let items = volume.list(id).unwrap();
    volume.close(id);
    items.into_iter().map(|item| item.name).collect()
}

#[test]
fn timestamps_keep_their_parts() {
    let time = Timestamp::new(2026, 12, 30, 23, 59, 58);
    assert_eq!(time.parts(), (2026, 12, 30, 23, 59, 58));
    assert_eq!(Timestamp::default().parts(), (1980, 1, 1, 0, 0, 0));
}

#[test]
fn files_and_folders() {
    let mut v = new_volume();
    let empty = v.free_bytes();
    v.create_folder("/Documents").unwrap();
    v.create_folder("Documents/Räume und Träume 日本").unwrap();
    let long = "Documents/Räume und Träume 日本/A rather long name, with 𝄞 and more.text";
    write_file(&mut v, long, b"hello").unwrap();
    write_file(&mut v, "/UPPER.TXT", b"").unwrap();
    write_file(&mut v, "notes.txt", &[7; 3000]).unwrap();
    assert_eq!(names(&mut v, "/"), ["Documents", "UPPER.TXT", "notes.txt"]);
    assert_eq!(names(&mut v, "/documents/RÄUME UND TRÄUME 日本").len(), 1);
    assert_eq!(read_file(&mut v, long).unwrap(), b"hello");
    assert_eq!(read_file(&mut v, "NOTES.TXT").unwrap(), [7; 3000]);

    let mut v = Volume::mount(v.into_inner()).unwrap();
    assert_eq!(read_file(&mut v, long).unwrap(), b"hello");
    assert_eq!(v.remove("Documents"), Err(Error::NotEmpty));
    v.remove(long).unwrap();
    v.remove("Documents/Räume und Träume 日本").unwrap();
    v.remove("Documents").unwrap();
    v.remove("notes.txt").unwrap();
    v.remove("UPPER.TXT").unwrap();
    assert_eq!(v.free_bytes(), empty);
    assert!(names(&mut v, "/").is_empty());
    v.flush().unwrap();
    check_with_fsck(v, "folders");
}

#[test]
fn wrong_requests_are_errors() {
    let mut v = new_volume();
    write_file(&mut v, "file", b"x").unwrap();
    v.create_folder("folder").unwrap();
    assert_eq!(v.open("missing", false), Err(Error::NotFound));
    assert_eq!(v.open("missing/file", true), Err(Error::NotFound));
    assert_eq!(v.open("file/x", true), Err(Error::NotAFolder));
    assert_eq!(v.create_folder("FILE"), Err(Error::AlreadyExists));
    assert_eq!(v.create_folder("/"), Err(Error::AlreadyExists));
    for name in ["a:b", "..", "end.", "end ", "tab\t", &"x".repeat(256)] {
        assert_eq!(v.open(name, true), Err(Error::BadName));
    }
    let id = v.open("folder", false).unwrap();
    assert_eq!(v.write(id, 0, b"x"), Err(Error::NotAFile));
    assert_eq!(v.remove("folder"), Err(Error::InUse));
    v.close(id);
    let id = v.open("file", false).unwrap();
    assert_eq!(v.write(id, u64::from(u32::MAX), b"x"), Err(Error::TooLarge));
    assert_eq!(v.write(id, 100 << 20, b"x"), Err(Error::NoSpace));
    assert_eq!(v.info(id).unwrap().size, 1);
    assert_eq!(v.rename("file", "other"), Err(Error::InUse));
    v.close(id);
    assert_eq!(v.rename("folder", "folder/inside"), Err(Error::InUse));
    assert_eq!(v.rename("folder", "file"), Err(Error::AlreadyExists));
    v.flush().unwrap();
    check_with_fsck(v, "errors");
}

#[test]
fn renaming_and_moving() {
    let mut v = new_volume();
    v.create_folder("a").unwrap();
    v.create_folder("b").unwrap();
    v.create_folder("a/sub").unwrap();
    write_file(&mut v, "a/sub/file.txt", b"data").unwrap();
    v.rename("a/sub", "b/Moved folder").unwrap();
    v.rename("b/Moved folder/file.txt", "b/Moved folder/FILE.txt").unwrap();
    assert_eq!(names(&mut v, "b/Moved folder"), ["FILE.txt"]);
    assert_eq!(read_file(&mut v, "b/moved folder/file.txt").unwrap(), b"data");
    assert!(names(&mut v, "a").is_empty());
    v.flush().unwrap();
    check_with_fsck(v, "rename");
}

#[test]
fn many_similar_names() {
    let mut v = new_volume();
    v.create_folder("many").unwrap();
    for number in 0..300 {
        write_file(&mut v, &format!("many/Holiday picture {number}.jpeg"), &[number as u8])
            .unwrap();
    }
    for number in (0..300).step_by(3) {
        v.remove(&format!("many/holiday picture {number}.JPEG")).unwrap();
    }
    write_file(&mut v, &format!("many/{}", "n".repeat(255)), b"long").unwrap();
    assert_eq!(names(&mut v, "many").len(), 201);
    for number in (0..300).filter(|n| n % 3 != 0) {
        let data = read_file(&mut v, &format!("many/Holiday picture {number}.jpeg")).unwrap();
        assert_eq!(data, [number as u8]);
    }
    v.flush().unwrap();
    check_with_fsck(v, "many");
}

#[test]
fn random_use_matches_a_simple_model() {
    let mut v = new_volume();
    let empty = v.free_bytes();
    let mut model: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut random = 42u64;
    let mut next = || {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (random >> 33) as usize
    };
    for step in 0..6000 {
        let path = format!("File number {}", next() % 20);
        match next() % 10 {
            0 => {
                let expected =
                    if model.remove(&path).is_some() { Ok(()) } else { Err(Error::NotFound) };
                assert_eq!(v.remove(&path), expected);
            }
            1 => {
                let to = format!("File number {}", next() % 20);
                if model.contains_key(&path) && !model.contains_key(&to) {
                    v.rename(&path, &to).unwrap();
                    let data = model.remove(&path).unwrap();
                    model.insert(to, data);
                }
            }
            2 | 3 => {
                let size = next() % 9000;
                let id = v.open(&path, true).unwrap();
                v.set_size(id, size as u64).unwrap();
                v.close(id);
                model.entry(path).or_default().resize(size, 0);
            }
            _ => {
                let offset = next() % 9000;
                let data = vec![step as u8; next() % 4000];
                let id = v.open(&path, true).unwrap();
                v.write(id, offset as u64, &data).unwrap();
                v.close(id);
                let file = model.entry(path).or_default();
                if !data.is_empty() {
                    file.resize(file.len().max(offset + data.len()), 0);
                    file[offset..offset + data.len()].copy_from_slice(&data);
                }
            }
        }
        if step % 500 == 0 {
            v = Volume::mount(v.into_inner()).unwrap();
        }
    }
    for (path, data) in &model {
        assert!(read_file(&mut v, path).unwrap() == *data, "{path} differs");
    }
    assert_eq!(names(&mut v, "/").len(), model.len());
    // Exactly the space of the files and of the longer root folder is in use.
    let used: u64 = model.values().map(|d| (d.len() as u64).div_ceil(SECTOR) * SECTOR).sum();
    assert!(empty - v.free_bytes() - used <= 8 * SECTOR);
    v.flush().unwrap();
    check_with_fsck(v, "random");
}

#[test]
fn a_full_disk_is_not_damaged() {
    let mut v = new_volume();
    let chunk = vec![1; 1 << 20];
    let id = v.open("big", true).unwrap();
    let mut size = 0;
    while v.write(id, size, &chunk) == Ok(()) {
        size += chunk.len() as u64;
    }
    assert_eq!(v.write(id, size, &chunk), Err(Error::NoSpace));
    let rest = v.free_bytes();
    v.write(id, size, &vec![2; rest as usize]).unwrap();
    assert_eq!(v.free_bytes(), 0);
    assert_eq!(v.create_folder("more"), Err(Error::NoSpace));
    v.set_size(id, 10).unwrap();
    v.close(id);
    assert_eq!(read_file(&mut v, "big").unwrap(), [1; 10]);
    v.flush().unwrap();
    check_with_fsck(v, "full");
}

#[test]
fn damaged_volumes_give_errors_not_crashes() {
    let mut v = new_volume();
    v.create_folder("folder").unwrap();
    for number in 0..30 {
        write_file(&mut v, &format!("folder/some file {number}"), &[3; 2000]).unwrap();
    }
    let good = v.into_inner();
    let mut random = 5u64;
    for _ in 0..400 {
        let mut disk = good.clone();
        for _ in 0..20 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let value = (random >> 20) as usize;
            // Hit the header, the start of the table and the first clusters.
            let area = [0, 32 * 512, 1128 * 512][value % 3];
            disk[area + value / 3 % 1600] = (value >> 24) as u8;
        }
        let Ok(mut v) = Volume::mount(disk) else { continue };
        if let Ok(id) = v.open("folder", false) {
            let items = v.list(id).unwrap_or_default();
            v.close(id);
            for item in items {
                let _ = read_small(&mut v, &format!("folder/{}", item.name));
                let _ = v.remove(&format!("folder/{}", item.name));
            }
        }
        let _ = write_file(&mut v, "folder/new file", &[1; 5000]);
        let _ = v.flush();
    }

    /// Damaged entries can claim any size, so read a part only.
    fn read_small(v: &mut Volume<Vec<u8>>, path: &str) -> Result<usize> {
        let id = v.open(path, false)?;
        let result = v.read(id, 0, &mut [0; 4096]);
        v.close(id);
        result
    }
}

#[test]
fn lost_clusters_come_back() {
    let mut v = new_volume();
    v.create_folder("/A").unwrap();
    v.create_folder("/A/B").unwrap();
    let data: Vec<u8> = (0..60_000u32).map(|n| (n >> 3) as u8).collect();
    write_file(&mut v, "/A/B/kept", &data).unwrap();
    write_file(&mut v, "/empty", b"").unwrap();
    let open = v.open("/open", true).unwrap();
    v.write(open, 0, &data[..5000]).unwrap();
    assert_eq!(v.free_lost(), Ok(0));
    let free = v.free_bytes();
    // As if the computer had lost power before the file got its name.
    let lost = v.allocate_for_test(9);
    assert!(lost != 0 && v.free_bytes() < free);
    assert_eq!(v.free_lost(), Ok(9));
    assert_eq!((v.free_bytes(), v.free_lost()), (free, Ok(0)));
    assert_eq!(read_file(&mut v, "/A/B/kept").unwrap(), data);
    v.close(open);
    assert_eq!(read_file(&mut v, "/open").unwrap(), data[..5000]);
    v.flush().unwrap();
    check_with_fsck(v, "lost");
}
