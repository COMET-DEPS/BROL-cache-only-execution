#include "module.h"

//NOTE: CR0 is per physical core, disable SMT to avoid mistakes!

//TODO change to ioctl

// ---- WBINVD ---------------------------------------------------------------//
//TODO deduplicate using user arg
static int wbinvd_show(struct seq_file* m, void* v) {
	unsigned int cpu = get_cpu(); /* preempt off */
	INFO("Executing WBINVD on CPU %u\n", cpu);
  asm volatile("wbinvd": : :"memory");
  //asm ("mfence"); //wbinvd is already a serializing instruction
	put_cpu(); /* preempt on */
	seq_printf(m, "[%s] WBINVD executed on CPU %u\n",
    THIS_MODULE->name, cpu);
	return 0;
}

static int wbinvd_open(struct inode *inode, struct file *file) {
	return single_open(file, wbinvd_show, NULL);
}

static int wbinvd_all_show(struct seq_file* m, void* v) {
	unsigned int cpu = get_cpu(); /* preempt off */
	INFO("Executing WBINVD on all CPUs, running from CPU %u\n", cpu);
  asm volatile("wbinvd": : :"memory"); //On the current (isolated) CPU
	wbinvd_on_all_cpus(); //On all online CPUs
  //asm ("mfence"); //wbinvd is already a serializing instruction
	put_cpu(); /* preempt on */
	seq_printf(m, "[%s] WBINVD executed on all CPUs, running from CPU %u\n",
    THIS_MODULE->name, cpu);
	return 0;
}

static int wbinvd_all_open(struct inode *inode, struct file *file) {
	return single_open(file, wbinvd_all_show, NULL);
}

// ---- ENTER_NOFILL ---------------------------------------------------------//
//static void read_cr0_wrapper(void* arg) {*(unsigned long*)arg = read_cr0();}
//static void write_cr0_wrapper(void* arg) {write_cr0(*(unsigned long*) arg);}

//Enter the no-fill cache mode (CD=1, NW=0)
//Careful when SMT is enabled!! The effective CR0.CD is for the whole physical
//core (thus for logical core 1 AND logical core 2)!
//Effective CR0.CD = CR0.CD of logical core 1 OR CR0.CD of logical core 2
//=> if logical core 1 is in no-fill mode, logical core 2 is too even if
//CR0.CD of logical core 2 is not set
static int enter_nofill_show(struct seq_file* m, void* v) {
  unsigned int this_cpu = get_cpu(); // preempt off
  INFO("Entering no-fill cache mode at CPU %u\n", this_cpu);

  unsigned long cr0 = 0;
  //if (smp_call_function_single(CPU, read_cr0_wrapper, (void*) &cr0, true)) {
  //  ERR("Could not read CR0 of CPU %u\n", CPU);
  //  return -1;
  //}
  cr0 = read_cr0();
  cr0 = cr0 | X86_CR0_CD;
  cr0 = cr0 & ~X86_CR0_NW;
  //cr0 = cr0 | X86_CR0_NW; //should also be nofill mode [manual]

  //if (smp_call_function_single(CPU, write_cr0_wrapper, (void*) &cr0, true)) {
  //  ERR("Could not write CR0 of CPU %u\n", CPU);
  //  return -1;
  //}
  write_cr0(cr0);

  put_cpu(); // preempt on
  seq_printf(m, "[%s] Entered no-fill cache mode at CPU %u\n",
    THIS_MODULE->name, this_cpu);
  return 0;
}

static int enter_nofill_open(struct inode *inode, struct file *file) {
	return single_open(file, enter_nofill_show, NULL);
}

// ---- EXIT_NOFILL ----------------------------------------------------------//
// Exit the no-fill cache mode (CD=0, NW=0)
static int exit_nofill_show(struct seq_file* m, void* v) {
  unsigned int this_cpu = get_cpu(); // preempt off
  INFO("Exiting no-fill cache mode at CPU %u\n", this_cpu);

  unsigned long cr0 = 0;
  //if (smp_call_function_single(CPU, read_cr0_wrapper, (void*) &cr0, true)) {
  //  ERR("Could not read CR0 of CPU %u\n", CPU);
  //  return -1;
  //}
  cr0 = read_cr0();
  cr0 = cr0 & ~X86_CR0_CD;
  cr0 = cr0 & ~X86_CR0_NW;

  //if (smp_call_function_single(CPU, write_cr0_wrapper, (void*) &cr0, true)) {
  //  ERR("Could not write CR0 of CPU %u\n", CPU);
  //  return -1;
  //}
  write_cr0(cr0);

  put_cpu(); // preempt on
  seq_printf(m, "[%s] Exiting no-fill cache mode at CPU %u\n",
    THIS_MODULE->name, this_cpu);
  return 0;
}

static int exit_nofill_open(struct inode *inode, struct file *file) {
	return single_open(file, exit_nofill_show, NULL);
}


// ---- MANAGEMENT -----------------------------------------------------------//
static const struct proc_ops wbinvd_all_ops = {
  .proc_open    = wbinvd_all_open,
  .proc_read    = seq_read,
  .proc_lseek   = seq_lseek,
  .proc_release = single_release,
};

static const struct proc_ops wbinvd_ops = {
  .proc_open    = wbinvd_open,
  .proc_read    = seq_read,
  .proc_lseek   = seq_lseek,
  .proc_release = single_release,
};

static const struct proc_ops enter_nofill_ops = {
  .proc_open    = enter_nofill_open,
  .proc_read    = seq_read,
  .proc_lseek   = seq_lseek,
  .proc_release = single_release,
};

static const struct proc_ops exit_nofill_ops = {
  .proc_open    = exit_nofill_open,
  .proc_read    = seq_read,
  .proc_lseek   = seq_lseek,
  .proc_release = single_release,
};

static struct proc_dir_entry* wbinvd_procfile;
static struct proc_dir_entry* wbinvd_all_procfile;
static struct proc_dir_entry* enter_nofill_procfile;
static struct proc_dir_entry* exit_nofill_procfile;

int x86_caching_init() {
  wbinvd_procfile =
    proc_create(PROCFILE_WBINVD, 0400, NULL, &wbinvd_ops);
  if (!wbinvd_procfile) {
    proc_remove(wbinvd_procfile);
    ERR("Could not initialize /proc/%s\n", PROCFILE_WBINVD);
    return -ENODEV;
  }

  wbinvd_all_procfile =
    proc_create(PROCFILE_WBINVD_ALL, 0400, NULL, &wbinvd_all_ops);
  if (!wbinvd_all_procfile) {
    proc_remove(wbinvd_all_procfile);
    ERR("Could not initialize /proc/%s\n", PROCFILE_WBINVD_ALL);
    return -ENODEV;
  }

  enter_nofill_procfile =
    proc_create(PROCFILE_ENTER_NOFILL, 0400, NULL, &enter_nofill_ops);
  if (!enter_nofill_procfile) {
    proc_remove(enter_nofill_procfile);
    ERR("[Could not initialize /proc/%s\n", PROCFILE_ENTER_NOFILL);
    return -ENODEV;
  }

  exit_nofill_procfile =
    proc_create(PROCFILE_EXIT_NOFILL, 0400, NULL, &exit_nofill_ops);
  if (!exit_nofill_procfile) {
    proc_remove(exit_nofill_procfile);
    ERR("[Could not initialize /proc/%s\n", PROCFILE_EXIT_NOFILL);
    return -ENODEV;
  }

  INFO("Successfully created /proc/%s, /proc/%s, /proc/%s, and /proc/%s\n",
    PROCFILE_WBINVD, PROCFILE_WBINVD_ALL,
    PROCFILE_ENTER_NOFILL, PROCFILE_EXIT_NOFILL);

  return 0;
}

void x86_caching_exit() {
  proc_remove(wbinvd_procfile);
  proc_remove(wbinvd_all_procfile);
  proc_remove(enter_nofill_procfile);
  proc_remove(exit_nofill_procfile);

  INFO("Successfully removed /proc/%s, /proc/%s, /proc/%s, and /proc/%s\n",
    PROCFILE_WBINVD, PROCFILE_WBINVD_ALL,
    PROCFILE_ENTER_NOFILL, PROCFILE_EXIT_NOFILL);
}
