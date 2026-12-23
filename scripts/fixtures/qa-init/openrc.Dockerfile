# Guest image for scripts/ci-qa-shutdown.sh that boots OpenRC.
FROM alpine:3.21
RUN apk add --no-cache openrc openssh
