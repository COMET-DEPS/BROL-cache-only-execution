#define _GNU_SOURCE
#include <sched.h>

cpu_set_t TEST_CORE_MASK;
cpu_set_t MANAGEMENT_CORE_MASK;

//Called by loader
void init_dienen_brol() {
  //Init CPU masks
  CPU_ZERO(&TEST_CORE_MASK);
  CPU_SET(2, &TEST_CORE_MASK); //[u8; 16]: [0,...,0,4]
  CPU_ZERO(&MANAGEMENT_CORE_MASK);
  CPU_SET(3, &MANAGEMENT_CORE_MASK); //[u8; 16]: [0,...,0,8]

  //Resolve in PLT (not required with "-z now")
  sched_setaffinity(0, sizeof(cpu_set_t), &MANAGEMENT_CORE_MASK);
}

//Both called by program under test (inserted by pass)
void to_test_core() {
  sched_setaffinity(0, sizeof(cpu_set_t), &TEST_CORE_MASK);
}
void to_management_core() {
  sched_setaffinity(0, sizeof(cpu_set_t), &MANAGEMENT_CORE_MASK);
}
