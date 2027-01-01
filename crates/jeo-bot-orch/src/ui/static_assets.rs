//! Embedded images and installable-app files (web app manifest and service worker).
//!
//! Everything here is public: these files are served without a login, so nothing in this
//! module may depend on the bot home, the session or the request.

use jeo_bot_policy::sha256_hex;
use std::sync::OnceLock;

const PNG: &str = "image/png";
const WEBP: &str = "image/webp";

pub(crate) const MANIFEST: &str = include_str!("../../assets/manifest.webmanifest");
pub(crate) const SERVICE_WORKER: &str = include_str!("../../assets/sw.js");
/// Replaced in `sw.js` by a hash of the shell, so a new release is a new worker and a new cache.
const SHELL_VERSION_PLACEHOLDER: &str = "__JBS_SHELL_VERSION__";

/// `(path, content type, bytes)`. An exact match on this list is the only way to reach a file.
const IMAGES: &[(&str, &str, &[u8])] = &[
    (
        "/assets/icons/apple-touch-icon.png",
        PNG,
        include_bytes!("../../assets/icons/apple-touch-icon.png"),
    ),
    (
        "/assets/icons/favicon-32.png",
        PNG,
        include_bytes!("../../assets/icons/favicon-32.png"),
    ),
    (
        "/assets/icons/icon-192.png",
        PNG,
        include_bytes!("../../assets/icons/icon-192.png"),
    ),
    (
        "/assets/icons/icon-512.png",
        PNG,
        include_bytes!("../../assets/icons/icon-512.png"),
    ),
    (
        "/assets/icons/icon-maskable-512.png",
        PNG,
        include_bytes!("../../assets/icons/icon-maskable-512.png"),
    ),
    (
        "/assets/art/hello.webp",
        WEBP,
        include_bytes!("../../assets/art/hello.webp"),
    ),
    (
        "/assets/art/sleep.webp",
        WEBP,
        include_bytes!("../../assets/art/sleep.webp"),
    ),
    (
        "/assets/art/phone.webp",
        WEBP,
        include_bytes!("../../assets/art/phone.webp"),
    ),
    (
        "/assets/art/chatroom.webp",
        WEBP,
        include_bytes!("../../assets/art/chatroom.webp"),
    ),
    (
        "/assets/art/team.webp",
        WEBP,
        include_bytes!("../../assets/art/team.webp"),
    ),
    (
        "/assets/avatars/jeo.webp",
        WEBP,
        include_bytes!("../../assets/avatars/jeo.webp"),
    ),
    (
        "/assets/avatars/nubi.webp",
        WEBP,
        include_bytes!("../../assets/avatars/nubi.webp"),
    ),
    (
        "/assets/avatars/dalkak.webp",
        WEBP,
        include_bytes!("../../assets/avatars/dalkak.webp"),
    ),
    (
        "/assets/avatars/kkom.webp",
        WEBP,
        include_bytes!("../../assets/avatars/kkom.webp"),
    ),
    (
        "/assets/avatars/tok.webp",
        WEBP,
        include_bytes!("../../assets/avatars/tok.webp"),
    ),
    (
        "/assets/avatars/jaekkak.webp",
        WEBP,
        include_bytes!("../../assets/avatars/jaekkak.webp"),
    ),
    (
        "/assets/avatars/memo.webp",
        WEBP,
        include_bytes!("../../assets/avatars/memo.webp"),
    ),
    (
        "/assets/avatars/pixel.webp",
        WEBP,
        include_bytes!("../../assets/avatars/pixel.webp"),
    ),
    (
        "/assets/mascot/mascot-idle.png",
        PNG,
        include_bytes!("../../assets/mascot/mascot-idle.png"),
    ),
    (
        "/assets/mascot/mascot-thinking.png",
        PNG,
        include_bytes!("../../assets/mascot/mascot-thinking.png"),
    ),
    (
        "/assets/mascot/mascot-responding-1.png",
        PNG,
        include_bytes!("../../assets/mascot/mascot-responding-1.png"),
    ),
    (
        "/assets/mascot/mascot-responding-2.png",
        PNG,
        include_bytes!("../../assets/mascot/mascot-responding-2.png"),
    ),
    (
        "/assets/mascot/mascot-sprite-strip.png",
        PNG,
        include_bytes!("../../assets/mascot/mascot-sprite-strip.png"),
    ),
];

/// Content type and body of an embedded file, or `None` when `path` is not on the list.
pub(crate) fn lookup(path: &str) -> Option<(&'static str, &'static [u8])> {
    match path {
        "/manifest.webmanifest" => Some((
            "application/manifest+json; charset=utf-8",
            MANIFEST.as_bytes(),
        )),
        "/sw.js" => Some((
            "application/javascript; charset=utf-8",
            service_worker().as_bytes(),
        )),
        _ => IMAGES
            .iter()
            .find(|(p, _, _)| *p == path)
            .map(|(_, content_type, body)| (*content_type, *body)),
    }
}

fn service_worker() -> &'static str {
    static RENDERED: OnceLock<String> = OnceLock::new();
    RENDERED.get_or_init(|| SERVICE_WORKER.replace(SHELL_VERSION_PLACEHOLDER, shell_version()))
}

/// First 16 hex digits of a hash over every file the service worker may store.
pub(crate) fn shell_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let mut digests = String::new();
        for body in [
            super::UI_INDEX_HTML.as_bytes(),
            super::UI_APP_CSS.as_bytes(),
            super::UI_APP_JS.as_bytes(),
            MANIFEST.as_bytes(),
            SERVICE_WORKER.as_bytes(),
        ]
        .into_iter()
        .chain(IMAGES.iter().map(|(_, _, body)| *body))
        {
            digests.push_str(&sha256_hex(body));
        }
        sha256_hex(digests.as_bytes())[..16].to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_types::BOT_AVATAR_IDS;

    #[test]
    fn avatars_follow_the_strict_allow_list() {
        for id in BOT_AVATAR_IDS {
            let (content_type, body) =
                lookup(&format!("/assets/avatars/{id}.webp")).unwrap_or_else(|| panic!("{id}"));
            assert_eq!(content_type, WEBP);
            assert_eq!(&body[..4], b"RIFF", "{id}");
            assert_eq!(&body[8..12], b"WEBP", "{id}");
        }
        let served = IMAGES
            .iter()
            .filter(|(p, _, _)| p.starts_with("/assets/avatars/"))
            .count();
        assert_eq!(served, BOT_AVATAR_IDS.len());
        for bad in [
            "/assets/avatars/",
            "/assets/avatars/evil.webp",
            "/assets/avatars/jeo.png",
            "/assets/avatars/JEO.webp",
            "/assets/avatars/../app.js",
            "/assets/avatars/jeo.webp/",
            "/assets/icons/",
            "/sw.js.map",
        ] {
            assert!(lookup(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn manifest_describes_an_installable_app_with_existing_icons() {
        let manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
        assert_eq!(manifest["start_url"], "/");
        assert_eq!(manifest["scope"], "/");
        assert_eq!(manifest["display"], "standalone");
        let icons = manifest["icons"].as_array().unwrap();
        for (size, purpose) in [
            ("192x192", "any"),
            ("512x512", "any"),
            ("512x512", "maskable"),
        ] {
            let icon = icons
                .iter()
                .find(|i| i["sizes"] == size && i["purpose"] == purpose)
                .unwrap_or_else(|| panic!("{size} {purpose} icon"));
            let (content_type, body) = lookup(icon["src"].as_str().unwrap()).unwrap();
            assert_eq!(content_type, icon["type"].as_str().unwrap());
            let side = u32::from_be_bytes(body[16..20].try_into().unwrap());
            assert_eq!(size, format!("{side}x{side}"));
        }
    }

    #[test]
    fn service_worker_is_versioned_and_only_names_files_that_exist() {
        let sw = service_worker();
        assert!(!sw.contains(SHELL_VERSION_PLACEHOLDER));
        assert!(sw.contains(shell_version()));
        let list = sw.split("const SHELL = [").nth(1).unwrap();
        let list = list.split("];").next().unwrap();
        let mut entries = 0;
        for path in list.split('"').skip(1).step_by(2) {
            entries += 1;
            assert!(!path.starts_with("/api"), "{path}");
            assert!(
                path == "/"
                    || path == "/assets/app.css"
                    || path == "/assets/app.js"
                    || lookup(path).is_some(),
                "sw.js names a file that is not served: {path}"
            );
        }
        assert!(entries > 10, "{entries}");
    }

    #[test]
    fn mascot_sprites_are_served_as_png() {
        for name in [
            "mascot-idle.png",
            "mascot-thinking.png",
            "mascot-responding-1.png",
            "mascot-responding-2.png",
            "mascot-sprite-strip.png",
        ] {
            let path = format!("/assets/mascot/{name}");
            let (content_type, body) = lookup(&path).unwrap_or_else(|| panic!("{path}"));
            assert_eq!(content_type, PNG);
            assert_eq!(&body[..8], b"\x89PNG\r\n\x1a\n", "{path}");
        }
        assert!(lookup("/assets/mascot/mascot-qa-preview.png").is_none());
    }
}
