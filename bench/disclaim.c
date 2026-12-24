// disclaim <exe> [args...]: exec a program as its own "responsible" process, so macOS attributes
// its XPC helpers (WebKit's WebContent, GPU, Networking) to it and not to the terminal.
#include <spawn.h>
#include <stdio.h>
extern char **environ;
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *, int);
int main(int c, char **v) {
  if (c < 2) return 2;
  posix_spawnattr_t a; posix_spawnattr_init(&a);
  posix_spawnattr_setflags(&a, POSIX_SPAWN_SETEXEC);
  responsibility_spawnattrs_setdisclaim(&a, 1);
  int e = posix_spawn(0, v[1], 0, &a, v + 1, environ);
  fprintf(stderr, "disclaim: %d\n", e); return 1;
}
