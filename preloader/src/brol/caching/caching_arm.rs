use std::os::fd::AsRawFd;
use log::*;

use crate::brol::config::*;

pub fn disable_dcache_and_preload(virt_addr: usize, size: usize) {
  nix::ioctl_write_buf!(disable_dcache_ioctl, 0, 3, usize);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
  let data = [virt_addr, size];
  unsafe {disable_dcache_ioctl(file.as_raw_fd(), &data).unwrap()};
  info!("Disabled d-ucache");
}

pub fn dcache_status() {
  nix::ioctl_read!(dcache_status_ioctl, 0, 6, usize);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(PROC_ARM_CACHING).unwrap();

  let mut value = 0;
  unsafe {dcache_status_ioctl(file.as_raw_fd(), &mut value).unwrap()};
  info!("Current dcache status: 0x{:x}", value);
}

pub fn flush_dcache_area(virt_addr: usize, size: usize) {
  nix::ioctl_write_buf!(dflush_area_ioctl, 0, 0, usize);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
  unsafe {dflush_area_ioctl(file.as_raw_fd(), &[virt_addr, size]).unwrap()};
}

//Core local apparently
pub fn enable_user_timer() {
  nix::ioctl_none!(enable_usert_timer_ioctl, 0, 9);
  let file = std::fs::OpenOptions::new()
    .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
  unsafe {enable_usert_timer_ioctl(file.as_raw_fd()).unwrap()};
}

//Returns (nanos, data) of data read access
//This requires the kernel module to set PMUSERENR
pub fn time_data_access_cycles(virt_addr: usize) -> (usize, usize) {
  println!("timing data access");
  let mut start: usize = 0;
  let mut end: usize = 0;
  let mut out: usize = 0;

  unsafe {std::arch::asm!(
    "dsb sy", "isb",
    "mrc p15, 0, {start}, c9, c13, 0", //Read PMCCNTR
    "dsb sy", "isb",
    "ldr {out}, [{addr}]", //Do the load
    "dsb sy", "isb",
    "mrc p15, 0, {end}, c9, c13, 0", //Read PMCCNTR
    "dsb sy", "isb",
    start = out(reg) start,
    end = out(reg) end,
    addr = in(reg) virt_addr,
    out = out(reg) out
  )};

  assert!(end > start);

  (end - start, out)
}
