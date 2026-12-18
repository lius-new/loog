cmake_minimum_required(VERSION 3.24)
project(InventoryGateway VERSION 2.4.0 LANGUAGES C CXX)

include(GNUInstallDirs)
include(CMakeDependentOption)
include(CMakePackageConfigHelpers)

option(GATEWAY_BUILD_TESTS "Build unit tests" ON)
option(GATEWAY_ENABLE_TLS "Enable TLS transport" OFF)
cmake_dependent_option(GATEWAY_BUILD_INTEGRATION "Build integration tests" OFF
    "GATEWAY_BUILD_TESTS" OFF)

set(CMAKE_C_STANDARD 17)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(gateway_sources
    src/catalog.cpp
    src/endpoint.cpp
    src/event_store.cpp)

find_package(Threads REQUIRED)
if(GATEWAY_ENABLE_TLS)
    find_package(OpenSSL 3.0 REQUIRED)
    list(APPEND gateway_sources src/tls_transport.cpp)
endif()

add_library(gateway_core STATIC ${gateway_sources})
add_library(InventoryGateway::Core ALIAS gateway_core)
target_include_directories(gateway_core PUBLIC
    $<BUILD_INTERFACE:${CMAKE_CURRENT_SOURCE_DIR}/include>
    $<INSTALL_INTERFACE:${CMAKE_INSTALL_INCLUDEDIR}>)
target_link_libraries(gateway_core PRIVATE Threads::Threads)
target_compile_definitions(gateway_core PUBLIC
    $<$<BOOL:${GATEWAY_ENABLE_TLS}>:GATEWAY_HAS_TLS=1>)
target_compile_options(gateway_core PRIVATE
    "$<$<CXX_COMPILER_ID:GNU,Clang>:-Wall;-Wextra;-Wconversion>"
    $<$<CXX_COMPILER_ID:MSVC>:/W4;/permissive->)

if(GATEWAY_ENABLE_TLS)
    target_link_libraries(gateway_core PRIVATE OpenSSL::SSL OpenSSL::Crypto)
endif()

function(configure_gateway target)
    target_link_libraries(${target} PRIVATE gateway_core)
    set_target_properties(${target} PROPERTIES
        RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/bin"
        POSITION_INDEPENDENT_CODE ON)
endfunction()

add_executable(inventory_gateway src/main.cpp)
configure_gateway(inventory_gateway)

set(manifest_text [=[
{
  "application": "inventory-gateway",
  "components": ["catalog", "events", "transport"]
}
]=])
file(GENERATE OUTPUT "${CMAKE_CURRENT_BINARY_DIR}/gateway-manifest.json" CONTENT "${manifest_text}")

if(GATEWAY_BUILD_TESTS)
    enable_testing()
    foreach(suite IN ITEMS catalog endpoint event_store)
        add_executable(test_${suite} tests/test_${suite}.cpp)
        configure_gateway(test_${suite})
        add_test(NAME ${suite} COMMAND test_${suite})
        set_tests_properties(${suite} PROPERTIES TIMEOUT 30 LABELS "unit")
    endforeach()
    if(GATEWAY_BUILD_INTEGRATION)
        add_test(NAME integration COMMAND inventory_gateway --self-test)
        set_tests_properties(integration PROPERTIES
            ENVIRONMENT "GATEWAY_ENV=test;GATEWAY_LOG_LEVEL=debug"
            LABELS "integration")
    endif()
endif()

install(TARGETS gateway_core inventory_gateway EXPORT InventoryGatewayTargets
    ARCHIVE DESTINATION "${CMAKE_INSTALL_LIBDIR}"
    RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
install(DIRECTORY include/ DESTINATION "${CMAKE_INSTALL_INCLUDEDIR}")
install(EXPORT InventoryGatewayTargets
    NAMESPACE InventoryGateway::
    DESTINATION "${CMAKE_INSTALL_LIBDIR}/cmake/InventoryGateway")

write_basic_package_version_file(
    "${CMAKE_CURRENT_BINARY_DIR}/InventoryGatewayConfigVersion.cmake"
    VERSION "${PROJECT_VERSION}"
    COMPATIBILITY SameMajorVersion)
configure_package_config_file(cmake/InventoryGatewayConfig.cmake.in
    "${CMAKE_CURRENT_BINARY_DIR}/InventoryGatewayConfig.cmake"
    INSTALL_DESTINATION "${CMAKE_INSTALL_LIBDIR}/cmake/InventoryGateway")
install(FILES
    "${CMAKE_CURRENT_BINARY_DIR}/InventoryGatewayConfig.cmake"
    "${CMAKE_CURRENT_BINARY_DIR}/InventoryGatewayConfigVersion.cmake"
    DESTINATION "${CMAKE_INSTALL_LIBDIR}/cmake/InventoryGateway")
