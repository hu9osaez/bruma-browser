// reads <pid> <path>: says yes or no, whether the sandbox of that process lets it read the file.
#include <stdio.h>
#include <stdlib.h>
#include <sys/types.h>
extern int sandbox_check(pid_t, const char *operation, int filter, ...);
enum { PATH = 1, NO_REPORT = 0x40000000 };

int main(int c, char **v) {
  if (c < 3) return 2;
  puts(sandbox_check(atoi(v[1]), "file-read-data", PATH | NO_REPORT, v[2]) ? "no" : "yes");
}
