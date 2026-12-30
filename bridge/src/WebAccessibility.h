// SPDX-License-Identifier: GPL-3.0-only

#pragma once

#include <AK/Forward.h>

#include <LibWeb/Export.h>
#include <LibWeb/Forward.h>

namespace Elaris {
WEB_API bool select_text(Web::Selection::Selection&, Web::DOM::Node&, u32 start, u32 end);
WEB_API void add_accessibility_info(Web::DOM::Element&, AK::JsonObject&);
} // namespace Elaris
