#pragma once

#include <LibWeb/DOM/Document.h>
#include <LibWeb/DOM/Element.h>
#include <LibWeb/HTML/AttributeNames.h>

#include "link_click.h"

namespace Elaris {

// Ladybird's click lookup skips SVG anchors, but DOM activation stops at the first one.
inline bool crosses_svg_anchor(Web::DOM::Node const& target, Web::DOM::Element const& link) {
    for (auto const* node = &target; node && node != &link; node = node->flat_tree_parent()) {
        if (is<Web::SVG::SVGAElement>(*node))
            return true;
    }
    return false;
}

// Both DOM activation and mouse dispatch must agree on which links the host handles.
inline bool can_open_link(Web::DOM::Element const& element) {
    if (!(element.is_html_anchor_element() || element.is_html_area_element() || element.is_mathml_anchor_element()) ||
        !element.has_attribute(Web::HTML::AttributeNames::href) ||
        element.has_attribute(Web::HTML::AttributeNames::download) || element.is_editable_or_editing_host())
        return false;
    auto url = element.document().encoding_parse_url(element.get_attribute_value(Web::HTML::AttributeNames::href));
    return url.has_value() && url->scheme().is_one_of("http"sv, "https"sv, "file"sv);
}

} // namespace Elaris
