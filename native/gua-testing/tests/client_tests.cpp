#include <gua/testing_client.hpp>
#include <cassert>
#include <future>
#include <thread>

using namespace std::chrono_literals;
using namespace gua::testing;

static void publish(gua_context_t* context, bool visible, bool ambiguous = false)
{
    gua_begin_frame(context, "menu");
    gua_register_node(context, "start\"one", "button", "Start", {0, 0, 1, 1}, visible, 1);
    if (ambiguous) gua_register_node(context, "other", "button", "Start", {0, 0, 1, 1}, 1, 1);
    gua_end_frame(context);
}

int main()
{
    std::unique_ptr<gua_context_t, decltype(&gua_destroy_context)> ctx(gua_create_context(), gua_destroy_context);
    auto* context = ctx.get();
    auto client = Client::local(context);
    auto locator = client.by_role("button", "Start");
    publish(context, true, true);
    auto all = client.execute(R"({"op":"query","selector":{"role":{"value":"button"}}})");
    assert(all.ok() && all.json().find(R"("id":"start\"one")") != std::string::npos &&
        all.json().find(R"("id":"other")") != std::string::npos && all.json().find(R"("revision":1)") != std::string::npos);
    auto none = client.execute(R"({"op":"query","selector":{"visible":false}})");
    assert(none.ok() && none.json().find(R"("nodes":[])") != std::string::npos);
    auto ambiguous = locator.click();
    assert(ambiguous.status() == GUA_TESTING_AMBIGUOUS && !ambiguous.request_id());
    publish(context, false);
    assert(locator.resolve().ok());
    assert(client.locate(R"({"name":{"value":"tar","match":"contains"},"visible":false})").resolve().ok());
    assert(client.locate(R"({"name":{"value":"Start","match":"invalid"}})").click().status() == GUA_TESTING_INVALID);
    assert(client.locate(R"({"id":{"value":""}})").click().status() == GUA_TESTING_INVALID);
    assert(client.locate(R"({"visible":2})").click().status() == GUA_TESTING_INVALID);
    auto hidden = locator.click({20ms, 1s});
    assert(hidden.status() == GUA_TESTING_TIMEOUT && hidden.request_id() == 0);
    assert(!gua_consume_click_request(context, "start\"one"));

    auto action = std::async(std::launch::async, [&] { return locator.click({2s, 1ms}); });
    publish(context, true);
    gua_action_request_t req{};
    req.struct_size = sizeof(req);
    auto until = std::chrono::steady_clock::now() + 2s;
    while (!gua_consume_action_request(context, GUA_ACTION_CLICK, "start\"one", &req)) {
        assert(std::chrono::steady_clock::now() < until);
        std::this_thread::sleep_for(1ms);
    }
    assert(req.request_id && action.wait_for(20ms) == std::future_status::timeout);
    gua_action_result_t unrelated{sizeof(unrelated), 0, GUA_ACTION_CLICK, GUA_ACTION_STATUS_SUCCEEDED, 0, "ordinary", "", 0};
    assert(gua_emit_action_result(context, &unrelated));
    gua_action_result_t done{sizeof(done), req.request_id, req.action, GUA_ACTION_STATUS_SUCCEEDED, 0, req.node_id, "", 0};
    assert(gua_emit_action_result(context, &done));
    auto result = action.get();
    assert(result.ok() && result.request_id() == req.request_id);
    assert(result.json().find("\"hostConfirmed\":true") != std::string::npos);
    gua_event_v3_t event{};
    event.struct_size = sizeof(event);
    event.base.struct_size = sizeof(event.base);
    assert(gua_poll_event_v3(context, &event) && !event.base.request_id);
    assert(!gua_poll_event_v3(context, &event));
    assert(client.by_id("start\"one").resolve().ok());

    Cancellation cancel;
    auto pending = std::async(std::launch::async, [&] { return locator.click({3s, 1s, &cancel}); });
    until = std::chrono::steady_clock::now() + 2s;
    while (!gua_consume_action_request(context, GUA_ACTION_CLICK, "start\"one", &req)) {
        assert(std::chrono::steady_clock::now() < until);
        std::this_thread::sleep_for(1ms);
    }
    cancel.request();
    assert(pending.wait_for(500ms) == std::future_status::ready);
    auto cancelled = pending.get();
    assert(cancelled.status() == GUA_TESTING_CANCELLED && cancelled.request_id() == req.request_id);
    assert(cancelled.json().find("\"sideEffectsUnknown\":true") != std::string::npos);
    done.request_id = req.request_id;
    assert(gua_emit_action_result(context, &done));
    assert(gua_poll_event_v3_for_request(context, req.request_id, &event));
    assert(cancelled.status() == GUA_TESTING_CANCELLED);
    return 0;
}
