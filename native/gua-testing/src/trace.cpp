#include "redaction.hpp"
#include "recording.hpp"
#include "trace_hash.hpp"
#include "trace_observe.hpp"
#include "trace_sink.hpp"
#include <ctime>
#include <random>

namespace gua::test_detail {
namespace {
std::string new_id()
{
    std::random_device random;
    std::uniform_int_distribution<unsigned> nibble(0, 15);
    std::string id(32, '0');
    for (auto& c : id) c = "0123456789abcdef"[nibble(random)];
    return id;
}

std::string utc_now()
{
    auto now = std::time(nullptr);
    std::tm utc{};
#ifdef _WIN32
    require(gmtime_s(&utc, &now) == 0);
#else
    require(gmtime_r(&now, &utc) != nullptr);
#endif
    char buf[32]{};
    require(std::strftime(buf, sizeof(buf), "%Y-%m-%dT%H:%M:%SZ", &utc) > 0);
    return buf;
}

bool is_outcome(const std::string& outcome)
{
    return outcome == "passed" || outcome == "failed" || outcome == "unknown" || outcome == "interrupted";
}

std::string decimal_id(const Json& data, const char* name)
{
    auto& value = field(data, name, Json::string).text;
    uint64_t id{};
    auto end = value.data() + value.size();
    auto parsed = std::from_chars(value.data(), end, id);
    require(parsed.ec == std::errc{} && parsed.ptr == end && value == std::to_string(id), "invalid_request");
    return value;
}

std::string request_key(const Json& request)
{
    allow(request, {"sourceId", "sessionEpoch", "requestId"});
    auto source = text(request, "sourceId");
    require(!source.empty() && source.size() <= 128, "invalid_request");
    auto epoch = decimal_id(request, "sessionEpoch"), id = decimal_id(request, "requestId");
    return trace_hash(dump(arr({str(source), str(epoch), str(id)})));
}

Result identified(Result result, const std::string& id)
{
    result.bytes.assign(id.begin(), id.end());
    return result;
}

struct Step {
    std::string id = new_id();
    std::set<std::string> requests;
    std::vector<TraceEntry> entries;
    size_t bytes = 0;
    bool ended = false;
};
} // namespace
} // namespace gua::test_detail

using namespace gua::test_detail;

struct gua_testing_trace {
    const std::string id = new_id(), started = utc_now();
    const Clock::time_point start = Clock::now();
    const Redaction redaction;
    const std::string mode, policy, profile;
    const size_t max_steps, memory_limit, artifact_limit, attachment_limit, event_limit;
    const Milliseconds timeout;
    std::deque<Step> steps;
    std::map<std::string, std::string> requests;
    std::map<std::string, trace_observe::Interval> intervals;
    std::set<std::string> issues;
    size_t bytes = 0;
    uint64_t sequence = 0, evicted = 0, dropped = 0, unfinished = 0;
    std::string outcome;
    bool stopped = false, closed = false;
    std::unique_ptr<TraceSink> sink;

    gua_testing_trace(const char* directory, const Json& options)
        : redaction(find(options, "secrets") ? options.at("secrets") : arr()),
          mode(text(options, "captureMode", "recent")), policy(text(options, "savePolicy", "onFailure")),
          profile(text(options, "profile", "debug")), max_steps(get<size_t>(options, "maxSteps", 100)),
          memory_limit(get<size_t>(options, "maxMemoryBytes", 16 << 20)),
          artifact_limit(get<size_t>(options, "maxArtifactBytes", 256 << 20)),
          attachment_limit(get<size_t>(options, "maxAttachmentBytes", 4 << 20)),
          event_limit(get<size_t>(options, "maxEventBytes", 256 << 10)),
          timeout(get<int>(options, "flushTimeoutMs", 5000))
    {
        allow(options, {"captureMode", "savePolicy", "profile", "maxSteps", "maxMemoryBytes", "maxQueueItems",
            "maxArtifactBytes", "maxAttachmentBytes", "maxEventBytes", "flushTimeoutMs", "secrets"});
        auto queue = get<size_t>(options, "maxQueueItems", 256);
        if (mode != "recent" && mode != "streaming") throw Failure{GUA_TESTING_UNSUPPORTED, "capture_mode"};
        require(directory && *directory && gua_value_detail::unicode(directory) &&
            (policy == "always" || policy == "onFailure") && (profile == "debug" || profile == "player") &&
            max_steps && max_steps <= 10000 && queue && queue <= 65536 && memory_limit >= 1024 &&
            artifact_limit >= 1024 && attachment_limit && event_limit >= 256 && timeout.count() > 0, "trace_options");
        const std::u8string utf8(directory, directory + std::strlen(directory));
        auto path = std::filesystem::absolute(std::filesystem::path(utf8)) / id;
        sink = std::make_unique<TraceSink>(path, dump(manifest(false)), queue, memory_limit);
    }

    void issue(const std::string& reason)
    {
        if (issues.size() < 64) issues.insert(reason);
    }

    Json manifest(bool final) const
    {
        auto reasons = arr();
        for (auto& reason : issues) reasons.items.push_back(str(reason));
        return obj({{"schemaVersion", num(1)}, {"traceId", str(id)}, {"captureMode", str(mode)},
            {"savePolicy", str(policy)}, {"profile", str(profile)},
            {"primaryOutcome", str(outcome.empty() ? "unknown" : outcome)}, {"finalized", boolean(final)},
            {"collectionClock", str("collector-monotonic:" + id)}, {"startedAt", str(started)},
            {"lastSequence", num(sequence)}, {"quality", obj({{"detailStopped", boolean(stopped)},
            {"evictedSteps", num(evicted)}, {"droppedEvents", num(dropped)}, {"issues", reasons}})}});
    }

    [[noreturn]] void stop(const char* reason)
    {
        ++dropped;
        stopped = true;
        issue(reason);
        throw Failure{GUA_TESTING_STORAGE, reason};
    }

    Step& lookup(const std::string& step_id)
    {
        for (auto& step : steps) if (step.id == step_id) return step;
        ++dropped;
        issue("step-outside-retention");
        invalid("step_outside_retention");
    }

    void append(Step& step, std::string type, const Json& data, bool sensitive = false,
        const std::string& blob_path = {}, std::string blob = {})
    {
        auto clean = redaction.apply(data, sensitive);
        if (!blob_path.empty()) clean.fields["blob"] = str(blob_path);
        if (dump(clean).size() > event_limit) stop("event-limit");
        type = redaction.clean(std::move(type));
        require(!type.empty() && type.size() <= 64, "invalid_type");
        auto next = sequence + 1;
        auto elapsed = std::chrono::duration<double, std::milli>(Clock::now() - start).count();
        auto event = obj({{"schemaVersion", num(1)}, {"traceId", str(id)}, {"sequence", num(next)},
            {"eventId", str("e" + std::to_string(next))}, {"stepId", str(step.id)},
            {"type", str(type)}, {"collectedMilliseconds", num(elapsed)}, {"data", std::move(clean)}});
        TraceEntry entry{next, dump(event) + "\n", blob_path, std::move(blob)};
        auto size = entry.bytes();
        if (mode == "recent") {
            if (size > std::min(memory_limit, artifact_limit) - bytes) stop("retained-byte-limit");
            step.entries.push_back(std::move(entry));
            step.bytes += size;
        } else {
            if (size > artifact_limit - bytes) stop("artifact-limit");
            if (auto* problem = sink->push(std::move(entry))) stop(problem);
        }
        bytes += size;
        sequence = next;
    }

    Result checkpoint(bool final)
    {
        if (final) {
            if (unfinished) issue("unfinished-steps");
            closed = true;
        }
        bool discard = final && outcome == "passed" && policy == "onFailure" && issues.empty() && !stopped;
        std::vector<TraceEntry> entries;
        if (!discard && mode == "recent") {
            for (auto& step : steps) entries.insert(entries.end(), step.entries.begin(), step.entries.end());
            std::sort(entries.begin(), entries.end(), [](auto& a, auto& b) { return a.sequence < b.sequence; });
        }
        const char* problem = sink->checkpoint(std::move(entries), dump(manifest(final)), mode == "recent", discard, timeout);
        if (problem) {
            stopped = true;
            issue(problem);
        }
        auto summary = manifest(final);
        summary.fields["saved"] = boolean(!discard && !problem);
        if (problem) summary.fields["error"] = str(problem);
        return Result(problem ? GUA_TESTING_STORAGE : GUA_TESTING_OK, dump(summary));
    }

    Result begin(const Json& command)
    {
        allow(command, {"op", "kind", "label", "parentStepId", "request"});
        auto kind = text(command, "kind");
        require(kind == "action" || kind == "assertion" || kind == "mark" || kind == "lifecycle", "invalid_kind");
        auto data = obj({{"kind", str(kind)}, {"label", field(command, "label", Json::string)}});
        if (auto* parent = find(command, "parentStepId")) data.fields["parentStepId"] = str(lookup(of(*parent, Json::string).text).id);
        std::string key;
        if (auto* request = find(command, "request")) {
            key = request_key(*request);
            if (auto existing = requests.find(key); existing != requests.end())
                return identified(ok(obj({{"stepId", str(existing->second)}})), existing->second);
            data.fields["request"] = *request;
        }
        if (steps.size() >= max_steps) {
            for (auto& request : steps.front().requests) requests.erase(request);
            if (mode == "recent") bytes -= steps.front().bytes;
            steps.pop_front();
            ++evicted;
        }
        auto& step = steps.emplace_back();
        append(step, "step.begin", data);
        if (!key.empty()) {
            step.requests.insert(key);
            requests.emplace(key, step.id);
        }
        ++unfinished;
        return identified(ok(obj({{"stepId", str(step.id)}})), step.id);
    }

    Result blob(Step& step, const Json& command, bool observation, const Json* metadata = nullptr)
    {
        auto data = obj();
        std::string observation_id;
        if (observation) {
            allow(command, {"op", "stepId", "channel", "reason", "availability", "host", "continuity", "content", "sensitive"});
            auto& host = field(command, "host", Json::object);
            require(!text(host, "sourceId").empty(), "invalid_host");
            decimal_id(host, "sessionEpoch");
            for (auto field_name : {"frame", "revision"})
                if (find(host, field_name)) decimal_id(host, field_name);
            auto availability = field(command, "availability", Json::string).text;
            require(!availability.empty() && !text(command, "channel").empty() && !text(command, "reason").empty(),
                "invalid_observation");
            if (availability == "partial" || availability == "gap" || availability == "failed" ||
                availability == "stale" || availability == "outsideRetention") issue("observation-" + availability);
            observation_id = new_id();
            data = obj({{"observationId", str(observation_id)}, {"channel", field(command, "channel", Json::string)},
                {"reason", field(command, "reason", Json::string)}, {"availability", str(availability)},
                {"host", host}, {"continuity", str(text(command, "continuity", "unverified"))}});
            if (metadata) data.fields["metadata"] = *metadata;
        } else {
            allow(command, {"op", "stepId", "schema", "content", "sensitive"});
            data.fields["schema"] = field(command, "schema", Json::string);
            require(find(command, "content") != nullptr, "missing_attachment");
        }
        std::string path, content;
        if (auto* payload = find(command, "content")) {
            auto masked = redaction.apply(*payload, flag(command, "sensitive"));
            if (!observation && text(command, "schema") == "gua.timed-segment-result.v1")
                validate_timed_result(masked);
            content = dump(masked);
            if (content.size() > attachment_limit) stop(observation ? "snapshot-limit" : "attachment-limit");
            path = (observation ? "snapshots/" : "attachments/") + trace_hash(content) + ".json";
        }
        append(step, observation ? "observation" : "attachment", data, false, path, std::move(content));
        return observation ? identified(ok(obj({{"observationId", str(observation_id)}})), observation_id) : ok(obj());
    }

    // A rejected payload is a trace quality failure even when the test
    // itself passed. Never store arbitrary error text or an untrusted path.
    Result capture_failure(const Json& command)
    {
        allow(command, {"op", "stepId", "channel", "reason"});
        auto channel = text(command, "channel");
        auto reason = text(command, "reason");
        require(channel == "attachment" || channel == "screenshot" || channel == "tree" ||
            channel == "diagnostics" || channel == "gua.spatial.batch.r1", "invalid_capture_channel");
        require(reason == "attachment-failed" || reason == "attachment-unavailable" ||
            reason == "attachment-invalid" || reason == "profile-mismatch" ||
            reason == "screenshot-unavailable" || reason == "spatial-storage-omitted" ||
            reason == "diagnostics-failed" || reason == "tree-failed", "invalid_capture_reason");
        issue(reason);
        auto& step = lookup(text(command, "stepId"));
        try {
            // This small terminal event is allowed after detail stops,
            // but append still enforces every byte, event and queue limit.
            append(step, "capture.failure", obj({{"channel", str(channel)}, {"reason", str(reason)}}));
        } catch (const Failure&) {
            issue("capture-failure:" + step.id + ":" + channel + ":" + reason);
            throw;
        }
        return ok(obj());
    }

    Result observations(const Json& command);

    Result write(const Json& command)
    {
        auto op = text(command, "op");
        if (sink->failed()) {
            stopped = true;
            issue("write-failed");
        }
        if (op == "status") return ok(manifest(closed));
        require(!closed, "trace_closed");
        if (op == "primary" || op == "complete") {
            allow(command, {"op", "outcome"});
            auto result = text(command, "outcome");
            require(is_outcome(result), "invalid_outcome");
            if (outcome.empty()) outcome = result;
            else require(op == "complete", "primary_already_set");
            return op == "complete" ? checkpoint(true) : ok(obj());
        }
        if (op == "flush") return checkpoint(false);
        if (op == "captureFailure") return capture_failure(command);
        if (op == "observeInterval") return observations(command);
        if (stopped) stop("detail-stopped");
        if (op == "begin") return begin(command);
        if (op == "phase") {
            allow(command, {"op", "request", "phase", "result", "sensitive"});
            auto key = request_key(command.at("request"));
            if (!requests.contains(key)) {
                issue("request-outside-correlation-window");
                invalid("request_not_retained");
            }
            append(lookup(requests.at(key)), "request.phase", obj({{"request", command.at("request")},
                {"phase", field(command, "phase", Json::string)}, {"result", command.at("result")}}), flag(command, "sensitive"));
            return ok(obj());
        }
        auto& step = lookup(text(command, "stepId"));
        if (op == "end") {
            allow(command, {"op", "stepId", "outcome"});
            auto result = text(command, "outcome");
            require(is_outcome(result) && !step.ended, "invalid_end");
            append(step, "step.end", obj({{"outcome", str(result)}}));
            if (result == "interrupted" || result == "unknown") issue("uncertain-step-outcome");
            step.ended = true;
            --unfinished;
        } else if (op == "correlate") {
            allow(command, {"op", "stepId", "request"});
            auto key = request_key(command.at("request"));
            if (auto p = requests.find(key); p != requests.end()) {
                require(p->second == step.id, "correlation_conflict");
                return ok(obj());
            }
            if (step.requests.size() >= 64) stop("correlation-limit");
            append(step, "request.correlated", command.at("request"));
            step.requests.insert(key);
            requests.emplace(key, step.id);
        } else if (op == "action") {
            allow(command, {"op", "stepId", "sourceId", "result", "status"});
            auto& action = field(command, "result", Json::object);
            const bool confirmed = flag(action, "hostConfirmed");
            auto request = numeric<uint64_t>(action.at("requestId"));
            auto epoch = numeric<uint64_t>(action.at("sessionEpoch"));
            const auto status = numeric<int>(command.at("status"));
            const bool success = status == GUA_TESTING_OK;
            require(confirmed == (success || status == GUA_TESTING_FAILED), "invalid_action_status");
            if (confirmed) {
                require(request && epoch && text(action, "stage") == "completion" &&
                    field(action, "succeeded", Json::boolean).text == (success ? "true" : "false") &&
                    (!success || !numeric<int>(action.at("hostError"))) && !flag(action, "sideEffectsUnknown"),
                    "uncorrelated_action");
            }
            auto data = obj({{"stage", field(action, "stage", Json::string)}, {"hostConfirmed", boolean(confirmed)},
                {"status", field(command, "status", Json::number)}, {"action", field(action, "action", Json::number)},
                {"hostError", field(action, "hostError", Json::number)}, {"nodeId", field(action, "nodeId", Json::string)}});
            if (request) {
                auto key = obj({{"sourceId", field(command, "sourceId", Json::string)},
                    {"sessionEpoch", str(std::to_string(epoch))}, {"requestId", str(std::to_string(request))}});
                write(obj({{"op", str("correlate")}, {"stepId", str(step.id)}, {"request", key}}));
                data.fields["request"] = key;
            }
            for (auto name : {"frameSequence", "revision"})
                data.fields[name] = str(std::to_string(numeric<uint64_t>(action.at(name))));
            for (auto name : {"error", "succeeded", "sideEffectsUnknown"})
                if (auto* value = find(action, name)) data.fields[name] = *value;
            append(step, confirmed ? "request.completion" : "caller.result", data);
        } else if (op == "record") {
            allow(command, {"op", "stepId", "type", "data", "sensitive"});
            auto type = text(command, "type");
            require(!type.empty() && type.size() <= 64 && type.find_first_not_of(
                "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-") == type.npos &&
                type != "step.begin" && type != "step.end" && type != "request.correlated" &&
                type != "attachment" && type != "observation", "invalid_type");
            append(step, type, command.at("data"), flag(command, "sensitive"));
        } else if (op == "attach" || op == "observe") return blob(step, command, op == "observe");
        else invalid("unknown_trace_command");
        return ok(obj());
    }
};

Result gua_testing_trace::observations(const Json& command)
{
    auto kind = text(command, "kind");
    bool first = kind == "start", poll = kind == "poll";
    auto interval_id = first ? new_id() : text(command, "intervalId");
    if (kind == "release") {
        allow(command, {"op", "kind", "intervalId"});
        require(intervals.erase(interval_id) == 1, "invalid_interval");
        return ok(obj());
    }
    allow(command, {"op", "kind", "intervalId", "stepId", "reason", "data"});
    require(first || poll || kind == "snapshot", "invalid_interval_operation");
    require(first ? !find(command, "intervalId") && intervals.size() < 64 : intervals.contains(interval_id),
        "invalid_interval");
    trace_observe::Interval initial;
    auto& interval = first ? initial : intervals.at(interval_id);
    const auto& reason = field(command, "reason", Json::string);
    require(!reason.text.empty(), "invalid_observation");
    trace_observe::Projection projection;
    auto& availability = projection.availability;
    auto& publication = projection.publication;
    if (poll && !interval.broken.empty()) availability = interval.broken;
    else if (auto* data = find(command, "data"); data && data->type != Json::null) {
        try {
            projection.prepare(*data, redaction, profile, interval, first, poll);
        } catch (const Failure&) { projection = {}; }
          catch (const gua_value_detail::failure&) { projection = {}; }
    }

    const bool available = availability == "available";
    if (!available) {
        issue("observe-" + availability);
        if (poll) interval.broken = availability;
    }
    size_t changes = 0;
    try {
        if (stopped) stop("detail-stopped");
        auto& step = lookup(text(command, "stepId"));
        if (poll && available) {
            const auto& catalogs = command.at("data").at("catalogs").items;
            for (const auto& change : projection.rows.items) {
                append(step, "observation.change", obj({{"channel", str("observe")}, {"reason", reason},
                    {"intervalId", str(interval_id)}, {"continuity", str("continuous")},
                    {"change", change.at("kind")}, {"host", trace_observe::host(change)},
                    {"received", change}, {"catalogs", catalogs[changes]}}));
                ++changes;
            }
            interval.sequence = projection.sequence;
        } else {
            auto host = publication.type == Json::null
                ? obj({{"sourceId", str(interval.source)}, {"sessionEpoch", str(std::to_string(interval.epoch))}})
                : trace_observe::host(publication);
            auto metadata = obj({{"intervalId", str(interval_id)}, {"publication", publication}});
            auto observation = obj({{"channel", str("observe")}, {"reason", reason}, {"host", host},
                {"availability", str(availability)},
                {"continuity", str(first && available ? "subscription-start" : "unverified")}});
            if (available) {
                observation.fields["content"] = obj({{"entries", std::move(projection.rows)},
                    {"catalogs", command.at("data").at("catalogs")}});
            }
            blob(step, observation, true, &metadata);
            if (available && first) {
                initial.source = text(publication, "sourceId");
                initial.epoch = numeric<uint64_t>(command.at("data").at("document").at("sessionEpoch"));
                initial.sequence = projection.sequence;
                intervals.emplace(interval_id, std::move(initial));
            }
        }
    } catch (...) {
        issue("observe-storage-gap");
        if (interval.broken.empty()) interval.broken = "gap";
        throw;
    }
    return ok(obj({{"availability", str(availability)}, {"intervalId", str(interval_id)}, {"changes", num(changes)}}));
}

extern "C" gua_testing_result_t* gua_testing_trace_create_v1(
    const char* directory, const char* options_json, gua_testing_trace_t** trace)
{
    if (trace) *trace = nullptr;
    std::unique_ptr<gua_testing_trace> created;
    auto* result = protect([&] {
        require(trace != nullptr);
        created = std::make_unique<gua_testing_trace>(directory, options_json ? parse(options_json) : obj());
        return identified(ok(obj({{"traceId", str(created->id)}})), created->id);
    });
    if (result && result->status == GUA_TESTING_OK) *trace = created.release();
    return result;
}

extern "C" gua_testing_result_t* gua_testing_trace_write_v1(gua_testing_trace_t* trace, const char* event_json)
{
    return protect([&] {
        require(trace != nullptr);
        try { return trace->write(parse(event_json)); }
        catch (...) {
            if (!trace->closed && !trace->stopped) trace->issue("capture-failed");
            throw;
        }
    });
}

extern "C" void gua_testing_trace_destroy(gua_testing_trace_t* trace)
{
    if (!trace) return;
    if (!trace->closed) {
        try {
            if (trace->outcome.empty()) trace->outcome = "interrupted";
            trace->checkpoint(true);
        } catch (...) { /* Explicit complete is the fallible boundary. */ }
    }
    delete trace;
}
