#pragma once

#include <AK/Function.h>
#include <AK/JsonObject.h>
#include <AK/Optional.h>
#include <AK/String.h>
#include <AK/Types.h>

#include <LibWebView/PasskeyPrompts.h>
#include <LibWebView/ViewImplementation.h>

#include <cstdint>
#include <functional>
#include <memory>
#include <optional>
#include <string>

namespace Elaris {

// TODO(passkeys): this only draws Ladybird's own passkeys. iCloud Keychain passkeys need Apple's browser entitlement
// and a separate AuthenticationServices backend; see docs/passkeys.md.
// Carries the steps of a WebAuthn ceremony between Ladybird's engine and the host.
//
// The engine asks a view what to show and ask the user, one step at a time: which passkey or authenticator to use,
// the touch of a security key (with a QR code for a phone), a PIN, or a message. Each step becomes one JSON document
// that the host draws, and the host answers by the id it was given. A step that takes the place of one the user did
// not answer leaves that one without an answer, as the engine expects.
//
// The JSON of a step, by its "step" field:
//   choice:       {"step","rp_id","choice","options":[string]}
//   security_key: {"step","rp_id","action","qr_code":{"size","modules"}|null,"phone"}
//   pin:          {"step","rp_id","reason","shortest"}
//   message:      {"step","rp_id","message"}
//   succeeded:    {"step","rp_id"}, under the id of the step it ends
// Names are the snake_case form of the engine's enumerators. "modules" has a '1' for each dark module of the QR
// code's square and a '0' for each light one, row by row.
//
// An authenticator that answers dismisses its step a moment before the ceremony succeeds, on the same turn of the
// event loop. So the engine's dismissal is held until the next turn: a success that comes first ends the step as
// succeeded, so the host can show that, and otherwise the step goes away as before. A success with no step up (the
// platform's own prompt answered) shows nothing.
class PasskeyPrompter {
  public:
    // Shows or replaces the step with this id. An empty document takes the step away.
    using Publish = std::function<void(uint64_t id, std::string const& json)>;

    // Installs the engine's callbacks on `view`, which must outlive the prompter.
    PasskeyPrompter(WebView::ViewImplementation& view, Publish);
    // Takes the engine's callbacks off the view. It does not answer what a step still owes: abandon() does.
    ~PasskeyPrompter();
    PasskeyPrompter(PasskeyPrompter const&) = delete;
    PasskeyPrompter& operator=(PasskeyPrompter const&) = delete;

    // The user chose an option of the current choice step.
    bool choose(uint64_t id, size_t index);
    // The user gave the PIN of the current PIN step. The engine checks it, as it does a PIN of a security key.
    bool submit_pin(uint64_t id, String pin);
    // The user left the current step without an answer: cancelled, or closed a message.
    bool cancel(uint64_t id);
    // The view went away or crashed with a step open.
    void abandon();

  private:
    enum class Kind : u8 {
        Choice,
        SecurityKey,
        Pin,
        Message,
    };

    struct Step {
        explicit Step(Kind kind) : kind(kind) {}

        uint64_t id{};
        Kind kind;
        size_t option_count{};
        WebView::PasskeyChoiceCallback on_choice;
        Function<void()> on_cancel;
        Function<void(Optional<String>)> on_pin;
    };

    // Takes the place of the current step, which then gets no answer.
    void show(Step, AK::JsonObject payload);
    void publish() const;
    void update_phone_state(WebView::PhonePromptState);
    // The ceremony gave the site its credential.
    void succeed();
    // Publishes the held dismissal, if it is still the one for `id`.
    void release_held(uint64_t id);
    // The ceremony went on or ended without the user. A message stays for the user to read.
    void dismiss();
    enum class Notify : u8 {
        No,
        Yes,
    };
    // Removes the current step and returns what it still owed, as answers of nothing.
    Function<void()> clear(Notify = Notify::Yes);
    // Whether the current step is this one and takes the kind of answer.
    bool is_open(uint64_t id, Kind) const;

    WebView::ViewImplementation& m_view;
    Publish m_publish;
    std::optional<Step> m_step;
    // What the current step shows, kept so a phone's progress can update it.
    AK::JsonObject m_payload;
    // A step the engine dismissed, kept until the next turn of the event loop, and what it showed.
    struct Held {
        uint64_t id;
        AK::JsonObject payload;
    };
    std::optional<Held> m_held;
    // Lets a held dismissal's deferred release see whether the prompter is still alive.
    std::shared_ptr<int> m_lifetime{std::make_shared<int>(0)};
    uint64_t m_next_id{};
};

} // namespace Elaris
