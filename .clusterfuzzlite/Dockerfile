# ClusterFuzzLite's build image (v1.3.2): OSS-Fuzz's Rust builder, pinned. Dependabot keeps it
# current (dependabot.yml, docker).
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:d00c92d66544aff1f020219c68ea9c5fabfd1dce786b4a7fefe1a3672d14ebff
COPY . $SRC/archtoys
WORKDIR $SRC/archtoys
COPY .clusterfuzzlite/build.sh $SRC/
