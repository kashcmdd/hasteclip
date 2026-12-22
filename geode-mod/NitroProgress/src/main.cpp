#include <Geode/Geode.hpp>
#include <Geode/modify/PlayLayer.hpp>

using namespace geode::prelude;

namespace {
std::string lastLevel;
int lastPercent = -1;

std::string escapeJson(std::string const& s) {
    std::string out;
    out.reserve(s.size() + 8);
    for (unsigned char c : s) {
        if (c == '"' || c == '\\') {
            out.push_back('\\');
            out.push_back(static_cast<char>(c));
        } else if (c == '\n' || c == '\r' || c == '\t') {
            out.push_back(' ');
        } else if (c >= 0x20) {
            out.push_back(static_cast<char>(c));
        }
    }
    return out;
}

void sendProgress(std::string const& level, int percent) {
    auto body = fmt::format(
        R"({{"token":"hasteclip","level":"{}","percent":{}}})",
        escapeJson(level), percent
    );
    geode::async::spawn(
        web::WebRequest()
            .header("Content-Type", "application/json")
            .bodyString(body)
            .post("http://127.0.0.1:52130/gd"),
        [](web::WebResponse) {}
    );
}
}

class $modify(NitroProgressPlayLayer, PlayLayer) {
    void postUpdate(float dt) {
        PlayLayer::postUpdate(dt);
        auto* level = m_level;
        if (!level) return;
        auto const& name = level->m_levelName;
        if (name.empty()) return;
        if (name != lastLevel) {
            lastLevel = name;
            lastPercent = -1;
        }
        int pct = this->getCurrentPercentInt();
        if (pct < 1) {
            lastPercent = -1;
            return;
        }
        if (pct < lastPercent) {
            lastPercent = pct;
            return;
        }
        if (pct <= lastPercent) return;
        lastPercent = pct;
        sendProgress(name, pct);
    }
};
