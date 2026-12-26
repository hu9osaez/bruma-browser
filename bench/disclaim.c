// disclaim [--orphan] <exe> [args...]: runs a program as its own "responsible" process, so macOS
// attributes its XPC helpers (WebKit's WebContent, GPU, Networking) to it and not to the terminal.
// It becomes the program. With --orphan it only waits for it: macOS brings to the front what the
// app in front starts, here the terminal of the person, unless it has no parent.
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
extern char **environ;
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *, int);
static void leave_the_parent(void) {
  int alive[2]; char none;
  if (pipe(alive)) _exit(1);
  if (fork()) {
    close(0); close(1); close(alive[1]);
    // Only the program has the other end, and it writes nothing.
    read(alive[0], &none, 1); _exit(0);
  }
  if (fork()) _exit(0);
  close(alive[0]);
  while (getppid() != 1) usleep(1000);
}
int main(int c, char **v) {
  if (c > 1 && !strcmp(v[1], "--orphan")) { leave_the_parent(); v++; c--; }
  if (c < 2) return 2;
  posix_spawnattr_t a; posix_spawnattr_init(&a);
  posix_spawnattr_setflags(&a, POSIX_SPAWN_SETEXEC);
  responsibility_spawnattrs_setdisclaim(&a, 1);
  int e = posix_spawn(0, v[1], 0, &a, v + 1, environ);
  fprintf(stderr, "disclaim: %d\n", e); return 1;
}
