//! Optional, negative-path checks for pinned APKs in our disposable AVD.
//! Never infer consent from a label or coordinate. If any identity differs,
//! leave the system prompt alone and report the interruption.
use super::{Device, Report, device, ui};
use anyhow::{Result, ensure};

const GRANT: &str = "com.android.permissioncontroller.permission.ui.GrantPermissionsActivity";

fn deny_node<'a>(nodes: &'a [ui::Node], owner: &str, prompt: &str) -> Result<&'a ui::Node> {
    ensure!(device::permission_dialog(owner), "不是系统权限窗口。");
    ui::exactly(nodes, owner, "permission_message", |node| {
        node.text == prompt
            || (node.id.ends_with(":id/permission_message")
                && node.text.contains("Organic Maps")
                && ["位置", "位置信息", "위치"]
                    .iter()
                    .any(|word| node.text.contains(word))
                && nodes
                    .iter()
                    .any(|v| v.pkg == owner && v.id.ends_with(":id/permission_location_accuracy")))
    })?;
    let node = ui::exactly(nodes, owner, "permission_deny_button", |n| {
        n.id.rsplit_once(":id/").is_some_and(|(pkg, name)| {
            device::permission_dialog(pkg)
                && matches!(
                    name,
                    "permission_deny_button" | "permission_deny_and_dont_ask_again_button"
                )
        }) && n.enabled
            && n.clickable
            && matches!(
                n.text.as_str(),
                "Don't allow" | "Don’t allow" | "不允许" | "拒绝" | "許可しない" | "허용 안 함"
            )
    })?;
    Ok(node)
}

pub fn decline_location(d: &mut impl Device, r: &mut Report, app: &str, name: &str) -> Result<()> {
    const PROMPT: &str = "Allow Organic Maps to access this device’s location?";
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let owner = loop {
        if let Some((owner, entry)) = device::current(d)? {
            if device::permission_dialog(&owner) && entry == GRANT {
                break owner;
            }
            ensure!(owner == app, "定位请求不属于目标应用。");
        }
        ensure!(std::time::Instant::now() < end, "未收到系统定位权限请求。");
        ui::ms(280);
    };
    let nodes = ui::tree(d)?;
    let node = deny_node(&nodes, &owner, PROMPT)?;
    if r.folder.is_some() {
        r.screen(d, name, &owner)?;
    }
    ui::activity(d, &owner, GRANT)?;
    ui::press(d, node)?;
    device::wait_focus(d, app, 10)?;
    let report = d.shell(&["dumpsys", "package", app])?;
    for name in ["ACCESS_COARSE_LOCATION", "ACCESS_FINE_LOCATION"] {
        let key = format!("android.permission.{name}: granted=");
        let mut results = report
            .lines()
            .filter_map(|l| l.trim_start().strip_prefix(&key));
        ensure!(
            results
                .next()
                .is_some_and(|v| v.starts_with("false,") || v == "false")
                && results.next().is_none(),
            "未能确认定位权限状态。"
        );
    }
    r.check(name);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_grant_or_unrelated_label_can_be_targeted() {
        let owner = "com.google.android.permissioncontroller";
        let message = "Allow Clock to send you notifications?";
        let xml = format!(
            r#"<hierarchy rotation="0"><node package="{owner}" text="{message}"/><node package="{owner}" text="Don’t allow" resource-id="{owner}:id/permission_deny_button" enabled="true" clickable="true" bounds="[1,2][55,40]"/></hierarchy>"#
        );
        let nodes = ui::parse(xml.as_bytes()).unwrap();
        assert!(deny_node(&nodes, owner, message).is_ok());
        assert!(deny_node(&nodes, owner, "permission").is_err());
        for (old, new) in [
            ("permission_deny_button", "permission_allow_button"),
            ("Don’t allow", "Allow"),
            (owner, "org.sample"),
        ] {
            let tree = ui::parse(xml.replace(old, new).as_bytes()).unwrap();
            assert!(deny_node(&tree, owner, message).is_err());
        }
    }
}
