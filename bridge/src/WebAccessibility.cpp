// SPDX-License-Identifier: GPL-3.0-only

#include "WebAccessibility.h"

#include <AK/JsonObject.h>

#include <LibWeb/DOM/Element.h>
#include <LibWeb/Selection/Selection.h>

extern "C" {
bool elaris_select_text(Web::Selection::Selection*, GC::Cell*, u32, u32);
void elaris_accessibility_info(GC::Cell*, void*, void (*)(void*, u8 const*, size_t, u8 const*, size_t));
}

namespace Elaris {
bool select_text(Web::Selection::Selection& selection, Web::DOM::Node& node, u32 start, u32 end) {
    return elaris_select_text(&selection, &node, start, end);
}

void add_accessibility_info(Web::DOM::Element& element, AK::JsonObject& overlay) {
    elaris_accessibility_info(&element, &overlay,
                              [](void* context, u8 const* role, size_t role_size, u8 const* name, size_t name_size) {
                                  auto& result = *static_cast<AK::JsonObject*>(context);
                                  if (role_size)
                                      result.set("role"sv, StringView{role, role_size});
                                  result.set("name"sv, StringView{name, name_size});
                              });
}
} // namespace Elaris
