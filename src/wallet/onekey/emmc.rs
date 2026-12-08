//! The OneKey Touch's eMMC: its two FAT volumes and the resource package on
//! the first (docs/wallets/onekey.md, *Touch: the eMMC*).
//!
//! **What is on it**, from the images' code: the bootloader and the
//! application both run FatFs with two logical drives on one physical
//! drive, `VolToPart` = `{0, 1}, {0, 2}` (read off both at run time: the
//! bootloader's at 0x200000EC, the application's at 0x200004C8), so drive
//! `0:` is the first MBR partition and `1:` the second. The bootloader's
//! strings name how the factory lays them out (its formatting routine is
//! not linked into the published 2.5.2, only its messages are left):
//! `f_fdisk(0, plist, work)`, `f_mkfs("0:")`, `f_setlabel("0:Onekey Data")`,
//! `f_mkdir("0:res")`, an empty `0:res/.ONEKEY_RESOURCE`, `f_mkdir("0:boot")`,
//! then `f_mkfs("1:")` and `f_setlabel("1:User Data")`. The application
//! mounts both (`fatfs.mount`: the drive `""`, then `"1:"`) and reads its
//! fonts and pictures from the first (`A:/res/...`, LVGL's drive `A` on
//! FatFs's default drive) and the user's wallpapers and NFTs from the second
//! (`1:/res/wallpapers`, `1:/res/nfts`). The resources are OneKey's
//! published package for the release (`res-<version>.zip`, a flat zip:
//! `.ONEKEY_RESOURCE`, the `lv_font_*.bin` fonts, PNGs), which a device gets
//! in `0:res/` from the factory or OneKey's app through the bootloader's
//! `EmmcFileWrite` (its handler writes the path the host names).
//!
//! So this board builds that layout host-side, as the factory would leave
//! it: an MBR with the two partitions, both FAT32, labelled as FatFs's
//! `f_setlabel` stores those names (upper case), `0:boot`, and the package's
//! files in `0:res/`. **A stand-in for the factory's programming**, declared
//! as such: the partition sizes (`plist`) and the part's capacity are not in
//! the published code [?].
//!
//! **How it is stored.** 8 GiB [?] of which a few hundred MiB are written:
//! a sparse medium of 4 KiB pages ([`Pages`]). The factory image is an
//! immutable base layer built once per open; what the firmware writes goes
//! to an overlay ([`Emmc`]). rsemu's eMMC takes it as a drive medium with
//! the `Reference` snapshot policy, so a machine snapshot does not copy
//! 8 GiB: the board's own save state carries the overlay instead
//! ([`Emmc::save`]), and the base is rebuilt from the same package (the
//! state file's identity names it).

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;

use fstool::fs::fat::{FatKind, FormatOpts, Timestamp, Volume};
use rsemu::core::error::BusError;
use rsemu::core::space::MemResult;
use rsemu::core::sync::Mutex;
use rsemu::dev::medium::{Medium, Snapshot};

use crate::firmware::zip::Zip;
use crate::wallet::state::{Reader, Writer};
use crate::{Error, Result};

/// Bytes per sector.
const SECTOR: usize = 512;
/// Bytes per page of the sparse store.
const PAGE: usize = 4096;
/// The user area: 8 GiB [?] (the part is not identified).
pub(crate) const CAPACITY: u64 = 8 << 30;
/// Where the first partition starts: 1 MiB in, as FatFs's `f_fdisk` and
/// every modern partitioner align [?].
const P1_START: u64 = 2048;
/// The first partition ("Onekey Data"): 1 GiB [?], room for the 183 MB
/// package of 4.12.0 several times over.
const P1_SECTORS: u64 = (1 << 30) / SECTOR as u64;
/// The volume serial numbers [`build`] gives the two volumes: fixed, so the
/// same package always makes the same bytes (a formatter derives them from
/// the clock).
const VOLUME_IDS: [u32; 2] = [0x4F4B_0001, 0x4F4B_0002];
/// The largest package member inflated: the biggest font in 4.12.0's is
/// 93 MB.
const MEMBER_MAX: u64 = 256 << 20;

type Page = Box<[u8; PAGE]>;

/// A sparse byte store in 4 KiB pages: what is not there reads as zero.
#[derive(Default, Clone)]
pub(crate) struct Pages(BTreeMap<u64, Page>);

impl core::fmt::Debug for Pages {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Pages({} held)", self.0.len())
    }
}

impl Pages {
    fn read(&self, offset: u64, dst: &mut [u8]) {
        let mut done = 0;
        while done < dst.len() {
            let at = offset + done as u64;
            let (page, within) = (at / PAGE as u64, (at % PAGE as u64) as usize);
            let n = (PAGE - within).min(dst.len() - done);
            match self.0.get(&page) {
                Some(p) => dst[done..done + n].copy_from_slice(&p[within..within + n]),
                None => dst[done..done + n].fill(0),
            }
            done += n;
        }
    }

    fn write(&mut self, offset: u64, src: &[u8]) {
        let mut done = 0;
        while done < src.len() {
            let at = offset + done as u64;
            let (page, within) = (at / PAGE as u64, (at % PAGE as u64) as usize);
            let n = (PAGE - within).min(src.len() - done);
            let part = &src[done..done + n];
            match self.0.get_mut(&page) {
                Some(p) => p[within..within + n].copy_from_slice(part),
                None if part.iter().all(|&b| b == 0) => {}
                None => {
                    let mut p: Page = Box::new([0; PAGE]);
                    p[within..within + n].copy_from_slice(part);
                    self.0.insert(page, p);
                }
            }
            done += n;
        }
    }

    /// Bytes held.
    fn held(&self) -> usize {
        self.0.len() * PAGE
    }
}

/// [`Pages`] as fstool's sector device, for building the factory image.
struct Build<'a>(&'a mut Pages);

impl fstool::device::SectorDriver for Build<'_> {
    type Error = core::convert::Infallible;

    fn sector_size(&self) -> u32 {
        SECTOR as u32
    }

    fn sector_count(&self) -> u64 {
        CAPACITY / SECTOR as u64
    }

    fn read_sectors(&mut self, lba: u64, buf: &mut [u8]) -> core::result::Result<(), Self::Error> {
        self.0.read(lba * SECTOR as u64, buf);
        Ok(())
    }

    fn write_sectors(&mut self, lba: u64, buf: &[u8]) -> core::result::Result<(), Self::Error> {
        self.0.write(lba * SECTOR as u64, buf);
        Ok(())
    }
}

fn stamp() -> Timestamp {
    Timestamp::from_ymd_hms(2024, 1, 1, 0, 0, 0)
}

fn fat<E: core::fmt::Debug>(what: &str) -> impl Fn(E) -> Error + '_ {
    move |e| Error::Emulator(format!("the Touch's eMMC, {what}: {e:?}"))
}

/// An MBR partition entry: LBA addressed (CHS "use the LBA fields"),
/// type 0x0C (FAT32, LBA).
fn mbr_entry(start: u64, sectors: u64) -> [u8; 16] {
    let mut e = [0u8; 16];
    e[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[4] = 0x0C;
    e[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    e[8..12].copy_from_slice(&(start as u32).to_le_bytes());
    e[12..16].copy_from_slice(&(sectors as u32).to_le_bytes());
    e
}

/// Format one FAT32 volume at `start` and run `fill` on it.
fn volume(
    pages: &mut Pages,
    start: u64,
    sectors: u64,
    label: &[u8; 11],
    id: u32,
    fill: impl FnOnce(&mut Volume<Build<'_>, SECTOR>) -> Result<()>,
) -> Result<()> {
    let mut opts = FormatOpts::default();
    opts.kind = Some(FatKind::Fat32);
    opts.volume_id = id;
    opts.label = *label;
    opts.time = stamp();
    let mut v = Volume::<Build<'_>, SECTOR>::format_at(Build(pages), start, sectors, &opts)
        .map_err(fat("format"))?;
    v.set_time(stamp());
    fill(&mut v)?;
    v.unmount().map_err(fat("unmount"))?;
    Ok(())
}

/// The factory image: the MBR, "Onekey Data" with `boot/` and `res/` (the
/// package's files, or only an empty `.ONEKEY_RESOURCE` without one), and
/// an empty "User Data".
///
/// `extra`: more files on the first volume, by path (`/data/x`; the
/// directories are made): what else the factory leaves there (the Pro's
/// image tail and its factory records, src/wallet/onekey.rs).
pub(crate) fn build_with(
    resources: Option<&[u8]>,
    extra: &[(&str, &[u8])],
    omit: &[&str],
) -> Result<Pages> {
    let mut pages = Pages::default();
    let p2_start = P1_START + P1_SECTORS;
    let p2_sectors = CAPACITY / SECTOR as u64 - p2_start;
    let mut mbr = [0u8; SECTOR];
    mbr[446..462].copy_from_slice(&mbr_entry(P1_START, P1_SECTORS));
    mbr[462..478].copy_from_slice(&mbr_entry(p2_start, p2_sectors));
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    pages.write(0, &mbr);

    let zip = resources.map(Zip::parse).transpose()?;
    volume(
        &mut pages,
        P1_START,
        P1_SECTORS,
        b"ONEKEY DATA",
        VOLUME_IDS[0],
        |v| {
            v.create_dir("/res").map_err(fat("mkdir res"))?;
            let mut flag = v
                .create_file("/res/.ONEKEY_RESOURCE")
                .map_err(fat("the resource flag"))?;
            flag.flush(v).map_err(fat("the resource flag"))?;
            v.create_dir("/boot").map_err(fat("mkdir boot"))?;
            for &(path, data) in extra {
                let what = |e| fat::<fstool::fs::fat::Error<_>>("a factory file")(e);
                let mut at = 0;
                while let Some(i) = path[at + 1..].find('/') {
                    at += 1 + i;
                    let dir = &path[..at];
                    if v.open_dir(dir).is_err() {
                        v.create_dir(dir).map_err(fat("mkdir"))?;
                    }
                }
                let mut f = v.open_or_create_file(path).map_err(what)?;
                f.set_len(v, 0).map_err(what)?;
                f.write_all(v, data).map_err(what)?;
                f.flush(v).map_err(what)?;
            }
            let (Some(zip), Some(bytes)) = (&zip, resources) else {
                return Ok(());
            };
            // The packages for 4.0.0 and before were zipped on a Mac: their
            // files sit under `res/`, beside `__MACOSX/` (the Finder's
            // AppleDouble metadata, `._<name>`), which is not a resource.
            let files = zip
                .members
                .iter()
                .filter(|m| !m.name.ends_with('/'))
                .filter(|m| !m.name.split('/').any(|c| c == "__MACOSX"))
                .filter(|m| {
                    !omit
                        .iter()
                        .any(|o| m.name.to_ascii_lowercase().ends_with(o))
                });
            for m in files {
                let name = m.name.rsplit('/').next().unwrap_or(&m.name);
                let data = zip.read_capped(bytes, m, MEMBER_MAX)?;
                let path = format!("/res/{name}");
                let what = |e| fat::<fstool::fs::fat::Error<_>>("a resource")(e);
                let mut f = v.open_or_create_file(&path).map_err(what)?;
                f.set_len(v, 0).map_err(what)?;
                f.write_all(v, &data).map_err(what)?;
                f.flush(v).map_err(what)?;
            }
            Ok(())
        },
    )?;
    volume(
        &mut pages,
        p2_start,
        p2_sectors,
        b"USER DATA  ",
        VOLUME_IDS[1],
        |_| Ok(()),
    )?;
    Ok(pages)
}

/// The Touch's eMMC user area as rsemu's eMMC sees it: the factory image
/// (shared, never written) under what the firmware has written since.
pub struct Emmc {
    base: Arc<Pages>,
    over: Mutex<BTreeMap<u64, Page>>,
    /// What the base was built from, for the snapshot reference.
    origin: String,
}

impl core::fmt::Debug for Emmc {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (base, over) = self.held();
        write!(
            f,
            "Emmc({}, {base} bytes from the factory, {over} written)",
            self.origin
        )
    }
}

impl Emmc {
    /// The eMMC over the factory image `base`, built from `origin`.
    pub(crate) fn new(base: Pages, origin: String) -> Emmc {
        Emmc {
            base: Arc::new(base),
            over: Mutex::new(BTreeMap::new()),
            origin,
        }
    }

    /// The overlay, for the board's save state.
    pub(crate) fn save(&self, w: &mut Writer) {
        let over = self.over.lock();
        w.str(&self.origin);
        w.u64(over.len() as u64);
        for (&i, p) in over.iter() {
            w.u64(i);
            w.bytes(&p[..]);
        }
    }

    /// The overlay back, from [`Emmc::save`]: refused when the state was
    /// saved over another factory image.
    pub(crate) fn load(&self, r: &mut Reader<'_>) -> Result<()> {
        let origin = r.str()?;
        if origin != self.origin {
            return Err(Error::State(format!(
                "the save state's eMMC was built from {origin}, this board's from {}",
                self.origin
            )));
        }
        let n = r.u64()?;
        let mut over = BTreeMap::new();
        for _ in 0..n {
            let i = r.u64()?;
            let bytes: [u8; PAGE] = r
                .bytes()?
                .try_into()
                .map_err(|_| Error::State(String::from("an eMMC page of the wrong size")))?;
            over.insert(i, Box::new(bytes));
        }
        *self.over.lock() = over;
        Ok(())
    }

    /// Bytes held: the factory image, then what was written over it.
    pub fn held(&self) -> (usize, usize) {
        (self.base.held(), self.over.lock().len() * PAGE)
    }

    /// A debugger's read of the user area as the firmware sees it.
    pub fn peek(&self, offset: u64, dst: &mut [u8]) {
        let over = self.over.lock();
        let mut done = 0;
        while done < dst.len() {
            let at = offset + done as u64;
            let (page, within) = (at / PAGE as u64, (at % PAGE as u64) as usize);
            let n = (PAGE - within).min(dst.len() - done);
            match over.get(&page) {
                Some(p) => dst[done..done + n].copy_from_slice(&p[within..within + n]),
                None => self.base.read(at, &mut dst[done..done + n]),
            }
            done += n;
        }
    }
}

impl Medium for Emmc {
    fn capacity(&self) -> u64 {
        CAPACITY
    }

    fn read_at(&self, offset: u64, dst: &mut [u8]) -> MemResult {
        if offset
            .checked_add(dst.len() as u64)
            .is_none_or(|e| e > CAPACITY)
        {
            return Err(BusError::BadAccess);
        }
        self.peek(offset, dst);
        Ok(())
    }

    fn write_at(&self, offset: u64, src: &[u8]) -> MemResult {
        if offset
            .checked_add(src.len() as u64)
            .is_none_or(|e| e > CAPACITY)
        {
            return Err(BusError::BadAccess);
        }
        let mut over = self.over.lock();
        let mut done = 0;
        while done < src.len() {
            let at = offset + done as u64;
            let (page, within) = (at / PAGE as u64, (at % PAGE as u64) as usize);
            let n = (PAGE - within).min(src.len() - done);
            let p = over.entry(page).or_insert_with(|| {
                let mut p: Page = Box::new([0; PAGE]);
                self.base.read(page * PAGE as u64, &mut p[..]);
                p
            });
            p[within..within + n].copy_from_slice(&src[done..done + n]);
            done += n;
        }
        Ok(())
    }

    /// The board's save state carries the overlay ([`Emmc::save`]); the
    /// machine snapshot only names the medium.
    fn snapshot(&self) -> Snapshot {
        Snapshot::Reference
    }

    fn describe(&self) -> String {
        format!("onekey-touch emmc {} bytes, {}", CAPACITY, self.origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factory_image_has_both_volumes() {
        let pages = build_with(None, &[], &[]).unwrap();
        let e = Emmc::new(pages, String::from("none"));
        let mut mbr = [0u8; SECTOR];
        e.peek(0, &mut mbr);
        assert_eq!(&mbr[510..], &[0x55, 0xAA]);
        assert_eq!(mbr[446 + 4], 0x0C);
        assert_eq!(mbr[462 + 4], 0x0C);
        // Each partition holds a FAT32 boot sector.
        for start in [P1_START, P1_START + P1_SECTORS] {
            let mut vbr = [0u8; SECTOR];
            e.peek(start * SECTOR as u64, &mut vbr);
            assert_eq!(&vbr[82..90], b"FAT32   ");
        }
        // Small: the FATs' zeros are not stored.
        assert!(e.held().0 < 4 << 20, "{:?}", e.held());
        // A write lands in the overlay and reads back; a save and a load
        // carry it.
        e.write_at(4096 * 3 + 5, b"hello").unwrap();
        let mut b = [0u8; 5];
        e.read_at(4096 * 3 + 5, &mut b).unwrap();
        assert_eq!(&b, b"hello");
        let mut w = Writer::new();
        e.save(&mut w);
        let saved = w.into_vec();
        let f = Emmc::new(build_with(None, &[], &[]).unwrap(), String::from("none"));
        f.load(&mut Reader::new(&saved)).unwrap();
        let mut c = [0u8; 5];
        f.read_at(4096 * 3 + 5, &mut c).unwrap();
        assert_eq!(&c, b"hello");
        let g = Emmc::new(Pages::default(), String::from("other"));
        assert!(g.load(&mut Reader::new(&saved)).is_err());
    }

    /// A stored-only zip of `files` (APPNOTE.TXT 4.3.7, 4.3.12, 4.3.16).
    fn zip(files: &[(&str, &[u8])]) -> alloc::vec::Vec<u8> {
        let mut out = alloc::vec::Vec::new();
        let mut dir = alloc::vec::Vec::new();
        for (name, data) in files {
            let at = out.len() as u32;
            let crc = crate::firmware::zip::crc32(data);
            let mut h = alloc::vec::Vec::new();
            h.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&[0, 0]);
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&h);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);
            dir.extend_from_slice(b"PK\x01\x02");
            dir.extend_from_slice(&[0, 0]);
            dir.extend_from_slice(&h);
            dir.extend_from_slice(&[0; 10]);
            dir.extend_from_slice(&at.to_le_bytes());
            dir.extend_from_slice(name.as_bytes());
        }
        let at = out.len() as u32;
        out.extend_from_slice(&dir);
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn the_package_lands_in_res_on_the_first_volume() {
        let pkg = zip(&[
            (".ONEKEY_RESOURCE", b"flag"),
            ("lv_font_test.bin", &[7u8; 10_000]),
        ]);
        let mut pages = build_with(Some(&pkg), &[], &[]).unwrap();
        let mut v = Volume::<Build<'_>, SECTOR>::mount_partition(Build(&mut pages), 1).unwrap();
        let mut f = v.open_file("/res/lv_font_test.bin").unwrap();
        let mut got = alloc::vec![0u8; f.len() as usize];
        f.read_exact(&mut v, &mut got).unwrap();
        assert_eq!(got, [7u8; 10_000]);
        let mut f = v.open_file("/res/.ONEKEY_RESOURCE").unwrap();
        assert_eq!(f.len(), 4);
        let mut flag = [0u8; 4];
        f.read_exact(&mut v, &mut flag).unwrap();
        assert_eq!(&flag, b"flag");
        assert!(v.open_dir("/boot").is_ok());
        drop(v);
        let v = Volume::<Build<'_>, SECTOR>::mount_partition(Build(&mut pages), 2).unwrap();
        assert_eq!(v.kind(), FatKind::Fat32);
    }

    #[test]
    fn a_mac_zipped_package_leaves_its_metadata_out() {
        let pkg = zip(&[
            ("res/lv_font_test.bin", b"font"),
            ("__MACOSX/res/._lv_font_test.bin", b"apple"),
        ]);
        let mut pages = build_with(Some(&pkg), &[], &[]).unwrap();
        let mut v = Volume::<Build<'_>, SECTOR>::mount_partition(Build(&mut pages), 1).unwrap();
        assert_eq!(v.open_file("/res/lv_font_test.bin").unwrap().len(), 4);
        assert!(v.open_file("/res/._lv_font_test.bin").is_err());
    }
}
