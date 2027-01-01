// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// Guard only the current thread's active data.mdb mapping.
//
// A probe or pure read-only operation (`vlie_probe`, `vlie_fault_try`) jumps
// back into its own C frame on a mapping fault, so LMDB lookups,
// iterator steps, metadata extent checks, and slice copies abort immediately
// instead of substituting a zero page under LMDB. Outside those frames (such
// as opening a read transaction or inside a write transaction), a SIGBUS maps
// one anonymous zero page over the faulting page and returns so locks and
// destructors run to completion, and the region reports the fault and discards
// the result. Note that resuming a write transaction on a zeroed page can
// still abort inside LMDB, because a jump cannot cross LMDB's writer mutex.
//
// Faults outside a guarded region, and faults raised by software (si_code
// <= 0), pass to the handler installed before this one.
#define _GNU_SOURCE
#include <errno.h>
#include <pthread.h>
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#ifdef __linux__
#include <sys/sysmacros.h>
#elif defined(__APPLE__)
#include <libproc.h>
#endif

#ifndef MAP_ANONYMOUS
#define MAP_ANONYMOUS MAP_ANON
#endif

// Initial-exec TLS lives in the static TLS block, so the handler reads it
// without calling into the dynamic loader.
struct mapping {
    uintptr_t base;
    size_t len;
};
static _Thread_local volatile struct mapping active
    __attribute__((tls_model("initial-exec")));
static _Thread_local sigjmp_buf *volatile target
    __attribute__((tls_model("initial-exec")));
static _Thread_local volatile sig_atomic_t faulted
    __attribute__((tls_model("initial-exec")));
static struct sigaction previous_bus, previous_segv;
static pthread_once_t once = PTHREAD_ONCE_INIT;
static int installed;
static uintptr_t page_mask;

static void on_fault(int sig, siginfo_t *info, void *context) {
    // Only recover address or protection faults in a pure mapped read.
    // Never replace a page on SIGSEGV: resuming a protection violation
    // could fault forever, and a jump across an LMDB lock is unsafe.
    const int in_map = info->si_code > 0 &&
        (uintptr_t)info->si_addr - active.base < active.len;
    if (in_map && target && (sig == SIGBUS || info->si_code == SEGV_MAPERR ||
                             info->si_code == SEGV_ACCERR))
        siglongjmp(*target, 1);
    if (in_map && sig == SIGBUS) {
        const int saved = errno;
        void *page = (void *)((uintptr_t)info->si_addr & page_mask);
        void *zero = mmap(page, ~page_mask + 1, PROT_READ,
                          MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
        errno = saved;
        if (zero != MAP_FAILED) {
            faulted = 1;
            return;
        }
    }
    const struct sigaction *previous = sig == SIGBUS ? &previous_bus : &previous_segv;
    if (previous->sa_handler == SIG_IGN)
        return;
    if (previous->sa_handler == SIG_DFL) {
        sigaction(sig, previous, NULL);
        raise(sig);
    } else if (previous->sa_flags & SA_SIGINFO) {
        previous->sa_sigaction(sig, info, context);
    } else {
        previous->sa_handler(sig);
    }
}

static void install(void) {
    const long size = sysconf(_SC_PAGESIZE);
    if (size <= 0) return;
    page_mask = ~((uintptr_t)size - 1);
    struct sigaction action = {0};
    sigemptyset(&action.sa_mask);
    // Chained stack-overflow handlers may require the alternate stack.
    action.sa_flags = SA_SIGINFO | SA_ONSTACK;
    action.sa_sigaction = on_fault;
    if (sigaction(SIGBUS, &action, &previous_bus)) return;
    if (sigaction(SIGSEGV, &action, &previous_segv)) {
        sigaction(SIGBUS, &previous_bus, NULL);
        return;
    }
    installed = 1;
}

// Install the handler once per process. Returns 0 when it can't be.
int vlie_fault_install(void) {
    return pthread_once(&once, install) == 0 && installed;
}

// LMDB's me_mapaddr is null unless MDB_FIXEDMAP is set. Identify its shared
// read-only data mapping by the open file and length, never by a path suffix.
// This runs only at open and resize, with no live transactions.
uintptr_t vlie_map_base(int fd, size_t len) {
    struct stat file;
    if (fstat(fd, &file)) return 0;
#ifdef __linux__
    FILE *maps = fopen("/proc/self/maps", "r");
    if (!maps) return 0;
    char *line = NULL;
    size_t cap = 0;
    unsigned long start, end, offset;
    unsigned long long inode;
    unsigned int major_id, minor_id;
    uintptr_t base = 0;
    while (getline(&line, &cap, maps) >= 0) {
        if (sscanf(line, "%lx-%lx r--s %lx %x:%x %llu", &start, &end, &offset,
                   &major_id, &minor_id, &inode) == 6 &&
            !offset && end - start == len && inode == file.st_ino &&
            makedev(major_id, minor_id) == file.st_dev) {
            base = start;
            break;
        }
    }
    free(line);
    fclose(maps);
    return base;
#elif defined(__APPLE__)
    struct proc_regionwithpathinfo region;
    uint64_t address = 0;
    while (proc_pidinfo(getpid(), PROC_PIDREGIONPATHINFO, address,
                        &region, sizeof(region)) == sizeof(region)) {
        const struct proc_regioninfo *r = &region.prp_prinfo;
        const struct vinfo_stat *s = &region.prp_vip.vip_vi.vi_stat;
        if (!r->pri_offset && r->pri_size == len &&
            s->vst_ino == file.st_ino && s->vst_dev == (uint32_t)file.st_dev)
            return r->pri_address;
        if (r->pri_address + r->pri_size <= address) break;
        address = r->pri_address + r->pri_size;
    }
#endif
    return 0;
}

struct mapping vlie_fault_enter(struct mapping map) {
    struct mapping outer = active;
    active = map;
    return outer;
}

// Leave one region. Returns 1 when a fault was absorbed since the outermost
// region began, and clears the record when that region ends.
int vlie_fault_leave(struct mapping outer) {
    const int result = faulted != 0;
    active = outer;
    if (!outer.len) faulted = 0;
    return result;
}

// Preflight the pages before exposing their bytes. Neither a Rust destructor
// nor an LMDB lock acquisition can lie between these two ends of the jump.
int vlie_probe(const volatile unsigned char *bytes, size_t len) {
    if (!len) return 1;
    sigjmp_buf here;
    struct mapping const outer = active;
    sigjmp_buf *const outer_target = target;
    if (sigsetjmp(here, 1)) {
        target = outer_target;
        active = outer;
        return 0;
    }
    active = (struct mapping){(uintptr_t)bytes, len};
    target = &here;
    for (size_t i = 0; i < len; i += ~page_mask + 1)
        (void)bytes[i];
    (void)bytes[len - 1];
    target = outer_target;
    active = outer;
    return 1;
}

// Run a pure read callback (such as an LMDB lookup or metadata read that holds
// no locks and owns no destructors) with faults jumping back into this C frame
// instead of substituting a zero page under LMDB.
int vlie_fault_try(void (*fn)(void *), void *ctx) {
    sigjmp_buf here;
    sigjmp_buf *const outer_target = target;
    if (sigsetjmp(here, 1)) {
        target = outer_target;
        faulted = 1;
        return 0;
    }
    target = &here;
    fn(ctx);
    target = outer_target;
    return 1;
}

// Whether a fault was absorbed in the current region so far.
int vlie_fault_seen(void) { return faulted != 0; }
