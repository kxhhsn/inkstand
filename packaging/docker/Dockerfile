# The version for servers as an image. The program is static and brings its own
# fonts, so there is nothing else in it. scripts/package_docker.sh lays out the
# files for each kind of processor; nothing is run while the image is built.
FROM scratch
ARG TARGETARCH
ARG VERSION
LABEL org.opencontainers.image.title="Inkstand" \
      org.opencontainers.image.description="Dashboard, apps and a voice assistant for e-paper displays" \
      org.opencontainers.image.source="https://github.com/kxhhsn/inkstand" \
      org.opencontainers.image.licenses="GPL-3.0-only" \
      org.opencontainers.image.version="${VERSION}"
COPY ${TARGETARCH}/ /
ENV INKSTAND_CONTAINER=1
WORKDIR /data
VOLUME /data
EXPOSE 8765/tcp 8765/udp
ENTRYPOINT ["/usr/local/bin/inkstand"]
CMD ["--server"]
