[image]
procnto -v
io-pkt -ptcpip -d e1000
devnp-e1000.so
deva-ctrl-ac97.so
io-audio dev=ac97 rate=44100 channels=2
slogger &
ifconfig en0 up
