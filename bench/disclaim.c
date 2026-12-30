// disclaim [--orphan] <exe> [args...]: runs a program as its own "responsible" process, so macOS
// attributes its XPC helpers (WebKit's WebContent, GPU, Networking) to it and not to the terminal.
// It becomes the program. With --orphan it only waits for it, and ends as it did: macOS brings to the front what the
// app in front starts, here the terminal of the person, unless it has no parent.
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <sys/event.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>
extern char **environ;
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *, int);
static void leave_the_parent(void) {
  int ends[2]; pid_t program = 0; struct kevent e;
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, ends)) _exit(1);
  if (fork()) {
    close(0); close(1); close(ends[1]);
    read(ends[0], &program, sizeof program);
    // It is not a child, so there is no wait() for it.
    int queue = kqueue(); EV_SET(&e, program, EVFILT_PROC, EV_ADD, NOTE_EXIT | NOTE_EXITSTATUS, 0, 0);
    if (kevent(queue, &e, 1, 0, 0, 0)) _exit(1);
    close(ends[0]);
    if (kevent(queue, 0, 0, &e, 1, 0) != 1) _exit(1);
    int how = (int)e.data; _exit(WIFSIGNALED(how) ? 128 + WTERMSIG(how) : WEXITSTATUS(how));
  }
  if (fork()) _exit(0);
  close(ends[0]); program = getpid();
  while (getppid() != 1) usleep(1000);
  // It starts once somebody waits for it.
  write(ends[1], &program, sizeof program); read(ends[1], &e, 1); close(ends[1]);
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
