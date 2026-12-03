# INIT=hello (default), INIT=runtime, INIT=drm (DRM probe) or INIT=fb (KMS test pattern; BOOT=uefi for the UEFI boot) or INIT=input (input event probe) selects the binary packed as /init.
# With INIT=runtime, APP=hello (default) | tcp-echo | web-api | line-echo selects the app it runs.
.PHONY: build image run test lint clean kernel-src patches

build image:
	image/build.sh

run:
	scripts/run.sh

test:
	scripts/test.sh

# kernel/patches/*.patch on top of the kernel/asterinas submodule: see docs/KERNEL_PATCHES.md.
kernel-src:
	scripts/kernel-patches.sh prepare

patches:
	scripts/kernel-patches.sh export

lint:
	@set -e; for m in image/hello image/drm-probe image/fb-demo image/input-probe runtime apps/hello apps/tcp-echo apps/web-api apps/line-echo; do \
		echo "== lint $$m"; \
		cargo fmt --check --manifest-path $$m/Cargo.toml --all; \
		cargo clippy --manifest-path $$m/Cargo.toml --all-targets -- -D warnings; \
	done

clean:
	rm -rf build image/hello/target image/drm-probe/target image/fb-demo/target image/input-probe/target runtime/target kernel/asterinas/target
	-git -C kernel/asterinas worktree prune
