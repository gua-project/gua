#pragma once
#include "client.hpp"
#include <array>
#include <condition_variable>
#include <mutex>

namespace gua::test_detail {
// At most one byte transfer is outstanding. The queue owns every byte,
// including while a peer is timing out or tearing down its half.
struct StreamQueue {
    std::mutex mutex;
    std::condition_variable changed;
    std::array<uint8_t, 16384> buffer{};
    enum { idle, pending, taken, done, closed } phase = idle;
    bool writing = false;
    int size = 0;

    void close() noexcept
    {
        std::lock_guard lock(mutex);
        phase = closed;
        changed.notify_all();
    }

    size_t exchange(const char* output, char* input, size_t length, const Budget& budget)
    {
        std::unique_lock lock(mutex);
        budget.check();
        if (phase != idle) throw Failure{GUA_TESTING_DISCONNECTED, "disconnected"};
        writing = output != nullptr;
        size = static_cast<int>(std::min(buffer.size(), length));
        if (writing) std::memcpy(buffer.data(), output, size);
        phase = pending;
        changed.notify_all();
        while (phase != done && phase != closed) changed.wait_for(lock, Milliseconds(budget.slice()));
        budget.check();
        if (phase == closed) throw Failure{GUA_TESTING_DISCONNECTED, "disconnected"};
        if (!writing) std::memcpy(input, buffer.data(), size);
        phase = idle;
        return static_cast<size_t>(size);
    }
};
} // namespace gua::test_detail

struct gua_testing_stream {
    std::shared_ptr<gua::test_detail::StreamQueue> queue;
};
