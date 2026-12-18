# Locate a locally installed telemetry library for the gateway build.
find_path(Telemetry_INCLUDE_DIR
    NAMES telemetry/client.h
    HINTS "${Telemetry_ROOT}"
    PATH_SUFFIXES include)
find_library(Telemetry_LIBRARY_RELEASE
    NAMES telemetry telemetry_client
    HINTS "${Telemetry_ROOT}"
    PATH_SUFFIXES lib lib64)
find_library(Telemetry_LIBRARY_DEBUG
    NAMES telemetryd telemetry_clientd
    HINTS "${Telemetry_ROOT}"
    PATH_SUFFIXES lib lib64)

include(SelectLibraryConfigurations)
select_library_configurations(Telemetry)

if(Telemetry_INCLUDE_DIR AND EXISTS "${Telemetry_INCLUDE_DIR}/telemetry/version.h")
    file(STRINGS "${Telemetry_INCLUDE_DIR}/telemetry/version.h" version_line
        REGEX [[^#define[ \t]+TELEMETRY_VERSION[ \t]+"[0-9.]+"]])
    if(version_line MATCHES [["([0-9.]+)"]])
        set(Telemetry_VERSION "${CMAKE_MATCH_1}")
    endif()
endif()

include(FindPackageHandleStandardArgs)
find_package_handle_standard_args(Telemetry
    REQUIRED_VARS Telemetry_LIBRARY Telemetry_INCLUDE_DIR
    VERSION_VAR Telemetry_VERSION)

if(Telemetry_FOUND AND NOT TARGET Telemetry::Client)
    add_library(Telemetry::Client UNKNOWN IMPORTED)
    set_target_properties(Telemetry::Client PROPERTIES
        INTERFACE_INCLUDE_DIRECTORIES "${Telemetry_INCLUDE_DIR}")
    foreach(config IN ITEMS RELEASE DEBUG)
        if(Telemetry_LIBRARY_${config})
            set_property(TARGET Telemetry::Client APPEND PROPERTY
                IMPORTED_CONFIGURATIONS "${config}")
            set_target_properties(Telemetry::Client PROPERTIES
                IMPORTED_LOCATION_${config} "${Telemetry_LIBRARY_${config}}")
        endif()
    endforeach()
endif()

mark_as_advanced(Telemetry_INCLUDE_DIR Telemetry_LIBRARY_RELEASE Telemetry_LIBRARY_DEBUG)
