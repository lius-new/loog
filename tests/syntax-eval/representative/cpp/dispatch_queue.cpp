#include <algorithm>
#include <chrono>
#include <compare>
#include <concepts>
#include <functional>
#include <iostream>
#include <memory>
#include <optional>
#include <ranges>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
#include <vector>

namespace dispatch {
using Clock = std::chrono::steady_clock;
using TaskId = unsigned long long;

enum class Priority : int { background = 0, normal = 1, urgent = 2 };

struct Download { std::string resource; unsigned retries = 0; };
struct Index { std::string directory; bool recursive = true; };
struct Notify { std::string topic; std::string message; };
using Work = std::variant<Download, Index, Notify>;

class Task {
public:
    Task(TaskId task_id, Priority priority, Work work)
        : id_{task_id}, priority_{priority}, work_{std::move(work)} {}
    [[nodiscard]] TaskId id() const noexcept { return id_; }
    [[nodiscard]] Priority priority() const noexcept { return priority_; }
    [[nodiscard]] Work const& work() const noexcept { return work_; }
    [[nodiscard]] Clock::time_point created_at() const noexcept { return created_at_; }
    auto operator<=>(Task const& other) const {
        if (auto order = priority_ <=> other.priority_; order != 0) return order;
        return other.id_ <=> id_;
    }
private:
    TaskId id_;
    Priority priority_;
    Work work_;
    Clock::time_point created_at_ = Clock::now();
};

template <typename Handler, typename Item>
concept Handles = requires(Handler& handler, Item const& item) {
    { handler(item) } -> std::same_as<bool>;
};

template <typename... Visitors>
struct Overload : Visitors... { using Visitors::operator()...; };
template <typename... Visitors> Overload(Visitors...) -> Overload<Visitors...>;

class Dispatcher {
public:
    template <typename Job> requires std::constructible_from<Work, Job>
    TaskId enqueue(Priority priority, Job&& job) {
        const TaskId id = ++sequence_;
        tasks_.emplace_back(id, priority, Work{std::forward<Job>(job)});
        return id;
    }

    bool cancel(TaskId id) {
        auto it = std::ranges::find(tasks_, id, &Task::id);
        if (it == tasks_.end()) return false;
        tasks_.erase(it);
        return true;
    }

    std::optional<Task> next() {
        if (tasks_.empty()) return std::nullopt;
        auto it = std::ranges::max_element(tasks_, [](auto const& a, auto const& b) {
            return a < b;
        });
        Task selected = std::move(*it);
        tasks_.erase(it);
        return selected;
    }

    template <typename Predicate>
    auto matching(Predicate&& predicate) const {
        return tasks_ | std::views::filter(std::forward<Predicate>(predicate));
    }

    template <typename Handler>
    requires Handles<Handler, Download> && Handles<Handler, Index> && Handles<Handler, Notify>
    std::size_t run_all(Handler handler) {
        std::size_t completed = 0;
        while (auto task = next()) {
            if (std::visit(handler, task->work())) ++completed;
        }
        return completed;
    }
private:
    std::vector<Task> tasks_;
    TaskId sequence_ = 0;
};

struct ConsoleHandler {
    bool operator()(Download const& download) const {
        std::cout << "fetch " << download.resource << " retries=" << download.retries << '\n';
        return download.resource.starts_with("asset://");
    }
    bool operator()(Index const& index) const {
        std::cout << "index " << index.directory << " recursive=" << std::boolalpha << index.recursive << '\n';
        return !index.directory.empty();
    }
    bool operator()(Notify const& notify) const {
        std::cout << '[' << notify.topic << "] " << notify.message << '\n';
        return true;
    }
};

} // namespace dispatch

int main() {
    using namespace dispatch;
    Dispatcher dispatcher;
    auto cancelled = dispatcher.enqueue(Priority::background, Index{"/tmp/cache", false});
    dispatcher.enqueue(Priority::urgent, Download{"asset://maps/tiles.json", 2});
    dispatcher.enqueue(Priority::normal, Notify{"status", "地图资料已就绪"});
    if (!dispatcher.cancel(cancelled)) throw std::logic_error("task disappeared");
    auto urgent = dispatcher.matching([](Task const& task) {
        return task.priority() == Priority::urgent;
    });
    for (Task const& task : urgent) std::cout << "pending urgent " << task.id() << '\n';
    const auto count = dispatcher.run_all(ConsoleHandler{});
    std::cout << "completed=" << count << '\n';
    return count == 2 ? 0 : 1;
}
