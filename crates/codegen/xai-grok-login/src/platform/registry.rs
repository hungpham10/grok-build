//! The set of platforms this build knows about.
//!
//! One line per platform. Everything else in the codebase iterates this list.

use super::Platform;
use super::chatgpt::ChatGptPlatform;
use super::grok::GrokPlatform;

static GROK_PLATFORM: GrokPlatform = GrokPlatform;
static CHATGPT_PLATFORM: ChatGptPlatform = ChatGptPlatform;

/// Every platform compiled into this build, in display order.
pub fn builtin_platforms() -> &'static [&'static dyn Platform] {
    static PLATFORMS: [&dyn Platform; 2] = [&GROK_PLATFORM, &CHATGPT_PLATFORM];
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
    fn registry_lists_every_builtin_platform() {
        for id in ids() {
            let platform = get(id).expect("every listed id resolves");
            assert_eq!(
                platform.id(),
                id,
                "registry id must match the platform's own id"
            );
        }
        assert!(ids().contains(&"grok"));
        assert!(ids().contains(&"chatgpt"));
        assert!(get("nope").is_none());
    }
}
