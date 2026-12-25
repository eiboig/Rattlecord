# scripts/package.sh fills dist/, since the Rattle compiler takes hours to build. Both programs are static,
# and Discord's certificate roots are in the edge, so the image needs nothing else.
#
# For your own bot, start from this image: FROM rattlecord, and then COPY your-bot /core.
FROM scratch
COPY rattlecord-edge /rattlecord-edge
COPY slash_bot /core
COPY LICENSES.txt /LICENSES.txt
USER 65534:65534
ENTRYPOINT ["/rattlecord-edge", "/core"]
