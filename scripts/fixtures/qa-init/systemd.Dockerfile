# Guest image for scripts/ci-qa-shutdown.sh that boots systemd as PID 1.
FROM ubuntu:24.04
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends systemd openssh-server \
    && rm -rf /var/lib/apt/lists/*
