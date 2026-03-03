#include "module.h"

#include <linux/device.h>
#include <linux/cdev.h>

struct alloc_phys_data {unsigned len; unsigned block_size; phys_addr_t* addrs;};
struct touch_phys_data {unsigned len; phys_addr_t* addrs;};

// ---- ALLOC PHYSICAL MEMORY ------------------------------------------------//
// -- VMA --
static vm_fault_t alloc_phys_fault(struct vm_fault *vmf) {
  ERR("Physical pages should already be assigned during mmap\n");
  return -1;
}

static void alloc_phys_close(struct vm_area_struct* vma) {
  pr_info("VMA unmap\n");
}

static struct vm_operations_struct vm_ops = {
  .fault = alloc_phys_fault,
  .close = alloc_phys_close,
  //.name = alloc_phys_name,
  //.may_split = alloc_phys_may_split,
};

// -- FILE --
//It apprears that this is only called when the file is closed and all mappings
//are unmapped???
static int alloc_phys_release(struct inode* inode, struct file* filp) {
  /*
  struct container* container = (struct container*)filp->private_data;

  if (container) {
    ERR("File private data container still contains data");
    kfree(container->data);
    kfree(container);
    filp->private_data = NULL;
  }
  */
  INFO("File closed");
  return 0;
}
/*
static ssize_t alloc_phys_write(
  struct file* filp, const char* __user buffer, size_t count, loff_t* f_pos
) {
  if (filp->private_data) {
    ERR("There is still a container with unprocesed data\n");
    return -1;
  }

  struct container* container = kmalloc(sizeof(struct container), GFP_KERNEL);
  unsigned long len = parse_phys_ptr_args(buffer, count, &container->data);
  container->len = len;

  if (!len) {
    ERR("Invalid length\n");
    kfree(container->data);
    kfree(container);
    filp->private_data = NULL;
    return -1;
   } else filp->private_data = container;

  INFO("Successfully written %lu container items\n", len);

  return count;
}
*/
//Map every requested [phys_addr_x, phys_addr_x+block_size[ region to user space
//Map them directly instead of using the page fault handler
//The phys pages should be reserved using the memmap boot parameter!!!
//OLD Format: N+1\nblock_size phys_addr_1 ... phys_addr_N
//Note: the VMA should be marked non-cow! (for example, by mmaping it
//with MAP_SHARED)
//If the mapping is cow, then it might get remapped later on a different
//physical page frame (TODO even with MLOCK??)
//Always free private_data before exiting with success or failure!
static int alloc_phys_mmap(struct file* filp, struct vm_area_struct* vma) {
  pr_info("VMA mmap\n");
  int ret = 0;

  struct alloc_phys_data* data = (struct alloc_phys_data*)filp->private_data;
  if (!data | !data->addrs) {
    ERR("No physical address were provided\n");
    ret = -1;
    goto out;
  }

  if (!(vma->vm_flags & VM_LOCKED)) {
    ERR("vma is not mlocked?\n");
    ret = -1;
    goto out;
  }

  unsigned long vma_len = vma->vm_end - vma->vm_start;
  unsigned long user_addr = vma->vm_start;
  unsigned long given_length = data->len * data->block_size;
  if (vma_len != given_length) {
    ERR("VMA length (0x%lx) does not match length of given data (0x%lx)\n",
      vma_len, given_length);
    ret = -1;
    goto out;
  }

  vma->vm_ops = &vm_ops;

  //The problem when changing the physical backing of an existing VMA is that
  //remap_pfn_range complains that their already is a PTE for the page

  for (unsigned idx = 0; idx < data->len; idx++, user_addr += PAGE_SIZE) {
    phys_addr_t phys_addr = data->addrs[idx];
    INFO("Mmapping phys addr %pa\n", &phys_addr);
    unsigned long pfn = phys_addr >> PAGE_SHIFT;

    /*
    //Reserved pages with memmap don't have a struct page representing them
    //TODO that doesn't seem correct (see POC given to Ema)
    if (pfn_valid(pfn) || pfn_to_online_page(pfn)) {
      ERR("Physical address %pa is not reserved\n", &phys_addr);
      ret = -1;
      goto out;
    }
    */

    //int r = vm_insert_page(vma, user_addr, p); //increases ref count
    //TODO cannot acquire mmap lock here
    //mmap_write_lock(current->mm);
    int r =
      remap_pfn_range(vma, user_addr, pfn, data->block_size, vma->vm_page_prot);
    //mmap_write_unlock(current->mm);
    if (r) {
      ERR("Failed to map pfn 0x%lx to user space: %d\n", pfn, r);
      ret = -1;
      goto out;
    } //else INFO("V0x%lx, P0x%lx\n", user_addr, phys_addr);
  }

  INFO("Successfully mmaped physical pages to user space\n");

out:
  if (data && data->addrs) kfree(data->addrs);
  if (data) kfree(data);
  filp->private_data = NULL;

  return ret;
}

// ---- TOUCH PHYSICAL MEMORY ------------------------------------------------//
/*
static ssize_t touch_phys_write(
  struct file* file, const char* __user buffer, size_t count, loff_t* f_pos
) {
  phys_addr_t* addrs = NULL;
  unsigned long addrs_len = parse_phys_ptr_args(buffer, count, &addrs);
  if (!addrs_len) {
    ret = -1;
    goto out;
  }
}
*/

static int touch_phys(struct touch_phys_data* data) {
  ssize_t ret = 0;
  int cpu = get_cpu(); //preempt off
  INFO("Executing on CPU %d\n", cpu);

  for (unsigned i = 0; i < data->len; i++) {
    phys_addr_t paddr = data->addrs[i];

    //Map pages in kernel virtual memory
    struct page* page = pfn_to_page(paddr >> PAGE_SHIFT);
    unsigned long mapped_page = (unsigned long)kmap(page);
    if (!mapped_page) {
      ERR("Failed to kmap the page for P%pa\n", &paddr);
      ret = -1;
      goto out;
    } else {
      //INFO("kmapped P0x%lx on KV0x%lx\n", paddr, mapped_page);
    }

    //Do the touching
    unsigned long a = mapped_page + paddr % PAGE_SIZE;
    READ_ONCE(*(unsigned long*)a);
    //unsigned long r = 0;
    //asm volatile ("movq %1, %0": "=r"(r): "r"(mapped_page + paddr % PAGE_SIZE));
    //INFO("Read garbage 0x%lx from KV0x%lx\n", r, mapped_page);

    kunmap((void*)mapped_page);
    //INFO("Unmapped KV0x%lx\n", mapped_page);
  }

  ret = 0;

out:
	if (cpu != -1) put_cpu(); //preempt on

  return ret;
}

#define PUSH_ALLOC_PHYS _IOW(0, 0, struct alloc_phys_data)
#define PUSH_TOUCH_PHYS _IOW(0, 1, struct touch_phys_data)
static long ioctl(struct file* file, unsigned int cmd, unsigned long arg) {
  unsigned long* __user user = (unsigned long* __user)arg;

  switch (cmd) {
  case PUSH_ALLOC_PHYS: {
    //__label__ err;
    struct alloc_phys_data* data =
      kmalloc(sizeof(struct alloc_phys_data), GFP_KERNEL);
    COPY_FROM_USER(data, user, goto err);
    phys_addr_t* phys_addrs =
      kmalloc(data->len * sizeof(phys_addr_t), GFP_KERNEL);
    //Copy the array from user space
    COPY_FROM_USER((phys_addr_t(*)[data->len])phys_addrs, data->addrs, goto err);
    data->addrs = phys_addrs; //replace user array with kernel array
    file->private_data = data;
    break;
err: //TODO err handling not correct
    if (data && data->addrs) kfree(data->addrs);
    if (data) kfree(data);
    return -1;
  }
  case PUSH_TOUCH_PHYS: {
    return -1; //TODO ioctl interface not tested
    struct touch_phys_data data;
    COPY_FROM_USER(&data, user, return -1);
    phys_addr_t phys_addrs[data.len];
    COPY_FROM_USER(&phys_addrs, data.addrs, return -1);
    data.addrs = phys_addrs; //replace user prt with kernel ptr
    touch_phys(&data);
    break;
  }
  default:
    ERR("ioctl command not supported\n");
    return -1;
  }

  return 0;
}

// ---- MANAGEMENT -----------------------------------------------------------//
/*
static const struct proc_ops touch_phys_ops = {
  .proc_write = touch_phys_write,
  .proc_ioctl = ioctl,
};
*/

//Create a proc and a dev file for alloc_phys
/*
static const struct proc_ops alloc_phys_ops = {
  .proc_release = alloc_phys_release,
  .proc_write = alloc_phys_write,
  .proc_mmap = alloc_phys_mmap,
};
*/
static const struct file_operations alloc_phys_ops_dev = {
  .release = alloc_phys_release,
  //.write = alloc_phys_write,
  .mmap = alloc_phys_mmap,
  .unlocked_ioctl = ioctl,
};

//static struct proc_dir_entry* touch_phys_procfile;
//static struct proc_dir_entry* alloc_phys_procfile;
static struct class* alloc_phys_class;
static dev_t alloc_phys_dev;
static struct cdev alloc_phys_cdev;

int memory_init(void) {
  //This is a device file instead of a proc file bcs we want its mappings to
  //be executable
  if (alloc_chrdev_region(&alloc_phys_dev, 0, 1, DEVFILE_ALLOC_PHYS) < 0) {
    ERR("Registering char device failed\n");
    return -ENODEV;
  }
  INFO("Registered char device %d:%d\n",
    MAJOR(alloc_phys_dev), MINOR(alloc_phys_dev));
  alloc_phys_class = class_create(/*THIS_MODULE,*/ DEVFILE_ALLOC_PHYS);
  if (IS_ERR(alloc_phys_class)) {
    ERR("Failed to create class\n");
    return -ENODEV;
  }
  struct device* d = device_create(
    alloc_phys_class, NULL, alloc_phys_dev, NULL, DEVFILE_ALLOC_PHYS);
  if (IS_ERR(d)) {
    ERR("Create failed\n");
    return -ENODEV;
  }
  cdev_init(&alloc_phys_cdev, &alloc_phys_ops_dev);
  if (cdev_add(&alloc_phys_cdev, alloc_phys_dev, 1) < 0) {
    ERR("Dev init failed\n");
    return -ENODEV;
  }
  INFO("Succesfully created device on /dev/%s\n", DEVFILE_ALLOC_PHYS);

  /*
  alloc_phys_procfile =
    proc_create(PROCFILE_ALLOC_PHYS, 0400, NULL, &alloc_phys_ops);
  if (!alloc_phys_procfile) {
    proc_remove(alloc_phys_procfile);
    ERR("[Could not initialize /proc/%s\n", PROCFILE_ALLOC_PHYS);
    return -ENODEV;
  }

  touch_phys_procfile =
    proc_create(PROCFILE_TOUCH_PHYS, 0400, NULL, &touch_phys_ops);
  if (!touch_phys_procfile) {
    proc_remove(touch_phys_procfile);
    ERR("[Could not initialize /proc/%s\n", PROCFILE_TOUCH_PHYS);
    return -ENODEV;
  }

  INFO("Successfully created /proc/%s\n", PROCFILE_TOUCH_PHYS);
  */

  return 0;
}

void memory_exit(void) {
  cdev_del(&alloc_phys_cdev);
  device_destroy(alloc_phys_class, alloc_phys_dev);
  class_destroy(alloc_phys_class);
  unregister_chrdev_region(alloc_phys_dev, 1);

  INFO("Successfully remove /dev/%s\n", DEVFILE_ALLOC_PHYS);

  //proc_remove(alloc_phys_procfile);
  //proc_remove(touch_phys_procfile);

  //INFO("Successfully removed /proc/%s, and /proc/%s\n",
  //  PROCFILE_TOUCH_PHYS, PROCFILE_MODULE);
}
