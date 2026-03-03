#include "module.h"

MODULE_LICENSE("GPL");
MODULE_AUTHOR("Ruben");
MODULE_DESCRIPTION("Grandmother with wheels");



// ---- HLT ------------------------------------------------------------------//
/*
static void hlt_wrapper(void* arg) {asm("cli\nhlt");}

static int hlt_show(struct seq_file* m, void* v) {
  unsigned int cpu = get_cpu(); //preempt off
  INFO("Executing HLT on CPU %u\n", cpu);
  cpumask_t mask;
  cpumask_setall(&mask);
  smp_call_function_many(&mask, hlt_wrapper, NULL, true);
  put_cpu(); //preempt on
  seq_printf(m, "[%s] HLT executed on CPU %u\n", THIS_MODULE->name, cpu);
  return 0;
}

static int hlt_open(struct inode *inode, struct file *file) {
  return single_open(file, hlt_show, NULL);
}
*/

// ---- MODULE ---------------------------------------------------------------//
static int module_show(struct seq_file* m, void* v) {
  INFO("Getting module code section info\n");
  struct module_memory mod = THIS_MODULE->mem[MOD_TEXT];
  //struct module_layout mod = THIS_MODULE->core_layout;
  seq_printf(m, "0x%lx 0x%x\n", (unsigned long)mod.base, mod.size);
  return 0;
}

static int module_open(struct inode* inode, struct file* file) {
  return single_open(file, module_show, NULL);
}

// ---- MANAGEMENT -----------------------------------------------------------//
/*
static const struct proc_ops hlt_ops = {
  .proc_open    = hlt_open,
  .proc_read    = seq_read,
  .proc_lseek   = seq_lseek,
  .proc_release = single_release,
};
*/

static const struct proc_ops module_ops = {
  .proc_open    = module_open,
  .proc_read    = seq_read,
  .proc_lseek   = seq_lseek,
  .proc_release = single_release,
};

//static struct proc_dir_entry* hlt_procfile;
static struct proc_dir_entry* module_procfile;

static int __init mod_init(void) {
  if (sizeof(void*) != sizeof(long)) return -ENODEV;

  int r = memory_init();
  if (r) return r;
#ifdef CONFIG_X86
  r = x86_caching_init();
#elif CONFIG_ARM
  r = armv7_caching_init();
#else
  #error "Architecture not supported"
#endif
  if (r) return r;

  /*
  hlt_procfile =
    proc_create(PROCFILE_HLT, 0400, NULL, &hlt_ops);
  if (!hlt_procfile) {
    proc_remove(hlt_procfile);
    ERR("[Could not initialize /proc/%s\n", PROCFILE_HLT);
    return -ENODEV;
  }
  */

  module_procfile =
    proc_create(PROCFILE_MODULE, 0400, NULL, &module_ops);
  if (!module_procfile) {
    proc_remove(module_procfile);
    ERR("[Could not initialize /proc/%s\n", PROCFILE_MODULE);
    return -ENODEV;
  }

  INFO("Successfully created /proc/%s\n", /*PROCFILE_HLT,*/ PROCFILE_MODULE);

  //Print the module memory location
  struct module_memory mod = THIS_MODULE->mem[MOD_TEXT];
  //struct module_layout mod = THIS_MODULE->core_layout;
  unsigned offset = (unsigned long)mod.base & PAGE_MASK;
  phys_addr_t phys_base =
    ((phys_addr_t)vmalloc_to_pfn(mod.base) << PAGE_SHIFT) | offset;
  INFO("Module location V0x%px, P%pa, size %#x\n",
    mod.base, &phys_base, mod.size);

  INFO("VMALLOC_START: %#lx, VMALLOC_END: %#lx\n", VMALLOC_START, VMALLOC_END);
  INFO("MODULES_VADDR: %#lx, MODULES_END: %#lx\n", MODULES_VADDR, MODULES_END);

  return 0;
}

static void __exit mod_exit(void) {
  INFO("EXITING\n");
  memory_exit();
#ifdef CONFIG_X86
  x86_caching_exit();
#elif CONFIG_ARM
  armv7_caching_exit();
#else
  #error "Architecture not supported"
#endif

  //proc_remove(hlt_procfile);
  proc_remove(module_procfile);

  INFO("Successfully removed /proc/%s\n", /*PROCFILE_HLT,*/ PROCFILE_MODULE);
}

module_init(mod_init);
module_exit(mod_exit);
