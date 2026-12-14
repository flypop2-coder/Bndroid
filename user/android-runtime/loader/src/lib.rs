//! Minimal ART bootstrap. Android app_process requires a static main in a
//! DEX class. Emit the JVM declarations in Rust and let the SDK's D8 create
//! the DEX. No Java sources, stored bytecode or application logic here.
//!
//! PackageStage extends Binder solely to capture the real IApplicationThread
//! proxy's typed transaction. Both native methods live in the Rust stage.
#![forbid(unsafe_code)]

#[derive(Default)]
struct ClassFile {
    pool: Vec<Vec<u8>>,
    fields: Vec<Vec<u8>>,
    methods: Vec<Vec<u8>>,
}
fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|x| x.to_be_bytes()).collect()
}
impl ClassFile {
    fn entry(&mut self, tag: u8, parts: &[u16], data: &[u8]) -> u16 {
        let mut item = vec![tag];
        item.extend(words(parts));
        item.extend(data);
        self.pool.push(item);
        self.pool.len().try_into().unwrap()
    }
    fn utf(&mut self, name: &str) -> u16 {
        assert!(name.is_ascii() && !name.contains('\0'));
        self.entry(1, &[name.len().try_into().unwrap()], name.as_bytes())
    }
    fn class(&mut self, name: &str) -> u16 {
        let utf = self.utf(name);
        self.entry(7, &[utf], &[])
    }
    fn reference(&mut self, class: u16, name: &str, desc: &str) -> u16 {
        let n = self.utf(name);
        let d = self.utf(desc);
        let signature = self.entry(12, &[n, d], &[]);
        self.entry(10, &[class, signature], &[])
    }
    fn field(&mut self, name: &str, desc: &str) {
        let n = self.utf(name);
        let d = self.utf(desc);
        self.fields.push(words(&[2, n, d, 0]))
    }
    fn method(&mut self, flags: u16, name: &str, desc: &str, body: &[u8]) {
        let n = self.utf(name);
        let d = self.utf(desc);
        let mut record = words(&[flags, n, d, u16::from(!body.is_empty())]);
        if !body.is_empty() {
            let len = u16::try_from(body.len()).unwrap();
            record.extend(words(&[self.utf("Code"), 0, len + 12, 1, 1, 0, len]));
            record.extend(body);
            record.extend(words(&[0, 0]));
        }
        self.methods.push(record)
    }
    fn emit(mut self) -> Vec<u8> {
        let this = self.class("PackageStage");
        let parent = self.class("android/os/Binder");
        let system = self.class("java/lang/System");
        let init = self.reference(parent, "<init>", "()V").to_be_bytes();
        let load = self
            .reference(system, "load", "(Ljava/lang/String;)V")
            .to_be_bytes();
        let prepare = self.reference(this, "prepare", "()V").to_be_bytes();
        let path = self.utf("/system/lib64/libbndroid_stage.so");
        let path = u8::try_from(self.entry(8, &[path], &[])).unwrap();
        self.field("target", "Landroid/os/Parcel;");
        self.field("expected", "I");
        self.field("binding", "Z");
        self.field("written", "Z");
        // aload_0, invokespecial Binder.<init>, return.
        self.method(1, "<init>", "()V", &[0x2a, 0xb7, init[0], init[1], 0xb1]);
        // ldc path, invokestatic System.load, invokestatic prepare, return.
        self.method(
            9,
            "main",
            "([Ljava/lang/String;)V",
            &[
                0x12, path, 0xb8, load[0], load[1], 0xb8, prepare[0], prepare[1], 0xb1,
            ],
        );
        self.method(0x10a, "prepare", "()V", &[]);
        self.method(
            0x104,
            "onTransact",
            "(ILandroid/os/Parcel;Landroid/os/Parcel;I)Z",
            &[],
        );
        let mut out = words(&[0xcafe, 0xbabe, 0, 49, self.pool.len() as u16 + 1]);
        for e in self.pool {
            out.extend(e)
        }
        out.extend(words(&[0x31, this, parent, 0, self.fields.len() as u16]));
        for f in self.fields {
            out.extend(f)
        }
        out.extend(words(&[self.methods.len() as u16]));
        for m in self.methods {
            out.extend(m)
        }
        out.extend(words(&[0]));
        out
    }
}
/// Return the native entry-point declarations required by app_process.
pub fn class_bytes() -> Vec<u8> {
    ClassFile::default().emit()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declarations_are_deterministic_and_have_no_dex_payload() {
        let class = class_bytes();
        assert!(class.starts_with(&[0xca, 0xfe, 0xba, 0xbe]));
        assert_eq!(class, class_bytes());
        let view = String::from_utf8_lossy(&class);
        assert!(
            view.contains("PackageStage")
                && view.contains("onTransact")
                && view.contains("bndroid_stage")
        );
        assert!(!view.contains("dex\n"));
    }
}
