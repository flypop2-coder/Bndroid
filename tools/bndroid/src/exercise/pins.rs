//! APK release pins. A matching name alone never enables input.
use super::App;

pub(super) struct Pin {
    pub app: App,
    pub package: &'static str,
    pub launcher: &'static str,
    pub sha256: &'static str,
}

pub(super) const RELEASES: &[Pin] = &[
    Pin {
        app: App::Calculator,
        package: "net.youapps.calcyou",
        launcher: "net.youapps.calcyou.MainActivity",
        sha256: "ca9e0a308c01d71af65380dbb18a7a760e86a5cb07f559c4326c541be5cf4af6",
    },
    Pin {
        app: App::Stopwatch,
        package: "org.fossify.clock",
        launcher: "org.fossify.clock.activities.SplashActivity.Green",
        sha256: "43cf9f0ec45f1f1ff2df47286622e5b8f3acedaeb07b7f7641b5243dbedca079",
    },
    Pin {
        app: App::Calendar,
        package: "org.fossify.calendar",
        launcher: "org.fossify.calendar.activities.SplashActivity.Green",
        sha256: "2825816d0a972bd85eb289e556221293fadecfd3179a4a2531bde6f89c6f0238",
    },
    Pin {
        app: App::Notebook,
        package: "org.fossify.notes",
        launcher: "org.fossify.notes.activities.SplashActivity.Green",
        sha256: "5a56e0e39cc488e1f3b947d3801006d3b7450ec73c67f03195c64c5fd3b6bced",
    },
    Pin {
        app: App::Puzzles,
        package: "fyi.mllab.puzzle",
        launcher: "com.quietgrid.sudoku.MainActivity",
        sha256: "e2dcbac9a6131efc33637c3c04ed9e7ce8f3417cabf7dddae73dc18d6b5c672b",
    },
    Pin {
        app: App::Sudoku,
        package: "com.galaxyrio.sudokusolver",
        launcher: "com.galaxyrio.sudokusolver.MainActivity",
        sha256: "1bf91c51a826eb9ba7efbcbc6f34a87df7ffe4252d2728800d682f985f3bae7d",
    },
    Pin {
        app: App::MapDownload,
        package: "app.organicmaps.web",
        launcher: "app.organicmaps.DownloadResourcesActivity",
        sha256: "d2cf20e0d4b8b092f7a9fbc693359e41cf4eae48da2b62ee3fdc0d1d38a1f010",
    },
    Pin {
        app: App::Markor,
        package: "net.gsantner.markor",
        launcher: "net.gsantner.markor.activity.MainActivity",
        sha256: "c105bf5cc9530f7486b984323a185c17086b459a56ec936a5990ceb8da3d8440",
    },
];
