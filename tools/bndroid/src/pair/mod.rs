//! Replay the task carousel, draft, clipboard and attachment assertions on
//! a frozen set of captures. Nothing here injects input or launches a guest.
mod capture;
mod editor;
mod handoff;

use anyhow::{Context, Result, ensure};
use capture::Frame;
use editor::lines;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Deserialize)]
pub struct Evidence {
    screenshots: BTreeMap<String, String>,
    #[serde(default)]
    fresh_cards: bool,
    package: Package,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Package {
    pair_demo: bool,
    pair_action: Option<String>,
    pair_recents: bool,
    pair_clipboard: bool,
    pair_send: bool,
    pair_files: bool,
    pair_quick: bool,
}
type Frames = BTreeMap<&'static str, Frame>;

impl Evidence {
    pub fn verify(&self, dir: &Path, log: &str) -> Result<()> {
        let p = &self.package;
        ensure!(
            (!p.pair_send || p.pair_clipboard) && (!p.pair_files || p.pair_send),
            "missing pair prerequisites"
        );
        let overlay = if p.pair_action.is_some() {
            "file-chooser"
        } else {
            "home"
        };
        let mut names = vec!["primary", overlay, "second", "second-home", "restored"];
        if p.pair_recents {
            names.extend(["overview", "other-card"]);
        }
        if p.pair_clipboard {
            names.extend(["source", "received", "pasted", "undo", "reference"]);
        }
        if p.pair_quick {
            names.extend(["quick-other", "quick-back"]);
        }
        if p.pair_send {
            names.extend([
                "send-home",
                "chooser",
                "shared",
                "separate",
                "send-reference",
            ]);
        }
        if p.pair_files {
            names.extend([
                "card-home",
                "card-sheet",
                "picture",
                "replace-home",
                "replace-sheet",
                "replacement",
                "closed",
            ]);
            if p.pair_demo && (self.fresh_cards || log.contains("message=PREVIEW_CARD_REFRESH ")) {
                handoff::verify(log)?;
            }
        }
        ensure!(
            names.len() == self.screenshots.len(),
            "unexpected capture count"
        );
        let mut images = Frames::new();
        for name in names {
            let file = format!("{name}.png");
            let hash = self
                .screenshots
                .get(&file)
                .with_context(|| format!("missing {file}"))?;
            images.insert(
                name,
                Frame::load(&dir.join(file), hash).with_context(|| format!("invalid {name}"))?,
            );
        }
        let primary = &images["primary"];
        let second = &images["second"];
        ensure!(
            primary.0 != second.0
                && primary.0 != images[overlay].0
                && second.0 != images["second-home"].0,
            "missing app screens"
        );
        if p.pair_recents {
            carousel(&images, p.pair_demo)?;
        }
        if p.pair_demo {
            // Status time and a blinking 4x60 caret may differ. The typed
            // lines themselves are also compared pixel-for-pixel below.
            same_body(primary, &images["restored"], 180, 880)?;
        }
        if p.pair_quick && p.pair_clipboard {
            same_body(&images["quick-back"], &images["restored"], 250, 610)?;
            ensure!(
                images["quick-other"].band(305, 655) == second.band(305, 655),
                "quick switch lost the count"
            );
        }
        if p.pair_clipboard {
            draft(&images, p)?;
        }
        if p.pair_files {
            picture(&images)?;
        }
        Ok(())
    }
}

fn same_body(a: &Frame, b: &Frame, y: usize, end: usize) -> Result<()> {
    let delta = a
        .band(y, end)
        .iter()
        .zip(b.band(y, end))
        .filter(|(a, b)| a != b)
        .count();
    ensure!(delta < 1200, "editor contents changed");
    Ok(())
}

fn draft(images: &Frames, p: &Package) -> Result<()> {
    let draft = lines(&images["primary"], 186, 1)?;
    for name in ["restored", "undo"] {
        ensure!(
            lines(&images[name], 186, 1)? == draft,
            "lost draft in {name}"
        );
    }
    if p.pair_quick {
        ensure!(
            lines(&images["quick-back"], 186, 1)? == draft,
            "quick switch lost the draft"
        );
    }
    let pasted = lines(&images["pasted"], 230, 1)?;
    ensure!(
        lines(&images["source"], 123, 1)? != draft
            && pasted[0].extends(&draft[0], 186)
            && pasted == lines(&images["reference"], 230, 1)?,
        "cross-app paste did not match the reference editor"
    );
    ensure!(
        images["received"].band(300, 700) != images["second"].band(300, 700),
        "counter did not change"
    );
    if p.pair_send {
        let shared = lines(&images["shared"], 123, 2)?;
        let separate = lines(&images["separate"], 167, 2)?;
        ensure!(
            shared[0] == pasted[0] && separate[0] == pasted[0],
            "sharing changed the first line"
        );
        ensure!(
            separate[1].extends(&shared[1], 123)
                && separate == lines(&images["send-reference"], 167, 2)?,
            "sharing overwrote the clipboard or the second line"
        );
        if p.pair_files {
            for name in ["picture", "replacement", "closed"] {
                ensure!(
                    lines(&images[name], 167, 2)? == separate,
                    "image delivery changed text in {name}"
                );
            }
        }
    }
    Ok(())
}

fn picture(images: &Frames) -> Result<()> {
    let sky = |name: &str| images[name].crop(408, 960, 222, 195);
    let digits = |name: &str| images[name].crop(106, 1010, 174, 110);
    let first = sky("picture");
    let closed = sky("closed");
    ensure!(
        first.iter().collect::<BTreeSet<_>>().len() > 75
            && first == sky("replacement")
            && digits("picture") != digits("replacement")
            && first != closed
            && closed == sky("send-reference"),
        "missing, stale or undismissed image preview"
    );
    Ok(())
}

fn carousel(images: &Frames, demo: bool) -> Result<()> {
    let first = &images["overview"];
    let second = &images["other-card"];
    ensure!(
        first.crop(630, 360, 90, 914) == second.crop(128, 360, 90, 914)
            && first.crop(502, 360, 90, 914) == second.crop(0, 360, 90, 914)
            && first.crop(136, 209, 450, 70) != second.crop(136, 209, 450, 70),
        "card or title did not travel with the gesture"
    );
    if !demo {
        return Ok(());
    }
    // Sample a flat 3x3 source patch to avoid resampling errors at edges.
    for (name, preview) in [("primary", second), ("second", first)] {
        let mut colors = BTreeSet::new();
        let (mut hits, mut total) = (0, 0);
        for y in (64..940).step_by(7) {
            for x in (38..430).step_by(5) {
                let left = (x * 100 + 50) / 65;
                let top = (y * 100 + 50) / 65;
                let area = images[name].crop(left - 1, top - 1, 3, 3);
                if area.chunks_exact(3).any(|p| p != &area[..3]) {
                    continue;
                }
                colors.insert([area[0], area[1], area[2]]);
                total += 1;
                hits += usize::from(preview.crop(126 + x, 301 + y, 1, 1) == area[..3]);
            }
        }
        ensure!(
            total > 1500 && colors.len() > 3 && hits * 100 >= total * 97,
            "stale or hidden preview of {name}"
        );
    }
    Ok(())
}
