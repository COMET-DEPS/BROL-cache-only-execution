use std::os::fd::AsRawFd;
use mmap::{MapOption, MemoryMap};
use libc::c_void;
use log::*;

use crate::brol::config::*;
use crate::brol::caching;

//Physical pages reserved with memmap do not have a struct page in the kernel
//representing them and, therefore, do not appear in the pagemap file (they are
//marked as not-present)
//So the regular virt_to_phys function will report them as not present
//However, if these pages are mapped to user space using remap_pfn_range, they
//are accessible and appear in the page tables so we can get their physical
//addresses directly from the page tables
#[cfg(target_arch = "x86_64")]
pub fn virt_to_phys_ptedit(virt_addr: usize) -> PhysAddrT {
  use crate::pteditor::*;
  let virt_page = virt_addr & PAGE_ALIGN_MASK;
  let vm = unsafe {ptedit_resolve.unwrap()(virt_page as *mut c_void, 0)};
  let valid = vm.valid as u32;
  assert!(unsafe {vm.__bindgen_anon_1.pgd} != 0, "Could not resolve PTs");
  assert!(valid & PTEDIT_VALID_MASK_PGD != 0);
  assert!(valid & PTEDIT_VALID_MASK_P4D != 0);
  assert!(valid & PTEDIT_VALID_MASK_PUD != 0);
  assert!(valid & PTEDIT_VALID_MASK_PMD != 0);
  assert!(valid & PTEDIT_VALID_MASK_PTE != 0);
  let pfn = (vm.pte >> 12) & ((1usize << 40) - 1);
  let phys_addr = (pfn << PAGE_SIZE_BITS) | (virt_addr & PAGE_OFFSET_MASK);
  phys_addr as PhysAddrT
}

#[cfg(target_arch = "arm")]
pub fn virt_to_phys_kernel(virt_addr: usize) -> PhysAddrT {
  nix::ioctl_readwrite!(phys2virt_ioctl, 0, 5, PhysAddrT);

  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
  let mut inout: PhysAddrT = virt_addr as PhysAddrT;
  unsafe {phys2virt_ioctl(file.as_raw_fd(), &mut inout).unwrap()};

  inout
}

//Write a byte slice directly to physical memory
//Multiple sequential physical pages are allocated to fit the lenght of
//arg:contents
pub fn write_frames_kernel(phys_addr: PhysAddrT, contents: &[u8]) {
  let block_size = round_up_boundary!(contents.len(), PAGE_SIZE);
  if block_size > PAGE_SIZE {warn!("Block size is larger than page size")}

  //Pass the required physical pages to the kernel module
  nix::ioctl_write_ptr!(alloc_phys_ioctl, 0, 0, AllocPhysData);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(DEV_ALLOC_PHYS).unwrap();
  let v = [phys_addr];
  let alloc_phys_data = AllocPhysData {
    len: 1,
    block_size: block_size as libc::c_uint,
    addrs: v.as_ptr() as *const PhysAddrT,
  };
  unsafe {alloc_phys_ioctl(file.as_raw_fd(), &alloc_phys_data).unwrap()};

  //module input format: N+1\nblock_size phys_addr
  //let s = format!("2\n0x{:x} 0x{:x} ", block_size, phys_addr);
  //Write::write_all(&mut file, &s.into_bytes()).unwrap();

  //Allocatate the physical pages
  let map = MemoryMap::new(block_size,
    &[MapOption::MapReadable, MapOption::MapWritable,
      MapOption::MapNonStandardFlags(libc::MAP_SHARED), //put before others!
      MapOption::MapFd(file.as_raw_fd())])
    .expect("Could not map pages");

  //Mark the pages UC before writing bcs the aliases map to the same cache set
  //as the preloaded code
  let start = map.data() as usize;
  let end = start + map.len() as usize;
  let pages = (start..end).step_by(PAGE_SIZE);
  caching::make_uncached(pages);

  //Write the contents to memory
  unsafe {std::ptr::copy_nonoverlapping(
    contents.as_ptr(), map.data() as *mut u8, contents.len())};

  /* this doesnt seem required
  #[cfg(target_arch = "x86_64")]
  caching_x86::flush_area(map.data() as usize, contents.len());
  #[cfg(target_arch = "arm")]
  caching_arm::flush_dcache_area(map.data() as usize, contents.len());
  */
}
