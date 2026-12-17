cmake_minimum_required(VERSION 3.25)
project(Relay LANGUAGES C CXX)

find_package(Qt6 6.12.1 QUIET REQUIRED COMPONENTS Core Quick QuickControls2)
qt_standard_project_setup(REQUIRES 6.12)
set(CMAKE_CXX_EXTENSIONS OFF)

qt_add_library(relay_core STATIC
    src/core/Approval.h
    src/core/SessionState.cpp
    src/core/SessionState.h
    src/core/TurnUpdate.h
    src/core/Turn.h
    src/core/Turn.cpp
)
target_include_directories(relay_core PUBLIC src/core)
target_compile_features(relay_core PUBLIC cxx_std_20)
target_link_libraries(relay_core PUBLIC Qt6::Core)

qt_add_library(relay_transport STATIC
    src/codex/transport/JsonLineReader.cpp
    src/codex/transport/JsonLineReader.h
    src/codex/transport/JsonLineProcess.cpp
    src/codex/transport/JsonLineProcess.h
)
target_include_directories(relay_transport PUBLIC src/codex/transport)
target_compile_features(relay_transport PUBLIC cxx_std_20)
target_link_libraries(relay_transport PUBLIC Qt6::Core)

find_package(yyjson QUIET CONFIG)
if(NOT TARGET yyjson::yyjson)
    include(FetchContent)
    FetchContent_Declare(yyjson
        URL https://deb.debian.org/debian/pool/main/y/yyjson/yyjson_0.12.0+ds.orig.tar.xz
        URL_HASH SHA256=40828f17feddccf475c164d1aa913476656b4263ab9896392106e4517d5b69dc
    )
    set(YYJSON_INSTALL OFF)
    set(YYJSON_DISABLE_WRITER ON)
    set(YYJSON_DISABLE_UTILS ON)
    FetchContent_MakeAvailable(yyjson)
    add_library(yyjson::yyjson ALIAS yyjson)
endif()

qt_add_library(relay_codex STATIC
    src/codex/RpcDecoder.cpp
    src/codex/AppServerRpc.cpp
    src/codex/AppServerRpc.h
    src/codex/CodexSession.cpp
    src/codex/CodexSession.h
    src/codex/TurnDecoder.cpp
    src/codex/TurnDecoder.h
    src/codex/TurnStream.cpp
    src/codex/TurnStream.h
)
target_include_directories(relay_codex PUBLIC src/codex)
target_link_libraries(relay_codex PUBLIC relay_core PRIVATE relay_transport yyjson::yyjson)

qt_add_library(relay_presentation STATIC
    src/presentation/WorkspaceModel.cpp
    src/presentation/WorkspaceModel.h
    src/presentation/WorkspaceText.cpp
    src/presentation/MessageModel.cpp
    src/presentation/MessageModel.h
)
target_include_directories(relay_presentation PUBLIC src/presentation)
target_link_libraries(relay_presentation PUBLIC relay_core)

qt_add_library(relay_app STATIC
    src/app/CodexConnection.cpp
    src/app/CodexConnection.h
)
target_include_directories(relay_app PUBLIC src/app)
target_link_libraries(relay_app PUBLIC relay_presentation PRIVATE relay_codex)

qt_add_qml_module(relay_text STATIC
    URI Relay.Text
    OUTPUT_DIRECTORY "${CMAKE_CURRENT_BINARY_DIR}/Relay/Text"
    SOURCES src/presentation/DraftText.h
)
target_compile_features(relay_text PRIVATE cxx_std_20)
target_include_directories(relay_text PRIVATE src/presentation)
target_link_libraries(relay_text PRIVATE Qt6::Quick)

qt_add_executable(relay WIN32 MACOSX_BUNDLE src/main.cpp)
target_link_libraries(relay PRIVATE relay_app relay_textplugin Qt6::Quick Qt6::QuickControls2)

qt_add_qml_module(relay
    URI Relay
    QML_FILES
        qml/Main.qml
        qml/Composer.qml
        qml/ConnectionButton.qml
        qml/ExecutablePicker.qml
        qml/FolderPicker.qml
        qml/ProjectSidebar.qml
        qml/RelayPalette.qml
        qml/SidebarToolButton.qml
        qml/Timeline.qml
        qml/WorkspaceNotice.qml
    RESOURCES
        qml/icons/relay.svg
        qml/icons/sidebar.svg
        qml/icons/folder.svg
        qml/icons/plus.svg
        qml/icons/send.svg
)

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 REQUIRED COMPONENTS QuickTest Test)
    qt_add_executable(tst_window tests/tst_window.cpp)
    target_compile_features(tst_window PRIVATE cxx_std_20)
    target_link_libraries(tst_window PRIVATE relay_textplugin Qt6::QuickTest)
    add_test(NAME window COMMAND tst_window -input "${CMAKE_CURRENT_SOURCE_DIR}/tests")

    add_executable(relay_test_peer tests/stdio_peer.cpp)
    target_compile_features(relay_test_peer PRIVATE cxx_std_20)
    qt_add_executable(tst_transport tests/tst_transport.cpp)
    target_link_libraries(tst_transport PRIVATE relay_transport Qt6::Test)
    add_dependencies(tst_transport relay_test_peer)
    add_test(NAME transport COMMAND tst_transport)

    qt_add_executable(relay_codex_peer tests/codex_peer.cpp)
    target_compile_features(relay_codex_peer PRIVATE cxx_std_20)
    target_link_libraries(relay_codex_peer PRIVATE Qt6::Core)
    qt_add_resources(relay_codex_peer "samples" PREFIX "/protocol" BASE tests/protocol
        FILES tests/protocol/sample.json tests/protocol/compatibility.json)
    foreach(suite IN ITEMS connection workspace chat)
        qt_add_executable(tst_${suite} tests/tst_${suite}.cpp tests/CodexTestUtils.h)
        target_link_libraries(tst_${suite} PRIVATE relay_app Qt6::Test)
        add_dependencies(tst_${suite} relay_codex_peer)
        add_test(NAME ${suite} COMMAND tst_${suite})
    endforeach()

    target_link_libraries(tst_connection PRIVATE relay_codex)
    target_link_libraries(tst_workspace PRIVATE relay_codex)
    target_link_libraries(tst_chat PRIVATE relay_textplugin Qt6::Quick Qt6::QuickControls2)
    qt_add_executable(tst_presentation tests/tst_presentation.cpp)
    target_link_libraries(tst_presentation PRIVATE relay_presentation relay_textplugin
        Qt6::Quick Qt6::QuickControls2 Qt6::Test)
    add_test(NAME presentation COMMAND tst_presentation)

    find_program(UV_EXECUTABLE uv REQUIRED)
    add_test(NAME protocol COMMAND "${UV_EXECUTABLE}" run --offline --locked
        --project "${CMAKE_CURRENT_SOURCE_DIR}/tests/protocol"
        "${CMAKE_CURRENT_SOURCE_DIR}/tests/protocol/check.py" $<TARGET_FILE:tst_chat>)
    set_tests_properties(window chat protocol presentation PROPERTIES
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software"
    )

    qt_add_executable(tst_core tests/tst_core.cpp)
    target_link_libraries(tst_core PRIVATE relay_core Qt6::Test)
    add_test(NAME core COMMAND tst_core)

    qt_add_executable(tst_turn tests/tst_turn.cpp)
    target_link_libraries(tst_turn PRIVATE relay_codex Qt6::Test)
    add_test(NAME turn COMMAND tst_turn)

    set(suites window transport connection workspace chat turn protocol presentation core)
    set_tests_properties(${suites} PROPERTIES TIMEOUT 30)
    # Qt Quick persists file dialog settings even when the user cancels.
    set_property(TEST ${suites} APPEND PROPERTY ENVIRONMENT
        "CODEX_HOME=${CMAKE_CURRENT_BINARY_DIR}/test-home"
        "XDG_CONFIG_HOME=${CMAKE_CURRENT_BINARY_DIR}/Testing/Temporary/xdg-config"
        "XDG_CACHE_HOME=${CMAKE_CURRENT_BINARY_DIR}/Testing/Temporary/xdg-cache")
endif()
