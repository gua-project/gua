#pragma once

#include <stddef.h>
#include <stdint.h>
#include "gua/gua.h"

#if defined(_WIN32)
# ifdef GUA_TESTING_BUILD
#  define GUA_TESTING_API __declspec(dllexport)
# else
#  define GUA_TESTING_API __declspec(dllimport)
# endif
#else
# define GUA_TESTING_API __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* Cdecl. Strings are borrowed, NUL-terminated UTF-8 for the duration of a call.
 * See protocol/specs/testing-abi-v1.md for the JSON contracts and lifetimes. */
#define GUA_TESTING_ABI_V1 1u
typedef struct gua_testing_result gua_testing_result_t;
typedef struct gua_testing_client gua_testing_client_t;
typedef struct gua_testing_ui_receipt gua_testing_ui_receipt_t;
typedef struct gua_testing_input_receipt gua_testing_input_receipt_t;
typedef struct gua_testing_cancel gua_testing_cancel_t;
typedef struct gua_testing_trace gua_testing_trace_t;
typedef struct gua_testing_stream gua_testing_stream_t;

enum {
    GUA_TESTING_OK = 0,
    GUA_TESTING_PENDING = 1,
    GUA_TESTING_INVALID = -1,
    GUA_TESTING_UNSUPPORTED = -2,
    GUA_TESTING_AMBIGUOUS = -3,
    GUA_TESTING_REJECTED = -4,
    GUA_TESTING_FAILED = -5,
    GUA_TESTING_TIMEOUT = -6,
    GUA_TESTING_CANCELLED = -7,
    GUA_TESTING_UNCONFIRMED = -8,
    GUA_TESTING_DISCONNECTED = -9,
    GUA_TESTING_STORAGE = -10,
    GUA_TESTING_INTERNAL = -11,
    GUA_TESTING_INVALID_RULE = -12
};

GUA_TESTING_API uint32_t gua_testing_abi_version(void);
/* Required UTF-8 byte count includes NUL, as in gua_copy_build_info_json. */
GUA_TESTING_API int gua_testing_copy_build_info_json(char* output, int capacity);
/* Each non-NULL result owns immutable JSON and optional binary data until destroy.
 * NULL denotes allocation failure. Never rerun a command to size its result. */
GUA_TESTING_API int32_t gua_testing_result_status(const gua_testing_result_t* result);
GUA_TESTING_API uint64_t gua_testing_result_request_id(const gua_testing_result_t* result);
/* 1 match, 0 mismatch, -1 no comparison. */
GUA_TESTING_API int32_t gua_testing_result_matched(const gua_testing_result_t* result);
GUA_TESTING_API const char* gua_testing_result_json(const gua_testing_result_t* result);
GUA_TESTING_API const uint8_t* gua_testing_result_bytes(const gua_testing_result_t* result, size_t* size);
GUA_TESTING_API void gua_testing_result_destroy(gua_testing_result_t* result);

/* One-shot cancellation. Only cancel_request may race with a synchronous call. */
GUA_TESTING_API gua_testing_cancel_t* gua_testing_cancel_create(void);
GUA_TESTING_API void gua_testing_cancel_request(gua_testing_cancel_t* token);
GUA_TESTING_API void gua_testing_cancel_destroy(gua_testing_cancel_t* token);

/* Shared decisions for bindings with their own async transport. */
GUA_TESTING_API gua_testing_result_t* gua_testing_resolve_v1(
    const char* before_json, const char* query_json, const char* after_json, const char* options_json);
GUA_TESTING_API int32_t gua_testing_completion_v1(
    uint64_t request_id, int32_t action, const char* node_id, uint64_t epoch,
    uint64_t event_id, int32_t event_action, const char* event_node_id, uint64_t event_epoch,
    int32_t succeeded, int32_t error);

/* Local context is borrowed. Loopback opens exactly one connection on first use.
 * Serialize calls per client. Cancel and join before destroying a client or its context. */
GUA_TESTING_API gua_testing_client_t* gua_testing_local_v1(gua_context_t* context);
GUA_TESTING_API gua_testing_client_t* gua_testing_loopback_v1(uint16_t port);
/* For bindings that own TCP/TLS. The separate pump is the only owner of
 * stream. No native callback enters the binding. Take blocks until one I/O
 * request (+ write, - read, 0 closed). Complete it with the positive byte
 * count, or zero for EOF/error. Buffers are borrowed during each call only.
 * Either endpoint can be destroyed first, after its own calls have ended. */
GUA_TESTING_API gua_testing_client_t* gua_testing_stream_v1(gua_testing_stream_t** stream);
GUA_TESTING_API int gua_testing_stream_take_v1(gua_testing_stream_t* stream, uint8_t* buffer, int capacity);
GUA_TESTING_API void gua_testing_stream_complete_v1(gua_testing_stream_t* stream, const uint8_t* buffer, int count);
GUA_TESTING_API void gua_testing_stream_destroy(gua_testing_stream_t* stream);
/* Authenticate a new stream client before any command. Supply just the HTTP
 * authority (host:port) and the separate key. No redirects or reconnect. */
GUA_TESTING_API gua_testing_result_t* gua_testing_authenticate_v1(
    gua_testing_client_t* client, const char* authority, const char* key,
    const char* options_json, const gua_testing_cancel_t* cancel);
GUA_TESTING_API int gua_testing_stream_closed_v1(const gua_testing_client_t* client);
GUA_TESTING_API void gua_testing_client_destroy(gua_testing_client_t* client);
GUA_TESTING_API gua_testing_result_t* gua_testing_execute_v1(
    gua_testing_client_t* client, const char* command_json, const gua_testing_cancel_t* cancel);
/* Split an act command at acceptance. A receipt borrows its serialized client
 * until destroyed. Begin and a pending poll are NOT completion results.
 * wait_for_completion: 0 = poll once, 1 = wait within options_json budget.
 * Only an OK pending:true result allows another poll. Destroy abandons the
 * local receipt without sending a second command or rolling back host work. */
GUA_TESTING_API gua_testing_result_t* gua_testing_ui_begin_v1(
    gua_testing_client_t* client, const char* command_json, const gua_testing_cancel_t* cancel,
    gua_testing_ui_receipt_t** receipt);
GUA_TESTING_API gua_testing_result_t* gua_testing_ui_poll_v1(
    gua_testing_ui_receipt_t* receipt, int wait_for_completion, const char* options_json,
    const gua_testing_cancel_t* cancel);
GUA_TESTING_API void gua_testing_ui_receipt_destroy(gua_testing_ui_receipt_t* receipt);
/* Explicitly consume the next queue event, including observations with
 * requestId 0. Do not mix a queue reader and outstanding receipt polling. */
GUA_TESTING_API gua_testing_result_t* gua_testing_next_event_v1(
    gua_testing_client_t* client, const char* options_json, const gua_testing_cancel_t* cancel);
/* Exclusive remote game_input receipt. Destroy before using the client again.
 * Abandoning an unconfirmed input closes its owning connection. Confirmed
 * holds still require a subsequent release_inputs command on that client. */
GUA_TESTING_API gua_testing_result_t* gua_testing_input_begin_v1(
    gua_testing_client_t* client, const char* command_json, const gua_testing_cancel_t* cancel,
    gua_testing_input_receipt_t** receipt);
GUA_TESTING_API gua_testing_result_t* gua_testing_input_poll_v1(
    gua_testing_input_receipt_t* receipt, int wait_for_completion, const char* options_json,
    const gua_testing_cancel_t* cancel);
GUA_TESTING_API void gua_testing_input_receipt_destroy(gua_testing_input_receipt_t* receipt);
/* Additional connection-scoped observations and controls on the same remote
 * client. Never accepts ordinary UI or game input dispatch. The transport
 * assigns the wire id. See testing-abi-v1.md for supported commands. */
GUA_TESTING_API gua_testing_result_t* gua_testing_bridge_v1(
    gua_testing_client_t* client, const char* command_json, const char* options_json,
    const gua_testing_cancel_t* cancel);

/* A NULL expected baseline means missing. Comparison status describes execution;
 * matched, reason and differences describe the comparison. No implicit writes. */
GUA_TESTING_API gua_testing_result_t* gua_testing_snapshot_v1(
    const char* ui_json, const char* world_json, const char* baseline_json, const char* options_json);
GUA_TESTING_API gua_testing_result_t* gua_testing_compare_rgba_v1(
    const uint8_t* expected, size_t expected_size, uint32_t expected_width, uint32_t expected_height,
    const uint8_t* actual, size_t actual_size, uint32_t actual_width, uint32_t actual_height,
    const char* options_json);
GUA_TESTING_API gua_testing_result_t* gua_testing_compare_png_v1(
    const uint8_t* expected, size_t expected_size, const uint8_t* actual, size_t actual_size,
    const char* options_json);
GUA_TESTING_API gua_testing_result_t* gua_testing_recording_v1(const char* recording_json);
/* Import UI operation/event history. Summary in JSON, recording v1 in bytes.
 * An imported request is historical data, not a verified completion. */
GUA_TESTING_API gua_testing_result_t* gua_testing_import_diagnostics_v1(const char* diagnostics_json);
/* With NULL conversion, validate a Timed Segment v1 plan. With explicit
 * timing options, convert a game-input-only Recording v2 to a v1 plan. */
GUA_TESTING_API gua_testing_result_t* gua_testing_timed_segment_v1(
    const char* document_json, const char* conversion_json);
GUA_TESTING_API gua_testing_result_t* gua_testing_timed_result_v1(const char* envelope_json);
GUA_TESTING_API gua_testing_result_t* gua_testing_record_step_v1(const gua_testing_result_t* action,
    int64_t relative_milliseconds, const char* secret_key, const char* wait_condition);
GUA_TESTING_API gua_testing_result_t* gua_testing_redact_v1(
    const char* data_json, const char* secrets_json, int32_t sensitive);

/* Replay validates the entire document first. Secrets and explicit input
 * permissions are execution arguments, outside the persisted recording. */
GUA_TESTING_API gua_testing_result_t* gua_testing_replay_v1(gua_testing_client_t* client,
    const char* recording_json, const char* options_json, const char* secrets_json,
    const gua_testing_cancel_t* cancel);

/* Trace capture is explicit. Pass one command at a time and finalize before destroy. */
GUA_TESTING_API gua_testing_result_t* gua_testing_trace_create_v1(
    const char* directory, const char* options_json, gua_testing_trace_t** trace);
GUA_TESTING_API gua_testing_result_t* gua_testing_trace_write_v1(
    gua_testing_trace_t* trace, const char* event_json);
GUA_TESTING_API void gua_testing_trace_destroy(gua_testing_trace_t* trace);

#ifdef __cplusplus
}
#endif
