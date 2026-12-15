add_executable(relay_fixture fixture.cpp)
target_link_libraries(relay_fixture PRIVATE Qt6::Core)

qt_add_executable(relay_tests tests.cpp workbenchwindow.h)
target_link_libraries(relay_tests PRIVATE relay_ui Qt6::Test)
if(qt_kind STREQUAL "SHARED_LIBRARY")
    set_property(TARGET relay_tests PROPERTY QT_QML_MODULE_NO_IMPORT_SCAN TRUE)
endif()
add_dependencies(relay_tests relay_fixture)
add_test(NAME workbench COMMAND relay_tests)
set_tests_properties(workbench PROPERTIES TIMEOUT 90
    ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software;RELAY_FIXTURE=$<TARGET_FILE:relay_fixture>")
foreach(scale 1.25 2)
    add_test(NAME scaling_${scale} COMMAND relay_tests
        interface sidebarSessions sidebarScrollPosition sidebarSessionOrder
        languageDuringStream shortcutsDuringGeneration shortcutsWhileSaving)
    set_tests_properties(scaling_${scale} PROPERTIES TIMEOUT 45
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software;QT_SCALE_FACTOR=${scale};RELAY_FIXTURE=$<TARGET_FILE:relay_fixture>")
endforeach()
foreach(size 1400x900 1280x800 1152x720 800x600)
    add_test(NAME snapshot_${size} COMMAND relay --snapshot "${CMAKE_CURRENT_BINARY_DIR}/relay-${size}.png" --size ${size})
    set_tests_properties(snapshot_${size} PROPERTIES TIMEOUT 20
        ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software;QT_FATAL_WARNINGS=1")
endforeach()

add_executable(relay_translation_tests translations.cpp)
target_link_libraries(relay_translation_tests PRIVATE relay_ui Qt6::Test)
add_test(NAME translations COMMAND relay_translation_tests)
set_tests_properties(translations PROPERTIES TIMEOUT 45
    ENVIRONMENT "RELAY_SOURCE=${PROJECT_SOURCE_DIR};RELAY_LUPDATE=$<TARGET_FILE:Qt6::lupdate>")

add_executable(relay_text_tests transcript_tests.cpp)
target_link_libraries(relay_text_tests PRIVATE relay_rendering Qt6::Test)
add_test(NAME transcript COMMAND relay_text_tests)
set_tests_properties(transcript PROPERTIES TIMEOUT 30 ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

add_executable(workspace_files_tests workspace_files_tests.cpp)
target_link_libraries(workspace_files_tests PRIVATE relay_core Qt6::Test)
add_test(NAME workspace_files COMMAND workspace_files_tests)
set_tests_properties(workspace_files PROPERTIES TIMEOUT 90)

add_executable(relay_agent_fixture agent_fixture.cpp)
target_link_libraries(relay_agent_fixture PRIVATE Qt6::Core)
add_executable(relay_agent_tests agents.cpp)
target_link_libraries(relay_agent_tests PRIVATE relay_agents relay_rendering Qt6::Test)
add_dependencies(relay_agent_tests relay_agent_fixture)
add_test(NAME agents COMMAND relay_agent_tests)
set_tests_properties(agents PROPERTIES TIMEOUT 60
    ENVIRONMENT "QT_FATAL_WARNINGS=1;RELAY_AGENT_FIXTURE=$<TARGET_FILE:relay_agent_fixture>")

add_executable(relay_filetree_tests filetree_tests.cpp)
target_link_libraries(relay_filetree_tests PRIVATE relay_core Qt6::Test)
add_test(NAME filetree COMMAND relay_filetree_tests)
set_tests_properties(filetree PROPERTIES TIMEOUT 30 ENVIRONMENT "QT_QPA_PLATFORM=offscreen")

qt_add_executable(workspace_files_ui_tests workspace_files_ui_tests.cpp workbenchwindow.h)
target_link_libraries(workspace_files_ui_tests PRIVATE relay_ui Qt6::Test)
if(qt_kind STREQUAL "SHARED_LIBRARY")
    set_property(TARGET workspace_files_ui_tests PROPERTY QT_QML_MODULE_NO_IMPORT_SCAN TRUE)
endif()
add_test(NAME workspace_files_ui COMMAND workspace_files_ui_tests)
set_tests_properties(workspace_files_ui PROPERTIES TIMEOUT 90
    ENVIRONMENT "QT_QPA_PLATFORM=offscreen;QT_QUICK_BACKEND=software")

add_executable(relay_process_fixture taskprocess_fixture.cpp)
target_link_libraries(relay_process_fixture PRIVATE Qt6::Network)
add_executable(relay_process_tests taskprocess_tests.cpp)
target_link_libraries(relay_process_tests PRIVATE relay_agents Qt6::Network Qt6::Test)
add_dependencies(relay_process_tests relay_process_fixture)
add_test(NAME taskprocess COMMAND relay_process_tests)
set_tests_properties(taskprocess PROPERTIES TIMEOUT 45
    ENVIRONMENT "QT_FATAL_WARNINGS=1;RELAY_PROCESS_FIXTURE=$<TARGET_FILE:relay_process_fixture>")

add_executable(relay_instance_tests instance_tests.cpp)
target_link_libraries(relay_instance_tests PRIVATE relay_app Qt6::Test)
add_test(NAME instance COMMAND relay_instance_tests)
set_tests_properties(instance PROPERTIES TIMEOUT 30 ENVIRONMENT "QT_FATAL_WARNINGS=1")

option(RELAY_TEST_LOCAL_CLIS "Test installed agent CLIs against a loopback model" OFF)
if(RELAY_TEST_LOCAL_CLIS)
    add_executable(relay_cli_smoke cli_smoke.cpp)
    target_link_libraries(relay_cli_smoke PRIVATE relay_agents Qt6::Network Qt6::Test)
    add_test(NAME local_clis COMMAND relay_cli_smoke)
    set_tests_properties(local_clis PROPERTIES TIMEOUT 235)
endif()
