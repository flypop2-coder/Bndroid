//! Provider metadata comes exclusively from the admitted package. Actual
//! provider binders stay in the application, never in a shared directory.
use super::*;

fn holder(p: &Parcel, expected: &Parcel) -> Result {
    matching(p, expected)?;
    check(p.object()?.remote() && p.binder()?.is_none())?;
    p.expect(1)?;
    p.expect(0)?;
    p.expect(0)
}
impl Package {
    pub fn publish_providers(
        &self,
        app: &Handle,
        state: [u64; 5],
        p: &Parcel,
        out: &mut Parcel,
    ) -> Result {
        let data = self.data()?;
        if state[0] != 5 || data.published.get() || data.providers.is_empty() {
            return out.status(IllegalState);
        }
        if application(p, app).is_err() {
            return out.status(Security);
        }
        let count = data.providers.len();
        if p.expect(count as i32).is_err() {
            return out.status(IllegalArgument);
        }
        for (i, provider) in data.providers.iter().enumerate() {
            if holder(p, &provider.info).is_err() {
                eprintln!("APK_PROVIDER_MISMATCH index={i}");
                return out.status(IllegalArgument);
            }
        }
        if !p.end() {
            return out.status(IllegalArgument);
        }
        data.published.set(true);
        println!(
            "APK_PROVIDERS_READY pid={} uid={} seq={} count={count}",
            state[1], state[2], state[4]
        );
        out.success()
    }
    pub fn provider(&self, app: &Handle, p: &Parcel, out: &mut Parcel) -> Result {
        if application(p, app).is_err() || p.name().as_deref() != Ok(self.id.name.as_str()) {
            return out.status(Security);
        }
        let (Ok(authority), Ok(user), Ok(stable), true) = (p.name(), p.int(), p.boolean(), p.end())
        else {
            return out.status(IllegalArgument);
        };
        out.success()?;
        if user == 0
            && authority == "settings"
            && let Some(display) = &self.data()?.display
        {
            println!("APK_SETTINGS_PROVIDER user=0 stable={}", u8::from(stable));
            return out.copy(&display.settings);
        }
        out.put_int(0)
    }
    fn attribution(&self, p: &Parcel) -> Result {
        let at = p.pos();
        let size = bounded(p, 16, p.remaining())?;
        let (pid, uid) = (p.int()?, p.int()?);
        p.expect(0)?;
        check(
            size & 3 == 0
                && uid == calling_uid() as i32
                && (pid == -1 || pid == calling_pid())
                && p.name()? == self.id.name
                && p.pos() <= at + size,
        )?;
        p.seek(at + size)
    }
    pub fn settings(&self, code: u32, p: &Parcel, out: &mut Parcel) -> Result {
        if code != PROVIDER_CALL {
            return Err(UNKNOWN);
        }
        if self.attribution(p).is_err() {
            return out.status(Security);
        }
        let Ok((method, key)) = settings_query(p) else {
            return out.status(IllegalArgument);
        };
        if !matches!(
            method.as_str(),
            "GET_global" | "GET_system" | "GET_secure" | "GET_config" | "LIST_config"
        ) {
            return out.status(Security);
        }
        out.success()?;
        match (method.as_str(), key.as_str()) {
            ("GET_system", "font_scale")
            | (
                "GET_global",
                "window_animation_scale" | "transition_animation_scale" | "animator_duration_scale",
            ) => {
                let scale = &self.data()?.display()?.scale;
                out.append(scale, 4, scale.size() - 4)
            }
            _ => out.put_int(0),
        }
    }
}
fn settings_query(p: &Parcel) -> Result<(String, String)> {
    check(p.name()? == "settings")?;
    let method = p.name()?;
    let key = if method == "LIST_config" {
        p.expect(-1)?;
        String::new()
    } else {
        p.name()?
    };
    let size = bounded(p, -1, 16384)?;
    if size > 0 {
        check(size % 4 == 0 && p.remaining() == size + 8)?;
        p.expect(0x4c444e42)?;
        p.seek(p.pos() + size)?;
        p.expect(0)?;
    }
    p.finish()?;
    Ok((method, key))
}
