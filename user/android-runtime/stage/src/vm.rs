//! Typed, scoped Android Framework calls. The staging process is short
//! lived. Returned objects use RAII references so loops over manifest
//! entries cannot exhaust the local reference table. No raw JNI pointers
//! or hand-coded vtable indices escape this module.
use anyhow::{Context, Result, ensure};
use jni::{
    JNIEnv,
    objects::{
        GlobalRef, JBooleanArray, JByteArray, JIntArray, JObject, JObjectArray, JString, JValue,
        JValueOwned,
    },
};
use std::cell::RefCell;

pub type Obj = GlobalRef;
pub type Arg<'a> = JValue<'static, 'a>;
pub struct Vm<'j>(RefCell<JNIEnv<'j>>);
pub fn o(obj: &Obj) -> Arg<'_> {
    JValue::Object(obj.as_obj())
}
pub fn nil() -> Arg<'static> {
    static NULL: std::sync::LazyLock<JObject<'static>> = std::sync::LazyLock::new(JObject::null);
    JValue::Object(&NULL)
}
pub fn opt(obj: Option<&Obj>) -> Arg<'_> {
    match obj {
        Some(value) => o(value),
        None => nil(),
    }
}
pub fn n(x: i32) -> Arg<'static> {
    x.into()
}
pub fn z(x: bool) -> Arg<'static> {
    x.into()
}
pub fn long(x: i64) -> Arg<'static> {
    x.into()
}
pub fn float(x: f32) -> Arg<'static> {
    x.into()
}

impl<'j> Vm<'j> {
    pub fn new(env: JNIEnv<'j>) -> Self {
        Self(RefCell::new(env))
    }
    pub fn error(&self, error: &anyhow::Error) {
        let mut env = self.0.borrow_mut();
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        let _ = env.throw_new(
            "java/lang/IllegalStateException",
            format!("Bndroid: {error:#}"),
        );
    }
    pub fn pending(&self) -> bool {
        self.0.borrow().exception_check().unwrap_or(true)
    }
    pub fn global(&self, obj: &JObject) -> Result<Obj> {
        Ok(self.0.borrow().new_global_ref(obj)?)
    }
    fn keep(&self, local: JObject<'j>) -> Result<Obj> {
        let env = self.0.borrow();
        let local = env.auto_local(local);
        Ok(env.new_global_ref(&local)?)
    }
    pub fn string(&self, s: &str) -> Result<Obj> {
        let local = self.0.borrow().new_string(s)?;
        self.keep(local.into())
    }
    pub fn text(&self, obj: &Obj) -> Result<String> {
        ensure!(!obj.is_null(), "expected a string");
        let text: &JString = obj.as_obj().into();
        let mut env = self.0.borrow_mut();
        Ok(env.get_string(text)?.into())
    }
    pub fn optional(&self, obj: &Obj) -> Result<Option<String>> {
        if obj.is_null() {
            Ok(None)
        } else {
            self.text(obj).map(Some)
        }
    }
    pub fn construct(&self, class: &str, signature: &str, args: &[Arg]) -> Result<Obj> {
        let obj = self
            .0
            .borrow_mut()
            .new_object(class, signature, args)
            .with_context(|| format!("new {class}{signature}"))?;
        self.keep(obj)
    }
    pub fn empty(&self, class: &str) -> Result<Obj> {
        self.construct(class, "()V", &[])
    }
    fn call(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<JValueOwned<'j>> {
        self.0
            .borrow_mut()
            .call_method(obj, method, sig, args)
            .with_context(|| format!("calling {method}{sig}"))
    }
    pub fn object(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<Obj> {
        self.keep(self.call(obj, method, sig, args)?.l()?)
    }
    pub fn void(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<()> {
        self.call(obj, method, sig, args)?.v()?;
        Ok(())
    }
    pub fn int(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<i32> {
        Ok(self.call(obj, method, sig, args)?.i()?)
    }
    pub fn char(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<u16> {
        Ok(self.call(obj, method, sig, args)?.c()?)
    }
    pub fn long(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<i64> {
        Ok(self.call(obj, method, sig, args)?.j()?)
    }
    pub fn boolean(&self, obj: &Obj, method: &str, sig: &str, args: &[Arg]) -> Result<bool> {
        Ok(self.call(obj, method, sig, args)?.z()?)
    }
    pub fn name(&self, obj: &Obj, method: &str) -> Result<String> {
        self.text(&self.object(obj, method, "()Ljava/lang/String;", &[])?)
    }
    pub fn class_name(&self, obj: &Obj) -> Result<String> {
        self.name(
            &self.object(obj, "getClass", "()Ljava/lang/Class;", &[])?,
            "getName",
        )
    }
    fn static_call(
        &self,
        class: &str,
        method: &str,
        sig: &str,
        args: &[Arg],
    ) -> Result<JValueOwned<'j>> {
        self.0
            .borrow_mut()
            .call_static_method(class, method, sig, args)
            .with_context(|| format!("calling {class}.{method}{sig}"))
    }
    pub fn factory(&self, class: &str, method: &str, sig: &str, args: &[Arg]) -> Result<Obj> {
        self.keep(self.static_call(class, method, sig, args)?.l()?)
    }
    pub fn static_void(&self, class: &str, method: &str, sig: &str, args: &[Arg]) -> Result<()> {
        self.static_call(class, method, sig, args)?.v()?;
        Ok(())
    }
    pub fn static_int(&self, class: &str, method: &str, sig: &str, args: &[Arg]) -> Result<i32> {
        Ok(self.static_call(class, method, sig, args)?.i()?)
    }
    pub fn constant(&self, class: &str, key: &str) -> Result<i32> {
        Ok(self
            .0
            .borrow_mut()
            .get_static_field(class, key, "I")
            .with_context(|| format!("constant {class}.{key}"))?
            .i()?)
    }
    pub fn static_field(&self, class: &str, key: &str, sig: &str) -> Result<Obj> {
        let field = self
            .0
            .borrow_mut()
            .get_static_field(class, key, sig)
            .with_context(|| format!("static {class}.{key}"))?
            .l()?;
        self.keep(field)
    }
    fn get(&self, obj: &Obj, key: &str, sig: &str) -> Result<JValueOwned<'j>> {
        self.0
            .borrow_mut()
            .get_field(obj, key, sig)
            .with_context(|| format!("field {key} {sig}"))
    }
    pub fn field(&self, obj: &Obj, key: &str, sig: &str) -> Result<Obj> {
        self.keep(self.get(obj, key, sig)?.l()?)
    }
    pub fn num(&self, obj: &Obj, key: &str) -> Result<i32> {
        Ok(self.get(obj, key, "I")?.i()?)
    }
    pub fn flag(&self, obj: &Obj, key: &str) -> Result<bool> {
        Ok(self.get(obj, key, "Z")?.z()?)
    }
    pub fn label(&self, obj: &Obj, key: &str) -> Result<String> {
        self.text(&self.field(obj, key, "Ljava/lang/String;")?)
            .with_context(|| format!("reading {key}"))
    }
    pub fn maybe(&self, obj: &Obj, key: &str) -> Result<Option<String>> {
        self.optional(&self.field(obj, key, "Ljava/lang/String;")?)
    }
    pub fn set(&self, obj: &Obj, key: &str, sig: &str, val: Arg) -> Result<()> {
        self.0
            .borrow_mut()
            .set_field(obj, key, sig, val)
            .with_context(|| format!("set {key} {sig}"))
    }
    pub fn set_name(&self, obj: &Obj, key: &str, value: &str) -> Result<()> {
        self.set(obj, key, "Ljava/lang/String;", o(&self.string(value)?))
    }
    pub fn set_num(&self, obj: &Obj, key: &str, value: i32) -> Result<()> {
        self.set(obj, key, "I", n(value))
    }
    pub fn set_flag(&self, obj: &Obj, key: &str, value: bool) -> Result<()> {
        self.set(obj, key, "Z", z(value))
    }
    pub fn list(&self, items: &[Obj]) -> Result<Obj> {
        let list = self.empty("java/util/ArrayList")?;
        for item in items {
            self.boolean(&list, "add", "(Ljava/lang/Object;)Z", &[o(item)])?;
        }
        Ok(list)
    }
    pub fn contents(&self, list: &Obj, limit: usize) -> Result<Vec<Obj>> {
        let count = self.int(list, "size", "()I", &[])?;
        ensure!(count >= 0 && count as usize <= limit, "collection capacity");
        (0..count)
            .map(|i| self.object(list, "get", "(I)Ljava/lang/Object;", &[n(i)]))
            .collect()
    }
    pub fn array(&self, class: &str, items: &[Obj]) -> Result<Obj> {
        let array = self.0.borrow_mut().new_object_array(
            items.len().try_into()?,
            class,
            JObject::null(),
        )?;
        for (i, x) in items.iter().enumerate() {
            self.0
                .borrow_mut()
                .set_object_array_element(&array, i as i32, x)?
        }
        self.keep(array.into())
    }
    pub fn strings(&self, items: &[&str]) -> Result<Obj> {
        let values = items
            .iter()
            .map(|s| self.string(s))
            .collect::<Result<Vec<_>>>()?;
        self.array("java/lang/String", &values)
    }
    pub fn objects(&self, obj: &Obj) -> Result<Vec<Obj>> {
        if obj.is_null() {
            return Ok(vec![]);
        }
        let array: &JObjectArray = obj.as_obj().into();
        let len = self.0.borrow().get_array_length(array)?;
        ensure!((0..=65536).contains(&len), "array length");
        (0..len)
            .map(|i| {
                let value = self.0.borrow_mut().get_object_array_element(array, i)?;
                self.keep(value)
            })
            .collect()
    }
    pub fn entries(&self, obj: &Obj, field: &str, class: &str) -> Result<Vec<Obj>> {
        self.objects(&self.field(obj, field, &format!("[L{class};"))?)
    }
    pub fn bytes(&self, obj: &Obj) -> Result<Vec<u8>> {
        let array: &JByteArray = obj.as_obj().into();
        Ok(self.0.borrow().convert_byte_array(array)?)
    }
    pub fn byte_array(&self, bytes: &[u8]) -> Result<Obj> {
        let array = self.0.borrow().byte_array_from_slice(bytes)?;
        self.keep(array.into())
    }
    pub fn integers(&self, obj: &Obj) -> Result<Vec<i32>> {
        let array: &JIntArray = obj.as_obj().into();
        let env = self.0.borrow();
        let mut out = vec![0; env.get_array_length(array)? as usize];
        env.get_int_array_region(array, 0, &mut out)?;
        Ok(out)
    }
    pub fn ints(&self, values: &[i32]) -> Result<Obj> {
        let array = self.0.borrow().new_int_array(values.len().try_into()?)?;
        self.0.borrow().set_int_array_region(&array, 0, values)?;
        self.keep(array.into())
    }
    pub fn booleans(&self, obj: &Obj) -> Result<Vec<bool>> {
        let array: &JBooleanArray = obj.as_obj().into();
        let env = self.0.borrow();
        let mut out = vec![0; env.get_array_length(array)? as usize];
        env.get_boolean_array_region(array, 0, &mut out)?;
        Ok(out.into_iter().map(|x| x != 0).collect())
    }
    pub fn floats(&self, values: &[f32]) -> Result<Obj> {
        let array = self.0.borrow().new_float_array(values.len().try_into()?)?;
        self.0.borrow().set_float_array_region(&array, 0, values)?;
        self.keep(array.into())
    }
    pub fn longs(&self, values: &[i64]) -> Result<Obj> {
        let array = self.0.borrow().new_long_array(values.len().try_into()?)?;
        self.0.borrow().set_long_array_region(&array, 0, values)?;
        self.keep(array.into())
    }
    pub fn strings_field(&self, obj: &Obj, field: &str) -> Result<Vec<String>> {
        self.entries(obj, field, "java/lang/String")?
            .iter()
            .map(|s| self.text(s))
            .collect()
    }
    pub fn empty_longs(&self) -> Result<Obj> {
        let a = self.0.borrow().new_long_array(0)?;
        self.keep(a.into())
    }
    pub fn log(&self, message: &str) -> Result<()> {
        self.static_int(
            "android/util/Log",
            "i",
            "(Ljava/lang/String;Ljava/lang/String;)I",
            &[
                o(&self.string("bndroid-package")?),
                o(&self.string(message)?),
            ],
        )?;
        Ok(())
    }
}
