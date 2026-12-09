//! AI-OS Wi-Fi, the hardware-independent part: IEEE 802.11 frames and the
//! WPA2-Personal supplicant (PSK, 4-way and group key handshakes). The
//! driver (kernel, Intel iwlwifi "mvm" firmware interface) moves frames and
//! installs the keys this crate derives; encryption of data frames (CCMP)
//! is done by the card.
#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod crypto;
pub mod eapol;
pub mod frames;
pub mod supplicant;
