use ftl_utils::static_assert;

pub const CDB_LEN: usize = 16;

pub const STATUS_GOOD: u8 = 0x00;
pub const STATUS_CHECK_CONDITION: u8 = 0x02;

const OPCODE_INQUIRY: u8 = 0x12;
const OPCODE_READ_16: u8 = 0x88;
const OPCODE_WRITE_16: u8 = 0x8a;
const OPCODE_SERVICE_ACTION_IN_16: u8 = 0x9e;
const SERVICE_ACTION_READ_CAPACITY_16: u8 = 0x10;

#[derive(Clone, Copy)]
#[repr(C, packed)]
struct InquiryCdb {
    opcode: u8,
    evpd: u8,
    page_code: u8,
    alloc_len: u16,
    control: u8,
    padding: [u8; 10],
}

#[derive(Clone, Copy)]
#[repr(C, packed)]
struct ReadCapacity16Cdb {
    opcode: u8,
    service_action: u8,
    lba: u64,
    alloc_len: u32,
    reserved: u8,
    control: u8,
}

#[derive(Clone, Copy)]
#[repr(C, packed)]
struct ReadWrite16Cdb {
    opcode: u8,
    flags: u8,
    lba: u64,
    blocks: u32,
    group: u8,
    control: u8,
}

#[repr(C, packed)]
pub struct InquiryData {
    peripheral: u8,
    rmb: u8,
    version: u8,
    response_format: u8,
    additional_len: u8,
    flags: [u8; 3],
    vendor: [u8; 8],
    product: [u8; 16],
    revision: [u8; 4],
}

impl InquiryData {
    pub fn qualifier(&self) -> Qualifier {
        Qualifier::from_bits(self.peripheral >> 5)
    }

    pub fn device_type(&self) -> DeviceType {
        DeviceType::from_bits(self.peripheral & 0x1f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Qualifier {
    Connected,
    NotConnected,
    NotSupported,
    Reserved(u8),
    VendorSpecific(u8),
}

impl Qualifier {
    fn from_bits(bits: u8) -> Self {
        match bits {
            0b000 => Self::Connected,
            0b001 => Self::NotConnected,
            0b011 => Self::NotSupported,
            0b100..=0b111 => Self::VendorSpecific(bits),
            _ => Self::Reserved(bits),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceType {
    DirectAccess,
    Other(u8),
}

impl DeviceType {
    fn from_bits(bits: u8) -> Self {
        match bits {
            0x00 => Self::DirectAccess,
            _ => Self::Other(bits),
        }
    }
}

#[repr(C, packed)]
pub struct ReadCapacity16Data {
    last_lba: u64,
    block_size: u32,
    reserved: [u8; 20],
}

impl ReadCapacity16Data {
    pub fn block_size(&self) -> usize {
        u32::from_be(self.block_size) as usize
    }

    pub fn num_blocks(&self) -> u64 {
        let last_lba = u64::from_be(self.last_lba);
        last_lba.saturating_add(1)
    }
}

/// A SCSI target identifier, i.e. a disk ID.
///
/// A virtio-scsi device can have multiple disks.
#[derive(Debug, Clone, Copy)]
pub struct Target(pub u8);

/// A SCSI command descriptor block.
#[derive(Clone, Copy)]
#[repr(C)]
pub union Cdb {
    inquiry: InquiryCdb,
    read_capacity: ReadCapacity16Cdb,
    read_write: ReadWrite16Cdb,
}

static_assert!(size_of::<Cdb>() == CDB_LEN);

impl Cdb {
    pub fn inquiry() -> Self {
        let alloc_len = size_of::<InquiryData>() as u16;
        Self {
            inquiry: InquiryCdb {
                opcode: OPCODE_INQUIRY,
                evpd: 0,
                page_code: 0,
                alloc_len: alloc_len.to_be(),
                control: 0,
                padding: [0; 10],
            },
        }
    }

    pub fn read_capacity() -> Self {
        let alloc_len = size_of::<ReadCapacity16Data>() as u32;
        Self {
            read_capacity: ReadCapacity16Cdb {
                opcode: OPCODE_SERVICE_ACTION_IN_16,
                service_action: SERVICE_ACTION_READ_CAPACITY_16,
                lba: 0,
                alloc_len: alloc_len.to_be(),
                reserved: 0,
                control: 0,
            },
        }
    }

    pub fn read16(lba: u64, blocks: u32) -> Self {
        Self::read_write16(OPCODE_READ_16, lba, blocks)
    }

    pub fn write16(lba: u64, blocks: u32) -> Self {
        Self::read_write16(OPCODE_WRITE_16, lba, blocks)
    }

    fn read_write16(opcode: u8, lba: u64, blocks: u32) -> Self {
        Self {
            read_write: ReadWrite16Cdb {
                opcode,
                flags: 0,
                lba: lba.to_be(),
                blocks: blocks.to_be(),
                group: 0,
                control: 0,
            },
        }
    }
}
