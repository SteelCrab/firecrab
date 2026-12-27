# Guest image for scripts/ci-qa-shutdown.sh that boots systemd as PID 1. The sudo
# is for scripts/ci-qa-shell.py: an import drops the set-user-ID bit of programs
# that come with the image.
FROM ubuntu:24.04
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends systemd openssh-server sudo \
    && rm -rf /var/lib/apt/lists/*
