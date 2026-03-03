# BROL: Cache-Only Execution
This repo contains the implementation of BROL.
In BROL, we protect a program against reverse engineering by storing it only in the CPU's instruction cache.
The main memory does not hold a copy of the protected code while it runs.
By design, the instruction cache does not allow for data read and write operations to its contents.
This primitive allows us to shield the protected code from attackers.
We use physical memory aliasing to erase the code from memory once its preloaded into the instruction cache.
You can find more details in our [paper](https://ojs.ub.rub.de/index.php/uASC/article/view/12708).

This repo contains multiple components:
- The cache preloader which loads the protected program in memory, then preloads it into cache, and finally, erases it from memory through physical memory aliases.
  This component contains infrastructure to experiment with the preloading process.
- A kernel module that allows the preloader to perform operations in physical memory and to change cache settings.
- A compiler pass which insert CPU affinity switches around calls to external (library) code (aka non-protected code).
  This prevents external code from evicting parts of the preloaded protected code from the caches.
  There is a small statically linked library containing the switching functions.

## Test Machine Setup
BROL supports x86 and ARMv7.

### Physical Memory Aliasing
To enable physical memory aliasing:
- On x86 with BadRAM, you have to modify the SPD chip on a DRAM module.
  Look at the BadRAM [repo] (https://github.com/badramattack/badram) for details.
  BadRAM introduces aliasing by adding an additional row bit (ghost bit) to the DRAM region.
  It is important that nothing on the system, apart for the BROL-protected program, touches the aliased memory.
  This would likely result a crash due to corrupted memory.
  Use the `memmap` kernel boot parameter to isolate the aliased physical memory area from the OS.
  **IMPORTANT!** You need the physical-to-DRAM address mapping functions in order to find the physical memory range(s) that corresponds to the DRAM region addressed with the ghost bit introduced by aliasing.
  For many older system, earlier work reverse engineered these functions.
  On these system the most-significant row bits correspond to the most-significant physical address bits.
  On our test system (Intel Alder Lake), the mapping functions are not reverse engineered yet but, in our experience, the condition above holds when using modules with 8 GiB of real (non-aliased) memory.
  In this case, we added the following boot parameters to `GRUB_CMDLINE_LINUX` in `/etc/default/grub`: `memmap=<MEM_SIZE>G\\\$<MEM_SIZE>G`
  This isolates `<MEM_SIZE>` GiBs starting at `<MEM_SIZE>`, with `<MEM_SIZE>` the original (non-aliased) size of the memory module.

- On ARMv7 with a modified u-boot bootloader.
  We used a Banana Pi M2 Ultra (u-boot board_name: sunxi) (Tip: make sure to use a capable power supply to survive the boot process. We used a 5V 1.5A output power supply.)
  ```shell
    git clone https://git.u-boot-project.org/u-boot/u-boot.git
    cd u-boot
    git checkout v2025.04 # Might produce errors on modern compilers, fix them
    git apply ../patches/uboot.patch # Applies physical memory aliasing
    make Bananapi_M2_Ultra_defconfig
    CROSS_COMPILE=arm-none-eabi- make all # Note: to cross compile for armv7 on x86, install a cross compiler (e.g., arm-none-eabi-gcc on Arch)
  ```

  Our Banana Pi M2 Ultra initially runs [Armbian](https://armbian.com/boards/bananapim2ultra) ([archive](https://rsync.armbian.com/archive/bananapim2ultra/archive/)) based on Debian 12 Bookworm.
  Flash the OS on a SD card and overwrite the bootloader with the u-boot instance compiled before.
  ```shell
    sudo dd if=Armbian_23.11.1_Bananapim2ultra_bookworm_current_6.1.63_minimal.img of=/dev/<sdcard_block_dev> status=progress
    # Boot and setup the system (updates, date, etc.)
    # Install a Linux kernel version 6.12 with LPAE (linux-image-6.12.<MINOR>+deb12-armmp-lpae)
    # Important! LPAE is required to use physical addresses above 4GiB on a 32-bit system. The system now has 4GiB of (doubled) RAM area whose address space is offset by the addresses used for mem-mapped IO. This means addressess go beyond 4GiB
    # Make sure the kernel boot correctly
    # Power off and flash the custom bootloader
    sudo dd if=u-boot/u-boot-sunxi-with-spl.bin of=/dev/<sdcard_block_dev> bs=1k seek=8
  ```
  The custom u-boot marks the aliased memory region as reserved in the flattened device tree to prevent the operating system from using it.
  Boot the Banana Pi and run `sudo cat /proc/iomem` to check that the `System RAM` capacity doubled.

### Test Core Isolation
BROL uses two CPU cores: the TEST_CORE to run the protected code on, and the MANAGEMENT_CORE to run all other code, i.e., setup code (preloading), external code, etc.
The test core should be isolated as much as possible to prevent interferences in its caches from other processes or the kernel.
The following Linux boot parameters isolates the MANAGEMENT_CORE (core 3) and the TEST_CORE (core 2), and disallow the kernel to run the process scheduler, kernel threads, interupt handlers, and RCU callbacks on the TEST_CORE: `rcu_nocb_poll rcu_nocbs=2 nohz=on nohz_full=2 kthread_cpus=0,1,3-<MAX_CORE> irqaffinity=0,1,3-<MAX_CORE> isolcpus=managed_irq,domain,2`
- for x86 with grub: add them to `GRUB_CMDLINE_LINUX` in `/etc/default/grub` and update grub according to your chosen distro's docs.
- for armv7 with u-boot: add them to `bootargs` in `/boot/armbianEnv.txt`.
  Alternatively, add them to `/boot/boot.cmd` and recompile with `mkimage -C none -A arm -T script -d /boot/boot.cmd /boot/boot.scr`

After rebooting, check that the boot parameters are applied with `cat /proc/cmdline`.

## Run BROL on x86
The preloader folder in this repo only contains the code used for the experiments in the paper.
It might contain traces of other experiments.
On our Intel Core i7-13700K with 8 GiB (non-aliased) memory, the alias mask is `0x200010000`.

The instructions below assume two machine: the test machine with memory aliasing, and the build machine for general compilation tasks.
This can be the same machine if you are sure the memmap covers the whole aliased physical memory area.
On our Alder Lake machine, the physical-to-DRAM address mapping are not fully reverse engineered so we cannot be sure.
We, therefore, split the work over two machines to reduce the risc of accidentally corrupting the test system.

### Preparation
BROL's x86 code links with the user space library of PTEditor.
At the repo root on the build machine, run:
```shell
  git clone https://github.com/misc0110/PTEditor.git
  cd PTEditor
  git checkout b6338d4d7ae0bc8cd8f61be4dd9ac02fc9e0630d
  git apply ../patches/pteditor.patch
  make ptedit.o
  bindgen ptedit.h > ptedit_h.rs
```

Build the BROL preloader on the build machine.
```shell
  cd preloader
  cargo build --release
```
Copy the desired (see experiments below) preloader binaries over to the test machine.

On the test machine, build and load the PTEditor kernel module.
You will need the kernel developement packages for your distro.
```shell
  git clone git@github.com:misc0110/PTEditor.git
  cd PTEditor
  git checkout b6338d4d7ae0bc8cd8f61be4dd9ac02fc9e0630d
  git apply ../patches/pteditor.patch
  make pteditor
  sudo insmod module/pteditor.ko
```

Build and load BROL's kernel module on the test machine.
Beware that the module requires a Linux kernel version >= 5.6 on the test machine.
```shell
  git clone <this_repo>
  cd this_repo/kernel_module
  make
  sudo insmod brol.ko
```

### Paper Experiments 1 and 2
The implementation generates the straight line code (experiment 1) and loop code (experiment 2) at run time.
Modify `preloader/src/instr_loader.rs` to select the desired one.
The resulting preloader binary is located at `target/release/brol_instruction_loader`.
Copy the binary to the test machine and run it with:
```shell
  taskset -c <MANAGEMENT_CORE> sudo ./brol_instruction_loader <alias_mask> <cl_start> <cl_count> <output_file>
```
See `src/instr_loader.rs` for details on the arguments.

### Paper Experiment 3 (suckless sbase)
On the build machine, build the compiler pass and run-time library.
The compiler pass is written for LLVM 19.
```shell
  cd compiler_pass
  clang -c -fPIC rt.c -o librt.a
  mkdir build && cd build && cmake -DLLVM_ENABLE_ASSERTIONS=true .. && make # add -DLLVM_DIR if you have multiple LLVM versions (e.g., -DLLVM_DIR=/usr/lib/llvm19/lib/cmake/llvm)
```

Build sbase with the BROL compiler pass on the build machine.
```shell
  git clone git://git.suckless.org/sbase
  cd sbase
  git checkout 0190f5e7bf8985af3ed768f7d17d192c23beb5d1
  git apply ../patches/sbase.patch
  CC=clang-19 CFLAGS="-flto -fPIC" LDFLAGS="-flto -fuse-ld=lld -Xlinker --load-pass-plugin=/path/to/libAffinityPass.so -z now -pie /path/to/librt.a -Wl,--export-dynamic-symbol=main,--export-dynamic-symbol=init_dienen_brol" make
```
The following sbase programs contain indirect function calls: chgrp, chmod, chown, cp, du, find, grep, ls, md5sum, mv, rm, sed, sha1sum, sha224sum, sha256sum, sha384sum, sha512sum, sha512-224sum, sha512-256sum, tail, tar, test, tftp, tr, uudecode, uuencode, xinstall.
In our benchmarks, we put affinity switches around all indirect calls as a conservative default.

Copy the sbase binaries and the preloader (at `target/release/brol_binary_loader`) to the test machine.
Invoke the BROL-protected sbase program with:
```shell
  taskset -c <MANAGEMENT_CORE> sudo ./brol_binary_loader <alias_mask> <program_bin_path> <program_args>
```
See `src/binary_loader.rs` for details on the arguments.


## Run BROL on ARMv7
On our Banana Pi M2 Ultra, the alias mask is `0x100000000`.

Build and load the kernel module on the test machine.
You will need the kernel header package (linux-headers-6.12.<MINOR>+deb12-armmp-lpae).
Beware that the module requires a Linux kernel version >= 5.6 on the test machine.
```shell
  git clone <this_repo>
  cd this_repo/kernel_module
  make
  sudo insmod brol.ko
```

Build the preloader on the build machine.
Modify `Cargo.toml` to enable the ARM target binary.
We use [`cross`](https://github.com/cross-rs/cross) to cross compile the Rust code to ARMv7.
```shell
  cross build -r --target=armv7-unknown-linux-gnueabihf
```
We only implemented basic BROL functionality for ARM in `src/arm_tests_loader.rs`.
Copy the preloader binary (at `target/armv7-unknown-linux-gnueabihf/release/brol_arm_tests_loader`) to the test machine.
On the test machine, run it with:
```shell
  taskset -c <MANAGEMENT_CORE> ./brol_arm_tests_loader <alias_mask>
```
See `src/arm_tests_loader.rs` for details on the arguments.

## Cite the Paper
```bibtex
@inproceedings{mechelinck2026brol,
  title={BROL: Cache-Only Execution for Software Protection},
  author={Mechelinck, Ruben and Volckaert, Stijn},
  booktitle={Proceedings of the Microarchitecture Security Conference},
  year={2026},
  doi={10.46586/uasc.2026.004}
}
```
