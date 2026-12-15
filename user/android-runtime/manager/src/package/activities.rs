//! A package can declare thousands of screens. Keep the parsed metadata
//! once, then specialize a shared Framework transaction for a requested
//! class. The component read from an Intent is a lookup hint only. The
//! resulting template must still match the entire incoming Parcel.
use super::*;
use bndr_sm::android_navigation::{Mode, unique_slot};
use std::{collections::BTreeMap, ops::Deref};

pub struct Activity {
    pub name: String,
    pub mode: Mode,
    pub ordinary_task: bool,
    pub info: Frame,
    flags: Option<(i32, i32)>,
}

impl Activity {
    pub(super) fn append_software(&self, out: &mut Parcel) -> Result {
        let start = out.pos();
        out.copy(&self.info)?;
        if let Some((offset, value)) = self.flags {
            let end = out.pos();
            out.seek(start + offset)?;
            out.put_int(value)?;
            out.seek(end)?;
        }
        Ok(())
    }
}

// A normal and a MAIN Intent have different actions and flag offsets.
// Use the package and class pair written by ComponentName as an anchor.
fn component(package: &str, class: &str) -> Result<Frame> {
    let mut f = Frame::new()?;
    f.put_name(package)?;
    f.put_name(class)?;
    Ok(f)
}

fn replace(src: &Parcel, old: &Parcel, new: &Parcel, end: i32) -> Result<Frame> {
    let at = unique_slot(&src.flat(0, end)?, &old.flat(0, old.size())?).ok_or(BAD_VALUE)? as i32;
    let mut output = Frame::new()?;
    if at > 0 {
        output.append(src, 0, at)?;
    }
    output.copy(new)?;
    let tail = at + old.size();
    if tail < src.size() {
        output.append(src, tail, src.size() - tail)?;
    }
    output.seek(0)?;
    Ok(output)
}
impl Filter {
    fn component(&self, old: &Parcel, new: &Parcel) -> Result<Self> {
        Ok(Self {
            plain: replace(&self.plain, old, new, self.plain.size())?,
            sample: replace(&self.sample, old, new, self.before)?,
            before: self.before + new.size() - old.size(),
            length: self.length,
        })
    }
}
impl IntentLayout {
    fn component(&self, old: &Parcel, new: &Parcel) -> Result<Self> {
        Ok(Self {
            filter: self.filter.component(old, new)?,
            flags: self.flags,
        })
    }
}

pub(super) struct Model {
    pub normal: IntentLayout,
    main: Option<IntentLayout>,
    document: Option<Filter>,
    pub info: Frame,
    pub launch: Step,
    component: Frame,
    class: String,
}
pub struct Targets {
    entries: BTreeMap<String, Rc<Activity>>,
    model: Option<Rc<Model>>,
    package: String,
}
pub struct Target {
    pub(super) entry: Rc<Activity>,
    pub(super) model: Rc<Model>,
    pub normal: IntentLayout,
    pub forwarded_main: Option<IntentLayout>,
    pub forwarded_document: Option<Filter>,
}
impl Deref for Target {
    type Target = Activity;
    fn deref(&self) -> &Activity {
        &self.entry
    }
}

impl Targets {
    pub(super) fn read(
        p: &Parcel,
        n: i32,
        catalog: &Catalog,
        id: &Identity,
        document: bool,
    ) -> Result<Self> {
        let mut entries = BTreeMap::new();
        let package = id.name.clone();
        if n == 0 {
            return Ok(Self {
                entries,
                model: None,
                package,
            });
        }
        let class = p.name()?;
        let normal = IntentLayout::read(p)?;
        let main = bit(p)?.then(|| IntentLayout::read(p)).transpose()?;
        if let Some(main) = &main {
            for frame in [&main.filter.plain, &main.filter.sample] {
                check(frame.size() <= 4096)?;
                frame.flat(0, frame.size())?;
            }
        }
        let model = Rc::new(Model {
            normal,
            main,
            document: document.then(|| Filter::read(p)).transpose()?,
            info: item(p)?,
            launch: Step::read(p, 3)?,
            component: component(&package, &class)?,
            class,
        });
        let flag = p.int()?;
        check(flag > 0 && flag.count_ones() == 1)?;
        for _ in 0..n {
            let name = p.name()?;
            check(catalog.component(&name).is_some())?;
            let mode = p.int()?;
            let ordinary_task = bit(p)?;
            let mode = Mode::read(mode, name == id.launcher || ordinary_task).ok_or(BAD_VALUE)?;
            let offset = p.int()?;
            let info = item(p)?;
            let flags = if offset == -1 {
                None
            } else {
                check(offset >= 4 && offset % 4 == 0 && offset <= info.size() - 4)?;
                info.seek(offset)?;
                let bits = info.int()?;
                check(bits & flag == flag)?;
                info.seek(0)?;
                Some((offset, bits & !flag))
            };
            let record = Rc::new(Activity {
                name: name.clone(),
                mode,
                ordinary_task,
                info,
                flags,
            });
            check(entries.insert(name, record).is_none())?;
        }
        let first = entries.get(&model.class).ok_or(BAD_VALUE)?;
        let mut sample = Frame::new()?;
        first.append_software(&mut sample)?;
        sample.seek(0)?;
        matching(&sample, &model.info)?;
        sample.finish()?;
        let this = Self {
            entries,
            model: Some(model),
            package,
        };
        for resolution in &catalog.resolutions {
            if matches!(resolution.query, Query::Action(_)) {
                check(
                    this.get(&catalog.components[resolution.component].name)
                        .is_some(),
                )?;
            }
        }
        println!("APK_ACTIVITY_INDEX count={} templates=1", this.len());
        Ok(this)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn get(&self, name: &str) -> Option<&Activity> {
        self.entries.get(name).map(Rc::as_ref)
    }
    pub fn target(&self, name: &str) -> Result<Rc<Target>> {
        let entry = self.entries.get(name).ok_or(BAD_VALUE)?.clone();
        let model = self.model.as_ref().ok_or(BAD_VALUE)?.clone();
        let new = component(&self.package, name)?;
        let old = &model.component;
        let normal = model.normal.component(old, &new)?;
        let (forwarded_main, forwarded_document) = if entry.ordinary_task {
            (
                model
                    .main
                    .as_ref()
                    .map(|m| m.component(old, &new))
                    .transpose()?,
                model
                    .document
                    .as_ref()
                    .map(|f| f.component(old, &new))
                    .transpose()?,
            )
        } else {
            (None, None)
        };
        Ok(Rc::new(Target {
            entry,
            model,
            normal,
            forwarded_main,
            forwarded_document,
        }))
    }
    pub fn candidate(&self, p: &Parcel) -> Result<Rc<Target>> {
        let (class, _) = self.component_hint(p)?;
        self.target(&class)
    }

    fn component_hint(&self, p: &Parcel) -> Result<(String, i32)> {
        let at = p.pos();
        let answer = (|| {
            let skip = |p: &Parcel| -> Result {
                let n = bounded(p, -1, 8192)?;
                if n >= 0 {
                    p.seek(p.pos() + ((n + 4) & !3))?;
                }
                Ok(())
            };
            p.expect(1)?;
            skip(p)?; // action
            match p.int()? {
                0 => {}
                1..=3 => skip(p)?, // URI
                _ => return Err(BAD_VALUE),
            }
            skip(p)?; // type
            skip(p)?; // identifier
            let flags = p.int()?;
            p.int()?; // extended flags
            skip(p)?; // explicit package
            check(p.name()? == self.package)?;
            Ok((p.name()?, flags))
        })();
        p.seek(at)?;
        answer
    }
    pub fn report_miss(&self, p: &Parcel, catalog: &Catalog) {
        if let Ok((name, flags)) = self.component_hint(p)
            && let Some(c) = catalog.component(&name)
        {
            eprintln!(
                "APK_ACTIVITY_MISS class={} admitted={} state={} flags={:x} size={}",
                c.name,
                self.entries.contains_key(&name),
                c.state.get(),
                flags,
                p.remaining()
            );
        }
    }
    pub(super) fn resolve(
        &self,
        query: &Parcel,
        catalog: &Catalog,
        single: bool,
    ) -> Result<(bool, Frame)> {
        let (class, _) = self.component_hint(query)?;
        let target = self.get(&class).ok_or(BAD_VALUE)?;
        let model = self.model.as_ref().ok_or(BAD_VALUE)?;
        let sample = self.get(&model.class).ok_or(BAD_VALUE)?;
        let entry = catalog
            .resolutions
            .iter()
            .find(|e| {
                matches!(e.kind, Kind::Activity)
                    && catalog.components[e.component].name == model.class
                    && matches!(e.query, Query::Explicit(_))
            })
            .ok_or(BAD_VALUE)?;
        let Query::Explicit(q) = &entry.query else {
            return Err(BAD_VALUE);
        };
        let next = component(&self.package, &class)?;
        let expected = replace(q, &model.component, &next, q.size())?;
        check(query.remaining() == expected.size() + 16)?;
        matching(query, &expected)?;
        let src = if single {
            entry.single.as_deref().ok_or(BAD_VALUE)?
        } else {
            &entry.list
        };
        // Both envelopes contain a typed ActivityInfo with a leading 1.
        let result = replace(src, &sample.info, &target.info, src.size())?;
        Ok((catalog.disabled(&class), result))
    }
}
