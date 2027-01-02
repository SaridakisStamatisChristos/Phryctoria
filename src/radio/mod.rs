//! The VHF and UHF link: mesh frames over ordinary voice radios.
//!
//! It carries the same signed and sealed messages as the LoRa mesh, slowly but
//! over tens of kilometres from a hill. Nothing here touches a device.

pub mod ax25;
pub mod kiss;
pub mod modem;
mod rs;
