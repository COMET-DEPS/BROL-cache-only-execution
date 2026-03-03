#include <linux/kernel.h>
#include <linux/module.h>
#include <linux/types.h>
#include <linux/init.h>
#include <linux/uaccess.h>
#include <linux/proc_fs.h>
#include <linux/smp.h>
#include <linux/seq_file.h>
#include <linux/io.h>
#include <linux/mm_types.h>
#include <linux/set_memory.h>
#include <linux/delay.h>
#include <linux/vmalloc.h>
#include <linux/mm.h>
#include <linux/highmem.h>
#include <linux/kallsyms.h>
#include <asm-generic/rwonce.h>

//We assume Linux >= 5.6 (new proc file API) & >= 6.5 (pte_offset_kernel)
//#define CPU 2 //assume target runs on core 3 (only used for nofill mode)

#define PROCFILE_WBINVD "wbinvd"
#define PROCFILE_WBINVD_ALL "wbinvd_all"
#define PROCFILE_ENTER_NOFILL "enter_nofill"
#define PROCFILE_EXIT_NOFILL "exit_nofill"
#define PROCFILE_HLT "hlt"
#define PROCFILE_TOUCH_PHYS "touch_phys"
#define DEVFILE_ALLOC_PHYS "alloc_phys"
#define PROCFILE_MODULE "module"
#define PROCFILE_CACHING "caching"

#define ERR(fmt, args...) pr_err("[%s] " fmt , THIS_MODULE->name, ##args)
#define INFO(fmt, args...) pr_info("[%s] " fmt , THIS_MODULE->name, ##args)

#define COPY_FROM_USER(dest_ptr, user_ptr, err_expr) \
  if (copy_from_user(dest_ptr, user_ptr, sizeof(*dest_ptr))) { \
    ERR("Failed to copy from user\n"); \
    err_expr; \
  }
#define COPY_TO_USER(src_ptr, user_ptr, err_expr) \
  if (copy_to_user(user_ptr, src_ptr, sizeof(*src_ptr))) { \
    ERR("Failed to copy to user\n"); \
    err_expr; \
  }


int x86_caching_init(void);
void x86_caching_exit(void);
int armv7_caching_init(void);
void armv7_caching_exit(void);

int memory_init(void);
void memory_exit(void);

//Utils
//unsigned long parse_phys_ptr_args(const char* __user buffer, size_t count, phys_addr_t** out);

