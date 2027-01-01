# ClusterFuzzLite's build image (v1.3.2): OSS-Fuzz's Rust builder, pinned. Dependabot keeps it
# current (dependabot.yml, docker).
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:b8b9f2da8f7e1a987ab1360e952c0a15caf63e028aa5603a6c335acce298a406
COPY . $SRC/archtoys
WORKDIR $SRC/archtoys
COPY .clusterfuzzlite/build.sh $SRC/
