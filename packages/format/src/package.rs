//! The file of a package.
//!
//! `LUXEPKG1`, the signature, the length of the description as four bytes, the
//! description, and then every file packed with DEFLATE.

use alloc::string::String;
use alloc::vec::Vec;

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use sha2::{Digest, Sha256};

use crate::info::{Content, LONGEST_INFO};
use crate::signature::{LENGTH, PACKAGE};
use crate::{Info, Key, Signer};

const MAGIC: &[u8; 8] = b"LUXEPKG1";
/// Bytes in front of the description.
pub const HEAD: usize = MAGIC.len() + LENGTH + 4;

pub fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The part of a package in front of the packed files.
#[derive(Clone, Debug)]
pub struct Head {
    pub info: Info,
    /// The description as it was signed.
    pub text: String,
    pub signature: [u8; LENGTH],
    /// Where the first file starts.
    pub length: usize,
}

impl Head {
    /// How long this part is, from the first [`HEAD`] bytes.
    pub fn length(start: &[u8]) -> Option<usize> {
        let length = start.get(HEAD - 4..HEAD)?.first_chunk::<4>()?;
        let length = u32::from_le_bytes(*length) as usize;
        (start.starts_with(MAGIC) && length <= LONGEST_INFO).then_some(HEAD + length)
    }

    /// Returns `None` if it is damaged or none of the keys has signed it.
    pub fn open(file: &[u8], keys: &[Key]) -> Option<Self> {
        let length = Self::length(file)?;
        let text = file.get(HEAD..length)?;
        let signature = file.get(MAGIC.len()..MAGIC.len() + LENGTH)?;
        Self::check(text, signature, keys).map(|head| Self { length, ..head })
    }

    /// The same for something whose hash was signed, so that it is known to be
    /// right.
    pub fn open_checked(file: &[u8]) -> Option<Self> {
        let length = Self::length(file)?;
        let text = core::str::from_utf8(file.get(HEAD..length)?).ok()?;
        let signature = *file.get(MAGIC.len()..)?.first_chunk()?;
        Some(Self { info: Info::parse(text)?, text: text.into(), signature, length })
    }

    /// The same with a description and a signature that are kept on their own.
    pub fn check(text: &[u8], signature: &[u8], keys: &[Key]) -> Option<Self> {
        if !keys.iter().any(|key| key.accepts(PACKAGE, text, signature)) {
            return None;
        }
        let text = core::str::from_utf8(text).ok()?;
        let info = Info::parse(text).filter(Info::has_its_programs)?;
        let signature = *signature.first_chunk()?;
        Some(Self { info, text: text.into(), signature, length: 0 })
    }

    /// Where each packed file starts in the package.
    pub fn places(&self) -> impl Iterator<Item = (u64, &Content)> {
        let mut at = self.length as u64;
        self.info.files.iter().map(move |file| {
            at += file.packed;
            (at - file.packed, file)
        })
    }
}

/// Puts files into a package. The list of files in the description is ignored.
pub fn pack(info: &Info, files: &[(String, Vec<u8>)], signer: &Signer) -> Option<Vec<u8>> {
    let mut info = info.without_files();
    let mut data = Vec::new();
    for (path, file) in files {
        let packed = compress_to_vec(file, 9);
        info.files.push(Content {
            path: path.clone(),
            size: file.len() as u64,
            packed: packed.len() as u64,
            hash: hash(file),
        });
        data.extend(packed);
    }
    let text = info.write();
    // Nobody should publish what others refuse.
    if Info::parse(&text).as_ref() != Some(&info) || !info.has_its_programs() {
        return None;
    }
    let mut package = Vec::from(*MAGIC);
    package.extend(signer.sign(PACKAGE, text.as_bytes()));
    package.extend((text.len() as u32).to_le_bytes());
    package.extend(text.as_bytes());
    package.extend(data);
    Some(package)
}

/// Unpacks one file and compares it with the description.
pub fn unpack(content: &Content, packed: &[u8]) -> Option<Vec<u8>> {
    let file = decompress_to_vec_with_limit(packed, content.size as usize).ok()?;
    (file.len() as u64 == content.size && hash(&file) == content.hash).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Version;

    fn example() -> (Info, Vec<(String, Vec<u8>)>) {
        let info = Info {
            name: "mines".into(),
            version: Version(1, 0, 0),
            title: "Mines".into(),
            summary: "A game".into(),
            app: Some("mines".into()),
            ..Info::default()
        };
        let program = (0..50_000u32).map(|n| ((n * n) >> 5) as u8).collect();
        (info, vec![("mines".into(), program), ("empty.txt".into(), vec![])])
    }

    #[test]
    fn packages_come_back_the_same() {
        let signer = Signer::new([1; 32]);
        let keys = [Key::parse(&signer.public_text()).unwrap()];
        let (info, files) = example();
        let package = pack(&info, &files, &signer).unwrap();
        let head = Head::open(&package, &keys).unwrap();
        assert_eq!(head.info.without_files(), info);
        let mut end = 0;
        for ((at, content), (path, file)) in head.places().zip(&files) {
            end = (at + content.packed) as usize;
            assert_eq!(&content.path, path);
            let packed = &package[at as usize..end];
            assert_eq!(unpack(content, packed).as_ref(), Some(file));
            assert!(unpack(content, &packed[..packed.len() - 1]).is_none());
        }
        assert_eq!(end, package.len());
        let again = Head::check(head.text.as_bytes(), &head.signature, &keys).unwrap();
        assert_eq!(again.info, head.info);
        // A program without its file.
        assert!(pack(&info, &files[1..], &signer).is_none());
    }

    #[test]
    fn every_changed_byte_is_noticed() {
        let signer = Signer::new([1; 32]);
        let keys = [Key::parse(&signer.public_text()).unwrap()];
        let (info, mut files) = example();
        files[0].1.truncate(300);
        let package = pack(&info, &files, &signer).unwrap();
        let is_good = |package: &[u8]| {
            Head::open(package, &keys).is_some_and(|head| {
                head.places().all(|(at, content)| {
                    let place = at as usize..(at + content.packed) as usize;
                    package.get(place).is_some_and(|packed| unpack(content, packed).is_some())
                })
            })
        };
        assert!(is_good(&package));
        let start = Head::length(&package).unwrap();
        let mut noticed = 0;
        for index in 0..package.len() {
            let mut bad = package.clone();
            bad[index] ^= 0x10;
            if is_good(&bad) {
                // DEFLATE has a few bits without a meaning at the end of a file.
                assert!(index >= start, "{index}");
            } else {
                noticed += 1;
            }
            assert!(!is_good(&package[..index]));
        }
        assert!(noticed + 4 >= package.len());
        let other = Signer::new([2; 32]);
        assert!(!is_good(&pack(&info, &files, &other).unwrap()));
    }

    #[test]
    fn files_cannot_grow_without_limit() {
        let zeros = vec![0; 1 << 20];
        let packed = compress_to_vec(&zeros, 9);
        let content = Content {
            path: "a".into(),
            size: 1000,
            packed: packed.len() as u64,
            hash: hash(&zeros[..1000]),
        };
        assert!(unpack(&content, &packed).is_none());
    }
}
