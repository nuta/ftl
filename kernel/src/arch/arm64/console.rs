use core::hint::spin_loop;
use core::ptr;

use ftl_utils::spinlock::SpinLock;

use super::gic;
use super::gic::IntId;
use super::gic::TriggerMode;
use super::paddr2vaddr;
use crate::address::PAddr;
use crate::address::VAddr;

const UART_DR: usize = 0x00;
const UART_FR: usize = 0x18;
const UART_LCR_H: usize = 0x2c;
const UART_CR: usize = 0x30;
const UART_IMSC: usize = 0x38;
const UART_ICR: usize = 0x44;
const INT_RX: u32 = 1 << 4;
const INT_RT: u32 = 1 << 6;
const FR_RXFE: u32 = 1 << 4;
const FR_TXFF: u32 = 1 << 5;

pub(super) static CONSOLE: SpinLock<Option<Pl011>> = SpinLock::new(None);

/// PL011 UART device driver.
///
/// <https://developer.arm.com/documentation/ddi0183/latest/>
pub(super) struct Pl011 {
    vaddr: VAddr,
    intid: IntId,
}

impl Pl011 {
    fn init(base: PAddr, intid: IntId) -> Self {
        let uart = Self {
            vaddr: paddr2vaddr(base),
            intid,
        };

        // Disable the UART while configuring it.
        uart.write_reg(UART_CR, 0);
        // 8N1 (8 data bits, no parity, 1 stop bit). FIFOs disabled.
        uart.write_reg(UART_LCR_H, 0b11 << 5);
        // Enable the UART, TX, and RX.
        uart.write_reg(UART_CR, (1 << 0) | (1 << 8) | (1 << 9));
        // Clear pending interrupts, and enable receive interrupts.
        uart.write_reg(UART_ICR, 0x7ff);

        // Drain the RX buffer.
        while uart.getchar().is_some() {
            // Do nothing. Ignore characters.
        }

        uart.write_reg(UART_IMSC, INT_RX | INT_RT);

        gic::enable(intid, TriggerMode::Level);
        uart
    }

    fn read_reg(&self, offset: usize) -> u32 {
        let vaddr = self.vaddr.as_usize() + offset;
        unsafe { ptr::read_volatile(vaddr as *const u32) }
    }

    fn write_reg(&self, offset: usize, value: u32) {
        let vaddr = self.vaddr.as_usize() + offset;
        unsafe { ptr::write_volatile(vaddr as *mut u32, value) };
    }

    fn putchar(&self, c: u8) {
        while self.read_reg(UART_FR) & FR_TXFF != 0 {
            spin_loop();
        }

        self.write_reg(UART_DR, c as u32);
    }

    fn getchar(&self) -> Option<u8> {
        if self.read_reg(UART_FR) & FR_RXFE != 0 {
            return None;
        }

        Some(self.read_reg(UART_DR) as u8)
    }

    pub fn intid(&self) -> IntId {
        self.intid
    }

    pub fn acknowledge_interrupt(&self) {
        self.write_reg(UART_ICR, 0x7ff);
    }
}

pub fn console_write(bytes: &[u8]) {
    let console = CONSOLE.lock();
    let Some(uart) = console.as_ref() else {
        return;
    };

    for byte in bytes {
        if *byte == b'\n' {
            uart.putchar(b'\r');
        }

        uart.putchar(*byte);
    }
}

pub fn console_read(bytes: &mut [u8]) -> usize {
    let console = CONSOLE.lock();
    let Some(uart) = console.as_ref() else {
        return 0;
    };

    let mut n = 0;
    while n < bytes.len() {
        let Some(byte) = uart.getchar() else {
            break;
        };

        bytes[n] = byte;
        n += 1;
    }

    n
}

pub(super) fn init(base: PAddr, intid: IntId) {
    let uart = Pl011::init(base, intid);
    *CONSOLE.lock() = Some(uart);
}
