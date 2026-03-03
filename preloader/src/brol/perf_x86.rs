use lazy_static::lazy_static;
use perfcnt::PerfCounter;
use log::*;

use crate::host_x86;
use crate::brol::config::*;

lazy_static! {
  //CAREFUL!
  //  - Beware of counter multiplexing
  //  - The number of executed instructions depends on the enabled counters
  //    (the counter overflow handling instructions)
  //    At least one instruction that still hits in the L1i (#counters =
  //    INST_RETIRED.ANY_P - FRONTEND_RETIRED.L1I_MISS without jitted insts)
  //  - There is only support for one FRONTEND and one OFFCORE event at a time!!
  //  - Careful to select P-core events! (https://github.com/intel/perfmon/tree/main/ADL/events)
  //  - When updating Rust or switching channel, follow steps in readme.txt
  //    in "external/excl_alderlake_perf_events" to add ADL to counter data
  pub static ref COUNTER_NAMES: Vec<&'static str> = match host_x86::get_uarch_name() {
    UARCH::Alderlake => vec![
      "INST_RETIRED.ANY_P", //precise, 8
      //"FRONTEND_RETIRED.L1I_MISS", //precise, 8
      //"FRONTEND_RETIRED.L2_MISS", //precise, 8
      //"MEM_LOAD_RETIRED.L1_MISS", //precise
      //"MEM_LOAD_RETIRED.L1_HIT", //precise
      //"MEM_LOAD_RETIRED.L2_HIT", //precise
      //"MEM_LOAD_RETIRED.L3_HIT", //precise

      "BR_INST_RETIRED.ALL_BRANCHES", //precise, 8
      "BR_MISP_RETIRED.ALL_BRANCHES", //precise, 8
      "BR_INST_RETIRED.COND", //precise, 8
      "BR_MISP_RETIRED.COND", //precise, 8
      "BR_MISP_RETIRED.INDIRECT", //precise, 8
      "BR_MISP_RETIRED.RET", //NP?, 8
      "INT_MISC.CLEARS_COUNT", //NP, 8

      /*
      "BACLEARS.ANY", //NP, 4
      "MACHINE_CLEARS.COUNT", //NP, 8
      "MACHINE_CLEARS.SMC", //NP, 8
      "FRONTEND_RETIRED.ITLB_MISS", //precise, 8
      //"FRONTEND_RETIRED.STLB_MISS", //precise, 8
      //"FRONTEND_RETIRED.UNKNOWN_BRANCH", //precise, 8
      //"ITLB_MISSES.WALK_COMPLETED", //NP, 4
      */
      /*
      "L2_LINES_OUT.SILENT", //NP, 4
      "L2_LINES_OUT.USELESS_HWPF", //NP, 4
      "L2_RQSTS.ALL_CODE_RD", //NP, 4
      "L2_RQSTS.CODE_RD_HIT", //NP, 4
      */
      /*
      "L2_RQSTS.CODE_RD_MISS", //NP, 4
      "OFFCORE_REQUESTS.DEMAND_CODE_RD", //NP, 4
      */

      //"OCR.DEMAND_DATA_RD.L3_HIT.SNOOP_HIT_WITH_FWD",
      //"OCR.DEMAND_CODE_RD.L3_HIT.SNOOP_HIT_WITH_FWD",
      //"OCR.DEMAND_CODE_RD.L3_HIT",
      //
      //"L2_RQSTS.CODE_RD_MISS", //also non-retired? non-precise
      //"L2_RQSTS.CODE_RD_HIT", //=0 even if L2 not evicted
      //"L2_RQSTS.HWPF_MISS", //=/=0 even if PF off
      //"MEM_LOAD_MISC_RETIRED.UC" //=0 prob bcs instr fetch not included //precise
      //Only on E-core, they said... Works on P-core but not on E-core...
      //"MEM_BOUND_STALLS.IFETCH_DRAM_HIT", //=0 ...? core not stalled? prefetching?
      //"ICACHE.MISSES",
      //"ICACHE.ACCESSES", //sequential accesses are one => counts CL crossings
      //"TOPDOWN_FE_BOUND.ICACHE", //=0 no complete stall? can introduce stalls?
      //"MEM_LOAD_UOPS_RETIRED.DRAM_HIT", //=0 only explicit load?
      //"MEM_LOAD_UOPS_RETIRED.L2_HIT", //=0 only explicit load?

      //"L2_RQSTS.DEMAND_DATA_RD_MISS",
      //"OFFCORE_REQUESTS.L3_MISS_DEMAND_DATA_RD",
      //"MEM_LOAD_RETIRED.L1_MISS",
      //"MEM_LOAD_RETIRED.L1_HIT",
      //"L1D.HWPF_MISS",


      //"UOPS_RETIRED.ALL" = 0?? (E-core)
    ],
    //Counter start/stop code contains (un)conditional branch instructions of
    //which some unconditionals are mispredicted (including one far jump)
    //The test instructions miss in the DSB (Decoded Stream Buffer = decoded
    //uop cache) despite being all the same (critical: stalls into backend)
    UARCH::Skylake => vec![
      "FRONTEND_RETIRED.L1I_MISS",
      "INST_RETIRED.ANY_P",
      //"RESOURCE_STALLS.ANY",

      //"MACHINE_CLEARS.SMC", //self-mod code, only internal CPU clears, no cache invalidations
      //"MACHINE_CLEARS.COUNT", //only internal CPU clears, no cache invalidations
      //"UOPS_EXECUTED.STALL_CYCLES", //RS dispatch stalls
      //"UOPS_ISSUED.STALL_CYCLES", //dispatch from RAT to BE stalls
      //"ICACHE_64B.IFTAG_HIT", //also include non-retired (discarded) instr
      //"ICACHE_64B.IFTAG_MISS",
      //"L2_LINES_IN.ALL", // also data fills
      //"FRONTEND_RETIRED.ANY_DSB_MISS",
      //"FRONTEND_RETIRED.L2_MISS",
      //"L2_RQSTS.CODE_RD_HIT", //L2 code hits
      //"L2_RQSTS.ALL_CODE_RD", //L2 code requests
      //"OFFCORE_RESPONSE.DEMAND_CODE_RD.L3_MISS_LOCAL_DRAM.ANY_SNOOP",
      //"OFFCORE_REQUESTS.DEMAND_CODE_RD"
      //"OFFCORE_RESPONSE.DEMAND_CODE_RD.L3_HIT_M.ANY_SNOOP",
    ],
    UARCH::Haswell => vec![
      //up to Broadwell: counts ALL instruction READS (also misses and UC!!)
      "ICACHE.HIT",
      "ICACHE.MISSES",
      "INST_RETIRED.ANY_P",

      //contains data caching
      //"L1D.REPLACEMENT",
      "L2_LINES_IN.ALL",

      //still something not UC?
      //"L2_RQSTS.ALL_CODE_RD",
      //"L2_RQSTS.CODE_RD_HIT",
      //"L2_RQSTS.REFERENCES",
      //"L2_TRANS.CODE_RD",

      "UOPS_ISSUED.ANY",
      "UOPS_RETIRED.ALL",
      //"L2_RQSTS.ALL_PF",
    ],
    _ => panic!("Unsupported architecture")
  };
}


//IMPORTANT: the counters start/stop/reset operations are done from kernel code
//which is still cacheable!
//=> Compare with a baseline where the counters are enabled without jit code
//Note! The counter management performs more operations the first time
//they are executed
#[cfg(feature = "perfcnt")]
pub fn count<T, F: Fn() -> T>(counters: &mut Vec<PerfCounter>, function: F) -> (T, Vec<u64>) {
  use perfcnt::AbstractPerfCounter;
  use std::time::SystemTime;

  info!("Measuring with performance counters");
  let start_time = SystemTime::now();
  counters.iter().for_each(|pc| pc.reset().expect("Reset counter fail"));
  counters.iter().for_each(|pc| pc.start().expect("Start counter fail"));
  let result = function();
  counters.iter().for_each(|pc| pc.stop().expect("Stop counter fail"));
  let duration = SystemTime::now().duration_since(start_time).unwrap();
  info!("Results:");
  info!("  Duration: {}ns", duration.as_nanos());
  let mut out = Vec::new();
  out.push(duration.as_nanos() as u64);
  counters.iter_mut().enumerate().for_each(|(i,pc)| {
    let value = pc.read().unwrap();
    out.push(value);
    info!("  {} = {}", COUNTER_NAMES[i], value); // as f64);
  });

  (result, out)
}

#[cfg(not(feature = "perfcnt"))]
pub fn count<T, F: Fn() -> T>(_: &mut Vec<PerfCounter>, function: F) -> (T, Vec<u64>) {
    (function(), Vec::new())
}

