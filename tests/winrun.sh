#!/bin/bash
# Run a Windows program under Wine with a clean environment
exec env -i HOME=/root PATH=/usr/bin:/bin LANG=C.UTF-8 LC_ALL=C.UTF-8 DISPLAY="$DISPLAY" LIBGL_ALWAYS_SOFTWARE=1 WINESERVER=/usr/lib/wine/wineserver64 WINELOADER=/usr/lib/wine/wine64 WINEDEBUG=${WINEDEBUG:--all} WINEPREFIX=/home/claude/work/wp4 /usr/lib/wine/wine64 "$@"
