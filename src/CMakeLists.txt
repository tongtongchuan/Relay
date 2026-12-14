add_subdirectory(rendering)

add_library(relay_transport STATIC
    transport/taskprocess.cpp transport/taskprocess.h
    transport/stdiotransport.cpp transport/stdiotransport.h
)
target_link_libraries(relay_transport PUBLIC Qt6::Core)

add_library(relay_agents STATIC
    core/agentregistry.cpp core/agentregistry.h
    agents/agent.h
    agents/editpatches.cpp agents/editpatches.h
    agents/agentprogram.cpp agents/agentprogram.h
    agents/stdioagent.cpp agents/stdioagent.h
    agents/jsonrpcagent.cpp agents/jsonrpcagent.h
    agents/codex/codex.cpp agents/codex/codex.h
    agents/pi/pi.cpp agents/pi/pi.h
    agents/acp/acp.cpp agents/acp/acp.h
    agents/demo/demo.cpp agents/demo/demo.h
)
target_link_libraries(relay_agents PUBLIC relay_transport)

add_library(relay_storage STATIC
    storage/store.cpp storage/store.h
    storage/history.cpp storage/examples.cpp
)
target_link_libraries(relay_storage PUBLIC Qt6::Sql PRIVATE Qt6::Concurrent)

add_library(relay_models STATIC
    models/filetree.cpp models/filetree.h
    models/messages.cpp models/messages.h
)
target_link_libraries(relay_models PUBLIC relay_storage)

add_library(relay_core STATIC
    core/command.cpp core/command.h
    core/conversations.cpp core/conversations.h
    core/git/repository.cpp core/git/repository.h
    core/git/project.cpp core/git/project_p.h
    core/git/scan.cpp core/git/preview.cpp
    core/profiles.cpp core/profiles.h
    viewmodels/workbench.cpp viewmodels/workbench.h
    viewmodels/sessiondiff.cpp viewmodels/sessiondiff.h
)
target_link_libraries(relay_core PUBLIC relay_agents relay_models relay_rendering PRIVATE Qt6::Concurrent)

add_library(relay_app STATIC
    app/instance.cpp app/instance.h
    app/language.cpp app/language.h
)
target_link_libraries(relay_app PUBLIC Qt6::Network)

foreach(target IN ITEMS relay_transport relay_agents relay_storage relay_models relay_core relay_app)
    target_include_directories(${target} PUBLIC "${CMAKE_CURRENT_SOURCE_DIR}")
endforeach()
