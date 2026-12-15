use core::fmt;
use core::hint::spin_loop;
use core::ptr::{read_volatile, write_volatile};

use bndroid_kernel::fdt::board::PL011 as UART0_BASE;
use core::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enable() {
    ENABLED.store(true, Ordering::Release);
}
const DATA_REGISTER: usize = 0x00;
const FLAG_REGISTER: usize = 0x18;
const FLAG_TX_FIFO_FULL: u32 = 1 << 5;

pub struct Uart;

impl Uart {
    #[cfg(feature = "linux-abi-runtime")]
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
    }

    fn write_byte(&mut self, byte: u8) {
        if !ENABLED.load(Ordering::Acquire) {
            return;
        }
        let flags = (UART0_BASE + FLAG_REGISTER) as *const u32;
        for _ in 0..65536 {
            if unsafe { read_volatile(flags) } & FLAG_TX_FIFO_FULL == 0 {
                unsafe { write_volatile((UART0_BASE + DATA_REGISTER) as *mut u32, byte as u32) };
                return;
            }
            spin_loop();
        }
        ENABLED.store(false, Ordering::Release);
    }
}

impl fmt::Write for Uart {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        for byte in value.bytes() {
            if byte == b'\n' {
                self.write_byte(b'\r');
            }
            self.write_byte(byte);
        }
        Ok(())
    }
}
