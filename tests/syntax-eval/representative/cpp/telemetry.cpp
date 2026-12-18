#include <algorithm>
#include <array>
#include <charconv>
#include <chrono>
#include <cmath>
#include <iomanip>
#include <iostream>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <system_error>
#include <utility>
#include <vector>

namespace telemetry {
enum class Unit { celsius, volt, percent };
struct Reading {
    std::string sensor;
    double value;
    Unit unit;
};

constexpr std::string_view unit_name(Unit unit) {
    switch (unit) {
    case Unit::celsius: return "°C";
    case Unit::volt: return "V";
    case Unit::percent: return "%";
    }
    return "?";
}

std::optional<Unit> parse_unit(std::string_view text) {
    if (text == "C") return Unit::celsius;
    if (text == "V") return Unit::volt;
    if (text == "%") return Unit::percent;
    return std::nullopt;
}

std::optional<Reading> parse(std::string_view line) {
    const auto first = line.find(',');
    if (first == std::string_view::npos) return std::nullopt;
    const auto last = line.find(',', first + 1);
    if (last == std::string_view::npos) return std::nullopt;
    const auto value_text = line.substr(first + 1, last - first - 1);
    double value = 0;
    auto [end, error] = std::from_chars(value_text.data(), value_text.data() + value_text.size(), value);
    const auto unit = parse_unit(line.substr(last + 1));
    if (error != std::errc{} || end != value_text.data() + value_text.size() || !unit) return std::nullopt;
    return Reading{std::string{line.substr(0, first)}, value, *unit};
}

template <typename T, std::size_t Capacity>
class Ring {
public:
    void push(T item) {
        slots_[next_] = std::move(item);
        next_ = (next_ + 1) % Capacity;
        count_ = std::min(count_ + 1, Capacity);
    }
    template <typename Visitor>
    void for_each(Visitor visit) const {
        const std::size_t beginning = count_ == Capacity ? next_ : 0;
        for (std::size_t offset = 0; offset < count_; ++offset) visit(slots_[(beginning + offset) % Capacity]);
    }
private:
    std::array<T, Capacity> slots_{};
    std::size_t next_ = 0, count_ = 0;
};

static constexpr std::string_view header = R"(sensor,"value",unit)";

void output(std::span<Reading const> readings) {
    std::cout << header << '\n';
    for (const auto& [sensor, value, unit] : readings) {
        std::cout << std::quoted(sensor) << ',' << std::fixed
                  << std::setprecision(1) << value << ',' << unit_name(unit) << '\n';
    }
}
} // namespace telemetry

int main() {
    telemetry::Ring<telemetry::Reading, 16> recent;
    std::vector<telemetry::Reading> snapshot;
    for (const std::string_view row : {"lab,23.6,C", "rack,12.1,V", "store,48.3,%"}) {
        if (auto reading = telemetry::parse(row)) recent.push(std::move(*reading));
    }
    recent.for_each([&snapshot](auto const& reading) { snapshot.push_back(reading); });
    telemetry::output(snapshot);
}
