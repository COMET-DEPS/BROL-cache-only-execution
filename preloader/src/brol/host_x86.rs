use std::collections::HashSet;
use std::str::FromStr;
use std::fs;
use log::*;

use crate::brol::config::*;
use crate::brol::utils;

pub fn get_motherboard_id() -> String {
  //motherboard serial number, falls back to product name
  let stdout = utils::run(&["dmidecode", "-t 2"]);
  let motherboard_id = match utils::regex(&stdout,
    r"\s*Serial Number:\s*(?P<serial>.*)\s*\n")[0]["serial"].as_ref() {
    "" | "Default string" => {
      utils::regex(&stdout,
        r"\s*Product Name:\s*(?P<name>.*)\s*\n")[0]["name"].to_owned()
    },
    t => t.to_owned()
  };

  motherboard_id
}

pub fn get_cpu_model() -> String {
  let stdout = utils::run(&["lscpu"]);
  utils::regex(&stdout, r"\s*Model name:\s*(?P<name>.*)\s*\n")[0]["name"].to_owned()
}

pub fn get_uarch_name() -> UARCH {
  let uarch_name =
    if let Ok(t) = fs::read_to_string("/sys/devices/cpu/caps/pmu_name") {t}
    else {fs::read_to_string("/sys/devices/cpu_core/caps/pmu_name").unwrap()};
  let uarch_name = uarch_name.trim();
  info!("uarch name: {}", uarch_name);
  match uarch_name {
    "sandy bridge" => UARCH::SandyBridge,
    "ivy bridge" => UARCH::IvyBridge,
    "haswell" => UARCH::Haswell,
    "skylake" => UARCH::Skylake,
    e if e.starts_with("alderlake") => UARCH::Alderlake,
    e => panic!("Unsupported micro-architecture: {}", e)
  }
}

pub fn check_turbo_boost_disabled() -> bool {
  let stdout = utils::run(&["rdmsr", "0x1a0", "-f", "38:38"]);
  let t = u32::from_str(stdout.trim()).expect("rdmsr turbo boost value NaN");
  assert!(t == 0 || t == 1);
  let turbo_disabled = t == 1;
  if !turbo_disabled {
    warn!("Turbo boost is NOT disabled! Enter anything to continue");
    std::io::stdin().read_line(&mut String::new()).unwrap();
  }

  turbo_disabled
}

pub fn check_smt_disabled() -> bool {
  let smt = fs::read_to_string("/sys/devices/system/cpu/smt/active").unwrap();
  let smt_disabled = match smt.trim() {
    "1" => {
      warn!("SMT is NOT disabled! Enter anything to continue");
      std::io::stdin().read_line(&mut String::new()).unwrap();
      false
    },
    "0" => true,
    _ => panic!("Cannot parse contents of /sys/devices/system/cpu/smt/control")
  };

  smt_disabled
}

//People from Intel confirmed disabling the prefetchers this way should work
pub fn check_prefetching_disabled() -> bool {
  let stdout = utils::run(&["rdmsr", "-p", &TEST_CORE_NR.to_string(), "0x1a4"]);
  let t = u32::from_str_radix(stdout.trim(), 16)
    .expect("rdmsr prefetcher value NaN");
  let prefetching_disabled = t == 0xf;
  if !prefetching_disabled {
    warn!("NOT all prefetchers are disabled! Enter anything to continue");
    std::io::stdin().read_line(&mut String::new()).unwrap();
  }

  prefetching_disabled
}

pub fn get_assigned_cpu_cores() -> HashSet<u32> {
  //get assigned cores with `taskset -p <own_pid>`
  let pid = std::process::id();
  let stdout = utils::run(&["taskset", "-p", &pid.to_string()]);
  let m = &utils::regex(&stdout, r".*:\s*(?P<mask>.*)\s*\n")[0]["mask"];
  let mask = u32::from_str_radix(m, 16).expect("taskset cpu mask NaN");
  //assume at most 32 cores
  (0..32).filter(|i| mask & (1 << i) != 0).collect()
}

pub fn get_isolated_cpu_cores() -> HashSet<u32> {
  //get all isolated cores from /sys/devices/system/cpu/isolated
  let isolated =
    fs::read_to_string("/sys/devices/system/cpu/isolated").unwrap();
  parse_sys_cpu_format(&isolated)
}

pub fn get_all_cpu_cores() -> HashSet<u32> {
  //get all isolated cores from /sys/devices/system/cpu/isolated
  let online = fs::read_to_string("/sys/devices/system/cpu/online").unwrap();
  parse_sys_cpu_format(&online)
}

fn parse_sys_cpu_format(sys_cpu: &str) -> HashSet<u32> {
  //format example: 1,5-8
  sys_cpu.trim().split(",").map(|x| {
    match &x.split("-").collect::<Vec<_>>()[..] {
      [c] if c.is_empty() =>
        Box::new(std::iter::empty()) as Box<dyn Iterator<Item = u32>>,
      [c] => Box::new(std::iter::once(u32::from_str(c)
        .expect("isolated core id NaN"))) as Box<dyn Iterator<Item = u32>>,
      [c1, c2] => {
        let i1 = u32::from_str(c1).expect("isolated core id NaN");
        let i2 = u32::from_str(c2).expect("isolated core id NaN");
        Box::new(i1..=i2) as Box<dyn Iterator<Item = u32>>
      },
      _ => panic!("Cannot parse contents of /sys/devices/system/cpu/isolated")
    }
  }).flatten().collect()
}

pub fn check_cpu_cores_isolated(cores_info: &mut Vec<(u32, Vec<String>)>) {
  let isolated_cores = get_isolated_cpu_cores();
  cores_info.iter_mut().for_each(|(core, info)| {
    //Check if the assigned cores are isolated
    let is_isolated = isolated_cores.contains(core);
    if !is_isolated {
      warn!("{}", format!("Core {} is NOT isolated! \
        Enter anything to continue", core));
      std::io::stdin().read_line(&mut String::new()).unwrap();
    }
    info.push(format!("is_isolated: {}", is_isolated));
  });
}

pub fn check_cpu_scaling_governer(cores_info: &mut Vec<(u32, Vec<String>)>) {
  cores_info.iter_mut().for_each(|(core, info)| {
    //check scaling governor of assigned cores
    let governor = fs::read_to_string(&format!(
      "/sys/devices/system/cpu/cpu{}/cpufreq/scaling_governor", core)).unwrap();
    if governor.trim() != "performance" {
      warn!("{}", format!("Scaling governor for core {} is NOT 'performance'! \
        Enter anything to continue", core));
      std::io::stdin().read_line(&mut String::new()).unwrap();
    }
    info.push(format!("scaling_governor: {}", governor));
  });
}

pub fn check_cpu_freq_maxed(cores_info: &mut Vec<(u32, Vec<String>)>) {
  cores_info.iter_mut().for_each(|(core, info)| {
    //check frequency of assigned cores
    let hw_max_freq = fs::read_to_string(&format!(
      "/sys/devices/system/cpu/cpu{}/cpufreq/cpuinfo_max_freq", core)).unwrap();
    let max_freq = fs::read_to_string(&format!(
      "/sys/devices/system/cpu/cpu{}/cpufreq/scaling_max_freq", core)).unwrap();
    let min_freq = fs::read_to_string(&format!(
      "/sys/devices/system/cpu/cpu{}/cpufreq/scaling_min_freq", core)).unwrap();

    let all_hw_max = max_freq.trim() == hw_max_freq.trim()
      && min_freq.trim() == hw_max_freq.trim();
    if !all_hw_max {
      warn!("{}", format!("Min & max frequency for core {} is NOT the \
        hardware max frequency! Enter anything to continue", core));
      std::io::stdin().read_line(&mut String::new()).unwrap();
    }
    info.push(format!("Frequencies: all_hw_max: {} (hw max: {}kHz, \
      max: {}kHz, min: {}kHz)", all_hw_max, hw_max_freq, max_freq, min_freq));
  });
}

pub fn get_os_info() -> (String, String) {
  //read os-release
  let os = fs::read_to_string("/etc/os-release").unwrap();
  let os_release = format!("{} {}",
    &utils::regex(&os, "^NAME=\"(.*)\"")[0][1],
    //flag 'm' enables multiline mode (= treat every line as string)
    &utils::regex(&os, "(?m)^VERSION=\"(.*)\"")[0][1]);

  let kernel = format!("{} {}",
    &utils::run(&["uname", "-s"]).trim(),
    &utils::run(&["uname", "-r"]).trim());

  (os_release, kernel)
}

