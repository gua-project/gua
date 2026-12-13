#pragma once

#include "internal.hpp"
#include <condition_variable>
#include <deque>
#include <filesystem>
#include <fstream>
#include <future>
#include <mutex>

namespace gua::test_detail {
struct TraceEntry {
    uint64_t sequence;
    std::string line, blob_path, blob;
    size_t bytes() const { return line.size() + blob.size(); }
};

// A single writer owns all file operations. No host calls or callbacks run on
// this thread. A timed-out checkpoint still owns its batch until the writer
// finishes. Destruction joins the writer, including any outstanding file I/O.
class TraceSink {
    struct Batch {
        std::vector<TraceEntry> entries;
        std::string manifest;
        bool replace = false, discard = false;
        size_t bytes = 0;
        std::shared_ptr<std::promise<void>> completion;
    };
    const std::filesystem::path directory_;
    const std::string initial_;
    const size_t max_items_, max_bytes_;
    std::mutex mutex_;
    std::condition_variable changed_;
    std::deque<Batch> queue_;
    size_t bytes_ = 0, count_ = 0;
    bool closing_ = false, pending_ = false;
    std::atomic<bool> failed_{false};
    bool created_ = false;
    std::set<std::string> written_;
    std::thread writer_;

    static void save(const std::filesystem::path& path, const std::string& content, bool append = false)
    {
        std::ofstream stream;
        stream.exceptions(std::ios::failbit | std::ios::badbit);
        stream.open(path, std::ios::binary | (append ? std::ios::app : std::ios::trunc));
        stream.write(content.data(), static_cast<std::streamsize>(content.size()));
        stream.close();
    }

    void replace_file(const std::string& name, const std::string& content)
    {
        auto temporary = directory_ / (name + ".tmp");
        save(temporary, content);
        std::filesystem::rename(temporary, directory_ / name);
    }

    void write(const Batch& batch)
    {
        namespace fs = std::filesystem;
        if (batch.discard) {
            if (created_) {
                // Only remove files the session itself created.
                for (auto& path : written_) fs::remove((directory_ / path).make_preferred());
                for (auto name : {"snapshots", "attachments", "events.jsonl", "manifest.json"})
                    fs::remove(directory_ / name);
                fs::remove(directory_);
            }
            return;
        }
        if (!created_) {
            fs::create_directories(directory_.parent_path());
            if (!fs::create_directory(directory_)) throw Failure{GUA_TESTING_STORAGE, "directory_exists"};
            created_ = true;
            replace_file("manifest.json", initial_);
            fs::create_directory(directory_ / "snapshots");
            fs::create_directory(directory_ / "attachments");
            save(directory_ / "events.jsonl", "");
        }
        std::string lines;
        std::set<std::string> keep;
        for (auto& entry : batch.entries) {
            if (!entry.blob_path.empty()) {
                // Trace references always use '/'. Extended-length Windows
                // paths require native separators even in the relative suffix.
                if (written_.insert(entry.blob_path).second)
                    save((directory_ / entry.blob_path).make_preferred(), entry.blob);
                if (batch.replace) keep.insert(entry.blob_path);
            }
            lines += entry.line;
        }
        if (batch.replace) {
            replace_file("events.jsonl", lines);
            for (auto& path : written_)
                if (!keep.contains(path)) fs::remove((directory_ / path).make_preferred());
            written_ = std::move(keep);
        } else if (!lines.empty()) save(directory_ / "events.jsonl", lines, true);
        if (!batch.manifest.empty()) replace_file("manifest.json", batch.manifest);
    }

    void loop()
    {
        for (;;) {
            std::unique_lock guard(mutex_);
            changed_.wait(guard, [&] { return closing_ || !queue_.empty(); });
            if (queue_.empty()) return;
            auto batch = std::move(queue_.front());
            queue_.pop_front();
            guard.unlock();
            if (!failed_) {
                try { write(batch); }
                catch (...) { failed_ = true; }
            }
            guard.lock();
            bytes_ -= batch.bytes;
            --count_;
            if (batch.completion) {
                pending_ = false;
                batch.completion->set_value();
            }
            changed_.notify_all();
        }
    }

public:
    TraceSink(std::filesystem::path directory, std::string initial, size_t max_items, size_t max_bytes)
        : directory_(std::move(directory)), initial_(std::move(initial)), max_items_(max_items), max_bytes_(max_bytes),
          writer_([this] { loop(); }) {}
    ~TraceSink()
    {
        {
            std::lock_guard guard(mutex_);
            closing_ = true;
            changed_.notify_all();
        }
        writer_.join();
    }

    bool failed() const { return failed_.load(); }

    const char* push(TraceEntry entry)
    {
        std::lock_guard guard(mutex_);
        if (failed_) return "write-failed";
        if (count_ >= max_items_) return "queue-limit";
        auto size = entry.bytes();
        if (size > max_bytes_ - bytes_) return "queue-byte-limit";
        Batch batch;
        batch.bytes = size;
        batch.entries.push_back(std::move(entry));
        queue_.push_back(std::move(batch));
        ++count_;
        bytes_ += size;
        changed_.notify_one();
        return nullptr;
    }

    const char* checkpoint(std::vector<TraceEntry> entries, std::string manifest,
        bool replace, bool discard, Milliseconds timeout)
    {
        auto until = Clock::now() + timeout;
        auto completion = std::make_shared<std::promise<void>>();
        auto future = completion->get_future();
        {
            std::unique_lock guard(mutex_);
            if (pending_) return "flush-pending";
            if (!changed_.wait_until(guard, until, [&] { return count_ < max_items_; })) return "flush-timeout";
            if (failed_) return "write-failed";
            queue_.push_back({std::move(entries), std::move(manifest), replace, discard, 0, std::move(completion)});
            ++count_;
            pending_ = true;
            changed_.notify_one();
        }
        if (future.wait_until(until) != std::future_status::ready) return "flush-timeout";
        return failed_ ? "write-failed" : nullptr;
    }
};
} // namespace gua::test_detail
