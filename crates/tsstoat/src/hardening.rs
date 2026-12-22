//! Protection of the process memory.

/// Forbids core dumps, which would write keys and messages to the disk (I7).
/// On Linux, this also stops other programs of the same user from reading the
/// memory of the process.
///
/// Windows has no safe interface for this, so nothing is done there.
#[cfg(unix)]
pub fn disable_core_dumps() -> std::io::Result<()> {
    use rustix::process::{Resource, Rlimit, setrlimit};
    setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )?;
    #[cfg(target_os = "linux")]
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable)?;
    Ok(())
}

#[cfg(not(unix))]
pub fn disable_core_dumps() -> std::io::Result<()> {
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn i7_core_dumps_are_disabled() {
        use rustix::process::{DumpableBehavior, Resource, dumpable_behavior, getrlimit};
        super::disable_core_dumps().unwrap();
        assert_eq!(getrlimit(Resource::Core).maximum, Some(0));
        assert_eq!(dumpable_behavior().unwrap(), DumpableBehavior::NotDumpable);
    }
}
