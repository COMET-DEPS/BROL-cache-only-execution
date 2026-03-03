
unsigned long pat_x_mtrr_type(u64 start, u64 end, enum page_cache_mode req_type);
u8 mtrr_type_lookup(u64 start, u64 end, u8 *uniform);
bool pat_pfn_immune_to_uc_mtrr(unsigned long pfn);
enum page_cache_mode get_page_memtype(struct page *pg);

#define PROCFILE_ALTER_PHYS "alter_phys"
static struct proc_dir_entry* alter_phys_procfile;

	proc_remove(alter_phys_procfile);


  alter_phys_procfile =
    proc_create(PROCFILE_ALTER_PHYS, 0400, NULL, &alter_phys_ops);
	if(!alter_phys_procfile) {
		proc_remove(alter_phys_procfile);
		pr_alert("[%s] Error: Could not initialize /proc/%s\n",
      THIS_MODULE->name, PROCFILE_ALTER_PHYS);
		return -ENODEV;
	}

// ---- ALTER PHYSICAL MEMORY ------------------------------------------------//
//Note: kernel MTRR change flushes cache, self-snooping (HW) ook op WC :(
//Requires changes in kernel headers
static ssize_t alter_phys_write(struct file* file, const char* __user buffer, size_t count, loff_t* f_pos) {
#ifdef COMMENT
  struct page* array[1] = {0};
  unsigned long mapped_page = 0;
  unsigned int cpu = -1;
  ssize_t ret = 0;

  unsigned long addr = parse_ptr_arg(file, buffer, count, f_pos);
  if (!addr) {
    ret = -1;
    goto out;
  }

  //Check page alignement
  if (addr % PAGE_SIZE) {
    pr_err("[%s] Address 0x%lx not page aligned\n", THIS_MODULE->name, addr);
    ret = -1;
    goto out;
  }

  cpu = get_cpu(); //preempt off
  pr_info("[%s] Executing on CPU %d\n", THIS_MODULE->name, cpu);

  //REAL STUFF STARTS HERE

  /*
  //Map the physical page frame to kernel address space non-cacheable (use physical address)
  pr_info("[%s] ioremapping P0x%lx\n", THIS_MODULE->name, addr);
  void* __iomem mapped_addr = ioremap_uc(addr, PAGE_SIZE);
  if (!mapped_addr) {
    pr_err("[%s] Failed to map physical memory\n", THIS_MODULE->name);
    ret = -1;
    goto out;
  } else {
    //Write to physical memory, bypasses the cache
    writel(0xDEADBEEF, mapped_addr);
	  pr_info("[%s] Altered physical memory address 0x%lx\n", THIS_MODULE->name, addr);
    iounmap((void*)mapped_addr);
	  pr_info("[%s] Unmapped physical memory address 0x%lx\n", THIS_MODULE->name, addr);
  }
  */

  //Map pages in kernel virtual memory (use user VIRTUAL address)
  unsigned flags = 0; //FOLL_WRITE | FOLL_FORCE;
  struct task_struct *p = get_current();
  if (pin_user_pages_fast(addr, 1, flags, array) <= 0 && array[0] != NULL) {
    pr_err("[%s] Failed to get user pages: %ld\n", THIS_MODULE->name, ret);
    ret = -1;
    goto out;
  }
  mapped_page = (unsigned long)kmap(array[0]);
  if (!mapped_page) {
    pr_err("[%s] Failed to kmap the page\n", THIS_MODULE->name);
    ret = -1;
    goto out;
  } else {
    pr_info("[%s] kmapped on KV0x%lx\n", THIS_MODULE->name, mapped_page);
  }

  //Make UC
  //Must avoid aliasing mappings in the highmem code
  //kmap_flush_unused();
  //vm_unmap_aliases();

  //__pa gives diff result compared to /proc/pid/pagemap?
  //pr_info("MTRR x PAT: %lu\n", pat_x_mtrr_type(mapped_page, mapped_page+4096, _PAGE_CACHE_MODE_UC));
  //int uniform = 0;
  //pr_info("PA: 0x%lx\n", __pa(addr));
  //pr_info("MTRR: %d (uniform: %d)\n", (int)mtrr_type_lookup(mapped_page, mapped_page+4096, (unsigned char*)&uniform), uniform);
  //pr_info("immune: %d\n", (int)pat_pfn_immune_to_uc_mtrr(__pa(mapped_page) >> 12));
  //pr_info("memtype: %d\n", get_page_memtype(array[0]));

  struct cpa_data cpa;
  memset(&cpa, 0, sizeof(cpa));
  cpa.vaddr = &mapped_page; //cannot make user page UC??
  cpa.pages = NULL;
  cpa.numpages = 1;
  cpa.mask_set = __pgprot(cachemode2protval(_PAGE_CACHE_MODE_WC));
  cpa.mask_clr = __pgprot(0);
  cpa.flags = 8; //CPA_NO_CHECK_ALIAS
  cpa.curpage = 0;
  cpa.force_split = 0;
  //if (__change_page_attr_set_clr(&cpa, 0)) {
  if (set_memory_wc(mapped_page, 1)) {
    pr_err("[%s] Failed to mark page KV0x%lx as WC", THIS_MODULE->name, mapped_page);
    ret = -1;
    goto out;
  } else {
    //__flush_tlb_all();
    pr_info("[%s] Succesfully marked page KV0x%lx as WC", THIS_MODULE->name, mapped_page);
  }

  //uniform = 0;
  //pr_info("MTRR: %d (uniform: %d)\n", (int)mtrr_type_lookup(mapped_page, mapped_page+4096, (unsigned char*)&uniform), uniform);

  //Perform mods through kernel page
  //unsigned long old_value = *(unsigned long*)mapped_page;
  pr_info("[%s] Altering KV0x%lx\n", THIS_MODULE->name, mapped_page);
  //writel(0xDEADBEEF, (void*)mapped_page);
  long tmp = 0xDEADBEEF;
  long* t = &tmp;
  asm volatile("movq (%1), %%mm0\n\t"
               "movntq %%mm0, (%0)\n\t"
               //"emms\n\t"
               //"mfence\n\t"

               //tmp not in WC mem => ST still reordered?
               //"mov (%1), %2\n\t"
               //"inc %2\n\t"
               //"mov %2, (%1)\n\t"
               //"movq (%1), %%mm0\n\t"

               //"movntq %%mm0, 0x100(%0)\n\t"
               //"emms\n\t"
               //"mfence\n\t"
               : "+r"(mapped_page)
               : "r"(t)
               : );
  // *(unsigned long*)mapped_page = 0xDEADBEEF; //through cache! of mapped page

  volatile long f = 0;
  for (unsigned long i = 0; i < 500000000; i++) {f += i % 123;}

  //*t += 0x1;
  //pr_info("%lx\n", *t);

  //pr_info("0x%lx\n", *(unsigned long*)(mapped_page+0x100));

  //Read to check (on KERNEL page!! which has different caching attributes)
  pr_info("[%s] Reading KV0x%lx(WC): 0x%lx\n", THIS_MODULE->name, mapped_page, *(unsigned long*)mapped_page);

  // *(unsigned long*)mapped_page = 0x1;

  //Read to check (on KERNEL page!! which has different caching attributes)
  //pr_info("[%s] Reading KV0x%lx(WB): 0x%lx\n", THIS_MODULE->name, mapped_page, *(unsigned long*)mapped_page);

  ret = count;

  //Cleanup
out:
  if (mapped_page) {
    kunmap((void*)mapped_page);
    pr_info("[%s] Unmapped KV0x%lx\n", THIS_MODULE->name, mapped_page);
  }
  if (array[0]) unpin_user_page(array[0]);
	if (cpu != -1) put_cpu(); //preempt on

  return ret;
#endif //COMMENT
  return -1;
}
    /* Not required bcs UC KERNEL page gets unmapped
    //Make WB
    struct cpa_data cpa;
    memset(&cpa, 0, sizeof(cpa));
    cpa.vaddr = &mapped_page;
    cpa.pages = NULL;
    cpa.numpages = 1;
    cpa.mask_set = __pgprot(cachemode2protval(_PAGE_CACHE_MODE_WB));
    cpa.mask_clr = __pgprot(0);
    cpa.flags = 8;
    cpa.curpage = 0;
    cpa.force_split = 0;
    if (__change_page_attr_set_clr(&cpa, 0)) {
      pr_err("[%s] Failed to mark page KV0x%lx as WB", THIS_MODULE->name, mapped_page);
      ret = -1;
      goto out;
    } else {
      pr_info("[%s] Succesfully marked page KV0x%lx as WB", THIS_MODULE->name, mapped_page);

      int uniform = '0';
      pr_info("MTRR: %d (uniform: %d)\n", (int)mtrr_type_lookup(mapped_page, mapped_page+4096, (unsigned char*)&uniform), uniform);
    }
    */

//assuming Linux >= 5.6
static const struct proc_ops alter_phys_ops = {
  .proc_write = alter_phys_write,
};


/* alloc_phys / alloc_sest
  //33 is max used non-ghost phys addr bit (8GiB) (assuming ghost bit is
  //top bit of phys addr (intel))
  //33 is conservative bcs there still is the whole in phys mem space for
  //the bus addresses
  //boot_cpu_data.x86_phys_bits = 46

      //pr_info("success on 0x%lx\n", phys_addr);

      //Filter out the unusable ones
      //if (!pfn_valid(pfn)) {ret = -1; ERR("hallo1"); goto out;}
      //struct page* p = pfn_to_online_page(pfn);
      //if(!p || !PageReserved(p)) {ret = -1; ERR("hallo3"); goto out;}

      //if (!p || PageReserved(p) || PageBuddy(p) || page_ref_count(p) != 0 ||
      //  page_has_type(p) || PageSlab(p) || PageCompound(p) || PageDirty(p) ||
      //  PageLocked(p) || PagePrivate(p) || PageOffline(p))
      //  continue;

      //struct page* p = pfn_to_page(pfn);
      //if (!p || !PageBuddy(p))
      //  continue;
      //pr_info("hallokes\n");
      //take_page_off_buddy(p);

      if (PageWriteback(p))
        pr_info("wb\n");
      //if (PageReferenced(p))
      //  pr_info("referenced\n");
      //if (PageActive(p))
      //  pr_info("active\n");
      if (PagePrivate(p))
        pr_info("private\n");
      if (PageWorkingset(p))
        pr_info("workingset\n");
      if (PageChecked(p))
        pr_info("checked\n");

      //remap
      //get_page(p); //increment ref count
      //if (page_ref_count(p) == 0) {put_page(p); ret = -1; ERR("hallo5"); goto out;} //TODO what does this mean?
      //mark_page_reserved(p);
      //SetPageReserved(p);

      //int r = vm_insert_page(vma, user_addr, p); //increases ref count
      int r = remap_pfn_range(vma, user_addr, pfn, PAGE_SIZE, vma->vm_page_prot);
      //put_page(p);

      if (r) {
        ERR("Failed to map pfn 0x%lx to user space: %d\n", pfn, r);
        //ClearPageReserved(p);
        ret = -1;
        goto out;
      }
      //pr_info("success on 0x%lx\n", phys_addr);

      //Register this page for cleanup at file close
      //struct page_list_entry* e =
      //  kmalloc(sizeof(struct page_list_entry), GFP_KERNEL);
      //e->entry = p;
      //e->next = filp_data->page_list;
      //filp_data->page_list = e;

      //if (page_ref_count(p) != 1) {
        //At this point is the page already mapped to userspace so the
        //file close operation will clean it up if this check fails
        //pr_err("huh! :o Kernel wants bad thing! %d\n", page_ref_count(p));
        //ret = -1;
        //goto out;
      //}

      user_addr += PAGE_SIZE;
      mapping_idx++;
    }
  }

out:
  //vm_unmap_aliases(); //flush unmapped vmaps
  //mmap_write_unlock(get_current()->mm);

  //Only free the container either on full success or when an error occurs
  //and there were already entries processed
  //Do not free it on error before any entry was processed
  kfree(container->data);
  kfree(container);
  filp_data->container = NULL;

  return ret;
}
    //free_reserved_page(e->entry);
    //ClearPageReserved(e->entry);
*/

      //p->flags |= __PG_MLOCKED;
      //if (!(p->flags & __PG_MLOCKED)) {
      //  pr_err("page not mlocked?\n");
      //}

      //pr_info("count: %d\n", page_ref_count(p));
      //pr_info("mapcount %d\n", atomic_read(&p->_mapcount));
      //void* kv = vmap(&p, 1, VM_MAP, PAGE_KERNEL);
      //if (!kv) {pr_err("vmap failed\n"); put_page(p); ret = -1; goto out;}
      //else {
        //list_del(&p->pcp_list);
      //}
      //vunmap(kv);

      //unsigned long f = p->flags & PAGE_FLAGS_CHECK_AT_FREE;
      //pr_info("page flags: 0x%lx\n", f);
      //if (f) {ret = -1; goto out;}

      //TODO process test:
      //PAGE_FLAGS_CHECK_AT_FREE flag(s) set
      //other processes: PAGE_FLAGS_CHECK_AT_PREP flag(s) set

