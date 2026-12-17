cmake_minimum_required(VERSION 3.16)
project(legacy-qnx7-app C)

# MIGRATE-LIBC-004: explicit -lc linker flag
set(LEGACY_LIBS -lc)

# MIGRATE-AUD-001: deva-ctrl-* legacy audio driver name
set(AUDIO_DRIVER deva-ctrl-ac97.so)

# MIGRATE-AUD-003: io-audio legacy configuration block
set(AUDIO_OPTS "io-audio dev=1 rate=48000 channels=2")

# MIGRATE-DRV-005: devnp-* reference in build logic
set(NIC_MODULE devnp-e1000.so)

add_executable(legacy-qnx7-app src/legacy.c src/interrupts_a.c src/interrupts_b.c)
target_link_libraries(legacy-qnx7-app PRIVATE ${LEGACY_LIBS})
