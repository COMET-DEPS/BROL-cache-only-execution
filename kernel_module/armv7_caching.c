#include "module.h"
#include <asm/cacheflush.h>
#include <asm/pgtable-3level.h>
#include <asm/pgtable-3level-types.h>

//Note: the make uncached functions do not flush the pages first

//We assume LPAE (3-level paging)
#ifndef _ASM_PGTABLE_3LEVEL_H
#error LPAE required
#endif

struct get_mts_data {unsigned long* user_addrs; char* out_mts; unsigned len;};
struct make_uc_data {unsigned long* user_addrs; unsigned len;};

struct dcache_flush_args {
  void* kstart;
  unsigned long size;
};
static void v7_flush_kern_cache_all_wrapper(void* args) {
  v7_flush_kern_cache_all();
}
static void v7_flush_kern_dcache_area_wrapper(void* args) {
  struct dcache_flush_args* a = (struct dcache_flush_args*)args;
  v7_flush_kern_dcache_area(a->kstart, a->size);
}


static void invalidate_tlb(void* niets) {
  int brol = 0;
  //TLBIALLIS
  asm("mcr p15, 0, %0, c8, c3, 0; dsb sy; isb" :: "r" (brol));
  asm("dsb sy; isb");
}

static long flush_all(void) {
  INFO("Flushing all caches\n");

  //flush_cache_all();
  v7_flush_kern_cache_all();
  on_each_cpu((smp_call_func_t)v7_flush_kern_cache_all_wrapper, NULL, 1);

  asm("dsb sy; isb");
  return 0;
}

//The data cache is PIPT so an aliasing kernel mapping is sufficient to flush
//the dcache
static long flush_dcache_area(unsigned long user_addr, unsigned long size) {
  INFO("Flushing data cache area: [V0x%lx-V0x%lx[\n", user_addr, user_addr + size);

  unsigned long end_addr = user_addr + size;
  unsigned num_pages = (end_addr >> PAGE_SHIFT) - (user_addr >> PAGE_SHIFT) + 1;
  struct page* pages[num_pages];

  INFO("num_pages: %u\n", num_pages);

  mmap_read_lock(current->mm);
  long r = get_user_pages(user_addr & PAGE_MASK, num_pages, FOLL_GET, pages);
  mmap_read_unlock(current->mm);
  if (r != 1) {
    ERR("GUP failed: %ld\n", r);
    return -1;
  }

  unsigned long kstart = (unsigned long)vmap(pages, num_pages, VM_MAP, PAGE_KERNEL);
  if (!kstart) {
    ERR("vmap failed\n");
    return -1;
  }

  //Run on this core and every online core
  v7_flush_kern_dcache_area((void*)kstart, size);
  struct dcache_flush_args a = {(void*)kstart, size};
  on_each_cpu((smp_call_func_t)v7_flush_kern_dcache_area_wrapper, &a, 1);

  /*
  unsigned DCACHE_LINE_SIZE = 64;
  unsigned DCACHE_LINE_MASK = ~((1 << 6) - 1);
  unsigned long t = kstart + (user_addr % PAGE_SIZE);
  unsigned long kline = t & DCACHE_LINE_MASK;
  unsigned long kend = t + size;
  for (; kline < kend; kline += DCACHE_LINE_SIZE) {
    //INFO("line %#lx\n", kline);
    asm("mcr	p15, 0, %0, c7, c14, 1"::"r" (kline));
    asm("dsb sy");
  }
  */

  asm("dsb sy; isb");

  return 0;
}

//Caller should unmap the pte page with pte_unmap
static int walk_pts(unsigned long vaddr, pte_t** out_pte) {
  //unsigned long ttbcr;
  //asm("mrc p15, 0, %0, c2, c0, 2; dsb sy; isb" : "=r" (ttbcr));
  //INFO("TTBCR %#lx\n", ttbcr);

  bool is_user = vaddr < PAGE_OFFSET && vaddr < MODULES_VADDR;

  int ret = 0;
  mmap_read_lock(current->mm);
  pte_t* pte = NULL;

  pgd_t* pgd = NULL;
  if (is_user) {
    pgd = pgd_offset(current->mm, vaddr); //uses current->mm->pgd
  } else {
    //pgd_t* pgd = pgd_offset_k(vaddr);
    unsigned long long ttbr1;
    asm("mrrc p15, 1, %Q0, %R0, c2; dsb sy; isb" : "=r" (ttbr1));
    unsigned long long p_pgd = ttbr1 & (((1ull << 46) - 1) << 1);
    //0x0000FFFFFFFFF000ULL;
    //INFO("p_pgd %#llx\n", p_pgd);
    pgd_t* v_pgd = (pgd_t*)phys_to_virt(p_pgd);
    //INFO("v_pgd %#lx\n", (unsigned long)v_pgd);
    pgd = v_pgd + pgd_index(vaddr);

    //CONFIG_PAGE_OFFSET + TEXT_OFFSET - PG_DIR_SIZE
    //0xC0000000 + - 0x5000
  }

  //INFO("pgd %#lx\n", (unsigned long)pgd);
  if (pgd_none_or_clear_bad(pgd)) {ret = -1; goto out;}

  //p4d and pud are folded
  p4d_t* p4d = p4d_offset(pgd, vaddr);
  if (p4d_none_or_clear_bad(p4d)) {ret = -1; goto out;}
  pud_t* pud = pud_offset(p4d, vaddr);
  if (pud_none(*pud)) {ret = -1; goto out;}

  pmd_t* pmd = pmd_offset(pud, vaddr);
  if (pmd_none(*pmd)) {ret = -1; goto out;}
  //INFO("pmd %#lx\n", (unsigned long)pmd);

  /*
  pte = pte_offset_kernel(pmd, vaddr);
  if (!pte) {ret = -1; goto out;}
  if (pmd_leaf(*pmd)) {
    ERR("pmd leaf\n");
    ret = -1;
    goto out;
  }
  */

  pte = __pte_map(pmd, vaddr);
  //INFO("pte %#lx\n", (unsigned long)pte);
  if (!pte) {ret = -1; goto out;}

  if (pte_none(*pte)) {
    ERR("*pte is 0x0");
    ret = -1;
    goto out;
  }

  *out_pte = pte;
  //INFO("pte entry %#llx\n", *(unsigned long long*)pte);

out:
  mmap_read_unlock(current->mm);
  return ret;

  //pte_t new_pte = pte_modify(*pte, L_PTE_MT_UNCACHED);
  //set_ptes(current->mm, vaddr, pte, new_pte);
}

static int set_pte_uc(unsigned long vaddr) {
  pte_t* pte = NULL;
  if(walk_pts(vaddr, &pte)) {
    ERR("Could not find pte for vaddr %#lx\n", vaddr);
    return -1;
  }

  mmap_write_lock(current->mm);
  *pte &= ~L_PTE_MT_MASK;
  *pte |= L_PTE_MT_UNCACHED;
  mmap_write_unlock(current->mm);
  if (pte) pte_unmap(pte);

  return 0;
}

/*
static long make_module_uc(void) {
  typedef int (*k_t)(unsigned long, int, pgprot_t);
  struct module_memory mod = THIS_MODULE->mem[MOD_TEXT];
  unsigned n = (mod.size + PAGE_SIZE - 1) / PAGE_SIZE;

  for (unsigned i = 0; i < n; i++) {
    unsigned long vaddr = (unsigned long)mod.base + i * PAGE_SIZE;
    if (set_pte_uc(vaddr)) {
      ERR("Could not mark vaddr %#lx as UC\n", vaddr);
      return -1;
    }
  }

  INFO("clearing tlb and flash\n");
  on_each_cpu((smp_call_func_t)invalidate_tlb, NULL, 1);
  flush_cache_all();

  INFO("Made module uncached\n");

  return 0;
}
*/

static long make_uc(unsigned long* user_addrs, unsigned len) {
  for (unsigned i = 0; i < len; i++) {
    unsigned long virt_page = user_addrs[i] & PAGE_MASK;

    if (set_pte_uc(virt_page)) {
      ERR("Could not mark vaddr %#lx as UC\n", virt_page);
      return -1;
    }
  }

  INFO("Clearing TLB\n");
  invalidate_tlb(NULL);
  on_each_cpu((smp_call_func_t)invalidate_tlb, NULL, 1);
  flush_all();

  asm("dsb sy; isb");

  INFO("Made pages uncached\n");
  return 0;
}

  /*
  //vma prot or page prot??
  for (unsigned i = 0; i < len; i++) {
    unsigned long virt_page = user_addrs[i] & PAGE_MASK;

    mmap_read_lock(current->mm);
    struct vm_area_struct* vma = find_vma(current->mm, virt_page);
    mmap_read_unlock(current->mm);
    if (!vma) {
      ERR("find_vma failed\n");
      return -1;
    }

    //pgprot_modify()
    mmap_write_lock(current->mm);
    vma->vm_page_prot = pgprot_noncached(vma->vm_page_prot);
    mmap_write_unlock(current->mm);
    if ((vma->vm_page_prot & L_PTE_MT_MASK) != L_PTE_MT_UNCACHED) {
      ERR("Addr V%#lx not UC!\n", virt_page);
      return -1;
    }
    //pgprot_device
    //print_mt(vma->vm_page_prot);
  }

  INFO("Made pages uncached\n");
  */

/*
static long make_wb(unsigned long user_addr) {
  //unsigned long virt_page = user_addr & PAGE_MASK;
  //TODO
  return -1;
}
*/

static int get_mts(unsigned long* user_addrs, char* out_mts, unsigned len) {
  for (unsigned i = 0; i < len; i++) {
    unsigned long virt_page = user_addrs[i] & PAGE_MASK;

    pte_t* pte = NULL;
    if (walk_pts(virt_page, &pte)) {
      ERR("Could not find pte for vaddr %#lx\n", virt_page);
      return -1;
    }

    mmap_read_lock(current->mm);
    unsigned long mt = *pte & L_PTE_MT_MASK;
    mmap_read_unlock(current->mm);
    out_mts[i] = mt;
    if (pte) pte_unmap(pte);
  }

  return 0;
}

/*
    mmap_read_lock(current->mm);
    struct vm_area_struct* vma = find_vma(current->mm, virt_page);
    mmap_read_unlock(current->mm);
    if (!vma) {
      ERR("find_vma failed\n");
      return -1;
    }

    out_mts[i] = (char)(vma->vm_page_prot & L_PTE_MT_MASK);
  }

  return 0;
}
*/

static void disable_L1d_prefetching(void) {
  unsigned long mask = ~(3UL << 13);
  unsigned long aux = 0;
  asm volatile("mrc p15, 0, %0, c1, c0, 1": "=r"(aux));
  aux &= mask;
  asm volatile("mcr p15, 0, %0, c1, c0, 1": "=r"(aux));
  INFO("Disabled L1d prefetcher\n");
}

//CPU local or system wide?
static void disable_du_cache(void) {
  unsigned long old;
  asm volatile("mrc p15, 0, %0, c1, c0, 0": "=r"(old));
	INFO("SCTLR value 0x%lx: i-cache enabled: %ld, du-cache enabled: %ld\n",
    old, (old >> 12) & 1, (old >> 2) & 1);

  flush_all();
  asm volatile(
    "dsb sy;"
    "isb;"
    "mcr p15, 0, %0, c1, c0, 0;"
    "dsb sy;"
    "isb;":: "r"(old & ~(1ul << 2)));

  asm volatile("mrc p15, 0, %0, c1, c0, 0": "=r"(old));
	INFO("SCTLR value 0x%lx: i-cache enabled: %ld, du-cache enabled: %ld\n",
    old, (old >> 12) & 1, (old >> 2) & 1);
}

static void toggle_aux_smp(void) {
  unsigned long mask = 1UL << 6;
  unsigned long aux = 0;
  asm volatile("mrc p15, 0, %0, c1, c0, 1": "=r"(aux));
  unsigned long old = aux;
  if (aux & mask) aux &= ~mask;
  else aux |= mask;
  asm volatile("mcr p15, 0, %0, c1, c0, 1": "=r"(aux));
  INFO("Toggled ACTLR.SMP from %lx to %lx\n", old, aux);
}

//System ConTroL Register
//SCTLR.C (bit 2): d-u-cache, SCTLR.I (bit 12): icache
static long disable_dcache_and_preload(unsigned long user_addr, unsigned long size) {
  INFO("DING DONG %#lx %#lx\n", user_addr, size);

  //L1i VIPT: line size: 32, associativity: 2, num sets: 512
  //VA: [31:14][13:5][4:0] -> [discarded][set_nr][line_idx]
  //=> preload in cache, with d-u-cache disabled in kernel mode, by running
  //code from VA with same set_nr bits mapped to the same phys memory


  //kmap or vmap to a choosen VA is not directly possible
  //We have full control over bits 0 to 11, only bits 12 and 13 are outside
  //the page address
  //A contiguoues mapping of 4 pages should cover it

  //Allocate VIPT aliasing pages
  unsigned long end_addr = user_addr + size;
  unsigned num_pages = (end_addr >> PAGE_SHIFT) - (user_addr >> PAGE_SHIFT) + 1;
  struct page* pages[num_pages];

  mmap_read_lock(current->mm);
  long rt = get_user_pages(user_addr & PAGE_MASK, num_pages, FOLL_GET, pages);
  mmap_read_unlock(current->mm);
  if (rt != 1) {
    ERR("GUP failed: %ld\n", rt);
    return -1;
  }

  //Search for a mapping with the required virtual address bits
  //Keep the unsatisfying mappings so each iteration makes a different mapping
  const unsigned long MASK = 3 << PAGE_SHIFT;
  #define MAX_ITR 20 //Should be enough
  void* region = NULL;
  void* brol[MAX_ITR] = {NULL};

  unsigned i = 0;
  for (; i < MAX_ITR; i++) {
    //vmap a region with the same phys addrs as the user pages
    region = vmap(pages, num_pages, VM_MAP, PAGE_KERNEL_EXEC);
    if (!region) {
      ERR("vmap failed\n");
      return -1;
    }
    INFO("Mapped %px, user_addr %#lx\n", region, user_addr);
    if (((unsigned long)region & MASK) == (user_addr & MASK)) break;
    else brol[i] = region;
  }

  for (unsigned j = 0; j < i; j++) vfree(brol[j]);

  if (i == MAX_ITR) {
    INFO("No region found");
    return -1;
  }
  INFO("Region found at KV0x%px", region);
  for (int i = 0; i < num_pages; i++) {
    INFO(" P%#lx", (page_to_pfn(vmalloc_to_page(region)) << PAGE_SHIFT));
  }

  unsigned long kptr = (unsigned long)region + user_addr % PAGE_SIZE;
  INFO("Content %#llx\n", *(unsigned long long*)kptr);

  disable_du_cache();
  //toggle_aux_smp();

  //Preload
  int (*test_fn)(void) = (int (*)(void))kptr;
  int r = test_fn();
  INFO("Preload result: %x\n", r);

  //toggle_aux_smp();

  for (unsigned j = 0; j < num_pages; j++) {
    INFO("P%#lx\n", page_to_pfn(pages[j]) << PAGE_SHIFT);
    put_page(pages[j]);
  }

  unsigned long old = 0;
  asm volatile("mrc p15, 0, %0, c1, c0, 0": "=r"(old));
	INFO("SCTLR value %#lx: i-cache enabled: %ld, du-cache enabled: %ld\n",
    old, (old >> 12) & 1, (old >> 2) & 1);

  return 0;
}

static long dcache_status(unsigned long* out) {
  asm volatile("mrc p15, 0, %0, c1, c0, 0": "=r"(*out));
	INFO("CP15 value 0x%lx\ni-cache enabled: %ld\nd-u-cache enabled: %ld\n",
    *out, (*out >> 12) & 1, (*out >> 2) & 1);
  return 0;
}

static long virt2phys(unsigned long user_addr, phys_addr_t* phys_addr) {
  unsigned long page_offset = user_addr & ~PAGE_MASK;

  mmap_read_lock(current->mm);
  struct vm_area_struct* vma = find_vma(current->mm, user_addr);
  mmap_read_unlock(current->mm);
  if (!vma) {
    ERR("find_vma failed\n");
    return -1;
  }

	if (!(vma->vm_flags & (VM_IO | VM_PFNMAP))) {
    //User pages
    struct page* page;
    mmap_read_lock(current->mm);
    long r = get_user_pages(user_addr & PAGE_MASK, 1, FOLL_GET, &page/*, NULL*/);
    mmap_read_unlock(current->mm);
    if (r != 1) {
      ERR("GUP failed: %ld\n", r);
      return -1;
    }
    *phys_addr = page_to_phys(page) + page_offset;
    put_page(page);
  } else {
    //kernel pages
    //6.12 version
    struct follow_pfnmap_args args = {.vma = vma, .address = user_addr};
    int r;
    if ((r = follow_pfnmap_start(&args))) {
      ERR("follow failed %d\n", r);
      //return -1;
    }
    *phys_addr = (phys_addr_t)args.pfn << PAGE_SHIFT | page_offset;
    follow_pfnmap_end(&args);

    /* old version, kernel 6.1
    unsigned long pfn;
    mmap_read_lock(current->mm);
    int r = follow_pfn(vma, user_addr, &pfn);
    mmap_read_unlock(current->mm);
    if (r) {
      ERR("follow_pfn failed: %d\n", r);
      return -1;
    }
    *phys_addr = (phys_addr_t)pfn << PAGE_SHIFT | page_offset;
    */
  }

  return 0;
}

static void enable_user_timer(void) {
  unsigned long tmp;
  asm volatile(
    //PMUSERENR enable user access to PMU
    "mrc p15, 0, %0, c9, c14, 0;"
    "orr %0, %0, #1;"
    "mcr p15, 0, %0, c9, c14, 0;"

    //Enable and reset PMCCNTR
    "mrc p15, 0, %0, c9, c12, 0;"
    "orr %0, %0, #5;"
    "bic %0, %0, #8;" //Disable clock divider
    "mcr p15, 0, %0, c9, c12, 0;"

    //Start PMCCNTR
    "mov %0, #1 << 31;"
    "mcr p15, 0, %0, c9, c12, 1;"
    "dsb sy;"
    "isb;"
    :"=r"(tmp)
  );
  INFO("Enabled user space access to PMU\n");
}

#define FLUSH_DCACHE_AREA _IOW(0, 0, unsigned long[2])
#define MAKE_UC _IOW(0, 1, struct make_uc_data)
//#define MAKE_WB _IOW(0, 2, unsigned long)
#define DISABLE_DCACHE _IOW(0, 3, unsigned long[2])
#define FLUSH_ALL _IO(0, 4)
#define VIRT_TO_PHYS _IOWR(0, 5, phys_addr_t)
#define DCACHE_STATUS _IOR(0, 6, unsigned long)
#define GET_MTS _IOW(0, 7, struct get_mts_data)
#define DISABLE_L1D_PREFETCH _IO(0, 8)
#define ENABLE_USER_TIMER _IO(0, 9)
static long ioctl(struct file* file, unsigned int cmd, unsigned long arg) {
  unsigned long* __user user = (unsigned long* __user)arg;
  long ret;

  INFO("ioctl: %u\n", cmd);

  switch (cmd) {
  case FLUSH_DCACHE_AREA: {
    unsigned long data[2];
    COPY_FROM_USER(&data, user, return -1);
    if ((ret = flush_dcache_area(data[0], data[1]))) return ret;
    break;
  }
  case MAKE_UC: {
    struct make_uc_data data;
    COPY_FROM_USER(&data, user, return -1);
    unsigned long arr[data.len];
    COPY_FROM_USER((unsigned long(*)[data.len])&arr, data.user_addrs, return -1);
    if ((ret = make_uc(arr, data.len))) return ret;
    break;
  }
  /*
  case MAKE_WB: {//TODO change like above
    unsigned long user_addr;
    COPY_FROM_USER(&user_addr, user, return -1);
    if ((ret = make_wb(user_addr))) return ret;
    break;
  }
  */
  case DISABLE_DCACHE: {
    unsigned long data[2];
    COPY_FROM_USER(&data, user, return -1);
    if ((ret = disable_dcache_and_preload(data[0], data[1]))) return ret;
    break;
  }
  case FLUSH_ALL:
    if ((ret = flush_all())) return ret;
    break;
  case VIRT_TO_PHYS: {
    unsigned long user_addr;
    COPY_FROM_USER(&user_addr, user, return -1);
    phys_addr_t phys_addr;
    if ((ret = virt2phys(user_addr, &phys_addr))) return ret;
    COPY_TO_USER(&phys_addr, user, return -1);
    break;
  }
  case DCACHE_STATUS: {
    unsigned long value;
    if((ret = dcache_status(&value))) return ret;
    COPY_TO_USER(&value, user, return -1);
    break;
  }
  case GET_MTS: {
    struct get_mts_data data;
    COPY_FROM_USER(&data, user, return -1);
    unsigned long arr[data.len];
    char out_mts[data.len];
    COPY_FROM_USER((unsigned long(*)[data.len])&arr, data.user_addrs, return -1);
    if ((ret = get_mts(arr, out_mts, data.len))) return ret;
    COPY_TO_USER(&out_mts, data.out_mts, return -1);
    break;
  }
  case DISABLE_L1D_PREFETCH: {
    disable_L1d_prefetching();
    break;
  }
  case ENABLE_USER_TIMER:
    enable_user_timer();
    break;
  default:
    ERR("ioctl command not supported\n");
    return -1;
  }

  return 0;
}

static void get_cache_info(
  unsigned level, unsigned* line_size, unsigned* associativity,
  unsigned* num_sets
) {
  asm volatile(
      "mcr p15, 2, %3, c0, c0, 0;" //Select level
      "isb;"
      //"level" is now used as scratch
      "mrc p15, 1, %3, c0, c0, 0;" //Read config
      /*
      //Extract line size
      "and %1, %3, #7;"
      "mov %0, #0x10;"
      "mov %0, %0, lsl %1;"
      //Extract associativity
      "mov %2, %3, lsr #3;"
      "mov %1, #0x3ff;"
      "and %2, %2, %1;"
      "mov %1, #1;"
      "mov %1, %1, lsl %2;"
      //Extract number of sets
      "lsr %3, #13;"
      "mov %2, #0x7fff;"
      "and %3, %3, %2;"
      "mov %2, #1;"
      "mov %2, %2, lsl %3;"
      */
      : "=r"(*line_size), "=r"(*associativity), "=r"(*num_sets), "+r"(level)
  );

  unsigned ccsidr = level;
  *num_sets = ((ccsidr >> 13) & 0x7fff) + 1;
  *associativity = ((ccsidr >> 3) & 0x3ff) + 1;
  *line_size  = 4 << ((ccsidr & 0x7) + 2); //4 bytes per word
}

// ---- MANAGEMENT -----------------------------------------------------------//
static const struct proc_ops caching_ops = {
  .proc_ioctl = ioctl,
};

static struct proc_dir_entry* caching_procfile;

int armv7_caching_init(void) {
  caching_procfile = proc_create(PROCFILE_CACHING, 0400, NULL, &caching_ops);
  if (!caching_procfile) {
    proc_remove(caching_procfile);
    ERR("Could not initialize /proc/%s\n", PROCFILE_CACHING);
    return -ENODEV;
  }
  INFO("Successfully created /proc/%s\n", PROCFILE_CACHING);

  unsigned L1d_line_size, L1d_associativity, L1d_num_sets;
  unsigned L1i_line_size, L1i_associativity, L1i_num_sets;
  unsigned L2d_line_size, L2d_associativity, L2d_num_sets;
  unsigned L2i_line_size, L2i_associativity, L2i_num_sets;
  get_cache_info(0, &L1d_line_size, &L1d_associativity, &L1d_num_sets); //L1d
  get_cache_info(1, &L1i_line_size, &L1i_associativity, &L1i_num_sets); //L1i
  get_cache_info(2, &L2d_line_size, &L2d_associativity, &L2d_num_sets); //L2d
  get_cache_info(3, &L2i_line_size, &L2i_associativity, &L2i_num_sets); //L2i

  INFO("CACHE CONFIG:\n" \
    "  L1i: line size: %u bytes, associativity: %u, num sets: %u\n" \
    "  L1d: line size: %u bytes, associativity: %u, num sets: %u\n" \
    "  L2i(u): line size: %u bytes, associativity: %u, num sets: %u\n" \
    "  L2d(u): line size: %u bytes, associativity: %u, num sets: %u\n",
    L1i_line_size, L1i_associativity, L1i_num_sets,
    L1d_line_size, L1d_associativity, L1d_num_sets,
    L2i_line_size, L2i_associativity, L2i_num_sets,
    L2d_line_size, L2d_associativity, L2d_num_sets);

  return 0;
}

void armv7_caching_exit(void) {
  proc_remove(caching_procfile);
  INFO("Successfully removed /proc/%s\n", PROCFILE_CACHING);
}

/*
static void print_mt(pgprot_t prot) {
  INFO("Page is ");
  switch (prot & L_PTE_MT_MASK) {
    case L_PTE_MT_UNCACHED:
      INFO("UNCACHED\n");
      break;
    case L_PTE_MT_BUFFERABLE: // = L_PTE_MT_DEV_WC
      INFO("BUFFERABLE\n");
      break;
    case L_PTE_MT_WRITETHROUGH:
      INFO("WRITETHROUGH\n");
      break;
    case L_PTE_MT_WRITEBACK: // = L_PTE_MT_DEV_CACHED
      INFO("WRITEBACK\n");
      break;
    case L_PTE_MT_WRITEALLOC:
      INFO("WRITEALLOC\n");
      break;
    case L_PTE_MT_DEV_SHARED: // = L_PTE_MT_DEV_NONSHARED
      INFO("DEV_SHARED\n");
      break;
    default:
      INFO("UNKNOWN\n");
  }
}
*/
