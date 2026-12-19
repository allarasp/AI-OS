//! AI-OS inference and training engine.
//!
//! `no_std` + `alloc` so the same code runs inside the kernel (on the AI
//! cores) and on a development host (tests, benchmarks against llama.cpp).
//! The host passes a thread pool; the kernel passes its AP worker pool.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod kbench;
pub mod cpu;
pub mod f16;
pub mod gguf;
pub mod pool;
pub mod tensor;
pub mod kernels;
pub mod kquant;
pub mod reflex;
pub mod tokenizer;
pub mod qwen3;
pub mod sampler;
pub mod chat;
pub mod synth;
pub mod train;
pub mod learn;
pub mod memory;
pub mod json;
pub mod exam;
pub mod juhan;
pub mod spec;
pub mod skill;
pub mod practice;
pub mod jengine;
pub mod kpack;
