// RemoteFerry viewer core for iOS: C interface of the rf-mobile static library.
// Callbacks run on background threads; strings are UTF-8 and only valid during
// the call. Events are JSON objects with a "type" field (see src/lib.rs).
#ifndef RF_MOBILE_H
#define RF_MOBILE_H

#include <stddef.h>
#include <stdint.h>

typedef void (*rf_event_cb)(void *ctx, const char *json);
typedef void (*rf_frame_cb)(void *ctx, const char *session, const uint8_t *data, size_t len,
                            uint32_t rtp_ts, uint8_t keyframe);

int32_t rf_start(const char *server_url, const char *data_dir, const char *device_name,
                 rf_event_cb event, rf_frame_cb frame, void *ctx);
int32_t rf_connect(const char *id, const char *password);
void rf_send(const char *session, const char *json);
void rf_request_keyframe(const char *session);
void rf_close(const char *session);
int32_t rf_presence(const char *ids_comma_separated);
char *rf_format_id(const char *id);
void rf_free_string(char *s);

#endif
