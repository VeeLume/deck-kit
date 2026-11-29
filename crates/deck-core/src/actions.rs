//! Platform-neutral action identity.

/// Compile-time helper (NOT a supertrait) for type-safe targeting and factories.
///
/// Each platform crate defines its own `Action` trait; this only carries the id,
/// so the bus can target "all instances of action type `A`" without knowing the platform.
pub trait ActionStatic {
    const ID: &'static str;
}
