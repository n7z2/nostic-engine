# Builds a game's C++ classes into the library the editor and the game's exe load:
# Binaries/<Name>.dll (lib<Name>.so elsewhere) beside the game's CMakeLists.txt,
# the same file for every configuration, as Unreal builds a project's game module.
# A game's CMakeLists.txt:
#
#     cmake_minimum_required(VERSION 3.20)
#     project(MyGame CXX)
#     set(NOS_ENGINE_DIR "C:/path/to/the/engine" CACHE PATH "The engine's folder")
#     include("${NOS_ENGINE_DIR}/crates/nos_engine/cmake/NosGame.cmake")
#     nos_add_game(MyGame src)
#
# Then build it from the editor (Build > C++ > Build C++), open the folder in Visual
# Studio (File > Open > Folder) or VS Code, run the engine's build tool on it
# (`cargo run --bin nos_build_tool -- my_game`), or:
#
#     cmake -S . -B build
#     cmake --build build --config RelWithDebInfo
#
# The engine is built first (cargo build in its folder): its header tool,
# nos_header_tool, reads the /// comments above the classes' fields, which Details
# shows as their tooltips.

include_guard(GLOBAL)

# The engine's folder: this file is in crates/nos_engine/cmake.
get_filename_component(NOS_ENGINE_ROOT "${CMAKE_CURRENT_LIST_DIR}/../../.." ABSOLUTE)
set(NOS_ENGINE_INCLUDE "${NOS_ENGINE_ROOT}/crates/nos_engine/include")

# nos_add_game(<Name> <folder>): every .cpp in <folder> (not its subfolders), with
# the engine's headers and the folder on the include path, C++17, into
# Binaries/<Name>.dll. The file with NOS_GAME_CLASSES includes nos_field_comments.h,
# made from the folder's headers.
#
# Settings: NOS_HEADER_TOOL, the header tool to run (the editor and the engine's
# build tool give theirs; otherwise, or if it's gone, the newer of the engine's
# target/release and target/debug ones, looked for again at every configure, so a
# stale one isn't kept); NOS_FIELD_COMMENTS_DIR, a folder where
# nos_field_comments.h is written already, so the header tool isn't run;
# NOS_BINARIES_DIR, the folder the library goes into instead of Binaries/ (Export
# Game's Final kind builds Release into its own, so the editor's isn't replaced).
function(nos_add_game name folder)
    get_filename_component(folder "${folder}" ABSOLUTE BASE_DIR "${CMAKE_CURRENT_SOURCE_DIR}")
    file(GLOB sources CONFIGURE_DEPENDS "${folder}/*.cpp")
    file(GLOB headers CONFIGURE_DEPENDS "${folder}/*.h" "${folder}/*.hpp" "${folder}/*.hh" "${folder}/*.hxx")
    if(NOT sources)
        message(FATAL_ERROR "nos_add_game(${name}): there are no .cpp files in ${folder}")
    endif()

    add_library(${name} SHARED ${sources} ${headers})
    target_compile_features(${name} PRIVATE cxx_std_17)
    target_include_directories(${name} PRIVATE "${NOS_ENGINE_INCLUDE}" "${folder}")
    if(NOS_BINARIES_DIR)
        set(binaries "${NOS_BINARIES_DIR}")
    else()
        set(binaries "${CMAKE_CURRENT_SOURCE_DIR}/Binaries")
    endif()
    set_target_properties(${name} PROPERTIES
        CXX_EXTENSIONS OFF
        # Only what NOS_GAME_EXPORT marks is seen from outside (as on Windows).
        CXX_VISIBILITY_PRESET hidden
        VISIBILITY_INLINES_HIDDEN ON
        # A generator expression ($<0:>) keeps Visual Studio from adding a folder
        # for each configuration: the engine loads one file.
        RUNTIME_OUTPUT_DIRECTORY "${binaries}$<0:>"
        LIBRARY_OUTPUT_DIRECTORY "${binaries}$<0:>")
    if(MSVC)
        target_compile_options(${name} PRIVATE /W4 /EHsc /utf-8)
        # The C library as the standard has it (sscanf, not only sscanf_s).
        target_compile_definitions(${name} PRIVATE _CRT_SECURE_NO_WARNINGS)
    else()
        target_compile_options(${name} PRIVATE -Wall -Wextra)
    endif()

    if(NOS_FIELD_COMMENTS_DIR)
        target_include_directories(${name} PRIVATE "${NOS_FIELD_COMMENTS_DIR}")
    else()
        set(header_tool "${NOS_HEADER_TOOL}")
        if(NOT header_tool OR NOT EXISTS "${header_tool}")
            set(header_tool "")
            foreach(profile release debug)
                set(built "${NOS_ENGINE_ROOT}/target/${profile}/nos_header_tool${CMAKE_EXECUTABLE_SUFFIX}")
                if(EXISTS "${built}" AND (NOT header_tool OR "${built}" IS_NEWER_THAN "${header_tool}"))
                    set(header_tool "${built}")
                endif()
            endforeach()
        endif()
        if(NOT header_tool)
            message(FATAL_ERROR
                "The engine's header tool (nos_header_tool) isn't built: run `cargo build` in "
                "${NOS_ENGINE_ROOT}, or set NOS_HEADER_TOOL to it")
        endif()
        set(comments "${CMAKE_CURRENT_BINARY_DIR}/nos_${name}")
        add_custom_command(
            OUTPUT "${comments}/nos_field_comments.h"
            COMMAND "${header_tool}" "${folder}" "${comments}"
            # It only writes what changed: dated now, so it isn't run again.
            COMMAND "${CMAKE_COMMAND}" -E touch "${comments}/nos_field_comments.h"
            DEPENDS ${headers} "${header_tool}"
            COMMENT "Reading the /// comments above ${name}'s fields"
            VERBATIM)
        target_sources(${name} PRIVATE "${comments}/nos_field_comments.h")
        target_include_directories(${name} PRIVATE "${comments}")
    endif()
endfunction()
