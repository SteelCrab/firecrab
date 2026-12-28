// Each process must keep its own executable and bundle identity.
#include <signal.h>

extern void ENTRY(void);

int main(void) {
    // Match the Rust executable when the other end of a pipe closes.
    signal(SIGPIPE, SIG_IGN);
    ENTRY();
    return 0;
}
