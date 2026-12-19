// Checks how the passkey prompter turns the engine's ceremony steps into host steps and the host's answers back into
// the engine's callbacks: what each step publishes, that an answer reaches the engine once and only for its own step,
// that a step the user did not answer is told so when another takes its place, and what a dismissal leaves.

#include "../src/passkey/passkey_prompter.h"

#include <elaris_ladybird.h>

#include <AK/JsonValue.h>

#include <LibCore/EventLoop.h>

#include <filesystem>
#include <iostream>
#include <string>
#include <vector>

namespace {

int failures = 0;

void check(bool condition, char const* what) {
    if (condition)
        return;
    std::cerr << "FAILED: " << what << "\n";
    ++failures;
}

// A view with nothing to show: the prompter only installs callbacks on it.
class BareView final : public WebView::ViewImplementation {
  public:
    Web::DevicePixelSize viewport_size() const override {
        return {};
    }
    Gfx::IntPoint to_content_position(Gfx::IntPoint position) const override {
        return position;
    }
    Gfx::IntPoint to_widget_position(Gfx::IntPoint position) const override {
        return position;
    }
};

struct Published {
    uint64_t id;
    std::string json;
};

bool contains(std::string const& text, char const* part) {
    return text.find(part) != std::string::npos;
}

void ignore_event(void*, ElarisLadybirdEvent const*) {}

// Runs what the prompter left for the next turn of the event loop, such as a held dismissal.
void next_turn() {
    Core::EventLoop::current().pump(Core::EventLoop::WaitMode::PollForEvents);
}

// Runs the checks with an engine application up, which a view needs to exist.
void run_checks();

} // namespace

int main(int argc, char** argv) {
    if (argc != 3) {
        std::cerr << "usage: elaris_ladybird_passkey_prompter RESOURCE_DIR PROFILE_DIR\n";
        return 2;
    }
    auto profile_dir = std::filesystem::absolute(argv[2]).string();
    ElarisLadybird* bridge = nullptr;
    if (elaris_ladybird_create(argv[1], profile_dir.c_str(), ignore_event, nullptr, &bridge) != 0) {
        std::cerr << "could not initialize the engine\n";
        return 1;
    }
    run_checks();
    elaris_ladybird_destroy(bridge);
    if (failures)
        return 1;
    std::cout << "passkey prompter checks passed\n";
    return 0;
}

namespace {

void run_checks() {
    BareView view;
    std::vector<Published> published;
    Elaris::PasskeyPrompter prompter(view,
                                     [&](uint64_t id, std::string const& json) { published.push_back({id, json}); });

    // A choice publishes its options, and an answer reaches the engine once.
    Optional<u32> chosen;
    int answers = 0;
    Vector<Utf16String> options;
    options.append(Utf16String::from_utf8("ada"sv));
    options.append(Utf16String::from_utf8("grace"sv));
    view.on_request_passkey_choice(WebView::PasskeyChoiceKind::Account, "example.com"_string, options,
                                   [&](Optional<u32> index) {
                                       chosen = index;
                                       ++answers;
                                   });
    check(published.size() == 1 && published[0].id == 1, "a choice is published as step 1");
    check(contains(published[0].json, "\"step\":\"choice\"") && contains(published[0].json, "\"ada\"") &&
              contains(published[0].json, "\"choice\":\"account\""),
          "a choice names its kind and options");
    check(!prompter.choose(2, 0), "an answer for another step is refused");
    check(!prompter.choose(1, 2), "an option that does not exist is refused");
    check(prompter.choose(1, 1) && chosen == 1u && answers == 1, "an option reaches the engine");
    check(!prompter.choose(1, 0) && answers == 1, "a step is answered only once");

    // A step that replaces an answered one owes nothing; one that replaces an unanswered one leaves it unanswered.
    bool key_cancelled = false;
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::SignIn, "example.com"_string, {},
                                        [&] { key_cancelled = true; });
    check(answers == 1 && published.back().id == 2, "an answered step is replaced without another answer");
    check(contains(published.back().json, "\"qr_code\":null") && contains(published.back().json, "\"phone\":null"),
          "a security key prompt without a phone has no QR code");
    // The engine dismisses the touch prompt before it asks for a PIN, which is not the user cancelling.
    view.on_dismiss_passkey_prompt();
    check(!key_cancelled, "a dismissed security key prompt is not reported as cancelled by the user");
    Optional<String> pin = "unset"_string;
    view.on_request_pin(WebView::PinPromptReason::SecurityKeyRequired, "example.com"_string,
                        [&](Optional<String> given) { pin = given; });
    check(contains(published.back().json, "\"shortest\":4"), "a security key PIN needs four characters");
    check(prompter.submit_pin(3, "1234"_string) && pin == "1234"_string, "a PIN reaches the engine");

    // The user leaves a step, which is taken away and answered with nothing.
    Optional<u32> left = 7u;
    view.on_request_passkey_choice(WebView::PasskeyChoiceKind::Authenticator, "example.com"_string, options,
                                   [&](Optional<u32> index) { left = index; });
    check(prompter.cancel(4) && !left.has_value() && published.back().id == 4 && published.back().json.empty(),
          "cancelling answers with nothing and takes the step away");

    // The prompt for a security key answers only when the user cancels it.
    key_cancelled = false;
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::CreatePasskey, "example.com"_string, {},
                                        [&] { key_cancelled = true; });
    view.on_dismiss_passkey_prompt();
    check(!published.back().json.empty(), "the engine's dismissal is held until the next turn");
    next_turn();
    check(!key_cancelled && published.back().json.empty(), "the engine's dismissal is not the user's cancel");
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::SignIn, "example.com"_string, {},
                                        [&] { key_cancelled = true; });
    check(prompter.cancel(6) && key_cancelled, "the user's cancel reaches the engine");

    // A QR code is a square of modules, and a phone's progress updates it.
    std::vector<u8> modules(21 * 21, 0);
    modules[0] = 1;
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::SignIn, "example.com"_string,
                                        ReadonlyBytes{modules.data(), modules.size()}, [] {});
    check(contains(published.back().json, "\"size\":21") &&
              contains(published.back().json, "\"phone\":\"shows_qr_code\""),
          "a QR code is published with its size");
    auto before = published.size();
    view.on_update_phone_prompt(WebView::PhonePromptState::Connecting);
    check(published.size() == before + 1 && contains(published.back().json, "\"phone\":\"connecting\"") &&
              published.back().id == 7,
          "a phone's progress updates the same step");
    view.on_dismiss_passkey_prompt();
    std::vector<u8> not_a_square(10, 1);
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::SignIn, "example.com"_string,
                                        ReadonlyBytes{not_a_square.data(), not_a_square.size()}, [] {});
    check(contains(published.back().json, "\"qr_code\":null"), "modules that are no square make no QR code");
    before = published.size();
    view.on_update_phone_prompt(WebView::PhonePromptState::Connecting);
    check(published.size() == before, "a prompt without a QR code has no phone to tell about");

    // A message stays through the engine's dismissal, until the user closes it.
    view.on_show_passkey_message(WebView::PasskeyMessage::SecurityKeyPinBlocked, "example.com"_string);
    auto message_id = published.back().id;
    view.on_dismiss_passkey_prompt();
    check(published.back().id == message_id && !published.back().json.empty(), "a message stays after a dismissal");
    check(prompter.cancel(message_id) && published.back().json.empty(), "the user closes a message");

    // A view that goes away with a question open leaves it unanswered.
    left = 7u;
    view.on_request_passkey_choice(WebView::PasskeyChoiceKind::Account, "example.com"_string, {},
                                   [&](Optional<u32> index) { left = index; });
    prompter.abandon();
    check(!left.has_value() && published.back().json.empty(), "abandoning answers with nothing");

    // A step that takes the place of an unanswered one, without a dismissal between, leaves it unanswered.
    left = 7u;
    view.on_request_passkey_choice(WebView::PasskeyChoiceKind::Account, "example.com"_string, options,
                                   [&](Optional<u32> index) { left = index; });
    view.on_show_passkey_message(WebView::PasskeyMessage::PhoneNotSupported, "example.com"_string);
    check(!left.has_value(), "a replaced question is answered with nothing");
    prompter.cancel(published.back().id);

    // An authenticator that answers dismisses its step, then the ceremony succeeds on the same turn.
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::SignIn, "example.com"_string,
                                        ReadonlyBytes{modules.data(), modules.size()}, [] {});
    auto key_id = published.back().id;
    view.on_dismiss_passkey_prompt();
    view.on_passkey_ceremony_succeeded();
    check(published.back().id == key_id && contains(published.back().json, "\"step\":\"succeeded\"") &&
              contains(published.back().json, "\"rp_id\":\"example.com\""),
          "a success after a dismissal ends that step as succeeded");
    before = published.size();
    next_turn();
    check(published.size() == before, "a succeeded step is not taken away as well");

    // A step still up when the ceremony succeeds ends as succeeded too.
    view.on_request_passkey_choice(WebView::PasskeyChoiceKind::Account, "example.com"_string, options,
                                   [](Optional<u32>) {});
    auto choice_id = published.back().id;
    check(prompter.choose(choice_id, 0), "the user chooses an account");
    view.on_passkey_ceremony_succeeded();
    check(published.back().id == choice_id && contains(published.back().json, "\"step\":\"succeeded\""),
          "a success with the step up ends it as succeeded");

    // A success with no step up, such as after the platform's own prompt, shows nothing.
    before = published.size();
    view.on_passkey_ceremony_succeeded();
    check(published.size() == before, "a success without a step publishes nothing");

    // A step that comes while a dismissal is held takes its place, and the held one is not taken away after it.
    view.on_request_security_key_prompt(WebView::SecurityKeyPromptKind::SignIn, "example.com"_string, {}, [] {});
    view.on_dismiss_passkey_prompt();
    view.on_request_pin(WebView::PinPromptReason::SecurityKeyRequired, "example.com"_string, [](Optional<String>) {});
    auto pin_id = published.back().id;
    next_turn();
    check(published.back().id == pin_id && !published.back().json.empty(), "a held dismissal yields to the next step");
    prompter.abandon();
}

} // namespace
