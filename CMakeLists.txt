cmake_minimum_required(VERSION 3.20)
project(icam-driver LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

# ── BaseClasses (Microsoft DirectShow base classes, MIT licensed) ──
set(BC_DIR ${CMAKE_SOURCE_DIR}/vendor/softcam/src/baseclasses)

add_library(baseclasses STATIC
    ${BC_DIR}/amfilter.cpp
    ${BC_DIR}/combase.cpp
    ${BC_DIR}/dllentry.cpp
    ${BC_DIR}/dllsetup.cpp
    ${BC_DIR}/mtype.cpp
    ${BC_DIR}/source.cpp
    ${BC_DIR}/winutil.cpp
    ${BC_DIR}/wxdebug.cpp
    ${BC_DIR}/wxlist.cpp
    ${BC_DIR}/wxutil.cpp
)
target_include_directories(baseclasses PUBLIC ${BC_DIR})
target_link_libraries(baseclasses PUBLIC
    winmm
    strmiids
    ole32
    oleaut32
    uuid
)

# ── SoftcamCore (the actual DirectShow filter + frame buffer) ──
set(SC_DIR ${CMAKE_SOURCE_DIR}/vendor/softcam/src/softcamcore)

add_library(softcamcore STATIC
    ${SC_DIR}/DShowSoftcam.cpp
    ${SC_DIR}/FrameBuffer.cpp
    ${SC_DIR}/Misc.cpp
    ${SC_DIR}/SenderAPI.cpp
    ${SC_DIR}/Watchdog.cpp
)
target_include_directories(softcamcore PUBLIC
    ${SC_DIR}
    ${CMAKE_SOURCE_DIR}/vendor/softcam/src
)
target_link_libraries(softcamcore PUBLIC baseclasses)

# ── Softcam DLL (the COM server / DirectShow filter) ──
set(SOFTCAM_DIR ${CMAKE_SOURCE_DIR}/vendor/softcam/src/softcam)

add_library(softcam SHARED
    ${SOFTCAM_DIR}/softcam.cpp
)
target_include_directories(softcam PUBLIC
    ${SOFTCAM_DIR}
    ${CMAKE_SOURCE_DIR}/vendor/softcam/src
)
target_link_libraries(softcam PUBLIC softcamcore baseclasses)

# .def file for exported symbols
set_target_properties(softcam PROPERTIES
    LINK_FLAGS "/DEF:${SOFTCAM_DIR}/softcam.def"
    OUTPUT_NAME "softcam"
)

# ── Installer tool (registers/unregisters the DLL) ──
add_executable(softcam-installer WIN32
    ${CMAKE_SOURCE_DIR}/vendor/softcam/examples/softcam_installer/softcam_installer.cpp
)
target_include_directories(softcam-installer PRIVATE
    ${CMAKE_SOURCE_DIR}/vendor/softcam/src
)

# Copy the header into a predictable place for Rust FFI
add_custom_command(TARGET softcam POST_BUILD
    COMMAND ${CMAKE_COMMAND} -E make_directory ${CMAKE_BINARY_DIR}/include
    COMMAND ${CMAKE_COMMAND} -E copy_if_different
        ${SOFTCAM_DIR}/softcam.h
        ${CMAKE_BINARY_DIR}/include/softcam.h
    COMMENT "Copying softcam.h for Rust FFI"
)