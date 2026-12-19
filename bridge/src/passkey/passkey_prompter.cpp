#include "passkey_prompter.h"

#include <AK/JsonArray.h>
#include <AK/StringBuilder.h>

#include <LibCore/EventLoop.h>

#include <utility>

namespace Elaris {

using namespace WebView;

static constexpr size_t shortest_security_key_pin = 4;

static StringView name(PasskeyChoiceKind kind) {
    switch (kind) {
    case PasskeyChoiceKind::Account:
        return "account"sv;
    case PasskeyChoiceKind::AccountOrSecurityKey:
        return "account_or_security_key"sv;
    case PasskeyChoiceKind::AccountForFormControl:
        return "account_for_form_control"sv;
    case PasskeyChoiceKind::Authenticator:
        return "authenticator"sv;
    case PasskeyChoiceKind::OtherWaysToSignIn:
        return "other_ways_to_sign_in"sv;
    case PasskeyChoiceKind::OtherWaysToCreate:
        return "other_ways_to_create"sv;
    case PasskeyChoiceKind::PasskeysNotRead:
        return "passkeys_not_read"sv;
    }
    VERIFY_NOT_REACHED();
}

static StringView name(SecurityKeyPromptKind kind) {
    switch (kind) {
    case SecurityKeyPromptKind::SignIn:
        return "sign_in"sv;
    case SecurityKeyPromptKind::CreatePasskey:
        return "create_passkey"sv;
    }
    VERIFY_NOT_REACHED();
}

static StringView name(PhonePromptState state) {
    switch (state) {
    case PhonePromptState::ShowsQRCode:
        return "shows_qr_code"sv;
    case PhonePromptState::BluetoothIsOff:
        return "bluetooth_is_off"sv;
    case PhonePromptState::BluetoothIsNotAllowed:
        return "bluetooth_is_not_allowed"sv;
    case PhonePromptState::NoBluetooth:
        return "no_bluetooth"sv;
    case PhonePromptState::Connecting:
        return "connecting"sv;
    case PhonePromptState::WaitingForUser:
        return "waiting_for_user"sv;
    }
    VERIFY_NOT_REACHED();
}

static StringView name(PinPromptReason reason) {
    switch (reason) {
    case PinPromptReason::SecurityKeyRequired:
        return "security_key_required"sv;
    case PinPromptReason::SecurityKeyWrong:
        return "security_key_wrong"sv;
    case PinPromptReason::NewBrowserPin:
        return "new_browser_pin"sv;
    case PinPromptReason::BrowserPinRequired:
        return "browser_pin_required"sv;
    case PinPromptReason::BrowserPinWrong:
        return "browser_pin_wrong"sv;
    }
    VERIFY_NOT_REACHED();
}

static StringView name(PasskeyMessage message) {
    switch (message) {
    case PasskeyMessage::SecurityKeyHasNoPasskey:
        return "security_key_has_no_passkey"sv;
    case PasskeyMessage::SecurityKeyAlreadyHasPasskey:
        return "security_key_already_has_passkey"sv;
    case PasskeyMessage::SecurityKeyPinBlocked:
        return "security_key_pin_blocked"sv;
    case PasskeyMessage::SecurityKeyNotSupported:
        return "security_key_not_supported"sv;
    case PasskeyMessage::PhoneHasNoPasskey:
        return "phone_has_no_passkey"sv;
    case PasskeyMessage::PhoneAlreadyHasPasskey:
        return "phone_already_has_passkey"sv;
    case PasskeyMessage::PhoneNotSupported:
        return "phone_not_supported"sv;
    }
    VERIFY_NOT_REACHED();
}

// The side of the square that the modules make, or nothing when they make none that a QR code can be. A QR code has
// from 21 to 177 modules on a side, in steps of four.
static Optional<size_t> qr_code_size(ReadonlyBytes modules) {
    for (size_t size = 21; size <= 177; size += 4) {
        if (modules.size() == size * size)
            return size;
    }
    return {};
}

static JsonValue qr_code_json(ReadonlyBytes modules) {
    auto size = qr_code_size(modules);
    if (!size.has_value())
        return {};
    StringBuilder dark_modules;
    for (auto module : modules)
        dark_modules.append(module ? '1' : '0');
    JsonObject qr_code;
    qr_code.set("size"sv, *size);
    qr_code.set("modules"sv, MUST(dark_modules.to_string()));
    return qr_code;
}

static JsonObject step_payload(StringView step, String const& rp_id) {
    JsonObject payload;
    payload.set("step"sv, step);
    payload.set("rp_id"sv, rp_id);
    return payload;
}

PasskeyPrompter::PasskeyPrompter(ViewImplementation& view, Publish publish) : m_view(view), m_publish(move(publish)) {
    view.on_request_passkey_choice = [this](PasskeyChoiceKind kind, String const& rp_id,
                                            Vector<Utf16String> const& options, PasskeyChoiceCallback on_choice) {
        auto payload = step_payload("choice"sv, rp_id);
        payload.set("choice"sv, name(kind));
        JsonArray option_names;
        for (auto const& option : options)
            option_names.must_append(option.to_utf8());
        payload.set("options"sv, move(option_names));
        Step step{Kind::Choice};
        step.option_count = options.size();
        step.on_choice = move(on_choice);
        show(move(step), move(payload));
    };
    view.on_request_security_key_prompt = [this](SecurityKeyPromptKind kind, String const& rp_id, ReadonlyBytes qr_code,
                                                 Function<void()> on_cancel) {
        auto payload = step_payload("security_key"sv, rp_id);
        payload.set("action"sv, name(kind));
        auto qr = qr_code_json(qr_code);
        payload.set("phone"sv, qr.is_null() ? JsonValue{} : JsonValue{name(PhonePromptState::ShowsQRCode)});
        payload.set("qr_code"sv, move(qr));
        Step step{Kind::SecurityKey};
        step.on_cancel = move(on_cancel);
        show(move(step), move(payload));
    };
    view.on_update_phone_prompt = [this](PhonePromptState state) { update_phone_state(state); };
    view.on_request_pin = [this](PinPromptReason reason, String const& rp_id, Function<void(Optional<String>)> on_pin) {
        auto payload = step_payload("pin"sv, rp_id);
        payload.set("reason"sv, name(reason));
        bool is_security_key =
            reason == PinPromptReason::SecurityKeyRequired || reason == PinPromptReason::SecurityKeyWrong;
        payload.set("shortest"sv, is_security_key ? shortest_security_key_pin : shortest_browser_pin);
        Step step{Kind::Pin};
        step.on_pin = move(on_pin);
        show(move(step), move(payload));
    };
    view.on_show_passkey_message = [this](PasskeyMessage message, String const& rp_id) {
        auto payload = step_payload("message"sv, rp_id);
        payload.set("message"sv, name(message));
        show(Step{Kind::Message}, move(payload));
    };
    view.on_dismiss_passkey_prompt = [this] { dismiss(); };
    view.on_passkey_ceremony_succeeded = [this] { succeed(); };
}

PasskeyPrompter::~PasskeyPrompter() {
    m_view.on_request_passkey_choice = nullptr;
    m_view.on_request_security_key_prompt = nullptr;
    m_view.on_update_phone_prompt = nullptr;
    m_view.on_request_pin = nullptr;
    m_view.on_show_passkey_message = nullptr;
    m_view.on_dismiss_passkey_prompt = nullptr;
    m_view.on_passkey_ceremony_succeeded = nullptr;
}

bool PasskeyPrompter::choose(uint64_t id, size_t index) {
    if (!is_open(id, Kind::Choice) || index >= m_step->option_count || !m_step->on_choice)
        return false;
    // The step stays up, answered, until the ceremony goes on to the next one or ends.
    auto on_choice = move(m_step->on_choice);
    on_choice(static_cast<u32>(index));
    return true;
}

bool PasskeyPrompter::submit_pin(uint64_t id, String pin) {
    if (!is_open(id, Kind::Pin) || !m_step->on_pin)
        return false;
    auto on_pin = move(m_step->on_pin);
    on_pin(move(pin));
    return true;
}

bool PasskeyPrompter::cancel(uint64_t id) {
    if (!m_step || m_step->id != id)
        return false;
    auto answer_nothing = clear();
    if (answer_nothing)
        answer_nothing();
    return true;
}

void PasskeyPrompter::abandon() {
    if (auto held = std::exchange(m_held, std::nullopt))
        m_publish(held->id, {});
    if (auto answer_nothing = clear())
        answer_nothing();
}

void PasskeyPrompter::show(Step step, JsonObject payload) {
    // A step that takes the place of one the user did not answer leaves that one without an answer, before the
    // new one is up: the engine can answer by going on to another step, or by dismissing the prompt. Such a step
    // that the answer starts is replaced as well.
    while (auto answer_nothing = clear(Notify::No))
        answer_nothing();
    // The new step takes the place of a held one in the host as well.
    m_held.reset();
    step.id = ++m_next_id;
    m_step = move(step);
    m_payload = move(payload);
    publish();
}

void PasskeyPrompter::publish() const {
    if (!m_step)
        return;
    auto json = m_payload.serialized().to_byte_string();
    m_publish(m_step->id, std::string{json.characters(), json.length()});
}

void PasskeyPrompter::update_phone_state(PhonePromptState state) {
    // Only the prompt that has a QR code has a phone to tell about.
    if (!m_step || m_step->kind != Kind::SecurityKey || m_payload.get("qr_code"sv)->is_null())
        return;
    m_payload.set("phone"sv, name(state));
    publish();
}

void PasskeyPrompter::dismiss() {
    if (!m_step || m_step->kind == Kind::Message)
        return;
    // The prompt for the touch of a security key answers only when the user cancels it, and here the user did not.
    m_step->on_cancel = nullptr;
    auto id = m_step->id;
    auto payload = m_payload;
    auto answer_nothing = clear(Notify::No);
    m_held = Held{id, move(payload)};
    Core::deferred_invoke([this, lifetime = std::weak_ptr<int>{m_lifetime}, id] {
        if (!lifetime.expired())
            release_held(id);
    });
    if (answer_nothing)
        answer_nothing();
}

void PasskeyPrompter::succeed() {
    // A step still up when the ceremony succeeds (an account the user chose) ends the same way as a dismissed one.
    dismiss();
    auto held = std::exchange(m_held, std::nullopt);
    if (!held)
        return;
    JsonObject payload;
    payload.set("step"sv, "succeeded"sv);
    payload.set("rp_id"sv, held->payload.get("rp_id"sv).value_or(JsonValue{}));
    auto json = payload.serialized().to_byte_string();
    m_publish(held->id, std::string{json.characters(), json.length()});
}

void PasskeyPrompter::release_held(uint64_t id) {
    if (!m_held || m_held->id != id)
        return;
    m_held.reset();
    m_publish(id, {});
}

Function<void()> PasskeyPrompter::clear(Notify notify) {
    if (!m_step)
        return {};
    auto step = move(*m_step);
    m_step.reset();
    m_payload = {};
    if (notify == Notify::Yes)
        m_publish(step.id, {});
    if (!step.on_choice && !step.on_cancel && !step.on_pin)
        return {};
    return [step = std::make_unique<Step>(move(step))]() mutable {
        if (step->on_choice)
            step->on_choice({});
        if (step->on_pin)
            step->on_pin({});
        if (step->on_cancel)
            step->on_cancel();
    };
}

bool PasskeyPrompter::is_open(uint64_t id, Kind kind) const {
    return m_step && m_step->id == id && m_step->kind == kind;
}

} // namespace Elaris
