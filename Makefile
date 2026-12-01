# INIT=hello (default) or INIT=runtime selects the binary packed as /init.
# With INIT=runtime, APP=hello (default) | tcp-echo | web-api selects the app it runs.
.PHONY: build image run test lint clean

build image:
	image/build.sh

run:
	scripts/run.sh

test:
	scripts/test.sh

lint:
	@set -e; for m in image/hello runtime apps/hello apps/tcp-echo apps/web-api; do \
		echo "== lint $$m"; \
		cargo fmt --check --manifest-path $$m/Cargo.toml --all; \
		cargo clippy --manifest-path $$m/Cargo.toml --all-targets -- -D warnings; \
	done

clean:
	rm -rf build image/hello/target runtime/target kernel/asterinas/target
