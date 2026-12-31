# Purpose:      Images that build and test the SDK, and run the service.
# Responsibilities: two images. The default one is for development: Debian 13
#               packages, the toolchain of rust-toolchain.toml and cargo-deny.
#               The "service" target holds aa-service, with wireless and FFmpeg, and
#               what it runs with.
# Does not own: the source code of the development image, which is mounted at
#               /work, the tools of the release checks, or the certificate and
#               key that the service needs.
# Dependencies: the debian:13 image, crates.io and the rustup download site.
# Consumer:     docker build, with the repository root as the context.
# Constraints:  holds no credential. Run the development image with the user ID
#               that owns the mounted checkout, or Git refuses to read it.
#               Every build needs BuildKit, for the cache mounts of the service:
#               the older builder runs that stage for the development image too.
# Schema:       https://docs.docker.com/reference/dockerfile/

FROM debian:13 AS dev

# libc6-dev-arm64-cross is what the ARM64 compiler needs to build C code. The
# GStreamer, SDL2 and FFmpeg packages build the adapters and run their tests;
# libclang-dev is for the FFmpeg bindings.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      build-essential ca-certificates gcc-aarch64-linux-gnu git \
      libc6-dev-arm64-cross rustup \
      pkg-config libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
      gstreamer1.0-plugins-base gstreamer1.0-plugins-bad gstreamer1.0-libav libsdl2-dev \
      libclang-dev libavcodec-dev libavformat-dev libavutil-dev libavdevice-dev \
 && rm -rf /var/lib/apt/lists/*

# The container runs as any user ID. Such a user has no home directory and must
# be able to write the toolchain and cargo directories (see chmod below).
ENV RUSTUP_HOME=/opt/rustup \
    CARGO_HOME=/opt/cargo \
    PATH=/opt/cargo/bin:$PATH \
    HOME=/tmp

# The first cargo command in a directory with the file installs that toolchain.
COPY rust-toolchain.toml /tmp/toolchain/
WORKDIR /tmp/toolchain
# The minimal profile leaves out the offline documentation. Permissions are set
# in the layer that writes the files, or the image would hold them twice.
RUN rustup set profile minimal \
 && cargo --version \
 && chmod -R a+rwX "$RUSTUP_HOME"

# cargo-deny needs a newer Rust than the pinned one; the newer one is removed
# again. 0.22.3 is the version recorded in docs/verification.md.
RUN rustup toolchain install stable --profile minimal \
 && CARGO_TARGET_DIR=/tmp/build cargo +stable install --locked cargo-deny@0.22.3 \
 && rustup toolchain uninstall stable \
 && rm -rf /tmp/build /tmp/toolchain "$CARGO_HOME/registry" \
 && chmod -R a+rwX "$CARGO_HOME"

# Kept apart from the host's build output, which uses other system libraries.
ENV CARGO_TARGET_DIR=/work/target/docker

WORKDIR /work
CMD ["sh", "scripts/ci.sh"]

# The service is built from a copy of the source, not from a mounted checkout.
FROM dev AS build
COPY . /src
WORKDIR /src
# The caches outlive the image, so a change to the source does not compile the
# dependencies again. They are shared by every checkout, and cargo compares file
# times: without touch, an older checkout would get the binary of a newer one.
# The binary is copied out, as a later stage cannot read a cache. "locked" keeps
# another build from replacing it before the copy. The id names the base image,
# so that a new one does not reuse output built against old system libraries.
RUN --mount=type=cache,target=/opt/cargo/registry \
    --mount=type=cache,id=aa-target-debian13,target=/tmp/target,sharing=locked \
    find crates -exec touch {} + \
 && CARGO_TARGET_DIR=/tmp/target cargo build --release --locked -p aa-service --features wireless,ffmpeg \
 && cp /tmp/target/release/aa-service /tmp/

# The plugins decode the video and reach a PulseAudio or ALSA sound device. The
# FFmpeg libraries do the same for --media ffmpeg.
FROM debian:13 AS service
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
      gstreamer1.0-libav gstreamer1.0-pulseaudio gstreamer1.0-alsa libsdl2-2.0-0 \
      libavcodec61 libavformat61 libavutil59 libavdevice61 \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /tmp/aa-service /usr/local/bin/
# Any user ID may run it, and GStreamer writes its plugin list under HOME.
ENV HOME=/tmp
ENTRYPOINT ["aa-service"]

# Last, so that a build without --target gives the development image.
FROM dev
