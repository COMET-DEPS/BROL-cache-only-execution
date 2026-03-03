use std::mem::transmute;
use std::os::fd::AsRawFd;
use std::ptr;
use mmap::{MemoryMap, MapOption};
use brol::affinity::run_on_test_core;
use log::*;

use preloader::*;
use brol::caching;
use brol::caching::caching_arm;
use brol::config::*;
use brol::physmem;

//This code is a minimal framework with a basic BROL workflow meant to extend
//for specialized experiments
//The baseline loads a short generated instruction trace in the cache and
//overwrites it in memory through physical memory aliasing on ARM
//This code contains more experimental parts and does not support any
//experiment presented in the paper

//Usage: ./target/release/brol_arm_tests_loader <alias_mask>

#[unsafe(naked)]
extern "C" fn code_fn() {
  std::arch::naked_asm!(
    "mov r0, #0",
    "add r0, r0, #1",
    "bx lr"
  );
}

#[inline]
fn dsb_isb() {
  unsafe {std::arch::asm!("dsb sy", "isb")};
}

fn main() {
  let args: Vec<_> = std::env::args().collect();
  assert!(args.len() == 2);
  let alias_mask = PhysAddrT::from_str_radix(&args[1][2..], 16).unwrap();
  info!("Alias mask {:#x}", alias_mask);
  brol::configure().init();

  //Disable L1d prefetcher
  nix::ioctl_none!(disable_l1d_prefetcher_ioctl, 0, 8);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
  unsafe {disable_l1d_prefetcher_ioctl(file.as_raw_fd()).unwrap()};

  //code_fn();

  let code_pages = caching::make_code_uncached();
  let module_pages = caching::make_module_uncached();

  caching::check_uc(
    code_pages.iter().chain(module_pages.iter()).cloned(),
    caching::CheckMtUcType::AllUc);

  //Original code
  let mut asm_bytes: Vec<u8> = Vec::new();
  asm_bytes.extend_from_slice(&MOV_R0_0);
  nop_align_vec(&mut asm_bytes, I_CACHE_LINE_SIZE);
  for _ in 0..700 {
    asm_bytes.extend_from_slice(&ADD_R0_1);
    nop_align_vec(&mut asm_bytes, I_CACHE_LINE_SIZE);
  }
  asm_bytes.extend_from_slice(&BX_LR);
  nop_align_vec(&mut asm_bytes, I_CACHE_LINE_SIZE);

  //Modified code
  let mut changed: Vec<u8> = Vec::new();
  changed.extend_from_slice(&MOV_R0_0);
  nop_align_vec(&mut changed, I_CACHE_LINE_SIZE);
  for _ in 0..700 {
    changed.extend_from_slice(&SUB_R0_1);
    nop_align_vec(&mut changed, I_CACHE_LINE_SIZE);
  }
  changed.extend_from_slice(&BX_LR);
  nop_align_vec(&mut changed, I_CACHE_LINE_SIZE);
  assert!(asm_bytes.len() == changed.len());

  //Alloc code page
  let code_page_count =
    round_up_boundary!(asm_bytes.len(), PAGE_SIZE) >> PAGE_SIZE_BITS;
  //assert!(code_page_count == 1);
  let code_page = MemoryMap::new(code_page_count * PAGE_SIZE,
    &[MapOption::MapReadable, MapOption::MapWritable,
      MapOption::MapExecutable]).unwrap();
  let code_page_addr = code_page.data() as usize;
  let phys_code_page_addr = physmem::virt_to_phys_kernel(code_page_addr);
  info!("Code page V{:#x} P{:#x}", code_page_addr, phys_code_page_addr);

  //Alloc alias code page
  let phys_addrs = [phys_code_page_addr ^ alias_mask];
  let alloc_phys_data = AllocPhysData {
    len: code_page_count as u32,
    block_size: PAGE_SIZE as u32, addrs: phys_addrs.as_ptr()};
  nix::ioctl_write_ptr!(push_alloc_phys_ioctl, 0, 0, AllocPhysData);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(DEV_ALLOC_PHYS).unwrap();
  unsafe {push_alloc_phys_ioctl(file.as_raw_fd(), &alloc_phys_data).unwrap()};
  let alias_code_page = MemoryMap::new(code_page_count * PAGE_SIZE,
    &[MapOption::MapReadable, MapOption::MapWritable,
      MapOption::MapNonStandardFlags(libc::MAP_SHARED), //put before others!
      MapOption::MapFd(file.as_raw_fd())
    ]).unwrap();
  let alias_code_page_addr = alias_code_page.data() as usize;
  let alias_code_pages =
    (0..code_page_count).map(|x| alias_code_page_addr + x * PAGE_SIZE);
  caching::make_uncached(alias_code_pages);
  let phys_alias_code_page_addr =
    physmem::virt_to_phys_kernel(alias_code_page_addr);
  info!("Alias code page V{:#x} P{:#x}",
    alias_code_page_addr, phys_alias_code_page_addr);

  //Write original code
  unsafe {ptr::copy_nonoverlapping(
    asm_bytes.as_ptr(), code_page_addr as *mut u8, asm_bytes.len())};
  let fn_ptr =
    unsafe {transmute::<usize, extern "C" fn() -> usize>(code_page_addr)};

  /*
  unsafe {assert!(libc::mprotect(code_page_addr as *mut libc::c_void,
    code_page_count * PAGE_SIZE,
    libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC) == 0)};
  */

  // run_on_test_core(|| caching_arm::enable_user_timer());

  //Start from an empty cache
  caching::flush_all();
  dsb_isb();

  //let (cycles, data) =
  //  run_on_test_core(|| caching_arm::time_data_access_cycles(code_page_addr));
  //println!("data access took {} cycles, data {:#x}", cycles, data);

  //Preload original code in L1i
  let before = run_on_test_core(|| {
    let res = fn_ptr();

    //To keep it out of ducache
    //caching_arm::disable_dcache_and_preload(code_page_addr, asm_bytes.len());
    //let res = 0;

    dsb_isb();
    res
  });

  //This apparently evicts from L1i too
  //caching_arm::flush_dcache_area(code_page_addr,
  //  round_up_boundary!(asm_bytes.len(), D_CACHE_LINE_SIZE));

  //It looks like this read evicts stuff from L1i
  //let (cycles, data) =
  //  run_on_test_core(|| caching_arm::time_data_access_cycles(code_page_addr));
  //println!("data access took {} cycles, data {:#x}", cycles, data);

  //Modify code through alias
  unsafe {ptr::copy_nonoverlapping(
    changed.as_ptr(), alias_code_page_addr as *mut u8, changed.len())};
  dsb_isb();

  /*
  //Validate that 'and 0xff' marks the line as modified without any real change
  //huh? updates icache too? or inv icache and fetch from ucache?
  run_on_test_core(|| unsafe {std::arch::asm!(
    "ldrb {t}, [{r}]",
    "and {t}, {t}, 0xff",
    "strb {t}, [{r}]",
    "dsb sy",
    "isb",
    t = out(reg) _,
    r = in(reg) code_page_addr,
  )});
  */

  //When modding through original code page, mod is visible without flush?
  //Does the CA7 have a mechanism similar to intel to detect SMC?

  //caching_arm::flush_dcache_area(code_page_addr,
  //  round_up_boundary!(asm_bytes.len(), D_CACHE_LINE_SIZE));

  //Run from cache
  let after = run_on_test_core(|| {
    let res = fn_ptr();
    dsb_isb();
    res
  });

  //The CA7 has a preudo-random replacement policy so it might work to evict L2?

  //Run from memory
  caching::flush_all();
  dsb_isb();
  std::thread::sleep(std::time::Duration::new(2,0));
  let after_flush = run_on_test_core(|| {
    let res = fn_ptr();
    dsb_isb();
    res
  });

  println!("before: {:#x}, after {:#x}, after_flush {:#x}",
    before, after, after_flush);

}

//On ARM, dynasm is not available
pub fn nop_align_vec(v: &mut Vec<u8>, boundary: usize) {
  let space = (boundary - v.len() % boundary) % boundary;
  assert!(space % NOP.len() == 0);
  for _ in (0..space).step_by(NOP.len()) {
    v.extend_from_slice(NOP.as_slice());
  }
}


