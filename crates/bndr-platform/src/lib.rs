#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

pub mod fdt;
pub mod gic;

pub const PAGE_SIZE: usize = 4096;
