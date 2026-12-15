//! One selection table for both build inputs and the corresponding
//! boot catalog. Accept no implicit Framework mode or arbitrary suffixes.
use super::Mode;
use anyhow::{Result, bail};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    Basic,
    Framework,
    Properties,
    Managed,
    Memory,
    Signals,
    Binder,
    Poll,
    Memfd,
    Launch,
    Service,
    Client,
    Thread,
    Application,
}
impl Work {
    pub(crate) fn parse(mode: &str) -> Result<Self> {
        Ok(match mode {
            "java" | "help" => Self::Basic,
            "framework" | "framework-help" => Self::Framework,
            "managed" => Self::Managed,
            "properties" => Self::Properties,
            "memory" => Self::Memory,
            "memfd" => Self::Memfd,
            "signals" | "signal-bad-frame" | "signal-bad-pc" | "signal-bad-fp"
            | "signal-default" | "signal-guard" => Self::Signals,
            "binder" => Self::Binder,
            "poll" => Self::Poll,
            "framework-identities" | "framework-services" => Self::Launch,
            "framework-bridge" => Self::Service,
            "framework-client" => Self::Client,
            "framework-activitythread" => Self::Thread,
            "framework-apk" => Self::Application,
            _ => bail!("unsupported ART check {mode}"),
        })
    }
}
impl Work {
    pub(crate) fn profile(self, mode: &str) -> Option<Mode> {
        Some(match self {
            Self::Launch if mode == "framework-identities" => Mode::Identities,
            Self::Launch => Mode::Services,
            Self::Service => Mode::Bridge,
            Self::Client => Mode::Client,
            Self::Thread => Mode::Activitythread,
            Self::Application => Mode::Apk,
            _ => return None,
        })
    }
    pub(crate) fn thread(self) -> bool {
        matches!(self, Self::Application | Self::Thread)
    }
    pub(crate) fn binder(self) -> bool {
        matches!(self, Self::Client | Self::Service)
    }
    pub(crate) fn app(self) -> bool {
        self == Self::Application
    }
    pub(crate) fn framework(self) -> bool {
        self == Self::Framework || self == Self::Launch || self.binder() || self.thread()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workload_is_an_explicit_closed_set() {
        use Work::*;
        for (mode, target) in [
            ("java", Basic),
            ("help", Basic),
            ("managed", Managed),
            ("memory", Memory),
            ("memfd", Memfd),
            ("properties", Properties),
            ("signals", Signals),
            ("signal-bad-pc", Signals),
            ("signal-bad-frame", Signals),
            ("signal-bad-fp", Signals),
            ("signal-guard", Signals),
            ("signal-default", Signals),
            ("binder", Binder),
            ("poll", Poll),
            ("framework", Framework),
            ("framework-help", Framework),
            ("framework-identities", Launch),
            ("framework-services", Launch),
            ("framework-client", Client),
            ("framework-bridge", Service),
            ("framework-activitythread", Thread),
            ("framework-apk", Application),
        ] {
            assert_eq!(Work::parse(mode).unwrap(), target);
        }
        for mode in [
            "",
            "framework-x",
            "../java",
            "signal",
            "signal-unknown",
            "--probe",
        ] {
            assert!(Work::parse(mode).is_err());
        }
    }
}
