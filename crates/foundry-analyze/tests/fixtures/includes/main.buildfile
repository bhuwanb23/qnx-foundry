%include "a.buildfile"

[+script]
slogger2 -b 1k &
waitfor /dev/slog2
random
pipe
io-sock
ksh
