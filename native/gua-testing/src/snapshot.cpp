#include "internal.hpp"

namespace gua::test_detail {
namespace {
using Path = std::vector<std::string>;
using Index = std::map<std::string, const Json*, Ordinal>;

struct Rule {
    Path pattern;
    bool ignore;
    std::optional<std::string> item;
};

std::string escape(std::string_view key)
{
    std::string result;
    for (auto c : key) {
        if (c == '~') result += "~0";
        else if (c == '/') result += "~1";
        else result += c;
    }
    return result;
}

bool prefix_matches(const Path& pattern, const Path& path)
{
    return pattern.size() >= path.size() && std::equal(path.begin(), path.end(), pattern.begin(),
        [](auto& segment, auto& token) { return token == "*" || token == segment; });
}

void check_rule(bool ok)
{
    if (!ok) throw Failure{GUA_TESTING_INVALID_RULE, "invalid_rule"};
}

std::vector<Rule> read_rules(const Json& options)
{
    std::vector<Rule> rules;
    auto* list = find(options, "rules");
    if (!list) return rules;
    check_rule(list->type == Json::array);
    for (auto& value : list->items) {
        check_rule(value.type == Json::object);
        allow(value, {"path", "itemId", "action"});
        const auto* path = find(value, "path");
        const auto* action = find(value, "action");
        check_rule(path && path->type == Json::string && path->text.starts_with('/') &&
            action && action->type == Json::string && (action->text == "mask" || action->text == "ignore"));
        auto& rule = rules.emplace_back(Rule{{}, action->text == "ignore", {}});
        if (auto* item = find(value, "itemId"); item && item->type != Json::null) {
            check_rule(item->type == Json::string);
            rule.item = item->text;
        }
        auto& p = rule.pattern;
        for (size_t i = 0; i < path->text.size(); ++i) {
            auto c = path->text[i];
            if (c == '/') p.emplace_back();
            else {
                if (c == '~') check_rule(i + 1 < path->text.size() &&
                    (path->text[i + 1] == '0' || path->text[i + 1] == '1'));
                p.back() += c;
            }
        }
        // Do not allow a rule to remove the version or the identity needed to
        // safely reapply item-specific rules to a previously approved baseline.
        check_rule(p.size() != 1 || !prefix_matches(p, {"snapshotVersion"}));
        check_rule(p.size() != 4 ||
            !((p[0] == "ui" || p[0] == "world" || p[0] == "*") &&
              (p[1] == "nodes" || p[1] == "objects" || p[1] == "*") && (p[3] == "id" || p[3] == "*")));
    }
    return rules;
}

// Add the number of shifted decimal places without converting a potentially
// arbitrary-precision exponent (or mantissa) to a machine number.
std::string exponent(std::string_view token, int64_t shift)
{
    bool negative = token.starts_with('-');
    if (negative || token.starts_with('+')) token.remove_prefix(1);
    auto first = token.find_first_not_of('0');
    if (first == token.npos) return std::to_string(shift);
    std::string a(token.substr(first));
    std::string b = std::to_string(std::abs(shift));
    bool subtract = negative != (shift < 0);
    if (a.size() < b.size() || (a.size() == b.size() && a < b)) {
        a.swap(b);
        negative = shift < 0;
    }
    int carry = 0;
    for (size_t i = 0; i < a.size(); ++i) {
        char& c = a[a.size() - i - 1];
        int digit = i < b.size() ? b[b.size() - i - 1] - '0' : 0;
        int n = c - '0' + (subtract ? -digit : digit) + carry;
        c = static_cast<char>('0' + (n + 10) % 10);
        carry = n < 0 ? -1 : n / 10;
    }
    if (carry) a.insert(a.begin(), '1');
    first = a.find_first_not_of('0');
    return first == a.npos ? "0" : (negative ? "-" : "") + a.substr(first);
}

std::string canonical_decimal(std::string_view raw)
{
    const bool negative = raw.starts_with('-');
    if (negative) raw.remove_prefix(1);
    auto e = raw.find_first_of("eE");
    std::string digits(raw.substr(0, e));
    auto dot = digits.find('.');
    int64_t shift = 0;
    if (dot != digits.npos) {
        shift = -static_cast<int64_t>(digits.size() - dot - 1);
        digits.erase(dot, 1);
    }
    auto start = digits.find_first_not_of('0');
    if (start == digits.npos) return "0";
    auto end = digits.find_last_not_of('0');
    shift += static_cast<int64_t>(digits.size() - end - 1);
    auto exp = exponent(e == raw.npos ? "0"sv : raw.substr(e + 1), shift);
    return (negative ? "-" : "") + digits.substr(start, end - start + 1) + (exp == "0" ? "" : "e" + exp);
}

bool collection(const Path& path)
{
    return path.size() == 2 && ((path[0] == "ui" && path[1] == "nodes") ||
        (path[0] == "world" && path[1] == "objects"));
}

struct Normalizer {
    bool metadata, geometry;
    std::vector<Rule> rules;
    Path path;

    bool keep(Json& node, std::string key, const std::string* id = nullptr)
    {
        if (!metadata && path.size() == 1 && (path[0] == "ui" || path[0] == "world") &&
            (key == "frameSequence" || key == "sessionEpoch" || key == "revision")) return false;
        if (collection(path)) {
            auto* item = find(node, "id");
            id = item && item->type == Json::string ? &item->text : nullptr;
        }
        path.push_back(std::move(key));
        bool mask = false;
        for (auto& rule : rules) {
            if (rule.pattern.size() != path.size() || !prefix_matches(rule.pattern, path) ||
                (rule.item && (!id || *id != *rule.item))) continue;
            if (rule.ignore) {
                path.pop_back();
                return false;
            }
            mask = true;
        }
        if (mask) node = str("[MASKED]");
        else transform(node, id);
        path.pop_back();
        return true;
    }

    void transform(Json& node, const std::string* id = nullptr)
    {
        if (node.type == Json::object) {
            for (auto p = node.fields.begin(); p != node.fields.end();) {
                if (keep(p->second, escape(p->first), id)) ++p;
                else p = node.fields.erase(p);
            }
        } else if (node.type == Json::array) {
            for (auto& rule : rules) {
                if (rule.pattern.size() > path.size() && prefix_matches(rule.pattern, path))
                    check_rule(rule.pattern[path.size()] == "*");
            }
            const bool items = collection(path);
            size_t dest = 0;
            for (size_t i = 0; i < node.items.size(); ++i) {
                auto& child = node.items[i];
                if (items && !geometry) {
                    child.fields.erase("position");
                    child.fields.erase("bounds");
                }
                if (keep(child, std::to_string(i), id)) {
                    if (dest != i) node.items[dest] = std::move(child);
                    ++dest;
                }
            }
            node.items.resize(dest);
        } else if (node.type == Json::number) node.text = canonical_decimal(node.text);
    }
};

Json tree(const char* input, const char* collection_key, const char* scene)
{
    auto value = parse(input);
    field(value, scene, Json::string);
    std::set<std::string> ids;
    for (auto& item : field(value, collection_key, Json::array).items) {
        auto& id = field(item, "id", Json::string).text;
        require(!id.empty() && ids.insert(id).second, "invalid_item_id");
    }
    return value;
}

bool index(const Json& array, Index& entries)
{
    for (auto& item : array.items) {
        auto* id = find(item, "id");
        if (!id || id->type != Json::string || !entries.emplace(id->text, &item).second) return false;
    }
    return true;
}

Json common_ids(const Json& array, const Index& other)
{
    auto ids = arr();
    for (auto& item : array.items)
        if (other.contains(item.at("id").text)) ids.items.push_back(item.at("id"));
    return ids;
}

struct Diff {
    Json changes = arr();

    void add(const char* kind, const std::string& path, const Json* expected, const Json* actual)
    {
        auto as_json = [](const Json* value) {
            return !value || value->type == Json::null ? Json{} : str(dump(*value));
        };
        changes.items.push_back(obj({{"kind", str(kind)}, {"path", str(path)},
            {"expectedJson", as_json(expected)}, {"actualJson", as_json(actual)}}));
    }

    void compare_entries(const Index& before, const Index& after, const std::string& prefix)
    {
        std::set<std::string, Ordinal> keys;
        for (auto& entry : before) keys.insert(entry.first);
        for (auto& entry : after) keys.insert(entry.first);
        for (auto& key : keys) {
            auto child = prefix + escape(key);
            if (!before.contains(key)) add("added", child, nullptr, after.at(key));
            else if (!after.contains(key)) add("removed", child, before.at(key), nullptr);
            else compare(*before.at(key), *after.at(key), child);
        }
    }

    void compare(const Json& before, const Json& after, const std::string& path)
    {
        Index a, b;
        if (before.type == Json::object && after.type == Json::object) {
            for (auto& [key, value] : before.fields) a.emplace(key, &value);
            for (auto& [key, value] : after.fields) b.emplace(key, &value);
            compare_entries(a, b, path + "/");
        } else if (before.type == Json::array && after.type == Json::array &&
                   (path == "/ui/nodes" || path == "/world/objects") && index(before, a) && index(after, b)) {
            compare_entries(a, b, path + "/@");
            auto left = common_ids(before, b);
            auto right = common_ids(after, a);
            if (dump(left) != dump(right)) add("order", path, &left, &right);
        } else if (dump(before) != dump(after)) {
            bool reorder = false;
            if (before.type == Json::array && after.type == Json::array && before.items.size() == after.items.size()) {
                std::multiset<std::string> left, right;
                for (auto& item : before.items) left.insert(dump(item));
                for (auto& item : after.items) right.insert(dump(item));
                reorder = left == right;
            }
            add(reorder ? "order" : "changed", path, &before, &after);
        }
    }
};
} // namespace
} // namespace gua::test_detail

using namespace gua::test_detail;

extern "C" gua_testing_result_t* gua_testing_snapshot_v1(
    const char* ui_json, const char* world_json, const char* baseline_json, const char* options_json)
{
    return protect([&] {
        const auto options = options_json ? parse(options_json) : obj();
        allow(options, {"rules", "includeGeometry", "includeRuntimeMetadata"});
        Normalizer normalizer{flag(options, "includeRuntimeMetadata"), flag(options, "includeGeometry"),
            read_rules(options), {}};
        auto actual = obj({{"snapshotVersion", num(1)}});
        actual.fields["ui"] = tree(ui_json, "nodes", "screen");
        if (world_json) actual.fields["world"] = tree(world_json, "objects", "scene");
        normalizer.transform(actual);
        Json expected;
        Diff diff;
        if (baseline_json) {
            expected = parse(baseline_json);
            if (get<int>(expected, "snapshotVersion") != 1)
                throw Failure{GUA_TESTING_UNSUPPORTED, "snapshot_version"};
            normalizer.transform(expected);
            diff.compare(expected, actual, "");
        }
        const bool matched = baseline_json && diff.changes.items.empty();
        const char* reason = !baseline_json ? "baseline_missing" : matched ? "matched" : "semantic_difference";
        auto payload = obj({{"matched", boolean(matched)}, {"reason", str(reason)}});
        payload.fields["actual"] = std::move(actual);
        payload.fields["expected"] = std::move(expected);
        payload.fields["differences"] = std::move(diff.changes);
        auto result = ok(payload);
        result.matched = matched;
        auto normalized = dump(payload.at("actual"));
        result.bytes.assign(normalized.begin(), normalized.end());
        result.bytes.push_back('\n');
        return result;
    });
}
