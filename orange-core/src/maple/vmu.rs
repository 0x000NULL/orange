//! The VMU's flash as a card image (M4): 128 KB, formatted blank as Comstedt's "VMS flash memory"
//! page (mc.pp.se/dc/vms/flashmem.html, modified 2001-02-12; CLEAN-ROOM) lays a card out. The
//! image is in flash order. **Not wired to Maple yet:** the memory function's replies (the media
//! information, the device information's function data, the write sequence) have no allowed
//! source, so a plugged-in card is not seen by titles (COMPAT).

/// "128 kilobytes of storage ... 256 blocks of 512 bytes each."
pub const BLOCK: usize = 512;
pub const BLOCKS: usize = 256;
pub const SIZE: usize = BLOCK * BLOCKS;
/// "Of these blocks, 200 are available for user files" (0-199).
pub const USER_BLOCKS: u16 = 200;
/// The system files' blocks: "241 . . . 253 Directory" (253 first), "254 FAT", "255 Root block".
pub const DIRECTORY: u16 = 253;
pub const DIRECTORY_BLOCKS: u16 = 13;
pub const FAT: u16 = 254;
pub const ROOT: u16 = 255;
/// FAT entries: "0xfffc This block is unallocated", "0xfffa ... the last block in that file".
pub const FREE: u16 = 0xFFFC;
pub const LAST: u16 = 0xFFFA;

/// The BCD time a blank card is formatted with: ours (2000-01-01 00:00:00, a Saturday: 5 in the
/// page's "0 = monday"), so a blank card's bytes never depend on the host's clock.
pub const FORMAT_TIME: [u8; 8] = [0x20, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x05];

fn put16(img: &mut [u8], at: usize, v: u16) {
    img[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// A formatted blank card: user blocks zero, the FAT with every user and unused block free and
/// the system files chained, an empty directory, and the root block.
///
/// The root block's fields are the page's; **its author marks the block's format as partly unsure**
/// ("I'm not sure about the actual format of this block, apart from the following"), so every
/// root-block field here is **provisional**: 0x55 in bytes 0-15, the standard colour (byte 10h
/// 0), the format time at 30h, the FAT at 46h (block 254, 1 block), the directory at 4Ah (block
/// 253, 13 blocks), the icon at 4Eh (0), the user blocks at 50h (200). Every other byte is 0.
pub fn blank() -> Vec<u8> {
    let mut img = vec![0u8; SIZE];
    // the FAT: 256 little-endian entries, block 0's first
    let fat = FAT as usize * BLOCK;
    for b in 0..BLOCKS {
        put16(&mut img, fat + 2 * b, FREE);
    }
    // the directory, 253 down to 241 ("253 being the first block of the Directory, and 241 the last")
    for b in (DIRECTORY - DIRECTORY_BLOCKS + 1..=DIRECTORY).rev() {
        let next = if b == DIRECTORY - DIRECTORY_BLOCKS + 1 { LAST } else { b - 1 };
        put16(&mut img, fat + 2 * b as usize, next);
    }
    put16(&mut img, fat + 2 * FAT as usize, LAST);
    put16(&mut img, fat + 2 * ROOT as usize, LAST);
    // the root block (provisional, above)
    let root = ROOT as usize * BLOCK;
    img[root..root + 16].fill(0x55);
    img[root + 0x30..root + 0x38].copy_from_slice(&FORMAT_TIME);
    put16(&mut img, root + 0x46, FAT);
    put16(&mut img, root + 0x48, 1);
    put16(&mut img, root + 0x4A, DIRECTORY);
    put16(&mut img, root + 0x4C, DIRECTORY_BLOCKS);
    put16(&mut img, root + 0x50, USER_BLOCKS);
    img
}

/// One controller's VMU: its image, whether it is in, and whether it changed since the apps last
/// read it.
#[derive(Clone, Debug)]
pub struct Vmu {
    pub image: Vec<u8>,
    pub inserted: bool,
    pub dirty: bool,
}

impl Vmu {
    pub fn new(inserted: bool) -> Self {
        Vmu { image: blank(), inserted, dirty: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fat(img: &[u8], b: usize) -> u16 {
        let at = FAT as usize * BLOCK + 2 * b;
        u16::from_le_bytes([img[at], img[at + 1]])
    }

    #[test]
    fn a_blank_card_is_formatted_as_the_page_lays_it_out() {
        let img = blank();
        assert_eq!(img.len(), 131_072);
        // every user and unused block free
        assert!((0..=240).all(|b| fat(&img, b) == FREE));
        // the directory chain from 253 down to 241, then the FAT and the root as one-block files
        let mut b = DIRECTORY as usize;
        let mut chain = vec![b];
        while fat(&img, b) != LAST {
            b = fat(&img, b) as usize;
            chain.push(b);
        }
        assert_eq!(chain, (241..=253).rev().collect::<Vec<_>>());
        assert_eq!((fat(&img, 254), fat(&img, 255)), (LAST, LAST));
        // the root block and an empty directory
        let root = &img[255 * BLOCK..];
        assert!(root[..16].iter().all(|&b| b == 0x55));
        assert_eq!(&root[0x46..0x52], &[254, 0, 1, 0, 253, 0, 13, 0, 0, 0, 200, 0]);
        assert!(img[241 * BLOCK..254 * BLOCK].iter().all(|&b| b == 0));
        assert!(img[..200 * BLOCK].iter().all(|&b| b == 0));
    }
}
