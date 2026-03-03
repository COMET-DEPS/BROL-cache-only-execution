use std::ffi::{c_void, CStr};
use std::collections::HashSet;
use std::time::Instant;
use log::*;

use crate::brol::caching::CheckMtUcType;
use crate::brol::config::*;
use crate::pteditor::*;


//If the module code is UC, the only kernel code that polutes the cache of the
//current core is the kernel code callee by the `write_cr0_wrapper` (nofill)
//function in the kernel module, which is, in total, two function epilogues
//after the CR0 write

//Wbind is a serializing instruction

pub fn wbinvd() {
  let module_text = std::fs::read_to_string(PROC_WBINVD)
    .expect(&format!("Could not open {}, did you load the kernel module?",
      PROC_WBINVD));
  info!("{}", module_text.trim());
}

pub fn wbinvd_all() {
  let module_text = std::fs::read_to_string(PROC_WBINVD_ALL)
    .expect(&format!("Could not open {}, did you load the kernel module?",
      PROC_WBINVD));
  info!("{}", module_text.trim());
}

pub fn flush_area(virt_addr: usize, size: usize) {
  unsafe {
    for cache_line in (virt_addr..virt_addr + size).step_by(CACHE_LINE_SIZE) {
      std::arch::x86_64::_mm_clflush(cache_line as *const u8);
    }
    std::arch::asm!("mfence");
  }
}

pub fn enter_nofill_mode() {
  let module_text = std::fs::read_to_string(PROC_ENTER_NOFILL)
    .expect(&format!("Could not open {}, did you load the kernel module?",
      PROC_ENTER_NOFILL));
  info!("{}", module_text.trim());
}

pub fn exit_nofill_mode() {
  let module_text = std::fs::read_to_string(PROC_EXIT_NOFILL)
    .expect(&format!("Could not open {}, did you load the kernel module?",
      PROC_EXIT_NOFILL));
  info!("{}", module_text.trim());
}

pub fn make_write_back(virt_pages: impl Iterator<Item = usize>) {
  //Having duplicates is not a problem bcs making UC is idempotent
  //Just removing duplicates to clear the logs
  let pages = virt_pages.map(|p| p & PAGE_ALIGN_MASK).collect::<HashSet<_>>();
  info!("Marking {} pages as write-back", pages.len());

  for page in pages { unsafe {
    let mut entry = ptedit_resolve.unwrap()(page.clone() as *mut c_void, 0);
    assert!(entry.valid != 0);
    assert!(entry.pte != 0);
    let pte = std::mem::transmute::<usize, ptedit_pte_t>(entry.pte);
    assert!(pte.present() == PTEDIT_PAGE_PRESENT as usize);
    let org_mt = CStr::from_ptr(ptedit_mt_to_string(
      ptedit_get_mt(ptedit_extract_mt(entry.pte)) as u8)).to_str().unwrap();

    //Set WB
    let wb_mt = ptedit_find_first_mt(PTEDIT_MT_WB as u8);
    //println!("{:x}", t);
    //assert!(t.count_ones() == 1, "No single WB MT available");
    //let wb_mt = t.trailing_zeros();
    entry.pte = ptedit_apply_mt(entry.pte, wb_mt as u8);
    entry.valid = PTEDIT_VALID_MASK_PTE as usize;
    ptedit_update.unwrap()(
      page.clone() as *mut c_void, 0, &mut entry as *mut ptedit_entry_t);
    let entry = ptedit_resolve.unwrap()(page.clone() as *mut c_void, 0);
    assert!(entry.valid != 0);
    assert!(entry.pte != 0);
    let pte = std::mem::transmute::<usize, ptedit_pte_t>(entry.pte);
    assert!(pte.present() == PTEDIT_PAGE_PRESENT as usize);
    let new_mt = CStr::from_ptr(ptedit_mt_to_string(
      ptedit_get_mt(ptedit_extract_mt(entry.pte)) as u8)).to_str().unwrap();
    debug!("  - changed page 0x{:x} from {} to {}", page, org_mt, new_mt);
  }}
}

//The TLB gets flushed
//There seems to be no code that flushes anything from the cache
//Earlier experiments also showed this does indeed not clear the
//corresponding cache lines
pub fn make_uncached(virt_pages: impl Iterator<Item = usize>) {
  //Having duplicates is not a problem bcs making UC is idempotent
  //Just removing duplicates to clear the logs
  let pages = virt_pages.map(|p| p & PAGE_ALIGN_MASK).collect::<HashSet<_>>();
  //info!("Marking {} pages as uncached", pages.len());

  for page in pages { unsafe {
    let mut entry = ptedit_resolve.unwrap()(page.clone() as *mut c_void, 0);
    assert!(entry.valid != 0);
    assert!(entry.pte != 0);
    let pte = std::mem::transmute::<usize, ptedit_pte_t>(entry.pte);
    assert!(pte.present() == PTEDIT_PAGE_PRESENT as usize);
    let org_mt = CStr::from_ptr(ptedit_mt_to_string(
      ptedit_get_mt(ptedit_extract_mt(entry.pte)) as u8)).to_str().unwrap();

    //Set UC
    //UC bit is cleared when page tables are purged at process exit
    let t = ptedit_find_mt(PTEDIT_MT_UC as u8);
    assert!(t.count_ones() == 1, "No single UC MT available");
    let uc_mt = t.trailing_zeros();
    entry.pte = ptedit_apply_mt(entry.pte, uc_mt as u8);
    entry.valid = PTEDIT_VALID_MASK_PTE as usize;
    ptedit_update.unwrap()(
      page.clone() as *mut c_void, 0, &mut entry as *mut ptedit_entry_t);
    //Check update memory type
    let entry = ptedit_resolve.unwrap()(page.clone() as *mut c_void, 0);
    assert!(entry.valid != 0);
    assert!(entry.pte != 0);
    let pte = std::mem::transmute::<usize, ptedit_pte_t>(entry.pte);
    assert!(pte.present() == PTEDIT_PAGE_PRESENT as usize);
    let new_mt = CStr::from_ptr(ptedit_mt_to_string(
      ptedit_get_mt(ptedit_extract_mt(entry.pte)) as u8)).to_str().unwrap();
    debug!("  - changed page 0x{:x} from {} to {}", page, org_mt, new_mt);
  }}
}

pub fn check_pat(
  virt_pages: impl Iterator<Item = usize>, check_type: CheckMtUcType
) -> bool {
  let mut ret = true;

  //having duplicates is not a problem bcs making UC is idempotent
  //just removing duplicates to clear the logs
  let virt_pages =
    virt_pages.map(|p| p & PAGE_ALIGN_MASK).collect::<HashSet<_>>();
  debug!("Checking if {} pages are marked as uncached", virt_pages.len());

  for page in virt_pages {
    let entry = unsafe {ptedit_resolve.unwrap()(page as *mut c_void, 0)};
    assert!(entry.valid != 0);
    assert!(entry.pte != 0);
    let pte = unsafe {std::mem::transmute::<usize, ptedit_pte_t>(entry.pte)};
    assert!(pte.present() == PTEDIT_PAGE_PRESENT as usize);
    let org_mt = unsafe {ptedit_get_mt(ptedit_extract_mt(entry.pte))} as u8;
    match check_type {
      CheckMtUcType::AllUc => {
        if org_mt != PTEDIT_MT_UC as u8 {
          ret = false;
          debug!("Virtual page 0x{:x} is not marked UC!", page);
        }
      },
      CheckMtUcType::AllNotUc => {
        if org_mt == PTEDIT_MT_UC as u8 {
          ret = false;
          debug!("Virtual page 0x{:x} is marked UC!", page);
        }
      }
    }
  }

  ret
}

//Returns nanos of execution
pub fn time_exec_accesses<T>(func: extern "C" fn() -> T) -> u64 {
  let start_time = Instant::now();
  func();
  let elapsed = start_time.elapsed().as_nanos();
  assert!(elapsed < u64::MAX as u128);
  elapsed as u64
}

//Returns nanos of data read access
pub fn time_data_access(virt_addr: usize) -> u64 {
  unsafe {std::arch::asm!("lfence", "mfence")} //emtpy ROB, then SB
  let start_time = Instant::now();
  unsafe {std::arch::asm!(
    "mov {tmp}, [{addr}]",
    "lfence",
    tmp = out(reg) _,
    addr = in(reg) virt_addr as *const u64
  )}
  let elapsed = start_time.elapsed().as_nanos();
  assert!(elapsed < u64::MAX as u128);
  elapsed as u64
}

//From paper: Efficient and Generic Microarchitectural Hash-Function Recovery
macro_rules! bit {($x:expr, $idx:expr) => {($x >> $idx) & 1 }}
pub fn get_alder_lake_l3_slice(phys_addr: PhysAddrT) -> u64 {
  let p = phys_addr;
  let a0: u64 = bit!(p, 6) ^ bit!(p, 11) ^ bit!(p, 12) ^ bit!(p, 16) ^
    bit!(p, 18) ^ bit!(p, 21) ^ bit!(p, 22) ^ bit!(p, 23) ^ bit!(p, 24) ^
    bit!(p, 26) ^ bit!(p, 30) ^ bit!(p, 31);
  let a1: u64 = bit!(p, 7) ^ bit!(p, 12) ^ bit!(p, 13) ^ bit!(p, 17) ^
    bit!(p, 19) ^ bit!(p, 22) ^ bit!(p, 23) ^ bit!(p, 24) ^ bit!(p, 25) ^
    bit!(p, 27) ^ bit!(p, 31);
  let a2: u64 = bit!(p, 8) ^ bit!(p, 13) ^ bit!(p, 14) ^ bit!(p, 18) ^
    bit!(p, 20) ^ bit!(p, 23) ^ bit!(p, 24) ^ bit!(p, 25) ^ bit!(p, 26) ^
    bit!(p, 28);
  let a3: u64 = bit!(p, 9) ^ bit!(p, 14) ^ bit!(p, 15) ^ bit!(p, 19) ^
    bit!(p, 21) ^ bit!(p, 24) ^ bit!(p, 25) ^ bit!(p, 26) ^ bit!(p, 27) ^
    bit!(p, 29);
  let a4: u64 = bit!(p, 10) ^ bit!(p, 15) ^ bit!(p, 16) ^ bit!(p, 20) ^
    bit!(p, 22) ^ bit!(p, 25) ^ bit!(p, 26) ^ bit!(p, 27) ^ bit!(p, 28) ^
    bit!(p, 30);
  let a5: u64 = bit!(p, 11) ^ bit!(p, 16) ^ bit!(p, 17) ^ bit!(p, 21) ^
    bit!(p, 23) ^ bit!(p, 26) ^ bit!(p, 27) ^ bit!(p, 28) ^ bit!(p, 29) ^
    bit!(p, 31);

  let val3: u64 = ((a4 | a5) & (a1 & a3)) & 1;
  let val2: u64 = (!val3 & a0) & 1;
  let val1: u64 = (!val3 & a2) & 1;
  let val0: u64 = bit!(p, 6) ^ bit!(p, 8) ^ bit!(p, 9) ^ bit!(p, 10) ^
    bit!(p, 14) ^ bit!(p, 15) ^ bit!(p, 17) ^ bit!(p, 18) ^ bit!(p, 20) ^
    bit!(p, 23) ^ bit!(p, 27) ^ bit!(p, 30) ^ bit!(p, 31);

  let slice: u64 = val0 | (val1 << 1) | (val2 << 2) | (val3 << 3);
  assert!(slice <= 10);
  slice
}

