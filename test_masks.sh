sed -i 's/unsafe { idt::PICS.lock().initialize() };/unsafe { let mut pics = idt::PICS.lock(); pics.initialize(); pics.write_masks(0, 0); };/' kernel/src/arch/mod.rs
source ~/.cargo/env && ./run.sh
