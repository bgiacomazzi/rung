//! The data file of a project, `System/PEData.plf`: a header, then blocks
//! to the end of the file. A block is one version of one object. A save
//! appends blocks, so the last block of an object is its current state.
//!
//! Two layouts exist. The newer one (TIA Portal V14 on) ends every block
//! with its SHA-256; the older one (V13) has no hash and writes two kinds of
//! bare 20-byte marker between blocks.

use crate::bytes::Bytes;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// Most blocks read from one file.
pub const MAX_BLOCKS: usize = 8_000_000;

/// Which of the two file layouts a file has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// 46-byte header, 28-byte block header, no hashes. Written by V13.
    Older,
    /// 98-byte header, 44-byte block header, a SHA-256 after every block.
    /// Written by V14 and later.
    Newer,
}

impl Layout {
    fn header_len(self) -> usize {
        match self {
            Layout::Older => 46,
            Layout::Newer => 98,
        }
    }

    /// Bytes of a block before its object data.
    pub fn block_header_len(self) -> usize {
        match self {
            Layout::Older => 28,
            Layout::Newer => 44,
        }
    }

    fn hash_len(self) -> usize {
        match self {
            Layout::Older => 0,
            Layout::Newer => 32,
        }
    }
}

/// The product version in the file header, such as `1700.0.4302.1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductVersion(pub [u32; 4]);

impl ProductVersion {
    /// `V17`, `V15.1`: the first number is the version times a hundred.
    pub fn name(&self) -> String {
        let (major, minor) = (self.0[0] / 100, self.0[0] % 100);
        if minor == 0 {
            format!("V{major}")
        } else {
            format!("V{major}.{minor}")
        }
    }

    /// The four numbers with dots.
    pub fn dotted(&self) -> String {
        self.0.map(|part| part.to_string()).join(".")
    }
}

/// One version of one object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// Where the block starts in the file.
    pub offset: usize,
    /// Its length without the hash.
    pub size: usize,
    /// The object's type, an id of the type model or of a system table.
    pub type_id: u32,
    /// The object's id.
    pub object_id: u64,
    /// Flags; [`Block::DELETED`] marks a tombstone.
    pub flags: u16,
    /// How many offsets the table at the start of the object data has.
    pub slot_count: u8,
}

impl Block {
    /// Flag bit of a block that deletes its object.
    pub const DELETED: u16 = 0x04;

    /// True when this block deletes the object.
    pub fn is_deleted(&self) -> bool {
        self.flags & Self::DELETED != 0
    }
}

/// Why a file is not a readable data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerError {
    /// The first bytes are not those of a data file.
    NotAProjectFile,
    /// The file ends inside its header.
    ShortHeader,
    /// The hash in the header does not match the header.
    HeaderHash,
    /// A block states a size that does not fit: too small for a block
    /// header, or past the end of the file.
    BlockSize {
        /// Offset of the block.
        offset: usize,
    },
    /// A block's hash does not match its bytes.
    BlockHash {
        /// Offset of the block.
        offset: usize,
    },
    /// More blocks than [`MAX_BLOCKS`].
    TooManyBlocks,
}

impl std::fmt::Display for ContainerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContainerError::NotAProjectFile => {
                f.write_str("the file does not start like a TIA Portal data file")
            }
            ContainerError::ShortHeader => f.write_str("the file ends inside its header"),
            ContainerError::HeaderHash => f.write_str("the header does not match its own checksum"),
            ContainerError::BlockSize { offset } => {
                write!(
                    f,
                    "the block at byte {offset} states a size that does not fit in the file"
                )
            }
            ContainerError::BlockHash { offset } => {
                write!(
                    f,
                    "the block at byte {offset} does not match its own checksum"
                )
            }
            ContainerError::TooManyBlocks => {
                write!(f, "the file has more than {MAX_BLOCKS} blocks")
            }
        }
    }
}

/// A data file split into blocks.
#[derive(Debug)]
pub struct Container<'a> {
    /// The whole file.
    pub bytes: &'a [u8],
    /// Which layout it has.
    pub layout: Layout,
    /// The product version of the header.
    pub version: ProductVersion,
    /// Every block, in file order.
    pub blocks: Vec<Block>,
    /// Save and close markers met (older layout: the bare records).
    pub markers: usize,
    /// For each object, the index in `blocks` of its last block.
    current: HashMap<(u32, u64), usize>,
}

const OLD_COMMIT: &[u8] = b"\x0a$$COMMIT$$";
const OLD_CLOSE: &[u8] = b"\x0a##CLOSE###";
const OLD_MARKER_LEN: usize = 20;

/// True when the first bytes are those of a data file of either layout.
pub fn looks_like(head: &[u8]) -> bool {
    layout_of(head).is_some()
}

fn layout_of(head: &[u8]) -> Option<Layout> {
    match head.get(..8)? {
        [0x40, 0, 0, 0, _, 0, 0, 0] => Some(Layout::Newer),
        [0x40, 0, 1, 0, _, 0, 0, 0] => Some(Layout::Older),
        _ => None,
    }
}

impl<'a> Container<'a> {
    /// Splits a data file into blocks and checks every size and, in the
    /// newer layout, every hash. Nothing is copied.
    pub fn open(bytes: &'a [u8]) -> Result<Self, ContainerError> {
        let layout = layout_of(bytes).ok_or(ContainerError::NotAProjectFile)?;
        let file = Bytes(bytes);
        let header = file
            .slice(0, layout.header_len())
            .ok_or(ContainerError::ShortHeader)?;
        if layout == Layout::Newer && Sha256::digest(&header[..65]).as_slice() != &header[65..97] {
            return Err(ContainerError::HeaderHash);
        }
        let head = Bytes(header);
        let part = |index: usize| head.u32(24 + 4 * index).unwrap_or(0);
        let version = ProductVersion([part(0), part(1), part(2), part(3)]);

        let mut blocks = Vec::new();
        let mut markers = 0;
        let mut offset = layout.header_len();
        while offset < bytes.len() {
            if layout == Layout::Older {
                let marker = file
                    .slice(offset, OLD_MARKER_LEN)
                    .filter(|m| m.starts_with(OLD_COMMIT) || m.starts_with(OLD_CLOSE));
                if marker.is_some() {
                    markers += 1;
                    offset += OLD_MARKER_LEN;
                    continue;
                }
            }
            let bad = ContainerError::BlockSize { offset };
            let size = file.size(offset).ok_or(bad.clone())?;
            let end = offset
                .checked_add(size)
                .and_then(|end| end.checked_add(layout.hash_len()));
            if size < layout.block_header_len() || end.is_none_or(|end| end > bytes.len()) {
                return Err(bad);
            }
            let body = file.slice(offset, size).ok_or(bad.clone())?;
            if layout == Layout::Newer {
                let stored = file.slice(offset + size, 32).ok_or(bad.clone())?;
                if Sha256::digest(body).as_slice() != stored {
                    return Err(ContainerError::BlockHash { offset });
                }
            }
            let block = Bytes(body);
            let type_id = block.u32(4).ok_or(bad.clone())?;
            if layout == Layout::Newer && matches!(type_id, 0x7000c | 0x70014 | 0x70015) {
                markers += 1;
            }
            if blocks.len() >= MAX_BLOCKS {
                return Err(ContainerError::TooManyBlocks);
            }
            blocks.push(Block {
                offset,
                size,
                type_id,
                object_id: block.u64(8).ok_or(bad.clone())?,
                flags: block.u16(24).ok_or(bad.clone())?,
                slot_count: block.u8(26).ok_or(bad)?,
            });
            offset += size + layout.hash_len();
        }

        let mut current = HashMap::with_capacity(blocks.len());
        for (index, block) in blocks.iter().enumerate() {
            current.insert((block.type_id, block.object_id), index);
        }
        Ok(Self {
            bytes,
            layout,
            version,
            blocks,
            markers,
            current,
        })
    }

    /// The current block of every object that is not deleted, in file order.
    ///
    /// Earlier versions of an object stay in the file after a save. They are
    /// never returned: this reader shows the saved state of a project, not
    /// its history.
    pub fn current(&self) -> impl Iterator<Item = &Block> + '_ {
        let mut indexes: Vec<usize> = self.current.values().copied().collect();
        indexes.sort_unstable();
        indexes
            .into_iter()
            .map(|index| &self.blocks[index])
            .filter(|block| !block.is_deleted())
    }

    /// The current block of one object, unless it is deleted or absent.
    pub fn get(&self, type_id: u32, object_id: u64) -> Option<&Block> {
        let block = &self.blocks[*self.current.get(&(type_id, object_id))?];
        (!block.is_deleted()).then_some(block)
    }

    /// The bytes of a block, header included. Offsets inside an object count
    /// from here.
    pub fn block_bytes(&self, block: &Block) -> Bytes<'a> {
        Bytes(
            self.bytes
                .get(block.offset..block.offset + block.size)
                .unwrap_or(&[]),
        )
    }

    /// The object data of a block: what follows the block header.
    pub fn data(&self, block: &Block) -> Bytes<'a> {
        Bytes(
            self.block_bytes(block)
                .from(self.layout.block_header_len())
                .unwrap_or(&[]),
        )
    }

    /// The payload of a system object: a length, that many bytes, then `FF`.
    pub fn system_payload(&self, block: &Block) -> Option<&'a [u8]> {
        let data = self.data(block);
        data.slice(4, data.size(0)?)
    }
}

#[doc(hidden)]
pub mod testfile {
    //! Builds data files in test code, here and in the crates that open
    //! files through this reader. Nothing here comes from a real project.
    use super::*;

    /// A header of the given layout and product version.
    pub fn header(layout: Layout, version: [u32; 4]) -> Vec<u8> {
        let mut out = vec![
            0x40,
            0,
            if layout == Layout::Older { 1 } else { 0 },
            0,
            1,
            0,
            0,
            0,
        ];
        out.extend([0u8; 16]);
        for part in version {
            out.extend(part.to_le_bytes());
        }
        match layout {
            Layout::Older => {
                out.resize(45, 0);
                out.push(0xff);
            }
            Layout::Newer => {
                out.resize(65, 0);
                let hash = Sha256::digest(&out);
                out.extend(hash);
                out.push(0xff);
            }
        }
        out
    }

    /// One block with the given object data.
    pub fn block(
        layout: Layout,
        type_id: u32,
        object_id: u64,
        flags: u16,
        slots: u8,
        data: &[u8],
    ) -> Vec<u8> {
        let size = layout.block_header_len() + data.len();
        let mut out = Vec::new();
        out.extend((size as u32).to_le_bytes());
        out.extend(type_id.to_le_bytes());
        out.extend(object_id.to_le_bytes());
        out.extend([0u8; 8]);
        out.extend(flags.to_le_bytes());
        out.push(slots);
        out.push(5);
        if layout == Layout::Newer {
            out.extend([0u8; 16]);
        }
        out.extend(data);
        if layout == Layout::Newer {
            let hash = Sha256::digest(&out);
            out.extend(hash);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testfile::{block, header};
    use super::*;

    fn file(layout: Layout) -> Vec<u8> {
        let mut bytes = header(layout, [1700, 0, 4302, 1]);
        bytes.extend(block(layout, 0x1234, 7, 0, 0, b"first"));
        bytes.extend(block(layout, 0x1234, 8, 0, 0, b"other"));
        bytes.extend(block(layout, 0x1234, 7, 0, 0, b"second"));
        bytes
    }

    #[test]
    fn both_layouts_split_to_the_last_byte() {
        for layout in [Layout::Older, Layout::Newer] {
            let bytes = file(layout);
            let container = Container::open(&bytes).unwrap();
            assert_eq!(container.layout, layout);
            assert_eq!(container.blocks.len(), 3);
            assert_eq!(container.version.name(), "V17");
            assert_eq!(container.version.dotted(), "1700.0.4302.1");
        }
        assert_eq!(ProductVersion([1501, 0, 0, 0]).name(), "V15.1");
    }

    #[test]
    fn the_last_block_of_an_object_is_its_current_state() {
        let bytes = file(Layout::Newer);
        let container = Container::open(&bytes).unwrap();
        let current: Vec<&[u8]> = container.current().map(|b| container.data(b).0).collect();
        assert_eq!(current, [b"other".as_slice(), b"second".as_slice()]);
        assert_eq!(
            container.data(container.get(0x1234, 7).unwrap()).0,
            b"second"
        );
    }

    #[test]
    fn a_deleted_object_is_gone() {
        let mut bytes = file(Layout::Newer);
        bytes.extend(block(Layout::Newer, 0x1234, 7, Block::DELETED, 0, b""));
        let container = Container::open(&bytes).unwrap();
        assert!(container.get(0x1234, 7).is_none());
        assert_eq!(container.current().count(), 1);
    }

    #[test]
    fn older_layout_markers_are_stepped_over() {
        let mut bytes = file(Layout::Older);
        bytes.extend(OLD_COMMIT);
        bytes.extend([0u8; 8]);
        bytes.push(0xff);
        bytes.extend(block(Layout::Older, 0x1234, 9, 0, 0, b"late"));
        let container = Container::open(&bytes).unwrap();
        assert_eq!((container.blocks.len(), container.markers), (4, 1));
    }

    #[test]
    fn damage_is_an_error() {
        assert_eq!(
            Container::open(b"PK\x03\x04").unwrap_err(),
            ContainerError::NotAProjectFile
        );
        let good = file(Layout::Newer);
        assert_eq!(
            Container::open(&good[..60]).unwrap_err(),
            ContainerError::ShortHeader
        );
        let mut header_flip = good.clone();
        header_flip[30] ^= 1;
        assert_eq!(
            Container::open(&header_flip).unwrap_err(),
            ContainerError::HeaderHash
        );
        let mut body_flip = good.clone();
        body_flip[98 + 44] ^= 1;
        assert_eq!(
            Container::open(&body_flip).unwrap_err(),
            ContainerError::BlockHash { offset: 98 }
        );
        let mut huge = good.clone();
        huge[98..102].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            Container::open(&huge).unwrap_err(),
            ContainerError::BlockSize { offset: 98 }
        );
        let mut tiny = good.clone();
        tiny[98..102].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(
            Container::open(&tiny).unwrap_err(),
            ContainerError::BlockSize { offset: 98 }
        );
        assert!(Container::open(&good[..good.len() - 5]).is_err());
        let old = file(Layout::Older);
        assert!(Container::open(&old[..old.len() - 2]).is_err());
    }
}
