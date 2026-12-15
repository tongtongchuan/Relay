add_library(relay_rendering STATIC
    preview.h
    diff/review.cpp diff/review.h
    highlight/codeformat.cpp highlight/codeformat_p.h
    markdown/transcript.cpp markdown/transcript.h
)
target_include_directories(relay_rendering PUBLIC "${PROJECT_SOURCE_DIR}/src")
target_link_libraries(relay_rendering PUBLIC Qt6::Gui)

option(RELAY_USE_CMARK "Prefer cmark-gfm with extensions for GitHub Markdown" ON)
if(RELAY_USE_CMARK)
    find_path(CMARK_GFM_INCLUDE_DIR cmark-gfm.h PATH_SUFFIXES cmark-gfm)
    find_path(CMARK_EXTENSIONS_INCLUDE_DIR cmark-gfm-core-extensions.h PATH_SUFFIXES cmark-gfm)
    find_library(CMARK_GFM_LIBRARY NAMES cmark-gfm)
    find_library(CMARK_EXTENSIONS_LIBRARY NAMES cmark-gfm-extensions)
    if(CMARK_GFM_INCLUDE_DIR AND CMARK_EXTENSIONS_INCLUDE_DIR AND CMARK_GFM_LIBRARY AND CMARK_EXTENSIONS_LIBRARY)
        target_compile_definitions(relay_rendering PRIVATE RELAY_HAS_CMARK)
        target_include_directories(relay_rendering PRIVATE ${CMARK_GFM_INCLUDE_DIR} ${CMARK_EXTENSIONS_INCLUDE_DIR})
        target_link_libraries(relay_rendering PRIVATE ${CMARK_EXTENSIONS_LIBRARY} ${CMARK_GFM_LIBRARY})
    else()
        message(STATUS "cmark-gfm with extensions unavailable, using Qt Markdown")
    endif()
endif()

option(RELAY_USE_KSYNTAX "Prefer KF6 syntax definitions for code and diffs" ON)
if(RELAY_USE_KSYNTAX)
    find_package(KF6SyntaxHighlighting QUIET)
    if(TARGET KF6::SyntaxHighlighting)
        target_compile_definitions(relay_rendering PRIVATE RELAY_HAS_KSYNTAX)
        target_link_libraries(relay_rendering PRIVATE KF6::SyntaxHighlighting)
    else()
        message(STATUS "KF6SyntaxHighlighting unavailable, using language-neutral highlighting")
    endif()
endif()
