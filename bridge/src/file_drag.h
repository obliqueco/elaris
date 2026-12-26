#pragma once

#include <elaris_ladybird.h>

#include <AK/LexicalPath.h>
#include <AK/Utf8View.h>

#include <LibWebCommon/HTML/SelectedFile.h>
#include <LibWebView/Utilities.h>

namespace Elaris {

inline Vector<Web::HTML::SelectedFile> files_for_drag(ElarisLadybirdFileDragType type, AK::StringView paths) {
    Vector<Web::HTML::SelectedFile> files;
    for (auto path : paths.split_view('\0')) {
        if (path.is_empty()) {
            continue;
        }
        if (type != ELARIS_LADYBIRD_FILE_DRAG_DROP) {
            files.empend(Utf16String{}, ByteBuffer{});
            continue;
        }
        auto filename = AK::LexicalPath::basename(path);
        if (!Utf8View(filename).validate()) {
            continue;
        }
        auto file = WebView::create_selected_file(AK::ByteString{path});
        if (!file.is_error()) {
            files.append(file.release_value());
        }
    }
    return files;
}

} // namespace Elaris
