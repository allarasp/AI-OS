# AI-OS build
#
#   make            build kernel, ESP image and bootable ISO
#   make run        boot the ISO in QEMU (window)
#   make test       headless boot test with screenshots (tools/harness.py)
#   make usb DEV=/dev/sdX   write the ISO to a USB stick (Linux host)
#   make deploy     hot-deploy the kernel to a paired AI-OS machine over the LAN

SHELL   := /bin/bash
CARGO   ?= $(shell command -v cargo || echo $(HOME)/.cargo/bin/cargo)
BUILD   := build
EFI     := kernel/target/x86_64-unknown-uefi/release/aios.efi
ESP     := $(BUILD)/esp.img
ISO     := $(BUILD)/aios.iso
OVMF_DIR ?= $(HOME)/.local/aios-tools/root/usr/share/OVMF

.PHONY: all kernel esp iso run test clean usb deploy persist

all: iso

kernel:
	cd kernel && AIOS_BUILD=$$(git describe --always --dirty 2>/dev/null || echo dev)-$$(date -u +%m%d.%H%M%S) $(CARGO) build --release

# hot-deploy the fresh kernel to a paired AI-OS machine (tools/aios pair <ip> first)
deploy: kernel
	python3 tools/aios deploy $(EFI)

# write the kernel to the paired machine's SSD and reboot into it
persist: kernel
	python3 tools/aios deploy --persist $(EFI)

$(BUILD):
	mkdir -p $(BUILD)

esp: kernel | $(BUILD)
	rm -f $(ESP)
	dd if=/dev/zero of=$(ESP) bs=1M count=48 status=none
	mformat -i $(ESP) -F -v AIOS-EFI ::
	mmd -i $(ESP) ::/EFI ::/EFI/BOOT ::/aios
	mcopy -i $(ESP) $(EFI) ::/EFI/BOOT/BOOTX64.EFI
	printf '# AI-OS configuration (key=value)\n# anthropic_key=sk-ant-...\n' > $(BUILD)/config
	@if [ -f config.local ]; then cat config.local >> $(BUILD)/config; fi
	mcopy -i $(ESP) $(BUILD)/config ::/aios/config

iso: esp
	rm -rf $(BUILD)/iso_root && mkdir -p $(BUILD)/iso_root
	cp README.md $(BUILD)/iso_root/README.txt
	cp $(ESP) $(BUILD)/iso_root/efi.img
	xorriso -as mkisofs -quiet -o $(ISO) -R -J -V AIOS \
		-e efi.img -no-emul-boot -isohybrid-gpt-basdat \
		$(BUILD)/iso_root
	@ls -la $(ISO)

run: iso
	cp -n $(OVMF_DIR)/OVMF_VARS_4M.fd $(BUILD)/vars.fd || true
	qemu-system-x86_64 -machine q35 -cpu max -m 2G -smp 4 \
		-drive if=pflash,format=raw,readonly=on,file=$(OVMF_DIR)/OVMF_CODE_4M.fd \
		-drive if=pflash,format=raw,file=$(BUILD)/vars.fd \
		-cdrom $(ISO) -serial stdio

test: iso
	python3 tools/harness.py --iso $(ISO) --out $(BUILD)/test

usb: iso
	@test -n "$(DEV)" || (echo "usage: make usb DEV=/dev/sdX" && exit 1)
	sudo dd if=$(ISO) of=$(DEV) bs=4M conv=fsync status=progress

clean:
	rm -rf $(BUILD)
	cd kernel && $(CARGO) clean
