#include <gua/testing_trace.hpp>
#include "../src/internal.hpp"
#include "../src/trace_hash.hpp"

#include <cassert>
#include <fstream>

using namespace gua::testing;
using namespace gua::test_detail;
namespace fs = std::filesystem;
static const auto root = fs::current_path() / "trace-tests";

static std::string read(const fs::path& path)
{
    std::ifstream input(path, std::ios::binary);
    assert(input);
    return {std::istreambuf_iterator<char>(input), {}};
}

static void check_capture(const std::string& mode)
{
    auto settings = obj({{"captureMode", str(mode)}, {"savePolicy", str("always")},
        {"secrets", arr({str("secret"), str("new-secret"), str("token=x"), str("x123456789private")})}});
    Trace trace(root, dump(settings));
    auto directory = root / trace.id();
    const auto key = obj({{"sourceId", str("game")}, {"sessionEpoch", str("4")},
        {"requestId", str("18446744073709551615")}});
    auto begin = dump(obj({{"op", str("begin")}, {"kind", str("action")},
        {"label", str("new-secret token=x123456789private")}, {"request", key}}));
    const auto step = trace.write(begin).text();
    assert(step.size() == 32 && trace.write(begin).text() == step);
    trace.record(step, "request.enqueue", R"({"sensitive":true,"value":"hidden"})").require_success();
    trace.attach(step, "example.v1", R"({"field-new-secret":"new-secret"})").require_success();
    auto content = obj({{"screen", str("title")}, {"nodes", arr()}});
    auto observation = dump(obj({{"op", str("observe")}, {"stepId", str(step)}, {"channel", str("ui")},
        {"reason", str("before")}, {"availability", str("available")},
        {"host", obj({{"sourceId", str("game")}, {"sessionEpoch", str("4")}})}, {"content", content}}));
    auto first = trace.write(observation).text();
    auto next = trace.write(observation).text();
    assert(first.size() == 32 && next.size() == 32 && next != first);
    trace.flush().require_success();
    assert(!flag(parse(read(directory / "manifest.json").c_str()), "finalized"));
    trace.end(step, "failed").require_success();
    trace.write(R"({"op":"primary","outcome":"failed"})").require_success();
    trace.write(dump(obj({{"op", str("phase")}, {"request", key},
        {"phase", str("late-completion")}, {"result", obj({{"succeeded", boolean(true)}})}}))).require_success();
    trace.complete("passed").require_success();
    assert(trace.end(step, "passed").status() == GUA_TESTING_INVALID);
    auto manifest = parse(read(directory / "manifest.json").c_str());
    assert(flag(manifest, "finalized") && get<int>(manifest, "lastSequence") == 7);
    assert(text(manifest, "primaryOutcome") == "failed" && text(manifest, "captureMode") == mode);
    assert(manifest.at("quality").at("issues").items.empty());
    auto lines = read(directory / "events.jsonl");
    assert(std::count(lines.begin(), lines.end(), '\n') == 7 && lines.ends_with('\n'));
    assert(lines.find("secret") == lines.npos && lines.find("hidden") == lines.npos);
    assert(lines.find("[redacted] [redacted]") != lines.npos && lines.find("123456789private") == lines.npos);
    assert(lines.find("18446744073709551615") != lines.npos);
    std::istringstream input(lines);
    std::string line;
    int ordinal = 0, blobs = 0;
    while (std::getline(input, line)) {
        auto event = parse(line.c_str());
        assert(get<int>(event, "sequence") == ++ordinal && text(event, "stepId") == step);
        assert(text(event, "traceId") == trace.id() && text(event, "eventId") == "e" + std::to_string(ordinal));
        if (auto* blob = find(event.at("data"), "blob")) {
            auto data = read(directory / blob->text);
            assert(blob->text.ends_with(trace_hash(data) + ".json"));
            if (ordinal == 3) assert(data == R"({"field-[redacted]":"[redacted]"})");
            else assert(data == dump(content));
            ++blobs;
        }
    }
    assert(blobs == 3);
}

static void check_network_interval()
{
    Trace trace(root, R"({"profile":"player","savePolicy":"always"})");
    const auto step = trace.begin("mark", "network").text();
    auto data = parse(R"({"document":{"kind":"snapshot","profile":"player","schemaVersion":1,"sourceId":"game",
        "sessionEpoch":7,"sequence":1,"revision":1,"uiFrame":1,"uiRevision":1,"worldFrame":0,"worldRevision":0,
        "entries":[]},"catalogs":[],"networkPlaytest":{"role":"player","deviceId":"abcd0123-1234-5678-9012-1234567890ab",
        "instanceId":"cccccccccccccccccccccccccccccccc"}})");
    auto command = obj({{"op", str("observeInterval")}, {"kind", str("start")}, {"stepId", str(step)},
                        {"reason", str("before")}, {"data", data}});
    auto opened = parse(trace.write(dump(command)).json().c_str());
    assert(text(opened, "availability") == "available");
    command.fields["intervalId"] = opened.at("intervalId");
    command.fields["kind"] = str("poll");
    auto& doc = command.fields["data"].fields["document"].fields;
    doc.erase("entries");
    doc["events"] = arr();
    doc["kind"] = str("changes");
    doc["status"] = str("ok");
    assert(text(parse(trace.write(dump(command)).json().c_str()), "availability") == "available");
    command.fields["data"].fields["networkPlaytest"].fields["instanceId"] = str(std::string(32, 'd'));
    assert(text(parse(trace.write(dump(command)).json().c_str()), "availability") == "stale");
    trace.end(step, "failed").require_success();
    trace.complete("failed").require_success();
    for (const auto& file : fs::recursive_directory_iterator(root / trace.id())) {
        if (!file.is_regular_file()) continue;
        const auto content = read(file.path());
        assert(content.find("networkPlaytest") == content.npos && content.find("abcd0123") == content.npos &&
            content.find(std::string(32, 'c')) == content.npos);
    }
}

int main()
{
    check_network_interval();
    assert(trace_hash("abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert(trace_hash(std::string(1000000, 'a')) == "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    for (std::string mode : {"recent", "streaming"}) {
        check_capture(mode);
        Trace passed(root, dump(obj({{"captureMode", str(mode)}})));
        auto step = passed.begin("mark", "ok").text();
        passed.end(step, "passed").require_success();
        passed.flush().require_success();
        passed.complete("passed").require_success();
        assert(!fs::exists(root / passed.id()));
    }
    std::string interrupted_id;
    {
        Trace interrupted(root, R"({"maxSteps":1})");
        interrupted_id = interrupted.id();
        auto first = interrupted.begin("action", "pending").text();
        auto second = interrupted.begin("mark", "second").text();
        assert(interrupted.record(first, "late", "{}").status() == GUA_TESTING_INVALID);
        interrupted.end(second, "passed").require_success();
    }
    auto interrupted_summary = parse(read(root / interrupted_id / "manifest.json").c_str());
    assert(text(interrupted_summary, "primaryOutcome") == "interrupted");
    assert(get<int>(interrupted_summary.at("quality"), "evictedSteps") == 1);
    assert(dump(interrupted_summary).find("unfinished-steps") != std::string::npos);
    assert(dump(interrupted_summary).find("step-outside-retention") != std::string::npos);

    Trace invalid(root);
    auto invalid_step = invalid.begin("action", "request pending").text();
    auto unconfirmed = parse(R"({"requestId":8,"sessionEpoch":9,"stage":"completion","action":1,"hostConfirmed":false,"nodeId":"start","hostError":0,"frameSequence":1,"revision":1})");
    auto forged = obj({{"op", str("action")}, {"stepId", str(invalid_step)}, {"sourceId", str("host")},
        {"status", num(GUA_TESTING_OK)}, {"result", unconfirmed}});
    assert(invalid.write(dump(forged)).status() == GUA_TESTING_INVALID);
    auto status = invalid.write(R"({"op":"status"})");
    assert(status.ok() && get<int>(parse(status.json().c_str()), "lastSequence") == 1);

    Trace limited(root, R"({"maxEventBytes":256})");
    auto step = limited.begin("action", "large").text();
    assert(limited.record(step, "large", quote(std::string(600, 'a'))).status() == GUA_TESTING_STORAGE);
    auto saved = limited.complete("passed");
    assert(saved.ok() && saved.json().find("event-limit") != std::string::npos);
    assert(fs::exists(root / limited.id() / "manifest.json"));

    auto invalid_directory = root / interrupted_id / "manifest.json";
    Trace broken(invalid_directory, R"({"savePolicy":"always"})");
    auto failed = broken.complete("passed");
    assert(failed.status() == GUA_TESTING_STORAGE);
    assert(failed.json().find("write-failed") != std::string::npos);
    assert(failed.json().find(interrupted_id) == std::string::npos);
    assert(text(parse(failed.json().c_str()), "primaryOutcome") == "passed");
    assert(!flag(parse(failed.json().c_str()), "saved", true));
}
