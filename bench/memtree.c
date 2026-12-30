// memtree <main-pid>: footprint, CPU, wakeups and energy of an app and every process macOS attributes to it.
// All but the footprint count from the start of each process. `wakeups` are the times it took the processor out of idle, and `interrupts` all its wakeups.
// Uses the kernel's phys_footprint, the figure Activity Monitor shows as "Memory".
#include <libproc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <mach/mach_time.h>
extern pid_t responsibility_get_pid_responsible_for_pid(pid_t);

static pid_t parent(pid_t p) {
  struct proc_bsdshortinfo i;
  return proc_pidinfo(p, PROC_PIDT_SHORTBSDINFO, 0, &i, sizeof i) == sizeof i ? (pid_t)i.pbsi_ppid : 0;
}
static int belongs(pid_t p, pid_t root) {
  if (p == root || responsibility_get_pid_responsible_for_pid(p) == root) return 1;
  for (int d = 0; p > 1 && d < 12; d++) if ((p = parent(p)) == root) return 1;
  return 0;
}
/** A name as JSON has it. */
static void say(const char *name) {
  for (; *name; name++) printf((unsigned char)*name < 32 ? "\\u%04x" : *name == '"' || *name == '\\' ? "\\%c" : "%c", *name);
}
int main(int c, char **v) {
  if (c < 2) return 2;
  pid_t root = atoi(v[1]), pids[8192];
  int n = proc_listallpids(pids, sizeof pids), count = 0;
  double mb = 0, cpu = 0, nj = 0;
  unsigned long long wakeups = 0, interrupts = 0;
  mach_timebase_info_data_t tb; mach_timebase_info(&tb);
  printf("{\"procs\":[");
  for (int i = 0; i < n; i++) {
    if (pids[i] <= 0 || !belongs(pids[i], root)) continue;
    struct rusage_info_v6 r;
    if (proc_pid_rusage(pids[i], RUSAGE_INFO_V6, (rusage_info_t *)&r)) continue;
    char name[256] = ""; proc_name(pids[i], name, sizeof name);
    double m = r.ri_phys_footprint / 1048576.0;
    double s = (double)(r.ri_user_time + r.ri_system_time) * tb.numer / tb.denom / 1e9;
    printf("%s{\"pid\":%d,\"name\":\"", count++ ? "," : "", pids[i]); say(name);
    printf("\",\"mb\":%.1f,\"cpu_s\":%.3f,\"wakeups\":%llu,\"interrupts\":%llu,\"energy_j\":%.4f}", m, s, r.ri_pkg_idle_wkups, r.ri_interrupt_wkups, r.ri_energy_nj / 1e9);
    mb += m; cpu += s; nj += r.ri_energy_nj; wakeups += r.ri_pkg_idle_wkups; interrupts += r.ri_interrupt_wkups;
  }
  printf("],\"count\":%d,\"mb\":%.1f,\"cpu_s\":%.3f,\"energy_j\":%.4f,\"wakeups\":%llu,\"interrupts\":%llu}\n", count, mb, cpu, nj / 1e9, wakeups, interrupts);
}
