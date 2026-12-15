//! PackageParser's legacy PackageInfo does not include <property> tags.
//! Resolve the compiled XML against this installation's own asset cookies
//! and let the target framework serialize PackageManager.Property values.
use super::*;
use std::collections::BTreeMap;

const PROP: &str = "android/content/pm/PackageManager$Property";
const NS: &str = "http://schemas.android.com/apk/res/android";
const STYLE: &str = "com/android/internal/R$styleable";
type Values = BTreeMap<(String, String), Obj>;

struct Reader<'a, 'j> {
    vm: &'a Vm<'j>,
    resources: Obj,
    package: Obj,
    attrs: Obj,
    name: i32,
    resource: i32,
    value: i32,
}
impl Reader<'_, '_> {
    fn parse(&self, array: &Obj, class: &str, values: &mut Values) -> Result<()> {
        let vm = self.vm;
        let key = vm.object(array, "getString", "(I)Ljava/lang/String;", &[n(self.name)])?;
        if key.is_null() {
            return Ok(());
        }
        let name = vm.text(&key)?;
        ensure!(
            !name.is_empty() && name.len() <= 511,
            "property name length"
        );
        let class_name = (!class.is_empty()).then(|| vm.string(class)).transpose()?;
        let owner = opt(class_name.as_ref());
        let id = vm.int(array, "getResourceId", "(II)I", &[n(self.resource), n(0)])?;
        let item = if id != 0 {
            vm.construct(
                PROP,
                "(Ljava/lang/String;IZLjava/lang/String;Ljava/lang/String;)V",
                &[o(&key), n(id), z(true), o(&self.package), owner],
            )?
        } else {
            let v = vm.object(
                array,
                "peekValue",
                "(I)Landroid/util/TypedValue;",
                &[n(self.value)],
            )?;
            if v.is_null() {
                return Ok(());
            }
            let raw = vm.num(&v, "data")?;
            match vm.num(&v, "type")? {
                3 => {
                    let text = vm.object(
                        array,
                        "getString",
                        "(I)Ljava/lang/String;",
                        &[n(self.value)],
                    )?;
                    vm.construct(PROP,"(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                        &[o(&key),o(&text),o(&self.package),owner])?
                }
                4 => vm.construct(
                    PROP,
                    "(Ljava/lang/String;FLjava/lang/String;Ljava/lang/String;)V",
                    &[
                        o(&key),
                        float(f32::from_bits(raw as u32)),
                        o(&self.package),
                        owner,
                    ],
                )?,
                18 => vm.construct(
                    PROP,
                    "(Ljava/lang/String;ZLjava/lang/String;Ljava/lang/String;)V",
                    &[o(&key), z(raw != 0), o(&self.package), owner],
                )?,
                16..=31 => vm.construct(
                    PROP,
                    "(Ljava/lang/String;IZLjava/lang/String;Ljava/lang/String;)V",
                    &[o(&key), n(raw), z(false), o(&self.package), owner],
                )?,
                _ => return Ok(()),
            }
        };
        values.insert((name, class.to_owned()), item);
        ensure!(
            values.len() <= installer::MAX_PROPERTIES as usize,
            "property count"
        );
        Ok(())
    }

    fn scan(&self, xml: &Obj, package: &str, values: &mut Values) -> Result<()> {
        let vm = self.vm;
        let mut app = false;
        let mut class = None;
        let ns = vm.string(NS)?;
        let key = vm.string("name")?;
        loop {
            match vm.int(xml, "next", "()I", &[])? {
                1 => return Ok(()),
                2 => (),
                _ => continue,
            }
            let depth = vm.int(xml, "getDepth", "()I", &[])?;
            if !(2..=4).contains(&depth) {
                continue;
            }
            let tag = vm.name(xml, "getName")?;
            if depth == 2 {
                app = tag == "application";
                continue;
            }
            if !app {
                continue;
            }
            if depth == 3 {
                class = None;
                if matches!(
                    tag.as_str(),
                    "activity" | "activity-alias" | "provider" | "service" | "receiver"
                ) {
                    let local = vm.object(
                        xml,
                        "getAttributeValue",
                        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                        &[o(&ns), o(&key)],
                    )?;
                    if let Some(id) = vm.optional(&local)? {
                        class = Some(if id.starts_with('.') {
                            format!("{package}{id}")
                        } else if id.contains('.') {
                            id
                        } else {
                            format!("{package}.{id}")
                        });
                    }
                }
            }
            if tag != "property" || depth == 4 && class.is_none() {
                continue;
            }
            let a = vm.object(
                &self.resources,
                "obtainAttributes",
                "(Landroid/util/AttributeSet;[I)Landroid/content/res/TypedArray;",
                &[o(xml), o(&self.attrs)],
            )?;
            let result = self.parse(&a, class.as_deref().unwrap_or(""), values);
            if !vm.pending() {
                vm.void(&a, "recycle", "()V", &[])?
            }
            result?;
        }
    }
}

pub fn write(data: &Wire, pkg: &Installed, boundaries: &mut Vec<i32>) -> Result<()> {
    let vm = data.vm;
    let package = vm.label(&pkg.app, "packageName")?;
    let assets = vm.empty("android/content/res/AssetManager")?;
    let mut paths = vec![vm.label(&pkg.app, "sourceDir")?];
    paths.extend(vm.strings_field(&pkg.app, "splitSourceDirs")?);
    let mut cookies = vec![];
    for path in paths {
        let cookie = vm.int(
            &assets,
            "addAssetPath",
            "(Ljava/lang/String;)I",
            &[o(&vm.string(&path)?)],
        )?;
        ensure!(cookie > 0, "property asset path");
        cookies.push(cookie);
    }
    let system = vm.factory(
        "android/content/res/Resources",
        "getSystem",
        "()Landroid/content/res/Resources;",
        &[],
    )?;
    let metrics = vm.object(
        &system,
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;",
        &[],
    )?;
    let config = vm.object(
        &system,
        "getConfiguration",
        "()Landroid/content/res/Configuration;",
        &[],
    )?;
    let reader=Reader{
        vm,
        resources:vm.construct("android/content/res/Resources","(Landroid/content/res/AssetManager;Landroid/util/DisplayMetrics;Landroid/content/res/Configuration;)V",&[o(&assets),o(&metrics),o(&config)])?,
        package:vm.string(&package)?,
        attrs:vm.static_field(STYLE,"AndroidManifestMetaData","[I")?,
        name:vm.constant(STYLE,"AndroidManifestMetaData_name")?,
        resource:vm.constant(STYLE,"AndroidManifestMetaData_resource")?,
        value:vm.constant(STYLE,"AndroidManifestMetaData_value")?,
    };
    let mut values = Values::new();
    for cookie in cookies {
        let xml = vm.object(
            &assets,
            "openXmlResourceParser",
            "(ILjava/lang/String;)Landroid/content/res/XmlResourceParser;",
            &[n(cookie), o(&vm.string("AndroidManifest.xml")?)],
        )?;
        let result = reader.scan(&xml, &package, &mut values);
        if !vm.pending() {
            vm.void(&xml, "close", "()V", &[])?
        }
        result?;
    }
    vm.void(&assets, "close", "()V", &[])?;
    data.count(values.len())?;
    for ((key, class), item) in values {
        boundaries.push(data.pos()?);
        data.string(&key)?;
        data.string(&class)?;
        data.item(&item)?;
    }
    Ok(())
}
