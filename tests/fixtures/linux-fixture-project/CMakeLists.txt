cmake_minimum_required(VERSION 3.16)
project(fixture-app C CXX)

# --- Planted build-system violations (see ../fixture-manifest.md) ---
# Rules 2/3/4 + 36: legacy link flags on the target_link_libraries
# line (-lpthread/-lrt/-ldl do not exist as separate QNX libraries;
# the adjacent -lpthread -lrt pair is the pkg-config cluster).

find_package(Threads REQUIRED)
find_package(PkgConfig)
pkg_check_modules(OPENSSL openssl)

add_executable(fixture-app
    src/main.c
    src/net.c
    src/platform.c
)
target_include_directories(fixture-app PRIVATE include)
target_link_libraries(fixture-app PRIVATE Threads::Threads -lpthread -lrt -ldl)
