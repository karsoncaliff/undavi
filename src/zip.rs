//! Zip files, as far as preset groups (`.ugp` files) need them: the files in one (stored
//! or deflated, the way zip tools make them), and a new one of files. See PKWARE's
//! APPNOTE.TXT for the format: each file's header and data, then a list of the files
//! (the central directory), then a record of where that list is.

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use std::io::{Read, Write};
use std::time::{SystemTime, UNIX_EPOCH};

/// The signatures each part starts with.
const FILE: u32 = 0x0403_4b50;
const LISTED: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
/// The end record without its comment.
const END_SIZE: usize = 22;
/// How files are compressed.
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// Flags: encrypted; the name is UTF-8.
const ENCRYPTED: u16 = 1;
const UTF8: u16 = 1 << 11;
/// The version of the format needed to read what's written (2.0: folders and
/// deflate).
const NEEDED: u16 = 20;

/// A file in a zip: where it is in it (`sound/Loud.usp`), and what's in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub data: Vec<u8>,
}

/// The files of a zip that were asked for, and what was left out of them: those
/// encrypted, compressed another way, damaged, or bigger than allowed.
#[derive(Debug, Default)]
pub struct Contents {
    pub files: Vec<File>,
    pub skipped: Vec<String>,
}

fn damaged() -> String {
    "it isn't a zip file, or it's damaged".into()
}

fn slice(zip: &[u8], at: usize, len: usize) -> Result<&[u8], String> {
    zip.get(at..at.checked_add(len).ok_or_else(damaged)?)
        .ok_or_else(damaged)
}

fn u16_at(zip: &[u8], at: usize) -> Result<u16, String> {
    let b = slice(zip, at, 2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(zip: &[u8], at: usize) -> Result<u32, String> {
    let b = slice(zip, at, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Where the end record is: the last one whose comment fits in what follows it.
fn find_end(zip: &[u8]) -> Option<usize> {
    let last = zip.len().checked_sub(END_SIZE)?;
    let first = last.saturating_sub(usize::from(u16::MAX));
    (first..=last).rev().find(|&at| {
        u32_at(zip, at).is_ok_and(|s| s == END)
            && u16_at(zip, at + 20).is_ok_and(|c| at + END_SIZE + usize::from(c) <= zip.len())
    })
}

/// The upper half of code page 437, which names are in when they aren't UTF-8 (the
/// format's first encoding, which Windows still uses).
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐\
                     └┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

fn name_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(name) => name.to_string(),
        Err(_) => bytes
            .iter()
            .map(|&b| match b {
                0..0x80 => char::from(b),
                _ => CP437.chars().nth(usize::from(b - 0x80)).unwrap_or('?'),
            })
            .collect(),
    }
}

fn crc(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

/// The files in `zip` that `wanted` asks for (by where they are in it), each at most
/// `limit` bytes, and `total` bytes in all. Folders aren't files. Fails if it isn't a
/// zip, or too big (a zip64 one, or more than `total`).
pub fn read(
    zip: &[u8],
    limit: usize,
    total: usize,
    wanted: impl Fn(&str) -> bool,
) -> Result<Contents, String> {
    let end = find_end(zip).ok_or_else(damaged)?;
    let count = u16_at(zip, end + 10)?;
    let list = u32_at(zip, end + 16)?;
    if count == u16::MAX || list == u32::MAX {
        return Err("it's too big".into());
    }
    let mut out = Contents::default();
    let mut read = 0;
    let mut at = list as usize;
    for _ in 0..count {
        if u32_at(zip, at)? != LISTED {
            return Err(damaged());
        }
        let flags = u16_at(zip, at + 8)?;
        let method = u16_at(zip, at + 10)?;
        let sum = u32_at(zip, at + 16)?;
        let packed = u32_at(zip, at + 20)? as usize;
        let size = u32_at(zip, at + 24)? as usize;
        let name_len = usize::from(u16_at(zip, at + 28)?);
        let extra_len = usize::from(u16_at(zip, at + 30)?);
        let comment_len = usize::from(u16_at(zip, at + 32)?);
        let header = u32_at(zip, at + 42)? as usize;
        let name = name_of(slice(zip, at + 46, name_len)?);
        at += 46 + name_len + extra_len + comment_len;
        if name.ends_with('/') || name.ends_with('\\') || !wanted(&name) {
            continue;
        }
        let usable = flags & ENCRYPTED == 0 && matches!(method, STORED | DEFLATED);
        if !usable || size > limit {
            out.skipped.push(name);
            continue;
        }
        read += size;
        if read > total {
            return Err("it's too big".into());
        }
        // The data follows the file's own header, whose name and extra field can be
        // longer or shorter than the list's.
        if u32_at(zip, header)? != FILE {
            return Err(damaged());
        }
        let skip = usize::from(u16_at(zip, header + 26)?) + usize::from(u16_at(zip, header + 28)?);
        let bytes = slice(zip, header + 30 + skip, packed)?;
        let data = if method == STORED {
            Some(bytes.to_vec())
        } else {
            let mut data = Vec::with_capacity(size);
            // (No more than it says, whatever the data says.)
            let mut inflate = DeflateDecoder::new(bytes).take(size as u64 + 1);
            inflate.read_to_end(&mut data).ok().map(|_| data)
        };
        match data {
            Some(data) if data.len() == size && crc(&data) == sum => {
                out.files.push(File { name, data });
            }
            _ => out.skipped.push(name),
        }
    }
    Ok(out)
}

/// A zip of `files`, deflated, with names in UTF-8, dated `when` (as UTC: the format
/// has no time zones).
pub fn write(files: &[File], when: SystemTime) -> Result<Vec<u8>, String> {
    let too_big = |_| "there's too much to put in a zip".to_string();
    let (time, date) = dos_time(when);
    let mut out: Vec<u8> = Vec::new();
    let mut list: Vec<u8> = Vec::new();
    for f in files {
        let mut deflate = DeflateEncoder::new(Vec::new(), Compression::default());
        let packed = (deflate.write_all(&f.data))
            .and_then(|()| deflate.finish())
            .map_err(|e| e.to_string())?;
        let name = f.name.as_bytes();
        let offset = u32::try_from(out.len()).map_err(too_big)?;
        let sizes = [
            crc(&f.data),
            u32::try_from(packed.len()).map_err(too_big)?,
            u32::try_from(f.data.len()).map_err(too_big)?,
        ];
        let name_len = u16::try_from(name.len()).map_err(too_big)?;
        // Its header, then the data.
        out.extend(FILE.to_le_bytes());
        for v in [NEEDED, UTF8, DEFLATED, time, date] {
            out.extend(v.to_le_bytes());
        }
        sizes.iter().for_each(|v| out.extend(v.to_le_bytes()));
        out.extend(name_len.to_le_bytes());
        out.extend(0u16.to_le_bytes());
        out.extend(name);
        out.extend(&packed);
        // Its place in the list: made by and for version 2.0 (MS-DOS), no extra field,
        // comment, disk or attributes.
        list.extend(LISTED.to_le_bytes());
        for v in [NEEDED, NEEDED, UTF8, DEFLATED, time, date] {
            list.extend(v.to_le_bytes());
        }
        sizes.iter().for_each(|v| list.extend(v.to_le_bytes()));
        for v in [name_len, 0, 0, 0, 0] {
            list.extend(v.to_le_bytes());
        }
        list.extend(0u32.to_le_bytes());
        list.extend(offset.to_le_bytes());
        list.extend(name);
    }
    let count = u16::try_from(files.len()).map_err(too_big)?;
    let list_at = u32::try_from(out.len()).map_err(too_big)?;
    let list_len = u32::try_from(list.len()).map_err(too_big)?;
    out.extend(list);
    out.extend(END.to_le_bytes());
    for v in [0, 0, count, count] {
        out.extend(u16::to_le_bytes(v));
    }
    out.extend(list_len.to_le_bytes());
    out.extend(list_at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

/// A time as zip files have it (MS-DOS's: two seconds at a time, from 1980), in UTC.
fn dos_time(when: SystemTime) -> (u16, u16) {
    let secs = when.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    // The day's date (Howard Hinnant's `civil_from_days`).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let (year, month, day) = match year {
        ..1980 => (1980, 1, 1),
        2108.. => (2107, 12, 31),
        year => (year, month, day),
    };
    let s = secs % 86_400;
    let time = (s / 3600) << 11 | (s % 3600 / 60) << 5 | (s % 60 / 2);
    let date = (year - 1980) << 9 | month << 5 | day;
    (time as u16, date as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn file(name: &str, data: &str) -> File {
        File {
            name: name.into(),
            data: data.as_bytes().to_vec(),
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        let files = [
            file("sound/Quiet.json", "{\"sensitivity\": 20}"),
            file("visualizer/catppuccin/Mocha.json", &"x".repeat(5000)),
            file("groups/Évening.json", ""),
        ];
        let zip = write(&files, SystemTime::now()).unwrap();
        let back = read(&zip, 1 << 20, 1 << 20, |_| true).unwrap();
        assert_eq!(back.files, files);
        assert!(back.skipped.is_empty());
        // Only what's asked for, and nothing too big.
        let back = read(&zip, 100, 1 << 20, |n| n.ends_with(".json")).unwrap();
        assert_eq!(back.files.len(), 2);
        assert_eq!(back.skipped, ["visualizer/catppuccin/Mocha.json"]);
        let back = read(&zip, 1 << 20, 1 << 20, |n| n.starts_with("sound/")).unwrap();
        assert_eq!(back.files, files[..1]);
        assert!(
            read(&zip, 1 << 20, 100, |_| true).is_err(),
            "too much in all"
        );
    }

    /// A zip as other tools make them: stored rather than deflated, a folder, a name in
    /// code page 437, and a comment.
    #[test]
    fn zips_from_elsewhere_read_too() {
        let data = b"{\"x\": 1}";
        let entries: [(&[u8], &[u8]); 3] = [
            (b"in/", b""),
            (b"in/caf\x82.json", data),
            (b"in/plain.json", b"{}"),
        ];
        let mut zip: Vec<u8> = Vec::new();
        let mut list: Vec<u8> = Vec::new();
        for (name, data) in entries {
            // What the file's header and its place in the list both have.
            let shared = |out: &mut Vec<u8>| {
                for v in [0u16, STORED, 0, 0x21] {
                    out.extend(v.to_le_bytes());
                }
                for v in [crc(data), data.len() as u32, data.len() as u32] {
                    out.extend(v.to_le_bytes());
                }
                out.extend((name.len() as u16).to_le_bytes());
                out.extend(0u16.to_le_bytes());
            };
            list.extend(LISTED.to_le_bytes());
            list.extend(10u16.to_le_bytes());
            list.extend(10u16.to_le_bytes());
            shared(&mut list);
            for v in [0u16, 0, 0] {
                list.extend(v.to_le_bytes());
            }
            list.extend(0u32.to_le_bytes());
            list.extend((zip.len() as u32).to_le_bytes());
            list.extend(name);
            zip.extend(FILE.to_le_bytes());
            zip.extend(10u16.to_le_bytes());
            shared(&mut zip);
            zip.extend(name);
            zip.extend(data);
        }
        let list_at = zip.len() as u32;
        zip.extend(&list);
        zip.extend(END.to_le_bytes());
        for v in [0u16, 0, 3, 3] {
            zip.extend(v.to_le_bytes());
        }
        zip.extend((list.len() as u32).to_le_bytes());
        zip.extend(list_at.to_le_bytes());
        let comment = b"made elsewhere";
        zip.extend((comment.len() as u16).to_le_bytes());
        zip.extend(comment);

        assert_eq!(CP437.chars().count(), 128);
        let back = read(&zip, 1 << 20, 1 << 20, |_| true).unwrap();
        let names: Vec<&str> = back.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["in/café.json", "in/plain.json"]);
        assert_eq!(back.files[0].data, data);
    }

    #[test]
    fn what_isnt_a_zip_says_so() {
        for bad in [
            &b""[..],
            b"PK",
            b"just some text that is long enough to look at",
        ] {
            assert!(read(bad, 1 << 20, 1 << 20, |_| true).is_err());
        }
        // Damaged data is left out, not read wrong.
        let mut zip = write(&[file("a.json", "{\"hello\": true}")], SystemTime::now()).unwrap();
        zip[38] ^= 0xFF;
        let back = read(&zip, 1 << 20, 1 << 20, |_| true).unwrap();
        assert!(back.files.is_empty());
        assert_eq!(back.skipped, ["a.json"]);
        // Cut short.
        let zip = write(&[file("a.json", "{}")], SystemTime::now()).unwrap();
        assert!(read(&zip[..zip.len() - 30], 1 << 20, 1 << 20, |_| true).is_err());
    }

    #[test]
    fn times_are_ms_dos_ones() {
        // 2001-09-09 01:46:40 UTC.
        let when = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        assert_eq!(
            dos_time(when),
            (1 << 11 | 46 << 5 | 20, 21 << 9 | 9 << 5 | 9)
        );
        // 2024-02-29 23:59:59, and before 1980.
        let when = UNIX_EPOCH + Duration::from_secs(1_709_251_199);
        assert_eq!(
            dos_time(when),
            (23 << 11 | 59 << 5 | 29, 44 << 9 | 2 << 5 | 29)
        );
        assert_eq!(dos_time(UNIX_EPOCH).1, 1 << 5 | 1);
    }
}
