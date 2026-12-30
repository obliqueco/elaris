static Web::UIEvents::KeyModifier to_modifiers(int32_t modifiers) {
    auto result = Web::UIEvents::KeyModifier::Mod_None;
    if (modifiers & ELARIS_LADYBIRD_MOD_ALT)
        result |= Web::UIEvents::KeyModifier::Mod_Alt;
    if (modifiers & ELARIS_LADYBIRD_MOD_CTRL)
        result |= Web::UIEvents::KeyModifier::Mod_Ctrl;
    if (modifiers & ELARIS_LADYBIRD_MOD_SHIFT)
        result |= Web::UIEvents::KeyModifier::Mod_Shift;
    if (modifiers & ELARIS_LADYBIRD_MOD_SUPER)
        result |= Web::UIEvents::KeyModifier::Mod_Super;
    return result;
}

static Web::UIEvents::MouseButton to_buttons(int32_t buttons) {
    auto result = Web::UIEvents::MouseButton::None;
    if (buttons & ELARIS_LADYBIRD_BUTTON_PRIMARY)
        result |= Web::UIEvents::MouseButton::Primary;
    if (buttons & ELARIS_LADYBIRD_BUTTON_SECONDARY)
        result |= Web::UIEvents::MouseButton::Secondary;
    if (buttons & ELARIS_LADYBIRD_BUTTON_MIDDLE)
        result |= Web::UIEvents::MouseButton::Middle;
    if (buttons & ELARIS_LADYBIRD_BUTTON_BACKWARD)
        result |= Web::UIEvents::MouseButton::Backward;
    if (buttons & ELARIS_LADYBIRD_BUTTON_FORWARD)
        result |= Web::UIEvents::MouseButton::Forward;
    return result;
}

extern "C" int32_t elaris_ladybird_set_screen_origin(ElarisLadybirdView* handle, int32_t x, int32_t y) {
    if (!handle || !on_owner_thread(handle->bridge))
        return fail("screen origin requires a view on the initialization thread");
    handle->screen_origin = Web::DevicePixelPoint{x, y};
    return succeed();
}

extern "C" int32_t elaris_ladybird_mouse_event(ElarisLadybirdView* handle, ElarisLadybirdMouseEvent const* event) {
    if (!handle || !event)
        return fail("view and mouse event are required");
    if (!on_owner_thread(handle->bridge))
        return fail("input must be sent on the initialization thread");

    Web::MouseEvent::Type type;
    switch (event->type) {
    case ELARIS_LADYBIRD_MOUSE_DOWN:
        type = Web::MouseEvent::Type::MouseDown;
        break;
    case ELARIS_LADYBIRD_MOUSE_UP:
        type = Web::MouseEvent::Type::MouseUp;
        break;
    case ELARIS_LADYBIRD_MOUSE_MOVE:
        type = Web::MouseEvent::Type::MouseMove;
        break;
    case ELARIS_LADYBIRD_MOUSE_CANCEL:
        type = Web::MouseEvent::Type::MouseCancel;
        break;
    case ELARIS_LADYBIRD_MOUSE_LEAVE:
        type = Web::MouseEvent::Type::MouseLeave;
        break;
    case ELARIS_LADYBIRD_MOUSE_WHEEL:
        type = Web::MouseEvent::Type::MouseWheel;
        break;
    default:
        return fail("unknown mouse event type");
    }

    Web::ScrollGesturePhase phase;
    switch (event->type == ELARIS_LADYBIRD_MOUSE_WHEEL ? event->wheel_phase : ELARIS_LADYBIRD_WHEEL_PHASE_NONE) {
    case ELARIS_LADYBIRD_WHEEL_PHASE_NONE:
        phase = Web::ScrollGesturePhase::None;
        break;
    case ELARIS_LADYBIRD_WHEEL_PHASE_ONGOING:
        phase = Web::ScrollGesturePhase::Ongoing;
        break;
    case ELARIS_LADYBIRD_WHEEL_PHASE_MOMENTUM:
        phase = Web::ScrollGesturePhase::Momentum;
        break;
    case ELARIS_LADYBIRD_WHEEL_PHASE_ENDED:
        phase = Web::ScrollGesturePhase::Ended;
        break;
    default:
        return fail("unknown wheel phase");
    }

    auto modifiers = to_modifiers(event->modifiers);
    if (type == Web::MouseEvent::Type::MouseUp && event->button == ELARIS_LADYBIRD_BUTTON_PRIMARY) {
        switch (event->link_click) {
        case ELARIS_LADYBIRD_LINK_DEFAULT:
            break;
        case ELARIS_LADYBIRD_LINK_PEEK:
            modifiers |= static_cast<Web::UIEvents::KeyModifier>(Elaris::open_link_in_peek);
            break;
        case ELARIS_LADYBIRD_LINK_WINDOW:
            modifiers |= static_cast<Web::UIEvents::KeyModifier>(Elaris::open_link_in_window);
            break;
        default:
            return fail("unknown link click");
        }
    }

    if (handle->picker == FormPicker::Datalist &&
        (type == Web::MouseEvent::Type::MouseDown || type == Web::MouseEvent::Type::MouseWheel))
        cancel_form_picker(*handle, true);
    auto precision = event->wheel_precise ? Web::WheelDeltaPrecision::Precise : Web::WheelDeltaPrecision::Discrete;
    Web::DevicePixelPoint position{event->x, event->y};
    auto mouse = Web::MouseEvent{
        type,
        position,
        position + handle->screen_origin,
        to_buttons(event->button),
        to_buttons(event->buttons),
        modifiers,
        event->wheel_delta_x,
        event->wheel_delta_y,
        Web::wheel_tick_120ths_from_pixel_delta(event->wheel_delta_x, precision),
        Web::wheel_tick_120ths_from_pixel_delta(event->wheel_delta_y, precision),
        precision,
        phase,
        event->click_count,
        nullptr,
    };
    if (event->locked)
        mouse.locked_pointer_movement =
            Gfx::FloatPoint{static_cast<float>(event->locked_movement_x), static_cast<float>(event->locked_movement_y)};
    // Ctrl-click opens a page menu on macOS.
    auto can_open_menu = event->press || event->button == ELARIS_LADYBIRD_BUTTON_SECONDARY ||
                         (event->modifiers & ELARIS_LADYBIRD_MOD_CTRL);
    if (type == Web::MouseEvent::Type::MouseDown && can_open_menu)
        handle->view->enqueue_menu_input(AK::move(mouse), event->press);
    else if (type == Web::MouseEvent::Type::MouseWheel)
        wheel_sent(*handle, handle->view->enqueue_wheel(AK::move(mouse)));
    else
        handle->view->enqueue_input_event(AK::move(mouse));
    return succeed();
}

extern "C" int32_t elaris_ladybird_pinch_event(ElarisLadybirdView* handle, ElarisLadybirdPinchEvent const* event) {
    if (!handle || !event)
        return fail("view and pinch event are required");
    if (!on_owner_thread(handle->bridge))
        return fail("input must be sent on the initialization thread");
    if (!std::isfinite(event->scale_delta))
        return fail("pinch scale must be finite");

    // As Ladybird's Qt view sends a native zoom gesture.
    Web::PinchEvent pinch;
    pinch.position = {event->x, event->y};
    pinch.modifiers = to_modifiers(event->modifiers);
    pinch.scale_delta = event->scale_delta;
    pinch.continues_gesture = event->continues_gesture != 0;
    handle->view->enqueue_input_event(AK::move(pinch));
    return succeed();
}

extern "C" int32_t elaris_ladybird_file_drag_event(ElarisLadybirdView* handle, ElarisLadybirdFileDragType type,
                                                   int32_t x, int32_t y, int32_t modifiers, uint8_t const* paths,
                                                   size_t length) {
    if (!handle || (!paths && length))
        return fail("view and file drag paths are required");
    if (!on_owner_thread(handle->bridge))
        return fail("input must be sent on the initialization thread");
    if (type < ELARIS_LADYBIRD_FILE_DRAG_START || type > ELARIS_LADYBIRD_FILE_DRAG_DROP)
        return fail("unknown file drag type");

    auto position = Web::DevicePixelPoint{x, y};
    auto keys = to_modifiers(modifiers);
    auto send = [&](Web::DragEvent::Type kind, Vector<Web::HTML::SelectedFile> files = {}) {
        handle->view->enqueue_input_event(
            Web::DragEvent{kind, position, position + handle->screen_origin, Web::UIEvents::MouseButton::None,
                           Web::UIEvents::MouseButton::None, keys, AK::move(files), nullptr});
    };
    auto end = [&] {
        if (handle->file_drag_started) {
            handle->file_drag_started = false;
            send(Web::DragEvent::Type::DragEnd);
        }
    };
    auto start = [&] {
        end();
        auto files = Elaris::files_for_drag(type, {reinterpret_cast<char const*>(paths), length});
        if (files.is_empty()) {
            return false;
        }
        handle->file_drag_started = true;
        send(Web::DragEvent::Type::DragStart, AK::move(files));
        return true;
    };

    switch (type) {
    case ELARIS_LADYBIRD_FILE_DRAG_START:
        start();
        break;
    case ELARIS_LADYBIRD_FILE_DRAG_MOVE:
        if (handle->file_drag_started || start()) {
            send(Web::DragEvent::Type::DragMove);
        }
        break;
    case ELARIS_LADYBIRD_FILE_DRAG_END:
        end();
        break;
    case ELARIS_LADYBIRD_FILE_DRAG_DROP:
        if (!start()) {
            break;
        }
        send(Web::DragEvent::Type::DragMove);
        handle->file_drag_started = false;
        send(Web::DragEvent::Type::Drop);
        break;
    }
    return succeed();
}

extern "C" int32_t elaris_ladybird_key_event(ElarisLadybirdView* handle, ElarisLadybirdKeyEvent const* event) {
    if (!handle || !event)
        return fail("view and key event are required");
    if (!on_owner_thread(handle->bridge))
        return fail("input must be sent on the initialization thread");
    if (event->type != ELARIS_LADYBIRD_KEY_PRESS && event->type != ELARIS_LADYBIRD_KEY_RELEASE)
        return fail("unknown key event type");

    auto key = Web::UIEvents::KeyCode::Key_Invalid;
    u32 code_point = 0;
    switch (event->key) {
    case ELARIS_LADYBIRD_KEY_CHARACTER:
        key = Web::UIEvents::code_point_to_key_code(event->code_point);
        code_point = event->code_point;
        break;
    case ELARIS_LADYBIRD_KEY_RETURN:
        key = Web::UIEvents::KeyCode::Key_Return;
        code_point = '\n';
        break;
    case ELARIS_LADYBIRD_KEY_BACKSPACE:
        key = Web::UIEvents::KeyCode::Key_Backspace;
        break;
    case ELARIS_LADYBIRD_KEY_DELETE:
        key = Web::UIEvents::KeyCode::Key_Delete;
        break;
    case ELARIS_LADYBIRD_KEY_TAB:
        key = Web::UIEvents::KeyCode::Key_Tab;
        code_point = '\t';
        break;
    case ELARIS_LADYBIRD_KEY_ESCAPE:
        key = Web::UIEvents::KeyCode::Key_Escape;
        break;
    case ELARIS_LADYBIRD_KEY_LEFT:
        key = Web::UIEvents::KeyCode::Key_Left;
        break;
    case ELARIS_LADYBIRD_KEY_RIGHT:
        key = Web::UIEvents::KeyCode::Key_Right;
        break;
    case ELARIS_LADYBIRD_KEY_UP:
        key = Web::UIEvents::KeyCode::Key_Up;
        break;
    case ELARIS_LADYBIRD_KEY_DOWN:
        key = Web::UIEvents::KeyCode::Key_Down;
        break;
    case ELARIS_LADYBIRD_KEY_HOME:
        key = Web::UIEvents::KeyCode::Key_Home;
        break;
    case ELARIS_LADYBIRD_KEY_END:
        key = Web::UIEvents::KeyCode::Key_End;
        break;
    case ELARIS_LADYBIRD_KEY_PAGE_UP:
        key = Web::UIEvents::KeyCode::Key_PageUp;
        break;
    case ELARIS_LADYBIRD_KEY_INSERT:
        key = Web::UIEvents::KeyCode::Key_Insert;
        break;
    case ELARIS_LADYBIRD_KEY_PRINTSCREEN:
        key = Web::UIEvents::KeyCode::Key_PrintScreen;
        break;
    case ELARIS_LADYBIRD_KEY_CAPSLOCK:
        key = Web::UIEvents::KeyCode::Key_CapsLock;
        break;
    case ELARIS_LADYBIRD_KEY_NUMLOCK:
        key = Web::UIEvents::KeyCode::Key_NumLock;
        break;
    case ELARIS_LADYBIRD_KEY_MENU:
        key = Web::UIEvents::KeyCode::Key_Menu;
        break;
    case ELARIS_LADYBIRD_KEY_SCROLLLOCK:
        key = Web::UIEvents::KeyCode::Key_ScrollLock;
        break;
    case ELARIS_LADYBIRD_KEY_PAUSE:
        key = Web::UIEvents::KeyCode::Key_PauseBreak;
        break;
    case ELARIS_LADYBIRD_KEY_SHIFTLEFT:
        key = Web::UIEvents::KeyCode::Key_LeftShift;
        break;
    case ELARIS_LADYBIRD_KEY_SHIFTRIGHT:
        key = Web::UIEvents::KeyCode::Key_RightShift;
        break;
    case ELARIS_LADYBIRD_KEY_CONTROLLEFT:
        key = Web::UIEvents::KeyCode::Key_LeftControl;
        break;
    case ELARIS_LADYBIRD_KEY_CONTROLRIGHT:
        key = Web::UIEvents::KeyCode::Key_RightControl;
        break;
    case ELARIS_LADYBIRD_KEY_ALTLEFT:
        key = Web::UIEvents::KeyCode::Key_LeftAlt;
        break;
    case ELARIS_LADYBIRD_KEY_ALTRIGHT:
        key = Web::UIEvents::KeyCode::Key_RightAlt;
        break;
    case ELARIS_LADYBIRD_KEY_SUPERLEFT:
        key = Web::UIEvents::KeyCode::Key_LeftSuper;
        break;
    case ELARIS_LADYBIRD_KEY_SUPERRIGHT:
        key = Web::UIEvents::KeyCode::Key_RightSuper;
        break;
    case ELARIS_LADYBIRD_KEY_PAGE_DOWN:
        key = Web::UIEvents::KeyCode::Key_PageDown;
        break;
    default:
        if (event->key >= ELARIS_LADYBIRD_KEY_F13 && event->key <= ELARIS_LADYBIRD_KEY_F19) {
            key = static_cast<Web::UIEvents::KeyCode>(static_cast<int>(Web::UIEvents::KeyCode::Key_F13) + event->key -
                                                      ELARIS_LADYBIRD_KEY_F13);
            break;
        }
        if (event->key < ELARIS_LADYBIRD_KEY_F1 || event->key > ELARIS_LADYBIRD_KEY_F12)
            return fail("unknown key");
        key = static_cast<Web::UIEvents::KeyCode>(static_cast<int>(Web::UIEvents::KeyCode::Key_F1) + event->key -
                                                  ELARIS_LADYBIRD_KEY_F1);
        break;
    }

    auto type = event->type == ELARIS_LADYBIRD_KEY_PRESS ? Web::KeyEvent::Type::KeyDown : Web::KeyEvent::Type::KeyUp;
    auto modifiers = to_modifiers(event->modifiers);
    // Shortcut chords (Ctrl or Command held) do not type their character.
    auto is_shortcut = (event->modifiers & (ELARIS_LADYBIRD_MOD_CTRL | ELARIS_LADYBIRD_MOD_SUPER)) != 0;
    auto should_insert_text = type == Web::KeyEvent::Type::KeyDown && code_point != 0 && !is_shortcut;
    auto input = Web::KeyEvent{type, key, modifiers, code_point, event->repeat != 0, should_insert_text, nullptr};
    if (type == Web::KeyEvent::Type::KeyDown && key == Web::UIEvents::KeyCode::Key_Menu && !event->repeat)
        handle->view->enqueue_menu_input(AK::move(input), 0);
    else
        handle->view->enqueue_input_event(AK::move(input));
    return succeed();
}

extern "C" int32_t elaris_ladybird_set_focus(ElarisLadybirdView* handle, int32_t focused) {
    if (!handle)
        return fail("view is required");
    if (!on_owner_thread(handle->bridge))
        return fail("focus must change on the initialization thread");
    handle->view->set_has_system_focus(focused != 0);
    if (focused) {
        handle->bridge->focused_view = handle;
        if (extension_eligible(handle)) {
            handle->bridge->last_active_extension_view = handle;
            s_application->show_next_extension_prompt();
        }
    } else if (handle->bridge->focused_view == handle)
        handle->bridge->focused_view = nullptr;
    return succeed();
}
