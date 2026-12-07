# Batch B notes

All 6 items done. Worker compiled with clang-cl+Ninja against MeshCore 75b04ef (checkout in scratchpad); not run.
Rerun: cargo test -p maarse-host meshcore; cmake -S tools/meshcore-host -B <dir> -G Ninja -DMESHCORE_DIR=<checkout> -DCMAKE_C_COMPILER=clang-cl -DCMAKE_CXX_COMPILER=clang-cl
