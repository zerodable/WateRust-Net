#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]

#[cfg(not(epanet_stub))]
include!(concat!(env!("OUT_DIR"), "/bindings.rs"));

#[cfg(epanet_stub)]
pub type EN_Project = *mut core::ffi::c_void;
