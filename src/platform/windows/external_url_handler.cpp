// SPDX-License-Identifier: GPL-3.0-only
#include "external_url_handler.h"

#include <AK/Utf16View.h>

// AK's Windows declarations must follow the other Ladybird headers.
#include <AK/Windows.h>

#include <shellapi.h>
#include <shlwapi.h>

namespace Elaris {

static String association(wchar_t const* scheme, ASSOCSTR property) {
    wchar_t buffer[1024];
    DWORD count = sizeof(buffer) / sizeof(*buffer);
    if (AssocQueryStringW(ASSOCF_IS_PROTOCOL, property, scheme, nullptr, buffer, &count) != S_OK || count < 2)
        return {};
    return MUST(String::from_utf16_with_replacement_character({reinterpret_cast<char16_t const*>(buffer), count - 1}));
}

class WindowsURLHandler final : public WebView::ExternalURLHandler {
  public:
    WindowsURLHandler(String name, String executable, bool is_elaris)
        : ExternalURLHandler(AK::move(name), is_elaris), m_executable(AK::move(executable)) {}

    void launch(URL::URL const& url, LaunchCallback callback) const override {
        auto scheme = to_wide_string(url.scheme());
        auto uri = to_wide_string(url.serialize().bytes_as_string_view());
        if (scheme.is_error() || uri.is_error() ||
            association(scheme.value().data(), ASSOCSTR_EXECUTABLE) != m_executable) {
            callback(false);
            return;
        }
        SHELLEXECUTEINFOW info{};
        info.cbSize = sizeof(info);
        info.fMask = SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC;
        info.lpVerb = L"open";
        info.lpFile = uri.value().data();
        info.nShow = SW_SHOWNORMAL;
        callback(ShellExecuteExW(&info));
    }

  private:
    String m_executable;
};

void resolve_external_url_handler(URL::URL const& url, WebView::ExternalURLHandlerCallback callback) {
    auto scheme = to_wide_string(url.scheme());
    if (scheme.is_error())
        return callback(nullptr);
    auto executable = association(scheme.value().data(), ASSOCSTR_EXECUTABLE);
    auto name = association(scheme.value().data(), ASSOCSTR_FRIENDLYAPPNAME);
    if (executable.is_empty() || name.is_empty())
        return callback(nullptr);
    bool is_elaris = executable.bytes_as_string_view().ends_with("\\elaris.exe"sv, CaseSensitivity::CaseInsensitive);
    callback(adopt_ref(*new WindowsURLHandler(AK::move(name), AK::move(executable), is_elaris)));
}

} // namespace Elaris
