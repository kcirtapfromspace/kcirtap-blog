FROM debian:trixie-slim AS build
RUN apt-get update && apt-get install -y --no-install-recommends clang lld git curl ca-certificates tzdata
ADD --checksum=sha256:668b100fa33ad18a6ecd06977bf758c0c24eccdcdf2ea8f813d37d83c7f483d9 \
    https://github.com/anomalyco/blood/releases/download/v0.0.24/blood-0.0.24-linux-arm64.tar.gz /tmp/blood.tar.gz
RUN mkdir /opt/blood && tar xzf /tmp/blood.tar.gz -C /opt/blood
# The cluster mixes several Arm boards, and not all have the newer instructions Blood assumes.
ENV PATH=/opt/blood:$PATH BLOOD_CPU=generic
WORKDIR /src
COPY package.blood package.lock ./
RUN blood pkg fetch
COPY . .
RUN blood test && blood build spotter.main -o /spotter

# glibc, root certificates and time zones, and nothing else.
FROM gcr.io/distroless/base-debian13
COPY --from=build /spotter /spotter
USER 65532
ENTRYPOINT ["/spotter"]
