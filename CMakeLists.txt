cmake_minimum_required(VERSION 3.22)
project(Relay VERSION 0.4.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
if(MSVC)
    add_compile_options(/utf-8 /permissive- /Zc:__cplusplus)
endif()

find_package(Qt6 6.8 REQUIRED COMPONENTS Quick QuickControls2 Sql Concurrent Network LinguistTools)
qt_standard_project_setup(REQUIRES 6.8)

add_subdirectory(src)

qt_add_executable(relay WIN32 MACOSX_BUNDLE src/app/main.cpp)
target_compile_definitions(relay PRIVATE RELAY_VERSION="${PROJECT_VERSION}")
set_target_properties(relay PROPERTIES
    MACOSX_BUNDLE_BUNDLE_NAME "Relay"
    MACOSX_BUNDLE_GUI_IDENTIFIER "dev.relay.workbench"
    MACOSX_BUNDLE_BUNDLE_VERSION "${PROJECT_VERSION}"
    MACOSX_BUNDLE_SHORT_VERSION_STRING "${PROJECT_VERSION}"
)
# The dynamic Qt runtime resolves the packaged imports. Avoid scanning the whole workspace.
get_target_property(qt_kind Qt6::Core TYPE)
if(qt_kind STREQUAL "SHARED_LIBRARY")
    set_property(TARGET relay PROPERTY QT_QML_MODULE_NO_IMPORT_SCAN TRUE)
endif()
file(GLOB_RECURSE ui_files CONFIGURE_DEPENDS src/ui/*.qml src/ui/*.js)
file(GLOB font_files RELATIVE "${CMAKE_CURRENT_SOURCE_DIR}" CONFIGURE_DEPENDS assets/fonts/*.ttf)
add_library(relay_ui OBJECT src/app/ui.cpp src/app/ui.h)
target_link_libraries(relay_ui PUBLIC relay_app relay_core Qt6::Quick Qt6::QuickControls2)
target_link_libraries(relay PRIVATE relay_ui)
qt_add_translations(TARGETS relay_ui
    TS_FILES i18n/relay_en.ts
    SOURCE_TARGETS relay_rendering relay_transport relay_agents relay_storage relay_models relay_core relay_app relay_ui relay
    SOURCES ${ui_files}
    LRELEASE_OPTIONS -nounfinished
    LUPDATE_OPTIONS -locations none -no-obsolete -source-language zh_CN
    RESOURCE_PREFIX "/i18n"
)
qt_add_resources(relay_ui fonts PREFIX "/" FILES ${font_files})
qt_add_resources(relay_ui icons PREFIX "/" FILES assets/relay.svg)
qt_add_resources(relay_ui ui PREFIX "/" BASE "${PROJECT_SOURCE_DIR}/src"
    FILES ${ui_files} src/ui/themes/qmldir)
include(GNUInstallDirs)
install(TARGETS relay BUNDLE DESTINATION . RUNTIME DESTINATION ${CMAKE_INSTALL_BINDIR})
install(DIRECTORY assets/fonts/ DESTINATION ${CMAKE_INSTALL_DATADIR}/relay/licenses
        FILES_MATCHING PATTERN "*.txt")
if(CMAKE_SYSTEM_NAME STREQUAL "Linux")
    install(FILES assets/linux/dev.relay.workbench.desktop DESTINATION ${CMAKE_INSTALL_DATADIR}/applications)
    install(FILES assets/relay.svg DESTINATION ${CMAKE_INSTALL_DATADIR}/icons/hicolor/scalable/apps
            RENAME dev.relay.workbench.svg)
endif()

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 REQUIRED COMPONENTS Test)
    add_subdirectory(tests)
endif()
