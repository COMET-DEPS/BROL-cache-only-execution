Perf events for the Intel Alder Lake architecture

Put ADL in ~/.cargo/registry/src/index.crates.io-<hash>/x86-0.49.0/x86data/perfmon_data/
Update mapfile.csv to point to it ("GenuineIntel-6-B7,V1.28,/ADL/alderlake_core_v1.28_p_e.json,core")

cargo clean and rebuild the project that uses the perfcnt dependency

Modifcations in the JSON file:
  - removed unsupported fields (bcs older version of x86 crate)
  - remove unsupported values (mistakes?)
  - merged P and E cores together leading to different events with the same name!

event source: https://github.com/intel/perfmon
