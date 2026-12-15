//! A Framework transaction is an immutable template. Replace only the
//! measured slots and retain the exact Binder object table for every copy.
use super::*;
use bndr_sm::android_navigation::Mode;

pub struct Filter {
    pub plain: Frame,
    pub sample: Frame,
    pub before: i32,
    pub length: i32,
}
impl Filter {
    pub fn read(p: &Parcel) -> Result<Self> {
        let (plain, sample) = (item(p)?, item(p)?);
        let before = bounded(p, 4, sample.size())?;
        let length = bounded(p, 16, sample.size() - before)?;
        check((before | length) & 3 == 0)?;
        Ok(Self {
            plain,
            sample,
            before,
            length,
        })
    }
    pub fn after(&self) -> i32 {
        self.sample.size() - self.before - self.length
    }
    pub fn with_bundle(&self, bytes: &[u8]) -> Result<Frame> {
        let mut body = Frame::new()?;
        body.append(&self.sample, 0, self.before)?;
        let extras = Frame::from_flat(bytes)?;
        body.copy(&extras)?;
        if self.after() > 0 {
            body.append(&self.sample, self.before + self.length, self.after())?
        }
        Ok(body)
    }
}
pub struct Step {
    data: Frame,
    tokens: Vec<i32>,
    field: Option<i32>,
}
enum Change<'a> {
    Lifecycle,
    Intent(&'a Parcel, &'a Parcel),
    Result(&'a Parcel),
}
impl Step {
    fn read(p: &Parcel, count: usize) -> Result<Self> {
        check((1..=3).contains(&count))?;
        let mut tokens = Vec::new();
        for _ in 0..count {
            let at = bounded(p, 8, 262143)?;
            check(at % 4 == 0 && tokens.last().is_none_or(|prev| at > *prev))?;
            tokens.push(at);
        }
        let field = if count > 1 {
            let n = bounded(p, tokens[0] + 1, tokens[1] - 1)?;
            check(n % 4 == 0)?;
            Some(n)
        } else {
            None
        };
        let data = item(p)?;
        check(tokens[count - 1] < data.size())?;
        Ok(Self {
            data,
            tokens,
            field,
        })
    }
    fn send(&self, thread: &Handle, root: &Handle, token: &Handle, change: Change<'_>) -> Result {
        let mut body = Frame::new()?;
        let mut at = 0;
        let mut delta = 0;
        let data = &self.data;
        for (slot, &pos) in self.tokens.iter().enumerate() {
            check(pos >= at)?;
            data.seek(pos)?;
            check(data.object()? == *root)?;
            body.append(data, at, pos - at)?;
            body.put_binder(Some(token))?;
            at = data.pos();
            check(at + delta == body.pos())?;
            if slot == 0
                && let Some(field) = self.field
            {
                check(field >= at)?;
                data.seek(field)?;
                body.append(data, at, field - at)?;
                match change {
                    Change::Intent(expected, intent) => {
                        matching(data, expected)?;
                        body.copy(intent)?
                    }
                    Change::Result(result) => {
                        data.expect(0x12567a34)?;
                        data.expect(0x234589ab)?;
                        data.expect(0)?;
                        body.copy(result)?
                    }
                    Change::Lifecycle => return Err(BAD_VALUE),
                }
                at = data.pos();
                delta = body.pos() - at;
            }
        }
        if at < data.size() {
            body.append(data, at, data.size() - at)?
        }
        check(at <= data.size() && body.size() == data.size() + delta)?;
        replay(&body, thread)
    }
    pub fn lifecycle(&self, thread: &Handle, root: &Handle, token: &Handle) -> Result {
        check(self.tokens.len() == 1)?;
        self.send(thread, root, token, Change::Lifecycle)
    }
}
pub struct IntentLayout {
    pub filter: Filter,
    pub flags: i32,
}
impl IntentLayout {
    fn read(p: &Parcel) -> Result<Self> {
        let filter = Filter::read(p)?;
        let flags = bounded(p, 20, 16384)?;
        check(flags % 4 == 0 && flags + 4 <= filter.before && flags + 4 <= filter.plain.size())?;
        for frame in [&filter.plain, &filter.sample] {
            check(frame.flat(flags, 4)? == [0; 4])?;
        }
        Ok(Self { filter, flags })
    }
}
pub struct Target {
    pub name: String,
    pub mode: Mode,
    pub ordinary_task: bool,
    pub info: Frame,
    pub normal: IntentLayout,
    pub forwarded_main: Option<IntentLayout>,
    pub forwarded_document: Option<Filter>,
    launch: Step,
}
impl Target {
    pub fn launch(
        &self,
        thread: &Handle,
        root: &Handle,
        token: &Handle,
        intent: &Parcel,
    ) -> Result {
        check(token != root)?;
        self.launch.send(
            thread,
            root,
            token,
            Change::Intent(&self.normal.filter.plain, intent),
        )
    }
}
pub struct Tasks {
    pub configuration: Frame,
    pub recent: [Frame; 2],
    pub running: [Frame; 2],
    pub base: [Frame; 2],
    pub cover: Step,
    pub stop: Step,
    pub resume: Step,
    pub permission: PermissionReplies,
    pub children: Option<Children>,
    pub targets: Vec<Rc<Target>>,
}
pub struct PermissionReplies {
    delivery: Step,
    request: Filter,
    response: Filter,
}
impl PermissionReplies {
    fn read(p: &Parcel) -> Result<Self> {
        Ok(Self {
            delivery: Step::read(p, 2)?,
            request: Filter::read(p)?,
            response: Filter::read(p)?,
        })
    }
    pub fn reply(&self, catalog: &Catalog, input: &Parcel) -> Result<(Frame, usize, usize)> {
        let bundle = self.request.extras(input)?;
        let (response, count, granted) = catalog.permission_result(&bundle)?;
        Ok((self.response.with_bundle(&response)?, count, granted))
    }
    pub fn deliver(
        &self,
        thread: &Handle,
        template: &Handle,
        token: &Handle,
        request: i32,
        result: &Frame,
    ) -> Result {
        let mut reply = Frame::new()?;
        reply.put_int(request)?;
        reply.put_int(-1)?; // RESULT_OK, with the actual per-permission decisions.
        reply.copy(result)?;
        self.delivery
            .send(thread, template, token, Change::Result(&reply))
    }
}
pub struct Children {
    pub pause: Step,
    pub stop: Step,
    pub destroy: Step,
    result: Step,
    pub reply: Filter,
    placeholder: Frame,
    new_intent: Step,
    pub share: Option<Share>,
    pub entry: Filter,
    pub document: Option<(String, Frame)>,
}
impl Children {
    fn read(p: &Parcel) -> Result<Self> {
        Ok(Self {
            pause: Step::read(p, 1)?,
            stop: Step::read(p, 1)?,
            destroy: Step::read(p, 1)?,
            result: Step::read(p, 2)?,
            reply: Filter::read(p)?,
            placeholder: item(p)?,
            new_intent: Step::read(p, 2)?,
            share: Share::read(p)?,
            entry: Filter::read(p)?,
            document: if bit(p)? {
                let mime = p.name()?;
                let options = item(p)?;
                check(options.size() <= 4096)?;
                options.flat(0, options.size())?;
                Some((mime, options))
            } else {
                None
            },
        })
    }
    pub fn deliver(
        &self,
        thread: &Handle,
        root: &Handle,
        token: &Handle,
        result: &Parcel,
    ) -> Result {
        self.result
            .send(thread, root, token, Change::Result(result))
    }
    pub fn new_intent(
        &self,
        thread: &Handle,
        root: &Handle,
        token: &Handle,
        call: &Call,
    ) -> Result {
        check(call.launch.reuse() && call.request == -1 && !call.nested)?;
        self.new_intent.send(
            thread,
            root,
            token,
            Change::Intent(&self.placeholder, &call.intent),
        )
    }
}
pub struct Share {
    pub allowed: i32,
    placeholder: Frame,
    delivery: Step,
    text: Option<Filter>,
    files: [Option<Frame>; 5],
}
impl Share {
    fn read(p: &Parcel) -> Result<Option<Self>> {
        let allowed = bounded(p, 0, 63)?;
        if allowed == 0 {
            return Ok(None);
        }
        let placeholder = item(p)?;
        let delivery = Step::read(p, 2)?;
        let text = (allowed & 1 != 0).then(|| Filter::read(p)).transpose()?;
        let mut files = std::array::from_fn(|_| None);
        for (i, f) in files.iter_mut().enumerate() {
            if allowed & (2 << i) != 0 {
                *f = Some(item(p)?)
            }
        }
        Ok(Some(Self {
            allowed,
            placeholder,
            delivery,
            text,
            files,
        }))
    }
    pub fn file(&self, thread: &Handle, token: &Handle, kind: i32, generation: i32) -> Result {
        check(kind >= 2 && kind & (kind - 1) == 0 && self.allowed & kind != 0 && generation > 0)?;
        let sample = self.files[kind.trailing_zeros() as usize - 1]
            .as_ref()
            .ok_or(BAD_VALUE)?;
        check(sample.size() <= 8192)?;
        let mut bytes = sample.flat(0, sample.size())?;
        let digits = format!("{generation:08x}");
        let mut count = 0;
        for i in 0..bytes.len().saturating_sub(9) {
            if &bytes[i..i + 10] == b"/00000000." {
                bytes[i + 1..i + 9].copy_from_slice(digits.as_bytes());
                count += 1
            }
        }
        check(count == 2)?;
        let intent = Frame::from_flat(&bytes)?;
        self.delivery.send(
            thread,
            token,
            token,
            Change::Intent(&self.placeholder, &intent),
        )
    }
    pub fn text(&self, thread: &Handle, token: &Handle, bytes: &[u8]) -> Result {
        check(bndr_sm::android_extras::share_text(bytes))?;
        let intent = self.text.as_ref().ok_or(BAD_VALUE)?.with_bundle(bytes)?;
        self.delivery.send(
            thread,
            token,
            token,
            Change::Intent(&self.placeholder, &intent),
        )
    }
}
impl Tasks {
    pub fn read(p: &Parcel, catalog: &Catalog, launcher: &str) -> Result<Self> {
        let n = bounded(p, 0, bndr_abi::android::installer::MAX_ACTIVITIES)?;
        let configuration = item(p)?;
        let recent = [item(p)?, item(p)?];
        let running = [item(p)?, item(p)?];
        let base = [item(p)?, item(p)?];
        let cover = Step::read(p, 1)?;
        let stop = Step::read(p, 1)?;
        let resume = Step::read(p, 1)?;
        let permission = PermissionReplies::read(p)?;
        let children = (n != 0).then(|| Children::read(p)).transpose()?;
        let mut targets = Vec::<Rc<Target>>::new();
        for _ in 0..n {
            let name = p.name()?;
            check(targets.iter().all(|t| t.name != name))?;
            let mode = p.int()?;
            let ordinary_task = bit(p)?;
            targets.push(Rc::new(Target {
                mode: Mode::read(mode, name == launcher || ordinary_task).ok_or(BAD_VALUE)?,
                ordinary_task,
                name,
                info: item(p)?,
                normal: IntentLayout::read(p)?,
                forwarded_main: if bit(p)? {
                    check(ordinary_task)?;
                    let main = IntentLayout::read(p)?;
                    for frame in [&main.filter.plain, &main.filter.sample] {
                        check(frame.size() <= 4096)?;
                        frame.flat(0, frame.size())?;
                    }
                    Some(main)
                } else {
                    None
                },
                forwarded_document: if ordinary_task
                    && children.as_ref().is_some_and(|c| c.document.is_some())
                {
                    Some(Filter::read(p)?)
                } else {
                    None
                },
                launch: Step::read(p, 3)?,
            }));
        }
        for resolution in &catalog.resolutions {
            if matches!(resolution.query, Query::Action(_)) {
                let name = &catalog.components[resolution.component].name;
                check(targets.iter().any(|t| t.name == *name))?;
            }
        }
        Ok(Self {
            configuration,
            recent,
            running,
            base,
            cover,
            stop,
            resume,
            permission,
            children,
            targets,
        })
    }
    pub fn children(&self) -> Result<&Children> {
        self.children.as_ref().ok_or(INVALID_OPERATION)
    }
}
