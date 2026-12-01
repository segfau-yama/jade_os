#!/usr/bin/env python3
"""Aggregate syscalls from kernel loglevel=info serial logs (build/measure/<case>.log).

Registered syscalls come from kernel/core/src/syscall/arch/x86.rs (impl_syscall_nums_and_dispatch_fn!).
Usage: syscalls.py [case ...]   (default: init-hello hello tcp-echo web-api)
Prints markdown tables: per-case used syscalls, the union, and the unused ones per category.
"""
import re
import sys
from pathlib import Path

root = Path(__file__).resolve().parents[2]
table = (root / "kernel/asterinas/kernel/core/src/syscall/arch/x86.rs").read_text()
registered = [m.lower() for m in re.findall(r"^\s+SYS_([A-Z0-9_]+)\s*=\s*\d+\s*=>", table, re.M)]

CATEGORIES = {
    "ファイル/FS": "read write open close stat fstat lstat lseek pread64 pwrite64 readv writev access sendfile "
    "fsync fdatasync truncate ftruncate getdents getdents64 getcwd chdir fchdir rename mkdir rmdir creat link "
    "unlink symlink readlink chmod fchmod chown fchown lchown umask utime utimes statfs fstatfs sync syncfs "
    "openat mkdirat mknodat fchownat futimesat fstatat unlinkat renameat linkat symlinkat readlinkat fchmodat "
    "faccessat utimensat fallocate preadv pwritev renameat2 preadv2 pwritev2 statx faccessat2 fchmodat2 "
    "fadvise64 flock mknod chroot pivot_root dup dup2 dup3 pipe pipe2 fcntl ioctl close_range memfd_create "
    "inotify_init inotify_add_watch inotify_rm_watch inotify_init1".split(),
    "マウント/新マウントAPI": "mount umount2 move_mount fsopen fsconfig fsmount listmount".split(),
    "xattr": "setxattr lsetxattr fsetxattr getxattr lgetxattr fgetxattr listxattr llistxattr flistxattr "
    "removexattr lremovexattr fremovexattr".split(),
    "メモリ": "mmap mprotect munmap brk mremap msync madvise".split(),
    "シグナル": "rt_sigaction rt_sigprocmask rt_sigreturn rt_sigpending rt_sigtimedwait rt_sigsuspend "
    "sigaltstack pause kill tkill tgkill signalfd signalfd4 pidfd_send_signal".split(),
    "プロセス/スレッド": "clone fork vfork execve execveat exit exit_group wait4 waitid clone3 unshare setns "
    "set_tid_address set_robust_list futex arch_prctl prctl pidfd_open pidfd_getfd gettid getpid getppid "
    "getpgrp getpgid getsid setpgid setsid".split(),
    "資格情報/ケイパビリティ": "getuid getgid setuid setgid geteuid getegid setreuid setregid getgroups setgroups "
    "setresuid getresuid setresgid getresgid setfsuid setfsgid capget capset".split(),
    "スケジューラ/優先度/rlimit": "sched_yield sched_setparam sched_getparam sched_setscheduler sched_getscheduler "
    "sched_get_priority_max sched_get_priority_min sched_setaffinity sched_getaffinity sched_setattr "
    "sched_getattr get_priority set_priority ioprio_set ioprio_get getcpu getrlimit setrlimit prlimit64 "
    "getrusage".split(),
    "時間/タイマ": "nanosleep clock_nanosleep clock_gettime gettimeofday time getitimer setitimer alarm "
    "timer_create timer_settime timer_gettime timer_delete timerfd_create timerfd_settime timerfd_gettime".split(),
    "イベント多重化": "poll select pselect6 ppoll epoll_create epoll_create1 epoll_wait epoll_ctl epoll_pwait "
    "epoll_pwait2 eventfd eventfd2".split(),
    "ネットワーク": "socket connect accept accept4 sendto recvfrom sendmsg recvmsg sendmmsg shutdown bind listen "
    "getsockname getpeername socketpair setsockopt getsockopt".split(),
    "SysV IPC": "semget semop semctl semtimedop".split(),
    "ptrace": ["ptrace"],
    "システム/その他": "uname sysinfo personality reboot sethostname setdomainname getrandom".split(),
}
cat_of = {n: c for c, names in CATEGORIES.items() for n in names}

cases = sys.argv[1:] or ["init-hello", "hello", "tcp-echo", "web-api"]
ansi = re.compile(r"\x1b\[[0-9;]*m")
pat = re.compile(r"\[pid=(\d+)\]\[tid=(\d+)\]\[id=(\d+)\]\[SYS_([A-Z0-9_]+)\]")
used = {}
for c in cases:
    names, calls = {}, 0
    for line in (root / "build/measure" / f"{c}.log").read_text(errors="replace").splitlines():
        m = pat.search(ansi.sub("", line))
        if m:
            n = m.group(4).lower()
            names[n] = names.get(n, 0) + 1
            calls += 1
    used[c] = names
    print(f"{c}: {len(names)} distinct syscalls, {calls} calls")

union = set().union(*(set(v) for v in used.values()))
runtime_union = set().union(*(set(v) for k, v in used.items() if k != "init-hello"))
unknown = sorted(union - set(registered))
print(f"\nregistered(x86_64)={len(registered)} union_used={len(union)} runtime_union_used={len(runtime_union)} "
      f"({len(runtime_union) * 100 / len(registered):.1f}%) not-in-table={unknown}")
print("\n## syscall x case (calls)\n")
print("| syscall | " + " | ".join(cases) + " |\n|:--|" + "--:|" * len(cases))
for n in sorted(union):
    print(f"| {n} | " + " | ".join(str(used[c].get(n, "")) for c in cases) + " |")
print("\n## category: total / used by runtime apps / unused\n")
print("| category | total | used | unused names |\n|:--|--:|--:|:--|")
for cat in list(CATEGORIES) + ["(未分類)"]:
    members = [n for n in registered if cat_of.get(n, "(未分類)") == cat]
    if not members:
        continue
    u = [n for n in members if n in runtime_union]
    print(f"| {cat} | {len(members)} | {len(u)} | {' '.join(n for n in members if n not in runtime_union)} |")
