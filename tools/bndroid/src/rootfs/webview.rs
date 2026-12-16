//! Optional WebView provider for the pinned arm64 SDK. APKs stay in the
//! per-boot read-only archive, with no emulated Android device or host mount.
use super::{Catalog, MIB};
use crate::{
    digest,
    sdk_image::originals::{Source, dump, image},
};
use anyhow::{Result, ensure};
use flate2::read::GzDecoder;
use serde_json::{Value, json};
use std::{io::Read, path::Path};

const ORIGIN: &str = "99a1987edb6714ea7cdd8a43d0c8ed691097788bbfa94294c9693e5fd58fe9ef";
struct Input {
    source: Source,
    destination: &'static str,
    unpack: Option<(usize, &'static str)>,
}
const FILES: [Input; 4] = [
    Input {
        source: Source {
            component: "",
            partition: "system",
            member: "/system/lib64/libwebviewchromium_plat_support.so",
            expected: "0da7cb31837ed7c9c4cb534f01c8c588e47cd42eedec1ddab4637a4bdf3c6eb9",
            limit: MIB as u64,
        },
        destination: "system/lib64/libwebviewchromium_plat_support.so",
        unpack: None,
    },
    Input {
        source: Source {
            component: "",
            partition: "system",
            member: "/system/lib64/libwebviewchromium_loader.so",
            expected: "a0b5af009e4a404b89d931d933b6c1a87d44d09af97edc1f8416e8f1d3e37034",
            limit: MIB as u64,
        },
        destination: "system/lib64/libwebviewchromium_loader.so",
        unpack: None,
    },
    Input {
        source: Source {
            component: "",
            partition: "product",
            member: "/app/WebViewGoogle/WebViewGoogle.apk.gz",
            expected: "737b58dbd7f46c0636180edf3fdc9958464e17e930485723f1572f966eed845f",
            limit: 48 * MIB as u64,
        },
        destination: "system/app/WebViewGoogle/WebViewGoogle.apk",
        unpack: Some((
            79349012,
            "25265ac27d6c4632693be95a47c3c761925ec4300511980069a0d2d85b2b89c5",
        )),
    },
    Input {
        source: Source {
            component: "",
            partition: "product",
            member: "/app/TrichromeLibrary/TrichromeLibrary.apk.gz",
            expected: "5fe1b01b908ae066eda07739dae4f1d01575dd77f920c057d644632d0c349c8b",
            limit: 64 * MIB as u64,
        },
        destination: "system/app/TrichromeLibrary/TrichromeLibrary.apk",
        unpack: Some((
            155935602,
            "ac7511d0519499abc70a73b2fac25d8d947406f74a3a103c511b854ae1eebbff",
        )),
    },
];
pub(super) fn available(record: &Value) -> bool {
    record["source"]["apk"]["source_image_sha256"] == ORIGIN && dump().is_file() && image().is_ok()
}

pub(super) fn add(tree: &mut Catalog, record: &mut Value, dir: &Path) -> Result<()> {
    ensure!(
        record["source"]["apk"]["source_image_sha256"] == ORIGIN,
        "WebView requires the matching Android 36.1 factory image"
    );
    let disk = image()?;
    let tool = dump();
    let mut entries = json!({});
    for input in FILES {
        let mut bytes = input.source.extract(&disk, &tool, dir)?;
        let hash = if let Some((size, hash)) = input.unpack {
            let mut decoded = Vec::with_capacity(size + 1);
            GzDecoder::new(&bytes[..])
                .take(size as u64 + 1)
                .read_to_end(&mut decoded)?;
            ensure!(
                decoded.len() == size && digest(&decoded) == hash,
                "WebView APK identity mismatch"
            );
            bytes = decoded;
            hash
        } else {
            input.source.expected
        };
        entries[input.destination] =
            json!({"source":input.source.member,"sha256":hash,"size":bytes.len()});
        tree.add(input.destination, bytes)?;
    }
    // Chromium must never allocate a writable executable page. The command
    // line is immutable, included in the boot identity, and has no host input.
    tree.add(
        "data/local/tmp/webview-command-line",
        b"webview --js-flags=--jitless\n".to_vec(),
    )?;
    record["webview"] = json!({"files":entries,"source_image_sha256":ORIGIN,"jitless":true});
    Ok(())
}
