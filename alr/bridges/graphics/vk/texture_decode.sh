#!/bin/sh
# Compiles texture_decode.comp into texture_decode.h (needs glslc from shaderc).
cd "$(dirname "$0")" || exit 1
{
    echo '// Made from texture_decode.comp by texture_decode.sh.'
    echo '#include <stdint.h>'
    echo 'static const uint32_t astc_shader[]='
    glslc -Os --target-env=vulkan1.0 -mfmt=c texture_decode.comp -o - || exit 1
    echo ';'
    echo 'static const uint32_t etc_shader[]='
    glslc -Os --target-env=vulkan1.0 -mfmt=c -DETC texture_decode.comp -o - || exit 1
    echo ';'
} > texture_decode.h.new && mv texture_decode.h.new texture_decode.h
