// SPDX-License-Identifier: GPL-3.0-only

//! Interface icons, one module per icon. Lune SVG paths use a 24-unit grid scaled onto Rune's 16-unit canvas.
//! Add each icon in its own file and register it with the module macro below.

use elaris_ui::Icon;

macro_rules! icon_module {
    ($module:ident, $($name:ident),+ $(,)?) => {
        mod $module;
        pub(crate) use $module::{$($name),+};
    };
}

icon_module!(activity, ACTIVITY);
icon_module!(tab_corner, TAB_CORNER_LEFT, TAB_CORNER_RIGHT);
icon_module!(arrow_down, ARROW_DOWN);
icon_module!(arrow_return, ARROW_RETURN);
icon_module!(autoplay, AUTOPLAY);
icon_module!(back, BACK);
icon_module!(bed, BED);
icon_module!(camera, CAMERA);
icon_module!(chevron_down, CHEVRON_DOWN);
icon_module!(chevron_right, CHEVRON_RIGHT);
icon_module!(chevron_up, CHEVRON_UP);
icon_module!(check, CHECK);
icon_module!(close, CLOSE);
icon_module!(contrast, CONTRAST);
icon_module!(dice, DICE);
icon_module!(sun, SUN);
icon_module!(moon, MOON);
icon_module!(copy, COPY);
icon_module!(cut, CUT);
icon_module!(download, DOWNLOAD, DOWNLOAD_MOTION);

icon_module!(duplicate, DUPLICATE);
icon_module!(edit, EDIT);
icon_module!(eye, EYE);
icon_module!(folder, FOLDER, FOLDER_MINUS, FOLDER_MOTION, FOLDER_PLUS);
icon_module!(feedback, FEEDBACK);
icon_module!(filter, FILTER);
icon_module!(folder_style, BOOK, CODE, HEART, folder_icon);
icon_module!(forward, FORWARD);
icon_module!(full_page, FULL_PAGE);
icon_module!(gauge, GAUGE);
icon_module!(gear, SETTINGS);
icon_module!(globe, GLOBE);
icon_module!(extension, EXTENSION, PIN, PIN_FILLED);
icon_module!(grip, GRIP);
icon_module!(grid, GRID);
icon_module!(history, HISTORY);
icon_module!(images, IMAGES);
icon_module!(info, INFO);
icon_module!(inspect, INSPECT);
icon_module!(keyboard, KEYBOARD);
icon_module!(layers, LAYERS);
icon_module!(link, LINK);
icon_module!(loading, LOADING);
icon_module!(location, LOCATION);
icon_module!(lock, LOCK);
#[cfg(elaris_ui = "linux")]
mod maximize;
#[cfg(elaris_ui = "linux")]
pub(crate) use maximize::{RESTORE, WINDOW_MAXIMIZE};
icon_module!(microphone, MICROPHONE);
icon_module!(minimize, MINIMIZE);
icon_module!(more, MORE);
icon_module!(fullscreen, FULLSCREEN);
icon_module!(zoom, ZOOM);
icon_module!(muted, MUTED);
icon_module!(notifications, NOTIFICATIONS);
icon_module!(open, OPEN);
icon_module!(open_tab, OPEN_TAB);
icon_module!(page, PAGE);
icon_module!(palette, PALETTE);
icon_module!(passkey, PASSKEY);
icon_module!(paste, PASTE);
icon_module!(pause, PAUSE);
icon_module!(playback, PLAY, PAUSE_FILLED, PREVIOUS_TRACK, NEXT_TRACK);
icon_module!(person, PERSON);
icon_module!(phone, PHONE);
icon_module!(picture_in_picture, PICTURE_IN_PICTURE);
icon_module!(plus, PLUS);
icon_module!(plus_square, PLUS_SQUARE);
icon_module!(power, POWER);
icon_module!(reload, RELOAD);
icon_module!(reload_fresh, RELOAD_FRESH);
icon_module!(resume, RESUME);
icon_module!(return_back, RETURN);
icon_module!(rotate, ROTATE);
icon_module!(search, SEARCH);
icon_module!(security_key, SECURITY_KEY);
icon_module!(select_all, SELECT_ALL);
icon_module!(sidebar, SIDEBAR);
icon_module!(sliders, SLIDERS);
icon_module!(site_controls, SITE_CONTROLS, SHIELD);
#[cfg(not(elaris_ui = "macos"))]
mod site_popover_arrow;
#[cfg(not(elaris_ui = "macos"))]
pub(crate) use site_popover_arrow::SITE_POPOVER_ARROW;
icon_module!(sort, SORT);
icon_module!(spaces, SPACES);
icon_module!(planet, PLANET);
icon_module!(flask, FLASK);
icon_module!(graduation, GRADUATION);
icon_module!(pizza, PIZZA);
icon_module!(split_view, SPLIT_VIEW);
icon_module!(star, STAR, STAR_FILLED);
icon_module!(swap, SWAP);
icon_module!(system, SYSTEM);
icon_module!(window, WINDOW);
mod tick;
icon_module!(title, TITLE);
icon_module!(translate, TRANSLATE);
icon_module!(trash, TRASH);

pub(crate) use tick::TICK;

const fn icon(name: &'static str, body: &'static str) -> Icon {
    Icon {
        name,
        view: 16.0,
        body,
    }
}
