use cfg_if::cfg_if;

// --- GENERAL ---
//Hostnames that should not get rowhammered
pub static FORBIDDEN_HOSTNAMES: [&str; 2] = ["illidan", "miranda"];

// --- SYSTEM CONFIG ---
//2log of the page size
pub static PAGE_SIZE_BITS: u32 = 12;
pub static PAGE_SIZE: usize = 1 << PAGE_SIZE_BITS;
pub static PAGE_OFFSET_MASK: usize = PAGE_SIZE - 1;
pub static PAGE_ALIGN_MASK: usize = !PAGE_OFFSET_MASK;
//Bitmask for the present bit of an entry in the pagemap
pub static PRESENT_MASK: u64 = 1 << 63;
//Bitmask for the swap bit of an entry in the pagemap
pub static SWAP_MASK: u64 = 1 << 62;

//Kernel module files
pub static PROC_ALLOC_PHYS: &str = "/proc/alloc_phys";
pub static DEV_ALLOC_PHYS: &str = "/dev/alloc_phys"; //For executable mappings
pub static PROC_ENTER_NOFILL: &str = "/proc/enter_nofill";
pub static PROC_EXIT_NOFILL: &str = "/proc/exit_nofill";
pub static PROC_WBINVD: &str = "/proc/wbinvd";
pub static PROC_WBINVD_ALL: &str = "/proc/wbinvd_all";
pub static PROC_MODULE: &str = "/proc/module";
pub static PROC_PT_MODULE: &str = "/proc/pt_module";
pub static PROC_ARM_CACHING: &str = "/proc/caching";
//IMPORTANT!! isolate core 2 and 3, 2 should be free of any interferances,
//launch this loader on core 3
pub const TEST_CORE_NR: u32 = 2; //careful to match with kernel module!!
pub const MANAGEMENT_CORE_NR: u32 = 3;

//PAE on 32 bit systems
cfg_if! {if #[cfg(feature = "pae")] {
  pub type PhysAddrT = u64;
} else {
  pub type PhysAddrT = usize;
}}

cfg_if! {if #[cfg(target_arch = "arm")] {
  pub static D_CACHE_LINE_SIZE_BITS: u32 = 6;
  pub static D_CACHE_LINE_SIZE: usize = 1 << D_CACHE_LINE_SIZE_BITS;
  pub static I_CACHE_LINE_SIZE_BITS: u32 = 5;
  pub static I_CACHE_LINE_SIZE: usize = 1 << I_CACHE_LINE_SIZE_BITS;
}}

cfg_if! {if #[cfg(target_arch = "x86_64")] {
  pub static CACHE_LINE_SIZE_BITS: u32 = 6;
  pub static CACHE_LINE_SIZE: usize = 1 << CACHE_LINE_SIZE_BITS;
  //Inner cache line indexing bits: ]6..0]
  //We assume:
  //Cache set indexing bits: ]X..6] of physical address, with X = 2log(#sets)+6
  //Cache tag bits [63..X] of virtual address
  //Make an (over)estimation for X, L3 is the biggest cache and should have
  //more sets than L2
  //Skylake: [/core]
  //  L2 is 256KiB, 4-way => 1024 sets (10 bits)
  //  L3 is (max) 3MiB, 12-way => 4096 sets (12 bits)
  //Raptor lake: [/P-core]
  //  L2 is 2MiB, 16-way => 2048 sets (11 bits)
  //  L3 is max 3MiB, 12-way => 4096 sets (12 bits)
  //See cpuid for details
  pub static CACHE_SET_MAX_MSB: u32 = 12 + 6; //exclusive
  pub static CACHE_SET_L1I_MSB: u32 = 6 + 6; //exclusive
  //Extract the cache set selection bits from the phys addrs
  pub static CACHE_SET_MASK_MAX: PhysAddrT =
    ((1 << (CACHE_SET_MAX_MSB - CACHE_LINE_SIZE_BITS)) - 1) << CACHE_LINE_SIZE_BITS;
  pub static CACHE_SET_MASK_L1I: PhysAddrT =
    ((1 << (CACHE_SET_L1I_MSB - CACHE_LINE_SIZE_BITS)) - 1) << CACHE_LINE_SIZE_BITS;
  pub static L1I_SIZE: usize = KiB!(32);
  pub static TRASH_BLOCK_SIZE: usize = 1 << CACHE_SET_MAX_MSB;
  pub static TRASH_ALLOCS_PER_SET: usize = 300; //Much bigger than associativity
  //The memmap region is 1GiB big which should be enough for every
  //TRASH_ALLOCS_PER_SET I would want
  //Be sure it is not mapped in the alias region
  pub static PHYS_TRASH_START: PhysAddrT = GiB!(6);
  pub static VIRT_TRASH_START: usize = 0x1234 << CACHE_SET_MAX_MSB;
  pub static PHYS_CODE_START: PhysAddrT = GiB!(5);
  pub static VIRT_CODE_START: usize = 0x12345 << CACHE_SET_MAX_MSB;
}}

// --- ARCHITECTURAL CONFIG ---
#[derive(Debug, PartialEq, Eq)]
pub enum UARCH {
  SandyBridge,
  IvyBridge,
  Haswell,
  Skylake, //includes Skylake, Kaby Lake, Coffee Lake, Whiskey Lake, and
           //Comet Lake
  Alderlake //includes Alderlake, Raptor Cove
}

pub static ARM_3LP_MT_UC: u8 = 0;

//Kernel ioctl structs
//TODO use kernel header file with bindgen
#[repr(C)]
pub struct AllocPhysData {
  pub len: libc::c_uint,
  pub block_size: libc::c_uint,
  pub addrs: *const PhysAddrT
}
#[repr(C)]
pub struct MakeUcData {
  pub virt_addrs: *mut libc::c_ulong,
  pub len: libc::c_uint,
}
#[repr(C)]
pub struct GetMtsData {
  pub virt_addrs: *mut libc::c_ulong,
  pub out_mts: *mut libc::c_char,
  pub len: libc::c_uint,
}

cfg_if::cfg_if! {if #[cfg(target_arch = "x86_64")] {
  pub const NOP: [u8; 1] = [0x90];
  pub const RET: [u8; 1] = [0xc3];
  pub const INT3: u8 = 0xcc;
  pub const ADD_RAX_1: [u8; 4] = [0x48, 0x83, 0xc0, 0x01];
  pub const ADD_RBX_1: [u8; 4] = [0x48, 0x83, 0xc3, 0x01];
  pub const SUB_RAX_1: [u8; 4] = [0x48, 0x83, 0xe8, 0x01];
  pub const SUB_RBX_1: [u8; 4] = [0x48, 0x83, 0xeb, 0x01];
  pub const INC_RAX: [u8; 3] = [0x48, 0xff, 0xc0];
  pub const DEC_RAX: [u8; 3] = [0x48, 0xff, 0xc8];
  pub const INC_EAX: [u8; 2] = [0xff, 0xc0];
  pub const INC_EDX: [u8; 2] = [0xff, 0xc2];
  pub const DEC_EAX: [u8; 2] = [0xff, 0xc8];
  pub const DEC_EDX: [u8; 2] = [0xff, 0xca];
  //shl rdx, 32; or rdx, rax; mov rax, rdx;
  pub const EAX_EDX_TO_RAX: [u8; 10] = [0x48, 0xc1, 0xe2, 0x20, 0x48, 0x09, 0xc2, 0x48, 0x89, 0xd0];
  pub const INC_RAX_RET: [u8; 4] = [0x48, 0xff, 0xc0, 0xc3];
  pub const XOR_RAX_INC_RAX_RET: [u8; 7] = [0x48, 0x31, 0xc0, 0x48, 0xff, 0xc0, 0xc3];
  pub const ADD_RAX_1_CL: [[u8; 4]; 16] = [ADD_RAX_1; 16];
  pub const SUB_RAX_1_CL: [[u8; 4]; 16] = [SUB_RAX_1; 16];
  pub const OR_ECX_BASE: [u8; 2] = [0x81, 0xc9]; //or ecx, ...
  pub const OR_EDX_BASE: [u8; 2] = [0x81, 0xca]; //or edx, ...
} else if #[cfg(target_arch = "arm")] {
  pub const NOP: [u8; 4] = [0x00, 0xf0, 0x20, 0xe3];
  pub const BX_LR: [u8; 4] = [0x1e, 0xff, 0x2f, 0xe1];
  pub const ADD_R0_1: [u8; 4] = [0x01, 0x00, 0x80, 0xe2];
  pub const SUB_R0_1: [u8; 4] = [0x01, 0x00, 0x40, 0xe2];
  pub const MOV_R0_0: [u8; 4] = [0x00, 0x00, 0xa0, 0xe3];
}}
