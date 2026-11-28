//! The set of platforms this build knows about.
//!
//! One line per platform. Everything else in the codebase iterates this list.

use super::Platform;
use super::grok::GrokPlatform;

static GROK_PLATFORM: GrokPlatform = GrokPlatform;

/// Every platform compiled into this build, in display order.
pub fn builtin_platforms() -> &'static [&'static dyn Platform] {
    static PLATFORMS: [&dyn Platform; 1] = [&GROK_PLATFORM];
    &PLATFORMS
}

/// Look up a platform by its CLI id.
pub fn get(id: &str) -> Option<&'static dyn Platform> {
    builtin_platforms().iter().copied().find(|p| p.id() == id)
}

/// Valid ids, for error messages and help text.
pub fn ids() -> Vec<&'static str> {
    builtin_platforms().iter().map(|p| p.id()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_lists_grok() {
        assert!(ids().contains(&"grok"));
        assert!(get("grok").is_some());
        assert!(get("nope").is_none());
    }
}
