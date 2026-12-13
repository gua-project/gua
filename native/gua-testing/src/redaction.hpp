#pragma once

#include "internal.hpp"

namespace gua::test_detail {
// Applied before retaining an event, computing a content hash or writing a file.
class Redaction {
    std::vector<std::string> secrets_;
public:
    explicit Redaction(const Json& secrets);
    std::string clean(std::string value) const;
    Json apply(const Json& data, bool sensitive = false) const;
};
} // namespace gua::test_detail
