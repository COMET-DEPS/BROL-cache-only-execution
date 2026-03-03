use log::*;
use sscanf::sscanf;
use std::os::fd::AsRawFd;

use crate::brol::{config::*, utils};

#[cfg(target_arch = "x86_64")]
pub mod caching_x86;
#[cfg(target_arch = "arm")]
pub mod caching_arm;


pub fn flush_all() {
  #[cfg(target_arch = "x86_64")]
  caching_x86::wbinvd_all();

  #[cfg(target_arch = "arm")] {
    nix::ioctl_none!(flush_all_ioctl, 0, 4);
    let file = std::fs::OpenOptions::new()
      .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
    unsafe {flush_all_ioctl(file.as_raw_fd()).unwrap()};
  }
}

pub fn make_uncached(virt_pages: impl Iterator<Item = usize>) {
  #[cfg(target_arch = "x86_64")]
  caching_x86::make_uncached(virt_pages);

  #[cfg(target_arch = "arm")] {
    nix::ioctl_write_ptr!(make_uc_ioctl, 0, 1, MakeUcData);
    let mut v = virt_pages.collect::<Vec<_>>();
    let make_uc_data = MakeUcData {
      virt_addrs: v.as_mut_ptr() as *mut libc::c_ulong,
      len: v.len() as libc::c_uint
    };
    let file = std::fs::OpenOptions::new()
      .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
    unsafe {make_uc_ioctl(file.as_raw_fd(), &make_uc_data).unwrap()};
  }
}

pub enum CheckMtUcType {
  AllUc, //return true if all pages are UC, false if at least is not
  AllNotUc //return true if all pages are not UC, false if at least one is UC
}

pub fn check_uc(
  virt_pages: impl Iterator<Item = usize>, check_type: CheckMtUcType
) -> bool {
  #[cfg(target_arch = "x86_64")]
  return caching_x86::check_pat(virt_pages, check_type);

  #[cfg(target_arch = "arm")] {
    nix::ioctl_write_ptr!(get_mts_ioctl, 0, 7, GetMtsData);
    let mut v = virt_pages.collect::<Vec<_>>();
    let mut mts = vec![0u8; v.len()];
    let get_mts_data = GetMtsData {
      virt_addrs: v.as_mut_ptr() as *mut libc::c_ulong,
      out_mts: mts.as_mut_ptr() as *mut libc::c_char,
      len: v.len() as libc::c_uint
    };
    let file = std::fs::OpenOptions::new()
      .write(true).read(true).open(PROC_ARM_CACHING).unwrap();
    unsafe {get_mts_ioctl(file.as_raw_fd(), &get_mts_data).unwrap()};

    let mut ret = true;
    for (i, mt) in mts.iter().enumerate() {
      match check_type {
        CheckMtUcType::AllUc => {
          if *mt != ARM_3LP_MT_UC {
            ret = false;
            info!("Virtual page 0x{:x} is not marked UC ({:#x})!", v[i], mt);
          }
        },
        CheckMtUcType::AllNotUc => {
          if *mt == ARM_3LP_MT_UC as u8 {
            ret = false;
            debug!("Virtual page 0x{:x} is marked UC!", v[i]);
          }
        }
      }
    }

    ret
  }
}

//Mark all current code pages (including shared libraries) as UC
pub fn make_code_uncached() -> Vec<usize>{
  info!("Marking all current code pages as UC");
  let pattern = "r-xp"; //assume private W⊕X pages
  let pages = utils::get_own_virt_pages(&pattern).map(|r| r.step_by(PAGE_SIZE))
    .flatten().filter(|x| (x >> (usize::BITS - 1)) == 0).collect::<Vec<_>>();
  //#[cfg(target_arch = "arm")] {
  //  pages.iter().for_each(|x| unsafe {std::arch::asm!(
  //    "ldr {out}, [{addr}]", out = out(reg) _, addr = in(reg)x)});
  //}
  make_uncached(pages.iter().cloned());
  assert!(check_uc(pages.iter().cloned(), CheckMtUcType::AllUc));

  pages
}

//This persists after the process exits!!
pub fn make_module_uncached() -> Vec<usize> {
  info!("Marking kernel module code UC");

  let module_text = std::fs::read_to_string(PROC_MODULE)
    .expect(&format!("Could not open {}, did you load the kernel module?",
      PROC_MODULE));
  let (module_base, module_size) =
    sscanf!(module_text.trim(), "{:x} {:x}", usize, usize).unwrap();
  //info!("{:#x} {:#x}", module_base, module_size);
  let mut virt_pages: Vec<_> =
    (0..module_size).step_by(PAGE_SIZE).map(|x| module_base + x).collect();

  #[cfg(target_arch = "x86_64")] {
    //PTEditor
    let pt_module_text = std::fs::read_to_string(PROC_PT_MODULE)
      .expect(&format!("Could not open {}, did you load the kernel module?",
        PROC_PT_MODULE));
    let (pt_base, pt_size) =
      sscanf!(pt_module_text.trim(), "{:x} {:x}", usize, usize).unwrap();
     virt_pages.extend((0..pt_size).step_by(PAGE_SIZE).map(|x| pt_base + x));
  }

  make_uncached(virt_pages.iter().cloned());
  assert!(check_uc(virt_pages.iter().cloned(), CheckMtUcType::AllUc));

  info!("Made kernel modules uncached at pages: {:#x?}", virt_pages);
  virt_pages
}
