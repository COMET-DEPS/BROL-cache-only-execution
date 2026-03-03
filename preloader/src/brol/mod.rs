use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;
use byteorder::{ByteOrder, LittleEndian};
use env_logger::Env;
use log::trace;
use nix::unistd::getuid;
use nix::sys::mman;
use mmap::{MapOption, MemoryMap};

use crate::brol::config::*;

pub mod config;
pub mod physmem;
pub mod utils;
pub mod caching;
pub mod affinity;

cfg_if::cfg_if! {if #[cfg(target_arch = "x86_64")] {
  pub mod host_x86;
  pub mod perf_x86;
}}

//Some basic checks every tool should perform
//Returns an env_logger::Builder instance for further tool-specific logger
//configurations, call `init()` on it to finish the creation of the instance
pub fn configure() -> env_logger::Builder {
  let hostname = hostname::get().expect("Could not get hostname");
  for name in config::FORBIDDEN_HOSTNAMES {
    assert!(hostname != OsStr::new(name),
      "No Ruben, you don't want to run this on {}...", name);
  }

  assert!(getuid().is_root(), "Program should run with root privileges");

  //Lock all current and future pages of this process in physical memory
  //(= prevent swapping)
  let fl = mman::MlockAllFlags::MCL_CURRENT | mman::MlockAllFlags::MCL_FUTURE;
  mman::mlockall(fl).expect("mlockall failed");

  //Load PTEditor
  #[cfg(target_arch = "x86_64")]
  if unsafe {crate::pteditor::ptedit_init()} != 0 {
    println!("Could not init PTEditor, did you load the kernel module?");
    std::io::stdin().read_line(&mut String::new()).unwrap();
  }

  //Construct the logger
  let mut logger_builder =
    env_logger::Builder::from_env(Env::default().default_filter_or("info"));
  logger_builder.format_timestamp(None);
  //logger_builder.format(|buf, record| writeln!(buf, "{}", record.args()));
  logger_builder
}

//Get the physical address using the pagemap
pub fn virt_to_phys(virt_addr: usize) -> PhysAddrT {
  let pagemap_offset: usize = (virt_addr >> 12) * 8;

  let path = Path::new("/proc/self/pagemap");
  let mut pagemap = File::open(path)
    .expect(&format!("Couldn't open {}", path.display()));

  pagemap.seek(std::io::SeekFrom::Start(pagemap_offset as u64))
    .expect("Failed to seek in pagemap");

  //read may fail if page is not present
  let mut buf: [u8; 8] = [0; 8];
  pagemap.read_exact(&mut buf)
    .expect("Failed to read physical address from pagemap");
  let ret = LittleEndian::read_u64(&buf);

  assert!((ret & PRESENT_MASK) != 0,
    "Virtual to physical address translation failed: page not present");

  assert!((ret & SWAP_MASK) == 0,
    "Virtual to physical address translation failed: page is swapped \
    (pages should be locked in memory or swap disabled");

  let page_offset = (virt_addr & PAGE_OFFSET_MASK) as PhysAddrT;
  ((ret & ((1 << 55) - 1)) << PAGE_SIZE_BITS) as PhysAddrT + page_offset
}

//Allocate one read+write+private+anonymous page and access it to put it in
//physical memory
//Return (physical address, MemoryMap)
pub fn allocate_page() -> (PhysAddrT, MemoryMap) {
  //default MAP_PRIVATE and MAP_ANONYMOUS
  let page = MemoryMap::new(
    PAGE_SIZE as usize,
    &[MapOption::MapReadable, MapOption::MapExecutable, MapOption::MapWritable]
  ).expect("Page allocation failed");
  let page_addr = page.data();

  //Access the page so it is placed in physical memory
  //(can use MAP_POPULATE in mmap for this)
  //Write some value on the page to trigger copy on write
  //(even though i didn't test with page dedupliction turned on)
  unsafe {std::ptr::write(page_addr, 1);}

  let frame_addr = virt_to_phys(page_addr as usize);

  trace!("Allocated page V0x{:x} (P0x{:x})", page_addr as u64, frame_addr);

  (frame_addr, page)
}

