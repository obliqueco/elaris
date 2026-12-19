# Compile patched copies of upstream sources without changing the checkout.
#
# Each upstream file is staged once, so a later patch to a file that an earlier patch owns goes after `THEN` in that
# patch's call and is applied, in order, to the same staged copies.
function(elaris_patch_ladybird name)
    find_program(ELARIS_PATCH patch REQUIRED)
    cmake_parse_arguments(PARSE_ARGV 1 arg "" "" "THEN")
    set(patch_files "")
    foreach(patch IN ITEMS ${name} ${arg_THEN})
        list(APPEND patch_files "${ELARIS_BRIDGE_DIR}/patches/${patch}.patch")
    endforeach()
    set(patched_dir "${CMAKE_BINARY_DIR}/elaris-${name}")
    set(inputs ${arg_UNPARSED_ARGUMENTS})
    foreach(input IN LISTS inputs)
        configure_file("${LADYBIRD_SOURCE_DIR}/${input}" "${patched_dir}/${input}.orig" COPYONLY)
    endforeach()

    # Patch staged inputs on every configure, then update the compiled copies only if they changed.
    foreach(input IN LISTS inputs)
        file(COPY_FILE "${patched_dir}/${input}.orig" "${patched_dir}/${input}")
    endforeach()
    foreach(patch_file IN LISTS patch_files)
        set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${patch_file}")
        execute_process(
            COMMAND "${ELARIS_PATCH}" --batch --forward -p1 -i "${patch_file}"
            WORKING_DIRECTORY "${patched_dir}"
            COMMAND_ERROR_IS_FATAL ANY)
    endforeach()
    foreach(input IN LISTS inputs)
        if(input MATCHES "^Services/WebContent/(.*)")
            set(target webcontentservice)
            set(relative_source "${CMAKE_MATCH_1}")
        else()
            string(REGEX MATCH "Libraries/([^/]+)/(.*)" match "${input}")
            set(target "${CMAKE_MATCH_1}")
            set(relative_source "${CMAKE_MATCH_2}")
            if(target STREQUAL "LibJS")
                # LibJS's own sources are an object library that LibJS and its standalone shell link.
                set(target LibJSObjects)
            endif()
        endif()
        configure_file("${patched_dir}/${input}" "${patched_dir}/compiled/${input}" COPYONLY)
        if(relative_source MATCHES "[.]h$")
            # Headers are included relative to Libraries/ or Services/, so that directory is the include root.
            if(input MATCHES "^Services/")
                set(headers "${patched_dir}/compiled/Services")
            else()
                set(headers "${patched_dir}/compiled/Libraries")
            endif()
            target_include_directories("${target}" BEFORE PRIVATE "${headers}")
            target_include_directories("${target}" BEFORE INTERFACE "$<BUILD_INTERFACE:${headers}>")
            set_property(TARGET "${target}" APPEND PROPERTY ELARIS_PATCHED_INCLUDE_DIRS "${headers}")
            continue()
        endif()
        get_target_property(sources "${target}" SOURCES)
        if(NOT relative_source IN_LIST sources)
            message(FATAL_ERROR "Could not replace ${input} for Elaris patch ${name}")
        endif()
        list(REMOVE_ITEM sources "${relative_source}")
        set_property(TARGET "${target}" PROPERTY SOURCES "${sources}")
        target_sources("${target}" PRIVATE "${patched_dir}/compiled/${input}")
    endforeach()
endfunction()

# Patches `.ipc` definitions and builds their endpoints from the patched copies. The generated header and
# implementation of an endpoint are outputs of Ladybird's own `compile_ipc`, so the patched ones are generated into this
# patch's directory instead; that directory goes ahead of the build tree's `Services` on the include path of every
# target that includes the endpoint, and the patched implementation replaces the original in LibWebCommon.
#
# A message may be added only at the end of an endpoint, so message IDs, and with them every target that was not given the
# patched header, stay compatible. `ELARIS_IPC_CONSUMERS` lists the targets that implement or send these messages.
function(elaris_patch_ladybird_ipc name)
    find_program(ELARIS_PATCH patch REQUIRED)
    set(patch_file "${ELARIS_BRIDGE_DIR}/patches/${name}.patch")
    set(patched_dir "${CMAKE_BINARY_DIR}/elaris-${name}")
    set(inputs ${ARGN})
    foreach(input IN LISTS inputs)
        configure_file("${LADYBIRD_SOURCE_DIR}/${input}" "${patched_dir}/${input}.orig" COPYONLY)
        file(COPY_FILE "${patched_dir}/${input}.orig" "${patched_dir}/${input}")
    endforeach()
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${patch_file}")
    execute_process(
        COMMAND "${ELARIS_PATCH}" --batch --forward -p1 -i "${patch_file}"
        WORKING_DIRECTORY "${patched_dir}"
        COMMAND_ERROR_IS_FATAL ANY)

    set(include_root "${patched_dir}/compiled/Services")
    foreach(input IN LISTS inputs)
        if(NOT input MATCHES "^Services/(.*)[.]ipc$")
            message(FATAL_ERROR "Elaris IPC patch ${name}: ${input} is not a Services/ .ipc file")
        endif()
        set(stem "Services/${CMAKE_MATCH_1}Endpoint")
        get_filename_component(header_name "${stem}.h" NAME)
        set(header "${patched_dir}/compiled/${stem}.h")
        set(implementation "${patched_dir}/compiled/${stem}.cpp")
        get_filename_component(output_directory "${header}" DIRECTORY)
        file(MAKE_DIRECTORY "${output_directory}")
        add_custom_command(
            OUTPUT "${header}" "${implementation}"
            COMMAND "${Python3_EXECUTABLE}" "${LADYBIRD_SOURCE_DIR}/Meta/Generators/generate_ipc_definitions.py"
                --input "${patched_dir}/${input}" --output "${header}.tmp" --implementation "${implementation}.tmp"
                --header-name "${header_name}" --library LibWebCommon
                "--export-macro=$<TARGET_PROPERTY:LibWebCommon,LADYBIRD_EXPORT_MACRO>"
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${header}.tmp" "${header}"
            COMMAND "${CMAKE_COMMAND}" -E copy_if_different "${implementation}.tmp" "${implementation}"
            COMMAND "${CMAKE_COMMAND}" -E remove "${header}.tmp" "${implementation}.tmp"
            VERBATIM
            DEPENDS "${LADYBIRD_SOURCE_DIR}/Meta/Generators/generate_ipc_definitions.py"
                "${LADYBIRD_SOURCE_DIR}/Meta/Utils/lexer.py"
                "${LADYBIRD_SOURCE_DIR}/Meta/Utils/utils.py"
            MAIN_DEPENDENCY "${patched_dir}/${input}")
        add_custom_target(elaris_generate_${name}_${header_name} DEPENDS "${header}" "${implementation}")
        add_dependencies(ladybird_codegen_accumulator elaris_generate_${name}_${header_name})

        # The original endpoint implementation is compiled into LibWebCommon; the patched one takes its place.
        get_target_property(sources LibWebCommon SOURCES)
        set(original_implementation "${CMAKE_BINARY_DIR}/${stem}.cpp")
        if(NOT original_implementation IN_LIST sources)
            message(FATAL_ERROR "Could not replace ${original_implementation} for Elaris IPC patch ${name}")
        endif()
        list(REMOVE_ITEM sources "${original_implementation}")
        set_property(TARGET LibWebCommon PROPERTY SOURCES "${sources}")
        target_sources(LibWebCommon PRIVATE "${implementation}")
    endforeach()

    foreach(target IN ITEMS LibWebCommon LibWebView webcontentservice)
        target_include_directories("${target}" BEFORE PRIVATE "${include_root}")
        set_property(TARGET "${target}" APPEND PROPERTY ELARIS_PATCHED_INCLUDE_DIRS "${include_root}")
    endforeach()
    target_include_directories(LibWebCommon BEFORE INTERFACE "$<BUILD_INTERFACE:${include_root}>")
endfunction()

# Puts every patched header ahead of the original for every target of the engine build. A patch that changes a class
# (a member added to WebContentClient or Timer) changes its layout, so a target that includes the original header while
# linking the patched library lays the class out differently from the code it calls, and corrupts memory. Ladybird's own
# test runner was such a target. Targets get the patched directories of the patch that owns the header by linking that
# library, but its own include directories come first, so that is not enough.
function(elaris_prefer_patched_headers)
    set(directories "${CMAKE_SOURCE_DIR}")
    set(targets "")
    while(directories)
        list(POP_FRONT directories directory)
        get_property(subdirectories DIRECTORY "${directory}" PROPERTY SUBDIRECTORIES)
        list(APPEND directories ${subdirectories})
        get_property(directory_targets DIRECTORY "${directory}" PROPERTY BUILDSYSTEM_TARGETS)
        list(APPEND targets ${directory_targets})
    endwhile()

    set(patched "")
    foreach(target IN LISTS targets)
        get_target_property(dirs "${target}" ELARIS_PATCHED_INCLUDE_DIRS)
        if(dirs)
            list(APPEND patched ${dirs})
        endif()
    endforeach()
    list(REMOVE_DUPLICATES patched)

    foreach(target IN LISTS targets)
        get_target_property(type "${target}" TYPE)
        if(type MATCHES "^(STATIC_LIBRARY|SHARED_LIBRARY|MODULE_LIBRARY|OBJECT_LIBRARY|EXECUTABLE)$")
            target_include_directories("${target}" BEFORE PRIVATE ${patched})
        endif()
    endforeach()
endfunction()
