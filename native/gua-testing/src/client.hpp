#pragma once
#include "internal.hpp"
#include <optional>

namespace gua::test_detail {
struct Budget {
    Clock::time_point deadline;
    Milliseconds interval;
    const gua_testing_cancel* cancel;

    Budget(const Json& options, const gua_testing_cancel* token) : cancel(token)
    {
        auto timeout = get<int>(options, "timeoutMs", 1000);
        auto poll = get<int>(options, "pollMs", 10);
        require(timeout >= 0 && poll > 0, "invalid_timeout");
        deadline = Clock::now() + Milliseconds(timeout);
        interval = Milliseconds(poll);
    }

    void check() const
    {
        if (cancel && cancel->requested.load()) throw Failure{GUA_TESTING_CANCELLED, "cancelled"};
        if (Clock::now() >= deadline) throw Failure{GUA_TESTING_TIMEOUT, "timeout"};
    }
    int slice() const
    {
        check();
        return static_cast<int>(std::clamp<int64_t>(
            std::chrono::ceil<Milliseconds>(deadline - Clock::now()).count(), 1, cancel ? 10 : 250));
    }
    void delay(Milliseconds duration) const
    {
        auto end = std::min(deadline, Clock::now() + duration);
        while (Clock::now() < end) {
            check();
            std::this_thread::sleep_until(cancel ? std::min(end, Clock::now() + Milliseconds(10)) : end);
        }
        check();
    }
};

struct Loopback {
    virtual ~Loopback() = default;
    virtual void close() noexcept = 0;
    virtual bool stream_closed() const noexcept = 0;
    virtual void authenticate(std::string_view authority, std::string_view key, const Budget& budget) = 0;
    virtual Json request(Json command, const Budget& budget) = 0;
};
struct StreamQueue;
std::unique_ptr<Loopback> network_stream(std::shared_ptr<StreamQueue> stream);
std::unique_ptr<Loopback> loopback(uint16_t port);

template<class Copy> Json capture(Copy copy, const Budget& budget)
{
    // A frame can grow between the size query and the copy.
    int size = copy(nullptr, 0);
    for (;;) {
        budget.check();
        require(size > 1, "no_snapshot");
        std::string buffer(static_cast<size_t>(size), '\0');
        int actual = copy(buffer.data(), size);
        if (actual > size) {
            size = actual;
            continue;
        }
        require(actual > 1, "no_snapshot");
        return parse(buffer.c_str());
    }
}

Result execute_one(gua_testing_client& client, const Json& command, const gua_testing_cancel* cancel, uint64_t& epoch);
Json current_tree(gua_testing_client& client, const Budget& budget);

// These are comparisons against the host's authority, not permission grants.
struct DispatchGuard {
    uint64_t epoch, revision;
    unsigned profile;
    void apply(Json& command) const
    {
        command.fields["type"] = str("guarded_" + text(command, "type"));
        command.fields["expectedSessionEpoch"] = num(epoch);
        command.fields["expectedProfile"] = num(profile);
        command.fields["expectedRevision"] = num(revision);
    }
};
DispatchGuard verify_guard(gua_testing_client& client, const Json& guard, const Budget& budget);
Result live_input(gua_testing_client& client, const Json& command, const Budget& budget,
    gua_testing_input_receipt_t* pending = nullptr);
} // namespace gua::test_detail

struct gua_testing_client {
    gua_context_t* context = nullptr;
    std::unique_ptr<gua::test_detail::Loopback> remote;
    // Both counters survive context resets, but use independent ID spaces.
    uint64_t last_action = 0;
    uint64_t last_input = 0;
};
