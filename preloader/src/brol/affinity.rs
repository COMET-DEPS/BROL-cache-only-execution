use lazy_static::lazy_static;

use crate::brol::config::*;

pub fn create_cpu_set_t(core_nr: u32) -> libc::cpu_set_t {
  unsafe {
    let mut mask: libc::cpu_set_t = std::mem::zeroed();
    libc::CPU_ZERO(&mut mask);
    libc::CPU_SET(core_nr as usize, &mut mask);
    mask
  }
}

lazy_static! {
  static ref CPU_SET_T_SIZE: usize = std::mem::size_of::<libc::cpu_set_t>();
  static ref TEST_CORE: libc::cpu_set_t = create_cpu_set_t(TEST_CORE_NR);
  static ref MANAGEMENT_CORE: libc::cpu_set_t =
    create_cpu_set_t(MANAGEMENT_CORE_NR);
}

pub fn run_on_test_core<T, F: Fn() -> T>(function: F) -> T {
  run_on_core(*TEST_CORE, function)
}

pub fn run_on_core<T, F: Fn() -> T>(core: libc::cpu_set_t, function: F) -> T {
  unsafe {
    assert!(libc::sched_setaffinity(0, *CPU_SET_T_SIZE, &core) == 0);
    //let mut ma: libc::cpu_set_t = std::mem::zeroed();
    //libc::sched_getaffinity(0, *CPU_SET_T_SIZE, &mut ma);
    //assert!(ma == core);
    //info!("Running on CPU {}", core);

    let result = function();

    assert!(libc::sched_setaffinity(0, *CPU_SET_T_SIZE, &*MANAGEMENT_CORE) == 0);
    //let mut ma: libc::cpu_set_t = std::mem::zeroed();
    //libc::sched_getaffinity(0, *CPU_SET_T_SIZE, &mut ma);
    //assert!(ma == *MANAGEMENT_CORE);
    //info!("Running on CPU {}", MANAGEMENT_CORE_NR);

    result
  }
}

