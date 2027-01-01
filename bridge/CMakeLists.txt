# Included through CMAKE_PROJECT_ladybird_INCLUDE. Defer target creation until
# Ladybird has declared its libraries, while keeping Ladybird the top-level
# project for its Rust rules and helper-process paths.
set(ELARIS_BRIDGE_DIR "${CMAKE_CURRENT_LIST_DIR}")

include("${ELARIS_BRIDGE_DIR}/Peek.cmake")

# Keep the build directory in debug info stable across checkouts for ccache.
if(NOT MSVC AND CMAKE_BUILD_TYPE STREQUAL "RelWithDebInfo" AND CMAKE_CXX_COMPILER_ID MATCHES "Clang|GNU")
    get_filename_component(elaris_root "${ELARIS_BRIDGE_DIR}" DIRECTORY)
    add_compile_options("$<$<COMPILE_LANGUAGE:C,CXX>:-fdebug-prefix-map=${elaris_root}=.>")
endif()

set(pdfjs_source "${ELARIS_VCPKG_PREFIX}/share/pdfjs")
if(EXISTS "${pdfjs_source}/web/viewer.html")
    set(PDFJS_DIR "${CMAKE_BINARY_DIR}/elaris-pdfjs")
    file(MAKE_DIRECTORY "${PDFJS_DIR}/web")
    foreach(dir IN ITEMS build web/images web/locale web/wasm)
        file(CREATE_LINK "${pdfjs_source}/${dir}" "${PDFJS_DIR}/${dir}" SYMBOLIC)
    endforeach()
    configure_file("${pdfjs_source}/web/viewer.html" "${PDFJS_DIR}/web/viewer.html" COPYONLY)
    foreach(file IN ITEMS viewer.css viewer.mjs)
        set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS
            "${pdfjs_source}/web/${file}" "${ELARIS_BRIDGE_DIR}/pdf/${file}")
        file(READ "${pdfjs_source}/web/${file}" upstream)
        file(READ "${ELARIS_BRIDGE_DIR}/pdf/${file}" elaris)
        file(CONFIGURE OUTPUT "${PDFJS_DIR}/web/${file}" CONTENT "@upstream@\n@elaris@" @ONLY)
    endforeach()
endif()

set(ELARIS_RUST_DIR "${CMAKE_BINARY_DIR}/elaris-rust-dependencies")
# Older build directories link all Libraries into the checkout. Never stage a crate through that link.
if(IS_SYMLINK "${ELARIS_RUST_DIR}/compiled/Libraries")
    file(REMOVE "${ELARIS_RUST_DIR}/compiled/Libraries")
endif()
if(IS_SYMLINK "${ELARIS_RUST_DIR}/compiled/Libraries/LibWeb")
    file(REMOVE "${ELARIS_RUST_DIR}/compiled/Libraries/LibWeb")
endif()
set(compositor_root "${CMAKE_SOURCE_DIR}/Services/Compositor")
# Watch directory timestamps. GLOB CONFIGURE_DEPENDS always schedules CMake during Ninja dry runs.
set(webview_root "${CMAKE_SOURCE_DIR}/Libraries/LibWebView/Rust")
set(bindings_root "${CMAKE_SOURCE_DIR}/Libraries/LibWeb/Bindings/Rust")
file(GLOB_RECURSE rust_entries LIST_DIRECTORIES true
    "${compositor_root}/Rust/*" "${webview_root}/*" "${bindings_root}/*")
list(APPEND rust_entries "${compositor_root}" "${compositor_root}/Rust" "${webview_root}" "${bindings_root}")
foreach(entry IN LISTS rust_entries)
    if(IS_DIRECTORY "${entry}")
        set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${entry}")
    endif()
endforeach()
file(GLOB_RECURSE compositor_sources RELATIVE "${CMAKE_SOURCE_DIR}"
    "${compositor_root}/Rust/*.rs" "${compositor_root}/Rust/*.toml" "${compositor_root}/*.ipc")
file(GLOB_RECURSE webview_sources RELATIVE "${CMAKE_SOURCE_DIR}" "${webview_root}/*" "${bindings_root}/*")
list(APPEND webview_sources Libraries/RustPanic.rs Libraries/RustDemangle.rs
    Meta/static-fly-string-sources.txt Libraries/LibWeb/Namespace.h Libraries/LibWeb/idl_files.cmake)
elaris_stage_ladybird("${ELARIS_RUST_DIR}"
    "Cargo.lock;Cargo.toml;Meta/CMake/rust_crate.cmake;Meta/CMake/licenses.cmake;${compositor_sources};${webview_sources}"
    rust-dependencies ctrl-wheel-compositor peek-compositor extension-copies-rust passkey-dismissal private-session-blocks-rust wheel-scroll-rust peek-input session-downloads-rust active-download-path session-download-save-rust accessibility-rust)
file(GLOB rust_peers RELATIVE "${CMAKE_SOURCE_DIR}"
    "${CMAKE_SOURCE_DIR}/Libraries/*" "${CMAKE_SOURCE_DIR}/Libraries/LibWeb/*"
    "${CMAKE_SOURCE_DIR}/Services/*" "${CMAKE_SOURCE_DIR}/Meta/*")
list(REMOVE_ITEM rust_peers Libraries/LibWeb Libraries/LibWeb/Bindings Libraries/LibWebView Services/Compositor Meta/CMake)
foreach(peer IN ITEMS AK Tests Utilities ${rust_peers})
    if(IS_DIRECTORY "${CMAKE_SOURCE_DIR}/${peer}")
        file(CREATE_LINK "${CMAKE_SOURCE_DIR}/${peer}" "${ELARIS_RUST_DIR}/compiled/${peer}" SYMBOLIC)
    endif()
endforeach()
set(ELARIS_LADYBIRD_LOCKFILE "${ELARIS_RUST_DIR}/compiled/Cargo.lock")
set(ELARIS_RUST_MODULES "${ELARIS_RUST_DIR}/compiled/Meta/CMake")
foreach(helper IN ITEMS run_quiet.cmake sync_rust_ffi_header.cmake start_sccache_server.cmake
        RustCrateInit.cpp.in rust_crate_symbols.map)
    configure_file("${CMAKE_SOURCE_DIR}/Meta/CMake/${helper}" "${ELARIS_RUST_MODULES}/${helper}" COPYONLY)
endforeach()
list(PREPEND CMAKE_MODULE_PATH "${ELARIS_RUST_MODULES}")

function(elaris_add_ladybird_bridge)
    get_target_property(fetch_sources LibFetch SOURCES)
    list(FILTER fetch_sources EXCLUDE REGEX "(^|/)ErrorPageTemplate\\.cpp$")
    set_property(TARGET LibFetch PROPERTY SOURCES "${fetch_sources}")
    target_sources(LibFetch PRIVATE "${ELARIS_BRIDGE_DIR}/src/ErrorPageTemplate.cpp")
    elaris_patch_ladybird(peek
        Libraries/LibWeb/DOM/Element.cpp
        Libraries/LibWeb/DOM/Node.cpp
        Libraries/LibWeb/Page/EventHandler.cpp
        Libraries/LibWebView/WebContentPage.cpp
        Libraries/LibWebView/ViewImplementation.h
        Libraries/LibWebView/Passkeys.cpp
        Libraries/LibWebView/WorkerAgentManager.cpp
        Libraries/LibWebView/WorkerAgentManager.h
        Libraries/LibWebView/WebWorkerClient.cpp
        THEN passkey-ceremony-succeeded session-broadcast view-session-header download-session extension-resources shields-count-header)
    # Only the default session owns the profile's extension registry.
    elaris_patch_ladybird(extension-sessions
        Libraries/LibWebView/Extension.cpp
        Libraries/LibWebView/ExtensionContentScripts.cpp
        Libraries/LibWebView/ExtensionTabs.cpp
        Libraries/LibWebView/ExtensionWebRequests.cpp
        Libraries/LibWebView/WebUI/ExtensionsUI.cpp
        # Runs a copy of an extension in each persistent session that it was turned on for.
        Libraries/LibWebView/Extension.h
        Libraries/LibWebView/ExtensionActions.cpp
        Libraries/LibWebView/ExtensionBackgroundPage.cpp
        Libraries/LibWebView/ExtensionCookies.cpp
        Libraries/LibWebView/ExtensionCookies.h
        Libraries/LibWebView/ExtensionDownloads.cpp
        Libraries/LibWebView/ExtensionDownloads.h
        Libraries/LibWebView/ExtensionMenus.cpp
        Libraries/LibWebView/ExtensionPlaces.cpp
        Libraries/LibWebView/ExtensionPopup.cpp
        Libraries/LibWebView/ExtensionPorts.cpp
        Libraries/LibWebView/ExtensionRegistry.cpp
        Libraries/LibWebView/ExtensionRegistry.h
        Libraries/LibWebView/ExtensionSidebar.cpp
        Libraries/LibWebView/ExtensionTabs.h
        Libraries/LibWebView/ExtensionWebNavigation.cpp
        Libraries/LibWebView/ExtensionWebRequests.h
        THEN extension-copies)
    # A frame of an extension stays transparent over a page of another color scheme, as its prompts and icons expect.
    elaris_patch_ladybird(extension-frame-canvas Libraries/LibWeb/Painting/PaintingRustBridge.cpp)
    elaris_patch_ladybird(file-picker-document Libraries/LibWeb/HTML/HTMLInputElement.cpp)
    elaris_patch_ladybird(viewport-screenshot Libraries/LibWeb/Page/Page.cpp)
    elaris_patch_ladybird(shields-player Libraries/LibWeb/DOM/Document.cpp)
    elaris_patch_ladybird(shields-repaint Services/WebContent/PageHost.cpp)
    configure_file("${ELARIS_BRIDGE_DIR}/src/shields/YouTubeFilter.h"
        "${CMAKE_BINARY_DIR}/elaris-shields-player/compiled/Libraries/LibWeb/DOM/YouTubeFilter.h" COPYONLY)
    elaris_patch_ladybird(external-url-host
        Libraries/LibWebView/ViewImplementation.cpp
        Libraries/LibWebView/HeadlessWebView.cpp
        Libraries/LibWebView/HeadlessWebView.h
        THEN view-session save-session session-policies-view shields-count ctrl-wheel-view extension-copies-view)
    elaris_patch_ladybird(ctrl-wheel Libraries/LibWebCommon/Page/InputEvent.h)
    # The audio and camera servers get the platform devices, not the synthetic ones a manual headless view would pick.
    elaris_patch_ladybird(audio-output Libraries/LibWebView/HelperProcess.cpp THEN camera-source decoder-restart)
    # Tells the host whether a wheel event scrolled sideways, so a sideways swipe over a scroller does not go back.
    elaris_patch_ladybird(wheel-scroll-result
        Libraries/LibWebCommon/Page/EventResult.h
        Libraries/LibWeb/HTML/EventLoop/EventLoop.cpp)
    elaris_patch_ladybird(disable-reporting
        Libraries/LibWebView/ReportSubmission.cpp
        Libraries/LibWebView/Settings.h)
    target_include_directories(LibWebView PRIVATE "${ELARIS_BRIDGE_DIR}/src")
    target_include_directories(LibWeb PRIVATE "${ELARIS_BRIDGE_DIR}/src")
    target_sources(LibWeb PRIVATE "${ELARIS_BRIDGE_DIR}/src/WebAccessibility.cpp")
    target_include_directories(webcontentservice PRIVATE "${ELARIS_BRIDGE_DIR}/src")
    elaris_patch_ladybird(private-request-servers
        Libraries/LibWebView/Application.cpp
        Libraries/LibWebView/RequestServerManager.cpp
        Libraries/LibWebView/RequestServerManager.h
        Libraries/LibWebView/Application.h
        Libraries/LibWebView/CanonicalNavigable.cpp
        Libraries/LibWebView/CanonicalTraversable.cpp
        Libraries/LibWebView/BrowsingSession.cpp
        Libraries/LibWebView/BrowsingSession.h
        Libraries/LibWebView/FileSystemStore.cpp
        Libraries/LibWebView/FileSystemStore.h
        Libraries/LibWebView/ServiceWorkerCacheStorage.cpp
        Libraries/LibWebView/ServiceWorkerCacheStorage.h
        Libraries/LibWebView/ServiceWorkerRegistry.cpp
        Libraries/LibWebView/ServiceWorkerRegistry.h
        Libraries/LibWebView/IndexedDBRegistry.cpp
        Libraries/LibWebView/IndexedDBRegistry.h
        Libraries/LibWebView/IndexedDBStore.cpp
        Libraries/LibWebView/IndexedDBStore.h
        Libraries/LibWebView/ServiceWorkerCacheStore.cpp
        Libraries/LibWebView/ServiceWorkerCacheStore.h
        Libraries/LibWebView/ServiceWorkerStore.h
        Libraries/LibWebView/ServiceWorkerStoredFiles.cpp
        Libraries/LibWebView/ServiceWorkerStoredFiles.h
        Libraries/LibWebView/DownloadStore.cpp
        Libraries/LibWebView/DownloadStore.h
        Libraries/LibWebView/FileDownloader.cpp
        Libraries/LibWebView/FileDownloader.h
        Libraries/LibWebView/UIRequestSession.h
        THEN renderer-session persistent-session session-permissions session-downloader session-policies session-download-path extension-registry application-restart extension-copies-session)
    elaris_patch_ladybird(session-filter-loader
        Libraries/LibFetch/Loader/ContentBlocker.h
        Libraries/LibFetch/Fetch/Engine/NetworkLoader.h
        Libraries/LibFetch/Fetch/Fetching/Fetching.cpp
        Libraries/LibWebView/FetchController.h
        Libraries/LibWebView/FetchController.cpp
        Libraries/LibWebView/ExtensionIdentity.cpp
        Libraries/LibWebView/ServiceWorkerNavigationPreload.cpp
        Libraries/LibWebView/ServiceWorkerScriptFetch.cpp
        THEN session-policies-network extension-copies-fetch)
    get_source_file_property(fetch_dependencies
        "${LADYBIRD_SOURCE_DIR}/Libraries/LibFetch/Fetch/Fetching/Fetching.cpp"
        TARGET_DIRECTORY LibFetch OBJECT_DEPENDS)
    set_property(SOURCE "${CMAKE_BINARY_DIR}/elaris-session-filter-loader/compiled/Libraries/LibFetch/Fetch/Fetching/Fetching.cpp"
        TARGET_DIRECTORY LibFetch PROPERTY OBJECT_DEPENDS "${fetch_dependencies}")
    elaris_patch_ladybird(accessibility-text-selection
        Services/WebContent/ConnectionFromClient.cpp
        Services/WebContent/ConnectionFromClient.h
        Services/WebContent/WebContentServer.ipc
        Services/WebContent/PageClient.cpp
        Services/WebContent/PageClient.h
        THEN devtools-overlay devtools-invalidation reader-projection highlight-directives)
    elaris_patch_ladybird(private-session-blocks
        Libraries/LibWebView/PermissionManager.cpp
        Libraries/LibWebView/PermissionManager.h)
    if(TARGET harfbuzz AND ELARIS_VCPKG_PREFIX)
        # The installed vcpkg config incorrectly publishes `//include/harfbuzz`.
        set_property(TARGET harfbuzz PROPERTY INTERFACE_INCLUDE_DIRECTORIES
            "${ELARIS_VCPKG_PREFIX}/include/harfbuzz")
    endif()

    if(UNIX AND ELARIS_VCPKG_PREFIX)
        foreach(helper IN LISTS ladybird_helper_processes)
            if(TARGET ${helper})
                target_link_options(${helper} PRIVATE
                    "-Wl,-rpath,${CMAKE_BINARY_DIR}/lib"
                    "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
            endif()
        endforeach()
    endif()

    get_target_property(patched_headers LibWebView ELARIS_PATCHED_INCLUDE_DIRS)
    get_target_property(patched_common_headers LibWebCommon ELARIS_PATCHED_INCLUDE_DIRS)
    list(APPEND patched_headers ${patched_common_headers})

    function(elaris_add_bridge target)
        add_library(${target} SHARED
            "${ELARIS_BRIDGE_DIR}/src/bridge.cpp"
            "${ELARIS_BRIDGE_DIR}/src/passkey/passkey_prompter.cpp")
        if(TARGET ladybird_build_resource_files)
            # Ladybird's UI target stages the pages, templates, PDF.js viewer and fonts that the helper processes load. Build
            # that step with the bridge, so a clean build has the resources it needs.
            add_dependencies(${target} ladybird_build_resource_files)
        endif()
        if(APPLE)
            set(objc_sources
                "${ELARIS_BRIDGE_DIR}/src/resize_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/notification_backend_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/external_url_handler_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/spell_checker_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/frame_blitter_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/picture_in_picture_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/media_controls_macos.mm"
                "${LADYBIRD_SOURCE_DIR}/UI/Qt/CaptureAuthorizerMacOS.mm")
            # Ladybird's macOS translator reaches Apple's Translation framework through its Swift library, which Ladybird's
            # UI builds only with Swift and a recent enough SDK. Without it, pages are not offered translation.
            if(TARGET ladybird_translation_service)
                list(APPEND objc_sources
                    "${LADYBIRD_SOURCE_DIR}/UI/Qt/TranslatorMac.mm"
                    "${LADYBIRD_SOURCE_DIR}/UI/Qt/Conversions.mm")
                target_link_libraries(${target} PRIVATE ladybird_translation_service "-framework NaturalLanguage")
                target_link_options(${target} PRIVATE "LINKER:-weak_framework,Translation")
                target_compile_definitions(${target} PRIVATE ELARIS_HAS_TRANSLATOR)
            endif()
            target_sources(${target} PRIVATE ${objc_sources})
            set_source_files_properties(${objc_sources} PROPERTIES COMPILE_FLAGS "-fobjc-arc")
            target_link_libraries(${target} PRIVATE
                "-framework AVFoundation" "-framework CoreServices" "-framework UserNotifications" "-framework Cocoa"
                "-framework MediaPlayer" "-framework QuartzCore" "-framework Metal" "-framework IOSurface")
        elseif(WIN32)
            set(platform_dir "${ELARIS_BRIDGE_DIR}/../src/platform/windows")
            target_sources(${target} PRIVATE
                "${platform_dir}/ladybird_sessions.cpp" "${platform_dir}/external_url_handler.cpp")
            target_link_libraries(${target} PRIVATE shell32 shlwapi)
            target_include_directories(${target} PRIVATE "${platform_dir}" "${ELARIS_BRIDGE_DIR}/src")
        elseif(LINUX)
            find_package(PkgConfig REQUIRED)
            pkg_check_modules(ELARIS_GIO REQUIRED IMPORTED_TARGET gio-2.0)
            target_sources(${target} PRIVATE "${ELARIS_BRIDGE_DIR}/src/external_url_handler_linux.cpp")
            target_link_libraries(${target} PRIVATE PkgConfig::ELARIS_GIO)
            if(NOT USE_VULKAN_DMABUF_IMAGES)
                message(FATAL_ERROR "Elaris requires Ladybird's Vulkan DMA-BUF support on Linux. Install glslangValidator and Vulkan development files, then rerun ./elaris setup --build.")
            endif()
            target_sources(${target} PRIVATE "${ELARIS_BRIDGE_DIR}/src/presentation_gpu_linux.cpp")
            target_link_libraries(${target} PRIVATE Vulkan::Vulkan)
        endif()
        if(WIN32)
            set_target_properties(${target} PROPERTIES WINDOWS_EXPORT_ALL_SYMBOLS ON)
        endif()
        target_compile_features(${target} PRIVATE cxx_std_20)
        target_include_directories(${target} PUBLIC "${ELARIS_BRIDGE_DIR}/include")
        target_compile_definitions(${target} PRIVATE
            "ELARIS_LADYBIRD_HELPER_DIR=\"$<TARGET_FILE_DIR:WebContent>\"")
        if(UNIX AND ELARIS_VCPKG_PREFIX)
            set_property(TARGET ${target} APPEND PROPERTY BUILD_RPATH "${ELARIS_VCPKG_PREFIX}/lib")
            target_link_options(${target} PRIVATE "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
        endif()
        target_include_directories(${target} SYSTEM BEFORE PRIVATE ${patched_headers})
        target_include_directories(${target} SYSTEM PRIVATE
            "${LADYBIRD_SOURCE_DIR}"
            "${LADYBIRD_SOURCE_DIR}/Libraries"
            "${LADYBIRD_SOURCE_DIR}/Services"
            "${CMAKE_BINARY_DIR}"
            "${CMAKE_BINARY_DIR}/Libraries"
            "${CMAKE_BINARY_DIR}/Services"
        )
        target_link_libraries(${target} PRIVATE AK LibGamepad LibRequests LibWebView LibWebCommon LibCore LibCrypto LibFileSystem LibGfx LibHTTP LibIPC LibURL LibUnicode)

        if(NOT MSVC AND CMAKE_CXX_COMPILER_ID MATCHES "Clang|GNU")
            target_compile_options(${target} PRIVATE -Wall -Wextra -Wpedantic)
        endif()
        if(CMAKE_CXX_COMPILER_ID MATCHES "Clang")
            # Ladybird's application declaration macro expands AK::TRY's GNU statement expression.
            target_compile_options(${target} PRIVATE -Wno-gnu-statement-expression-from-macro-expansion)
        endif()
    endfunction()

    elaris_add_bridge(elaris_ladybird)

    if(WIN32)
        add_executable(elaris_windows_sessions_test EXCLUDE_FROM_ALL
            "${ELARIS_BRIDGE_DIR}/tests/windows_sessions.cpp"
            "${ELARIS_BRIDGE_DIR}/../src/platform/windows/ladybird_sessions.cpp")
        target_include_directories(elaris_windows_sessions_test PRIVATE "${ELARIS_BRIDGE_DIR}/../src/platform/windows")
        target_compile_features(elaris_windows_sessions_test PRIVATE cxx_std_20)
        add_test(NAME elaris_windows_sessions_test COMMAND elaris_windows_sessions_test)
    endif()
    if(ELARIS_BUILD_SMOKE_TESTS)
        if(APPLE)
            add_executable(elaris_resize_test
                "${ELARIS_BRIDGE_DIR}/tests/resize_macos.mm"
                "${ELARIS_BRIDGE_DIR}/src/resize_macos.mm")
            target_include_directories(elaris_resize_test PRIVATE "${ELARIS_BRIDGE_DIR}/include")
            target_link_libraries(elaris_resize_test PRIVATE "-framework Foundation" "-framework QuartzCore")
            set_target_properties(elaris_resize_test PROPERTIES OBJCXX_STANDARD 20)
            add_test(NAME elaris_resize_test COMMAND elaris_resize_test)
            set_tests_properties(elaris_resize_test PROPERTIES SKIP_RETURN_CODE 77 TIMEOUT 5)
        endif()
        add_executable(elaris_snapshot_test "${ELARIS_BRIDGE_DIR}/tests/snapshot.cpp")
        target_compile_features(elaris_snapshot_test PRIVATE cxx_std_20)
        add_test(NAME elaris_snapshot_test COMMAND elaris_snapshot_test)
        add_executable(elaris_media_keys_test "${ELARIS_BRIDGE_DIR}/tests/media_keys.cpp")
        target_compile_features(elaris_media_keys_test PRIVATE cxx_std_20)
        target_link_libraries(elaris_media_keys_test PRIVATE AK LibWebView LibWebCommon LibGfx)
        add_test(NAME elaris_media_keys_test COMMAND elaris_media_keys_test)
        # Keep test-only identity creation and child termination out of runtime artifacts.
        elaris_add_bridge(elaris_session_probes)
        set_target_properties(elaris_session_probes PROPERTIES
            EXCLUDE_FROM_ALL TRUE LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/probes")
        target_compile_definitions(elaris_session_probes PRIVATE ELARIS_BUILD_SMOKE_TESTS)
        find_package(SQLite3 REQUIRED)
        if(TARGET SQLite3::SQLite3)
            target_link_libraries(elaris_session_probes PRIVATE SQLite3::SQLite3)
        else()
            target_link_libraries(elaris_session_probes PRIVATE SQLite::SQLite3)
        endif()
        # The shipped library carries no test-only exports.
        add_test(NAME elaris_ladybird_admission COMMAND "${CMAKE_NM}" -g $<TARGET_FILE:elaris_ladybird>)
        set_tests_properties(elaris_ladybird_admission PROPERTIES
            PASS_REGULAR_EXPRESSION "elaris_ladybird_open_session_at"
            FAIL_REGULAR_EXPRESSION "elaris_ladybird_test_")
        add_executable(elaris_ladybird_smoke "${ELARIS_BRIDGE_DIR}/tests/smoke.cpp")
        target_compile_features(elaris_ladybird_smoke PRIVATE cxx_std_20)
        target_link_libraries(elaris_ladybird_smoke PRIVATE elaris_session_probes)
        if(UNIX AND ELARIS_VCPKG_PREFIX)
            set_property(TARGET elaris_ladybird_smoke APPEND PROPERTY BUILD_RPATH "${ELARIS_VCPKG_PREFIX}/lib")
            target_link_options(elaris_ladybird_smoke PRIVATE "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
        endif()
        add_test(NAME elaris_ladybird_smoke
            COMMAND elaris_ladybird_smoke
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-smoke-profile"
                "${ELARIS_BRIDGE_DIR}/tests/smoke.html"
        )
        add_test(NAME elaris_ladybird_form_pickers
            COMMAND elaris_ladybird_smoke
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-picker-smoke-profile"
                "${ELARIS_BRIDGE_DIR}/tests/smoke.html"
                --form-pickers
        )
        add_test(NAME elaris_ladybird_fullscreen
            COMMAND elaris_ladybird_smoke
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-fullscreen-smoke-profile"
                "${ELARIS_BRIDGE_DIR}/tests/smoke.html"
                --fullscreen
        )
        if(APPLE)
            set_tests_properties(elaris_ladybird_smoke elaris_ladybird_form_pickers elaris_ladybird_fullscreen PROPERTIES
                ENVIRONMENT "DYLD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        elseif(UNIX)
            set_tests_properties(elaris_ladybird_smoke elaris_ladybird_form_pickers elaris_ladybird_fullscreen PROPERTIES
                ENVIRONMENT "LD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        endif()

        add_executable(elaris_ladybird_download_smoke "${ELARIS_BRIDGE_DIR}/tests/download_smoke.cpp")
        target_compile_features(elaris_ladybird_download_smoke PRIVATE cxx_std_20)
        target_link_libraries(elaris_ladybird_download_smoke PRIVATE elaris_session_probes)
        if(UNIX AND ELARIS_VCPKG_PREFIX)
            set_property(TARGET elaris_ladybird_download_smoke APPEND PROPERTY BUILD_RPATH "${ELARIS_VCPKG_PREFIX}/lib")
            target_link_options(elaris_ladybird_download_smoke PRIVATE "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
        endif()
        find_package(Python3 3.10 REQUIRED COMPONENTS Interpreter)
        add_test(NAME elaris_ladybird_session_tls
            COMMAND "${Python3_EXECUTABLE}" "${ELARIS_BRIDGE_DIR}/tests/session_tls.py"
                $<TARGET_FILE:elaris_ladybird_download_smoke> "${LADYBIRD_SOURCE_DIR}/Base/res")
        add_test(NAME elaris_ladybird_download_smoke
            COMMAND elaris_ladybird_download_smoke
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-download-smoke"
        )
        if(APPLE)
            # The aggregate smoke launches a fresh engine for each persistent-session and worker phase.
            # Allow for macOS helper startup and idle worker shutdown without changing operation deadlines.
            set_tests_properties(elaris_ladybird_download_smoke PROPERTIES TIMEOUT 360)
            set_tests_properties(elaris_ladybird_download_smoke elaris_ladybird_session_tls PROPERTIES
                ENVIRONMENT "DYLD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        elseif(UNIX)
            set_tests_properties(elaris_ladybird_download_smoke elaris_ladybird_session_tls PROPERTIES
                ENVIRONMENT "LD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        endif()

        if(APPLE)
            add_executable(elaris_ladybird_picture_in_picture "${ELARIS_BRIDGE_DIR}/tests/picture_in_picture.cpp")
            target_compile_features(elaris_ladybird_picture_in_picture PRIVATE cxx_std_20)
            target_link_libraries(elaris_ladybird_picture_in_picture PRIVATE elaris_ladybird)
            if(UNIX AND ELARIS_VCPKG_PREFIX)
                set_property(TARGET elaris_ladybird_picture_in_picture APPEND PROPERTY BUILD_RPATH "${ELARIS_VCPKG_PREFIX}/lib")
                target_link_options(elaris_ladybird_picture_in_picture PRIVATE "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
            endif()
            add_test(NAME elaris_ladybird_picture_in_picture
                COMMAND elaris_ladybird_picture_in_picture
                    "${LADYBIRD_SOURCE_DIR}/Base/res"
                    "${CMAKE_BINARY_DIR}/elaris-picture-in-picture-profile"
                    "${ELARIS_BRIDGE_DIR}/tests/picture_in_picture.html"
                    "${LADYBIRD_SOURCE_DIR}/Tests/LibMedia/vp9_in_webm.webm"
            )
            set_tests_properties(elaris_ladybird_picture_in_picture PROPERTIES
                ENVIRONMENT "DYLD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        endif()

        add_executable(elaris_ladybird_passkey_prompter
            "${ELARIS_BRIDGE_DIR}/tests/passkey_prompter.cpp"
            "${ELARIS_BRIDGE_DIR}/src/passkey/passkey_prompter.cpp")
        target_compile_features(elaris_ladybird_passkey_prompter PRIVATE cxx_std_20)
        target_include_directories(elaris_ladybird_passkey_prompter SYSTEM BEFORE PRIVATE ${patched_headers})
        target_include_directories(elaris_ladybird_passkey_prompter SYSTEM PRIVATE
            "${LADYBIRD_SOURCE_DIR}" "${LADYBIRD_SOURCE_DIR}/Libraries" "${LADYBIRD_SOURCE_DIR}/Services"
            "${CMAKE_BINARY_DIR}" "${CMAKE_BINARY_DIR}/Libraries" "${CMAKE_BINARY_DIR}/Services")
        target_link_libraries(elaris_ladybird_passkey_prompter PRIVATE elaris_ladybird AK LibWebView LibWebCommon LibCore LibURL)
        if(UNIX AND ELARIS_VCPKG_PREFIX)
            set_property(TARGET elaris_ladybird_passkey_prompter APPEND PROPERTY BUILD_RPATH "${ELARIS_VCPKG_PREFIX}/lib")
            target_link_options(elaris_ladybird_passkey_prompter PRIVATE "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
        endif()
        add_test(NAME elaris_ladybird_passkey_prompter
            COMMAND elaris_ladybird_passkey_prompter
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-passkey-prompter-profile"
        )
        if(APPLE)
            set_tests_properties(elaris_ladybird_passkey_prompter PROPERTIES
                ENVIRONMENT "DYLD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        elseif(UNIX)
            set_tests_properties(elaris_ladybird_passkey_prompter PROPERTIES
                ENVIRONMENT "LD_LIBRARY_PATH=${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        endif()

        add_executable(elaris_ladybird_engine_features "${ELARIS_BRIDGE_DIR}/tests/engine_features.cpp")
        target_compile_features(elaris_ladybird_engine_features PRIVATE cxx_std_20)
        target_link_libraries(elaris_ladybird_engine_features PRIVATE elaris_session_probes AK LibWebView LibWebCommon LibIPC LibURL)
        if(UNIX AND ELARIS_VCPKG_PREFIX)
            set_property(TARGET elaris_ladybird_engine_features APPEND PROPERTY BUILD_RPATH "${ELARIS_VCPKG_PREFIX}/lib")
            target_link_options(elaris_ladybird_engine_features PRIVATE "-Wl,-rpath,${ELARIS_VCPKG_PREFIX}/lib")
        endif()
        set(extension_fixture "${CMAKE_BINARY_DIR}/elaris-fixture.xpi")
        set(extension_files manifest.json sidebar.html popup.html popup.js frame.html frame.js inner.html inner.js icon.png background.js login.js granted.js)
        foreach(file IN LISTS extension_files)
            set_property(TARGET elaris_ladybird_engine_features APPEND PROPERTY LINK_DEPENDS "${ELARIS_BRIDGE_DIR}/tests/extension/${file}")
        endforeach()
        add_custom_command(TARGET elaris_ladybird_engine_features POST_BUILD
            COMMAND "${CMAKE_COMMAND}" -E tar cf "${extension_fixture}" --format=zip ${extension_files}
            WORKING_DIRECTORY "${ELARIS_BRIDGE_DIR}/tests/extension")
        add_test(NAME elaris_ladybird_engine_features
            COMMAND elaris_ladybird_engine_features
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-engine-features-profile"
                "${ELARIS_BRIDGE_DIR}/tests/sample.pdf"
                "${extension_fixture}"
        )
        add_test(NAME elaris_ladybird_extension_startup
            COMMAND elaris_ladybird_engine_features
                "${LADYBIRD_SOURCE_DIR}/Base/res"
                "${CMAKE_BINARY_DIR}/elaris-extension-startup-profile"
                --extension-startup
                "${extension_fixture}"
        )
        if(APPLE)
            set_tests_properties(elaris_ladybird_engine_features elaris_ladybird_extension_startup PROPERTIES
                ENVIRONMENT "DYLD_LIBRARY_PATH=$<TARGET_FILE_DIR:elaris_session_probes>:${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        elseif(UNIX)
            set_tests_properties(elaris_ladybird_engine_features elaris_ladybird_extension_startup PROPERTIES
                ENVIRONMENT "LD_LIBRARY_PATH=$<TARGET_FILE_DIR:elaris_session_probes>:${CMAKE_BINARY_DIR}/lib:${ELARIS_VCPKG_PREFIX}/lib")
        endif()

    endif()

    # After every patch is applied, so every patched header directory is known.
    elaris_prefer_patched_headers()
endfunction()

cmake_language(DEFER DIRECTORY "${CMAKE_BINARY_DIR}" CALL elaris_add_ladybird_bridge)
