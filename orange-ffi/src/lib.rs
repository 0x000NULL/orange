//! CORE-ABI for the apps (`..\ios\docs\CORE-ABI.md`); M7. Only the version for now.

/// CORE-ABI major version.
#[unsafe(no_mangle)]
pub extern "C" fn fb_orange_abi_version() -> u32 {
    1
}
