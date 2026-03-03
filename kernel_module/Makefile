# Current module assumes linux >= 5.6
KVER:=$(shell uname -r)
KVER_S:=$(subst ., ,$(KVER))
KMAJ:=$(word 1, $(KVER_S))
KMIN:=$(word 2, $(KVER_S))
# TODO  $(error This modules requires Linux >= 5.6)

ccflags-y := -Wno-vla

obj-m += brol.o
ifeq ($(CONFIG_X86), y)
	brol-objs := x86_caching.o
else ifeq ($(CONFIG_ARM), y)
	brol-objs := armv7_caching.o
endif
brol-objs += module.o memory.o utils.o

all:
	make -C /lib/modules/$(KVER)/build M=$(PWD) modules
clean:
	make -C /lib/modules/$(KVER)/build M=$(PWD) clean
