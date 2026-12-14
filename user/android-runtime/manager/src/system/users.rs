//! The temporary profile has one unlocked user and no installed accounts,
//! administrators, spell checkers or role controller.
use super::*;

pub fn roles(q: Query<'_>) -> Result {
    let Query { code, p, out, pkg } = q;
    if code == ROLE_SMS {
        if p.int() != Ok(0) || !p.end() {
            return out.status(Security);
        }
        println!("APK_ROLE_SMS user=0 installed=0");
        out.success()?;
        return out.put_string(None);
    }
    if !matches!(code, ROLE_AVAILABLE | ROLE_HELD) {
        return Err(UNKNOWN);
    }
    if p.name().is_err() {
        return out.status(IllegalArgument);
    }
    if code == ROLE_HELD && !owner(p, pkg) || p.int() != Ok(0) || !p.end() {
        return out.status(Security);
    }
    println!(
        "APK_ROLE_QUERY held_query={} result=0",
        u8::from(code == ROLE_HELD)
    );
    answer(out, 0)
}
pub fn spell(Query { code, p, out, .. }: Query<'_>) -> Result {
    let label = match code {
        SPELL_ENABLED => "enabled",
        SPELL_CURRENT => "current",
        SPELL_LIST => "list",
        SPELL_SUBTYPE => "subtype",
        _ => return Err(UNKNOWN),
    };
    if p.int() != Ok(0) {
        return out.status(Security);
    }
    if code == SPELL_CURRENT {
        p.optional()?;
    }
    if code == SPELL_SUBTYPE {
        p.boolean()?;
    }
    p.finish()?;
    println!("APK_SPELL_QUERY type={label} result=0");
    answer(out, 0)
}
pub fn restrictions(Query { code, p, out, pkg }: Query<'_>) -> Result {
    match code {
        RESTRICTIONS_PROVIDER | RESTRICTIONS_APPROVAL => {
            p.finish()?;
            answer(out, 0)
        }
        RESTRICTIONS_ADMINS => {
            if p.int() == Ok(0) && owner(p, pkg) && p.end() {
                answer(out, 0)
            } else {
                out.status(Security)
            }
        }
        RESTRICTIONS_APP => {
            if !owner(p, pkg) || !p.end() {
                return out.status(Security);
            }
            println!("APK_RESTRICTIONS_APP managed=0");
            empty(out)
        }
        _ => Err(UNKNOWN),
    }
}
pub fn user(Query { code, p, out, pkg }: Query<'_>) -> Result {
    match code {
        USER_PROFILE | USER_RUNNING | USER_VISIBLE | USER_FOREGROUND | USER_UNLOCKING
        | USER_UNLOCKED | USER_MAIN | USER_DEMO | USER_QUIET => {
            let user = p.int()?;
            p.finish()?;
            out.success()?;
            if code == USER_PROFILE {
                out.put_string((user == 0).then_some(""))
            } else {
                out.put_bool(user == 0 && !matches!(code, USER_DEMO | USER_QUIET))
            }
        }
        USER_PROFILES | USER_VISIBLE_PROFILES => {
            if p.int() != Ok(0) || p.boolean().is_err() || !p.end() {
                return out.status(Security);
            }
            println!("APK_USER_PROFILES count=1");
            empty(out)
        }
        USER_SERIAL | USER_HANDLE => {
            let user = p.int()?;
            p.finish()?;
            answer(out, if user == 0 { 0 } else { -1 })
        }
        USER_SAME_GROUP => {
            let (Ok(0), Ok(user), true) = (p.int(), p.int(), p.end()) else {
                return out.status(Security);
            };
            answer(out, (user == 0).into())
        }
        USER_HEADLESS => {
            p.finish()?;
            answer(out, 0)
        }
        USER_RESTRICTED => {
            if p.name().is_ok() && p.int() == Ok(0) && p.end() {
                answer(out, 0)
            } else {
                out.status(Security)
            }
        }
        USER_RESTRICTIONS | USER_APP_RESTRICTIONS | USER_APP_RESTRICTIONS_FOR => {
            if code != USER_RESTRICTIONS && !owner(p, pkg)
                || code != USER_APP_RESTRICTIONS && p.int() != Ok(0)
                || !p.end()
            {
                return out.status(Security);
            }
            empty(out)
        }
        _ => Err(UNKNOWN),
    }
}
pub fn ui(Query { code, p, out, pkg }: Query<'_>) -> Result {
    match code {
        UI_CALLBACK_ADD | UI_CALLBACK_REMOVE => {
            if !p.object().is_ok_and(|b| b.remote())
                || !matches!(p.int(), Ok(0 | -10000))
                || !p.end()
            {
                return out.status(Security);
            }
            out.success()
        }
        UI_APPLICATION_NIGHT => {
            let (Ok(mode), true) = (bounded(p, 0, 3), p.end()) else {
                return out.status(IllegalArgument);
            };
            if mode == 2 {
                return out.status(Unsupported);
            }
            println!("APK_APPLICATION_NIGHT requested={mode} night=0");
            out.success()
        }
        UI_CURRENT_MODE | UI_NIGHT_MODE => {
            if p.int() != Ok(0) || !p.end() {
                return out.status(IllegalArgument);
            }
            if code == UI_CURRENT_MODE {
                println!("APK_UI_MODE normal=1 night=0")
            }
            answer(out, 1)
        }
        UI_CONTRAST | UI_INVERT | UI_INVERT_OVERRIDE => {
            if !matches!(p.int(), Ok(0 | -10000))
                || code == UI_INVERT_OVERRIDE && !owner(p, pkg)
                || !p.end()
            {
                return out.status(Security);
            }
            out.success()?;
            if code == UI_CONTRAST {
                out.put_float(0.0)
            } else {
                out.put_int(0)
            }
        }
        UI_LOCKED | UI_NIGHT_LOCKED => {
            p.finish()?;
            answer(out, 1)
        }
        UI_PROJECTIONS | UI_PROJECTORS => {
            if code == UI_PROJECTORS {
                p.int()?;
            }
            p.finish()?;
            answer(out, 0)
        }
        _ => Err(UNKNOWN),
    }
}
fn list(p: &Parcel) -> Result {
    for _ in 0..bounded(p, -1, 64)? {
        p.name()?;
    }
    Ok(())
}
pub fn accounts(Query { code, p, out, pkg }: Query<'_>, response: Class) -> Result {
    let valid = match code {
        ACCOUNT_FEATURES => {
            let Ok(target) = p.object() else {
                return out.status(Security);
            };
            if !target.remote()
                || p.name().is_err()
                || list(p).is_err()
                || !owner(p, pkg)
                || !p.end()
                || target.associate(response).is_err()
            {
                return out.status(Security);
            }
            if target
                .oneway(ACCOUNT_RESULT, |msg| {
                    msg.copy(&pkg.data()?.catalog.empty_accounts)
                })
                .is_err()
            {
                return out.status(IllegalState);
            }
            println!("APK_ACCOUNT_FEATURES accounts=0");
            return out.success();
        }
        ACCOUNT_AUTHENTICATORS => p.int() == Ok(0),
        ACCOUNT_FOR_PACKAGE => {
            owner(p, pkg) && p.int() == Ok(calling_uid() as i32) && owner(p, pkg)
        }
        ACCOUNT_FOR_TYPE => p.optional().is_ok() && owner(p, pkg) && owner(p, pkg),
        ACCOUNT_LIST => p.optional().is_ok() && p.int() == Ok(0) && owner(p, pkg),
        ACCOUNT_REGISTER | ACCOUNT_UNREGISTER => {
            return if list(p).is_ok() && owner(p, pkg) && p.end() {
                out.success()
            } else {
                out.status(Security)
            };
        }
        _ => return Err(UNKNOWN),
    };
    if !valid || !p.end() {
        return out.status(Security);
    }
    println!(
        "APK_ACCOUNT_LIST authenticators={} count=0",
        u8::from(code == ACCOUNT_AUTHENTICATORS)
    );
    answer(out, 0)
}
pub fn profiles(Query { code, p, out, pkg }: Query<'_>) -> Result {
    if !matches!(code, CROSS_TARGETS | CROSS_ALLOWED | CROSS_REQUEST) {
        return Err(UNKNOWN);
    }
    if !owner(p, pkg) || !p.end() {
        return out.status(Security);
    }
    if code == CROSS_TARGETS {
        println!("APK_PROFILES_TARGETS count=0")
    }
    answer(out, 0)
}
