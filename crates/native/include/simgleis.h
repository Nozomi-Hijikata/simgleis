#ifndef SIMGLEIS_H
#define SIMGLEIS_H
#include <stdint.h>
#include <stddef.h>

// v1. A nonzero handle is owned by the caller. Calls may originate on different
// threads. Request arguments are borrowed for the duration of the call only.
// Reply data is immutable and valid only for the duration of the callback.
// Return exactly one reply per request, inline or later, on any thread.
// A zero status means success. AX returns JSON roots, input replies have no body.
typedef void (*sg_reply)(uint64_t token, int32_t status, const uint8_t *data, size_t len);
enum { SG_AX = 1, SG_TAP = 2, SG_SWIPE = 3, SG_TYPE = 4 };
uint32_t sg_version(void);
uintptr_t sg_open(const char *udid);
void sg_close(uintptr_t handle);
void sg_request(uintptr_t handle, uint64_t token, int32_t op,
                double x, double y, double end_x, double end_y, uint32_t delay_ms,
                const uint8_t *text, size_t len, sg_reply reply);
// A video subscription has its own handle. Frames are JPEG, nonzero status
// ends the stream. Callbacks racing stop are ignored by their numeric token.
uintptr_t sg_video_start(uintptr_t handle, uint64_t token, sg_reply frame);
void sg_video_stop(uintptr_t subscription);
#endif
