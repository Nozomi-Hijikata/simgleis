// Verify the actual C calling convention, including register order and optional pointers.
#include <stdint.h>
#include <stdlib.h>
struct point { double x, y; };

void *IndigoHIDMessageForMouseNSEvent(const struct point *first, const struct point *second,
                                     uint32_t target, int32_t kind, double w, double h, uint32_t edge) {
    if (!first || second || target != 0x32 || (kind != 1 && kind != 2) ||
        first->x != (kind == 1 ? 0.25 : 0.75) || first->y != 1 - first->x ||
        w != 1 || h != 1 || edge != 0) return NULL;
    return malloc(64);
}

void *IndigoHIDMessageForKeyboardArbitrary(uint32_t code, uint32_t direction) {
    if (code != 4 || (direction != 1 && direction != 2)) return NULL;
    return malloc(64);
}
