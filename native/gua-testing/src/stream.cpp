#include "stream.hpp"
#include "gua/build_config.h"

using namespace gua::test_detail;

gua_testing_client_t* gua_testing_stream_v1(gua_testing_stream_t** stream)
{
    if (!stream) return nullptr;
    *stream = nullptr;
#if GUA_COMPILED_REMOTE
    try {
        auto queue = std::make_shared<StreamQueue>();
        auto client = std::make_unique<gua_testing_client>();
        client->remote = network_stream(queue);
        *stream = new gua_testing_stream{std::move(queue)};
        return client.release();
    } catch (...) { return nullptr; }
#else
    return nullptr;
#endif
}

int gua_testing_stream_take_v1(gua_testing_stream_t* stream, uint8_t* buffer, int capacity)
{
    if (!stream) return 0;
    auto& q = *stream->queue;
    try {
        std::unique_lock lock(q.mutex);
        if (!buffer || capacity <= 0 || q.phase == StreamQueue::taken) {
            q.phase = StreamQueue::closed;
            q.changed.notify_all();
            return 0;
        }
        q.changed.wait(lock, [&] { return q.phase == StreamQueue::pending || q.phase == StreamQueue::closed; });
        if (q.phase == StreamQueue::closed) return 0;
        q.size = std::min(q.size, capacity);
        if (q.writing) std::memcpy(buffer, q.buffer.data(), q.size);
        q.phase = StreamQueue::taken;
        return q.writing ? q.size : -q.size;
    } catch (...) { q.close(); return 0; }
}

void gua_testing_stream_complete_v1(gua_testing_stream_t* stream, const uint8_t* buffer, int count)
{
    if (!stream) return;
    auto& q = *stream->queue;
    try {
        std::lock_guard lock(q.mutex);
        if (q.phase != StreamQueue::taken || count <= 0 || count > q.size || (!q.writing && !buffer))
            q.phase = StreamQueue::closed;
        else {
            if (!q.writing) std::memcpy(q.buffer.data(), buffer, count);
            q.size = count;
            q.phase = StreamQueue::done;
        }
        q.changed.notify_all();
    } catch (...) { q.close(); }
}

void gua_testing_stream_destroy(gua_testing_stream_t* stream)
{
    if (stream) stream->queue->close();
    delete stream;
}

gua_testing_result_t* gua_testing_authenticate_v1(gua_testing_client_t* client, const char* authority,
    const char* key, const char* options_json, const gua_testing_cancel_t* cancel)
{
    return protect([&] {
        require(client && client->remote && authority && key);
        auto options = options_json ? parse(options_json) : obj();
        allow(options, {"timeoutMs", "pollMs"});
        client->remote->authenticate(authority, key, Budget(options, cancel));
        return ok(obj({{"authenticated", boolean(true)}}));
    });
}

int gua_testing_stream_closed_v1(const gua_testing_client_t* client)
{
    return !client || !client->remote || client->remote->stream_closed();
}
