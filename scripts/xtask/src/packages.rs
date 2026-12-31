//! Makes packages, the repository and the system update.
//!
//! `packages/NAME/info.txt` describes a package. Programs that it names come
//! from the crate `packages/programs`, the icon from `icon.png`, and everything
//! in `files` goes along as it is.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use luxe_package::{Content, Entry, Head, Index, Info, Key, SYSTEM, Signer, hash, pack, seal_text};

use crate::{First, Result, contents, output, pictures, root, target_folder};

/// The packages that come with this source.
const PACKAGES: [&str; 5] = ["clock", "english-words", "letters", "mines", "read-page"];
pub const INDEX: &str = "index.luxe";

type Files = Vec<(String, Vec<u8>)>;

/// Where the secret key is, which never goes into the repository of the source.
fn key_path() -> PathBuf {
    let path = std::env::var_os("LUXE_KEY").map(PathBuf::from);
    path.unwrap_or_else(|| root().join("signing-key/luxe-os.key"))
}

fn public_key_path() -> PathBuf {
    root().join("assets/keys/luxe-os.txt")
}

/// The secret key, if this computer has it.
pub fn signer() -> Result<Option<Signer>> {
    let path = key_path();
    if !path.exists() {
        return Ok(None);
    }
    let signer = Signer::parse(&std::fs::read_to_string(&path)?);
    let signer = signer.ok_or_else(|| format!("{} holds no key", path.display()))?;
    // Otherwise Luxe OS would refuse everything that is signed with it.
    if !std::fs::read_to_string(public_key_path())?.contains(signer.public_text().trim()) {
        return Err(format!("{} does not belong to assets/keys", path.display()).into());
    }
    Ok(Some(signer))
}

/// Creates the pair of keys that signs packages.
pub fn create_key() -> Result<()> {
    let (secret, public) = (key_path(), public_key_path());
    if secret.exists() || public.exists() {
        let text = "there is a key already. With a new one, every installed Luxe OS would refuse \
                    the next update";
        return Err(text.into());
    }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random numbers: {e}"))?;
    let signer = Signer::new(bytes);
    let folder = secret.parent().ok_or("the key needs a folder")?;
    std::fs::create_dir_all(folder)?;
    std::fs::create_dir_all(public.parent().ok_or("the key needs a folder")?)?;
    let warning = "This key signs packages and updates of Luxe OS. Whoever has it can publish\n\
                   programs that every Luxe OS trusts. Keep a copy, and never publish it.\n";
    std::fs::write(&secret, format!("{warning}{}", signer.secret_text()))?;
    let about = "Luxe OS trusts packages and updates that this key has signed.\n";
    std::fs::write(&public, format!("{about}{}", signer.public_text()))?;
    println!("Created {}. Keep a copy, and never publish it", secret.display());
    Ok(())
}

fn description(name: &str) -> Result<Info> {
    let path = root().join("packages").join(name).join("info.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let info = Info::parse(&text.replace("\r\n", "\n"));
    let info = info.filter(|info| info.name == name);
    Ok(info.ok_or_else(|| format!("{} is not a good description", path.display()))?)
}

/// The version of the system comes from the source, not from its description.
pub fn system_description() -> Result<Info> {
    let info = description(SYSTEM)?;
    let source = env!("CARGO_PKG_VERSION");
    if info.version.to_string() != source {
        return Err(format!("packages/{SYSTEM}/info.txt has to describe version {source}").into());
    }
    Ok(info)
}

fn read_folder(folder: &Path, start: &str, files: &mut Files) -> Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    let mut items = std::fs::read_dir(folder)?
        .map(|item| Ok(item?.path()))
        .collect::<Result<Vec<PathBuf>>>()?;
    items.sort();
    for path in items {
        let name = format!("{start}{}", path.file_name().unwrap_or_default().to_string_lossy());
        if path.is_dir() {
            read_folder(&path, &format!("{name}/"), files)?;
        } else {
            files.push((name, std::fs::read(&path)?));
        }
    }
    Ok(())
}

/// Collects what belongs to a package.
fn collect(info: &Info) -> Result<Files> {
    let folder = root().join("packages").join(&info.name);
    let programs = target_folder().join("x86_64-unknown-none/release");
    let mut files = Vec::new();
    for name in info.app.iter().chain(&info.commands) {
        files.push((name.clone(), std::fs::read(programs.join(name))?));
    }
    if folder.join("icon.png").exists() {
        files.push(("icon.qoi".into(), pictures::convert(&folder.join("icon.png"))?));
    }
    read_folder(&folder.join("files"), "", &mut files)?;
    Ok(files)
}

/// A package with its place in an index.
pub fn seal(info: &Info, files: &Files, signer: &Signer) -> Result<(Entry, Vec<u8>)> {
    let name = format!("{}-{}.luxe", info.name, info.version);
    let package = pack(info, files, signer).ok_or_else(|| format!("{name} is not possible"))?;
    let key = Key::parse(&signer.public_text()).ok_or("the key is damaged")?;
    let head = Head::open(&package, &[key]).ok_or_else(|| format!("{name} is damaged"))?;
    let entry = Entry {
        info: info.without_files(),
        path: name,
        length: package.len() as u64,
        head: head.length as u64,
        size: head.info.size(),
        hash: hash(&package[..head.length]),
    };
    Ok((entry, package))
}

/// An index and its packages, as files of a repository.
pub fn repository(
    packages: Vec<(Entry, Vec<u8>)>,
    (number, date): (u64, u64),
    signer: &Signer,
) -> Files {
    let mut files = Vec::new();
    let mut index = Index { number, date, entries: Vec::new() };
    for (entry, package) in packages {
        files.push((entry.path.clone(), package));
        index.entries.push(entry);
    }
    files.push((INDEX.into(), seal_text(&index.write(), signer)));
    files
}

/// The packages that come with the system, so that some can be installed
/// without a network. Without the secret key there are none.
pub fn on_the_disk() -> Result<Files> {
    let Some(signer) = signer()? else {
        println!("No signing key here, so no packages go on the disk");
        return Ok(Vec::new());
    };
    let packages = all(&signer)?;
    // The number stays the same, so that the same source gives the same disk.
    Ok(repository(packages, (0, 0), &signer))
}

fn all(signer: &Signer) -> Result<Vec<(Entry, Vec<u8>)>> {
    let one = |name: &&str| {
        let info = description(name)?;
        seal(&info, &collect(&info)?, signer)
    };
    PACKAGES.iter().map(one).collect()
}

/// The description of the files of a system, which goes next to them.
pub fn describe_system(files: &Files) -> Result<String> {
    let mut info = system_description()?;
    info.files = files
        .iter()
        .map(|(path, file)| Content {
            path: path.clone(),
            size: file.len() as u64,
            packed: 0,
            hash: hash(file),
        })
        .collect();
    let text = info.write();
    match Info::parse(&text) {
        Some(_) => Ok(text),
        None => Err("the files of the system cannot be described".into()),
    }
}

/// Writes everything for a repository to `build/repository`.
pub fn publish() -> Result<()> {
    let signer = signer()?.ok_or("the signing key is not here. See DEVELOPMENT.md")?;
    let system = contents(First::Desktop)?;
    let mut packages = all(&signer)?;
    let info = system_description()?;
    packages.push(seal(&info, &system.files, &signer)?);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs();
    let folder = output()?.join("repository");
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    std::fs::create_dir_all(&folder)?;
    for (name, file) in repository(packages, (now, now), &signer) {
        println!("{name}: {} KiB", file.len().div_ceil(1024));
        std::fs::write(folder.join(name), file)?;
    }
    println!("Created {}", folder.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_package_has_a_good_description() {
        for name in PACKAGES {
            let info = description(name).unwrap();
            assert!(info.name != SYSTEM && !info.news.is_empty(), "{name}");
            assert_eq!(
                info.app.is_some(),
                root().join("packages").join(name).join("icon.png").exists(),
                "{name}"
            );
            for need in &info.needs {
                assert!(need.name == SYSTEM || PACKAGES.contains(&need.name.as_str()), "{name}");
            }
        }
        assert_eq!(system_description().unwrap().name, SYSTEM);
    }

    #[test]
    fn the_public_key_is_good() {
        let text = std::fs::read_to_string(public_key_path()).unwrap();
        assert!(Key::parse(&text).is_some() && !text.contains("secret"));
    }
}
