
//Kernel threads are excluded from test core
//Only test code runs on test core
//Syscalls and kernel module calls are executed within context (and affinity)
//of the calling proccess:
//  - Kernel module code is made UC
//  - Syscalls (write, mmap, ...) are not UC
//    During test, the only code that runs on the test core is the counter code
//    and the code to change affinity (sys_sched_setaffinity syscall does run
//    a lot of code)
//    Having the counters enabled does not seem to have a negative impact?
//Unwanted cache eviction does lower when removing parts of interfering kernel
//code from test core

#[macro_export]
macro_rules! KiB {($x:expr) => {$x * 1024}}
#[macro_export]
macro_rules! MiB {($x:expr) => {KiB!($x) * 1024}}
#[macro_export]
macro_rules! GiB {($x:expr) => {MiB!($x) * 1024}}
#[macro_export]
macro_rules! round_up_boundary {
  ($x:expr, $boundary: expr) => {($x + $boundary - 1) & !($boundary - 1)}
}

pub mod brol;

cfg_if::cfg_if! {if #[cfg(target_arch = "x86_64")] {
#[allow(dead_code)]
#[allow(non_snake_case)]
#[allow(non_camel_case_types)]
#[allow(non_upper_case_globals)]
pub mod pteditor {
  include!("../../PTEditor/ptedit_h.rs");
}

use perfcnt::linux::PerfCounterBuilderLinux;
use perfcnt::PerfCounter;
use dynasmrt::DynasmApi;
use dynasmrt::x64::Assembler;
use log::*;

use brol::config::*;
use brol::perf_x86::*;
use brol::host_x86;
use brol::affinity;


pub fn loader_init() -> Vec<PerfCounter> {
  brol::configure().init();

  /* doesnt work
  use nix::sys::signal::*;
  extern "C" fn handler_fn(int_no: libc::c_int) {
    println!("Catched signal {}", int_no);
    //assuming core 1 is available
    caching::exit_nofill_mode("1");
  }

  //Install signal handlers to exit cache nofill mode
  let mut signal_set = SigSet::empty();
  signal_set.add(Signal::SIGSEGV);
  signal_set.add(Signal::SIGINT);
  let handler = SigHandler::Handler(handler_fn);
  SigAction::new(handler, SaFlags::empty(), signal_set);
  */

  //Check SMT disabled
  host_x86::check_smt_disabled();

  //Check isolated core
  let mut cores = host_x86::get_assigned_cpu_cores();
  assert!(cores.len() == 1);
  //The program should start on the management core
  assert!(*cores.iter().next().unwrap() == MANAGEMENT_CORE_NR);
  cores.insert(TEST_CORE_NR);
  let mut cores_info = cores.iter().map(|x| (*x, Vec::new())).collect();
  host_x86::check_cpu_cores_isolated(&mut cores_info);
  info!("Test core: {}, management core: {}", TEST_CORE_NR, MANAGEMENT_CORE_NR);

  //Check prefetching disabled
  //Doesn't really matter since there is no prefetcher into L1i
  //Note: the L2 HW prefetcher does prefetch instructions into L2
  //For details about the prefetchers, see:
  //https://community.intel.com/t5/Intel-Moderncode-for-Parallel/Hardware-prefetch-and-shared-multi-core-resources-on-Xeon/m-p/1074003
  //All prefetchers have a window of at most 4KiB
  host_x86::check_prefetching_disabled();

  //Init the lazy statics and setup performance counters while still in
  //cacheable mode
  let counters: Vec<PerfCounter> = if cfg!(feature = "perfcnt") {
    info!("Selecting performance counters: {:?}", *COUNTER_NAMES);
    //hst::wrmsr(&cores, &MSRIndex::One(0x3f1), 0x1); //IA32_PEBS_ENABLE
    COUNTER_NAMES.iter().map(|name| {
      let event = x86::perfcnt::intel::events().unwrap()
        .get(name).expect(&format!("Counter {} not found", name));
      println!("{}, event_code: {:?}, umask: {:?}, MSR_index: {:?}",
        event.event_name, event.event_code, event.umask, event.msr_index);
      PerfCounterBuilderLinux::from_intel_event_description(event)
        .on_cpu(TEST_CORE_NR as isize)
        //.on_cpu(MANAGEMENT_CORE_NR as isize)
        .exclude_idle().exclude_kernel().finish().unwrap()
    }).collect()
  } else {Vec::new()};

  affinity::run_on_test_core(|| println!("Hello from TEST_CORE"));

  counters
}

}}




