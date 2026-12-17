cmake_minimum_required(VERSION 3.16)
project(fixture-app C CXX)

# --- Planted build-system violations (see ../fixture-manifest.md) ---
# Rule 36: pkg-config style injected library cluster.
set(PKG_LIBS "-lpthread -lrt")
# Rule 2/3/4: legacy link flags that do not exist as separate QNX libraries.
set(LEGACY_LIBS -lpthread -lrt -ldl)

find_package(Threads REQUIRED)
find_package(PkgConfig)
pkg_check_modules(OPENSSL openssl)

add_executable(fixture-app
    src/main.c
    src/net.c
    src/platform.c
)
target_include_directories(fixture-app PRIVATE include)
target_link_libraries(fixture-app PRIVATE Threads::Threads ${LEGACY_LIBS} ${PKG_LIBS})
