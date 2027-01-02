# Where the Linux packages of the `ferry` command are built
# (scripts/cli/package.sh). Nothing of it is shipped.
#
# An old system on purpose: a program runs where the C library is as new as
# the one it was linked with, or newer. This one's is 2.31, of 2020. Linking
# the library in (musl) would run anywhere, but it finds no `nas.local`:
# those names come from the system's own resolver.
#
# Either processor builds for both, without emulation.
FROM ubuntu:20.04
RUN case "$(dpkg --print-architecture)" in arm64) other=x86-64 ;; *) other=aarch64 ;; esac \
    && apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -qq -y --no-install-recommends \
    ca-certificates curl cmake make git python3 \
    gcc-10 g++-10 \
    "gcc-10-$other-linux-gnu" "g++-10-$other-linux-gnu" \
    && rm -rf /var/lib/apt/lists/*
# A plain `cc` for the build scripts, and one name for each target.
RUN ln -s /usr/bin/gcc-10 /usr/local/bin/cc && ln -s /usr/bin/g++-10 /usr/local/bin/c++
ARG RUST
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/usr/local/bin:/usr/bin:/bin
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y -q --no-modify-path --profile minimal --default-toolchain "$RUST" \
    && rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu \
    && chmod -R a+rwX /opt
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc-10 \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc-10 CXX_x86_64_unknown_linux_gnu=x86_64-linux-gnu-g++-10 \
    AR_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc-ar-10 \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc-10 \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc-10 CXX_aarch64_unknown_linux_gnu=aarch64-linux-gnu-g++-10 \
    AR_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc-ar-10
WORKDIR /src
