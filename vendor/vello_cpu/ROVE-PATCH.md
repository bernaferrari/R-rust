# Vello CPU 0.2.0

This directory contains the published Vello CPU 0.2.0 library at upstream
revision `7073a85d61ee099d1d3595651ddf92302b074348`. The original licenses
are included.

Low-precision solid fill and pixel transfer accept byte-aligned scratch
buffers. The renderer still uses the word fill and SIMD pixel transfer
when the scratch buffer has the required alignment. Published example
programs are omitted.

[Upstream source](https://github.com/linebender/vello/tree/7073a85d61ee099d1d3595651ddf92302b074348/sparse_strips/vello_cpu)
