//! The display broker translates scan codes before dispatch. Advertise
//! only the virtual touch surface and the US hardware key map it provides.
use super::*;
use std::collections::BTreeMap;

const KEYBOARD: i32 = -1;
const LETTER_A: i32 = 29;
const DIGIT_0: i32 = 7;
const SHIFT: i32 = 1;
const CAPS: i32 = 1 << 20;
const KCM: &str = "android/view/KeyCharacterMap";
const INPUT: &str = "android/view/InputDevice";

type Keys = BTreeMap<i32, (u8, u8)>;
fn layout() -> Keys {
    let mut keys = Keys::new();
    for i in 0..26u8 {
        keys.insert(LETTER_A + i32::from(i), (b'a' + i, b'A' + i));
    }
    for (i, &shifted) in b")!@#$%^&*(".iter().enumerate() {
        keys.insert(DIGIT_0 + i as i32, (b'0' + i as u8, shifted));
    }
    for (code, base, shifted) in [
        (68, b'\x60', b'~'),
        (69, b'-', b'_'),
        (70, b'=', b'+'),
        (71, b'[', b'{'),
        (72, b']', b'}'),
        (73, b'\\', b'|'),
        (74, b';', b':'),
        (75, b'\'', b'"'),
        (55, b',', b'<'),
        (56, b'.', b'>'),
        (76, b'/', b'?'),
        (62, b' ', b' '),
        (66, b'\n', b'\n'),
        (61, b'\t', b'\t'),
    ] {
        keys.insert(code, (base, shifted));
    }
    // Back, deletion, D-pad, Home / End, Shift, Ctrl and Caps Lock.
    for code in [4, 67, 112, 21, 22, 19, 20, 122, 123, 59, 60, 113, 114, 115] {
        keys.insert(code, (0, 0));
    }
    keys
}

// Android 16 native KCM contains an aligned String8 and integer records.
// No Binder, pointer or file descriptor can appear in this scalar block.
fn words(id: i32, kind: i32, keys: &Keys) -> Vec<i32> {
    let mut data = vec![
        id,
        1,
        0,
        0,
        kind,
        0,
        if id == KEYBOARD { keys.len() as i32 } else { 0 },
    ];
    if id == KEYBOARD {
        for (&code, &(base, upper)) in keys {
            data.extend([
                code,
                i32::from(base.to_ascii_uppercase()),
                if base.is_ascii_digit() {
                    i32::from(base)
                } else {
                    0
                },
            ]);
            if base != 0 {
                let mut behavior = |meta, value: u8| data.extend([1, meta, i32::from(value), 0, 0]);
                if base.is_ascii_alphabetic() {
                    behavior(SHIFT | CAPS, base);
                    behavior(CAPS, upper)
                }
                if base != upper {
                    behavior(SHIFT, upper)
                }
                behavior(0, base);
            }
            data.push(0);
        }
    }
    data.extend([0, 0, 0]);
    data
}
fn characters(vm: &Vm, id: i32, keys: &Keys) -> Result<Obj> {
    let data = Wire::new(vm)?;
    let kind = vm.constant(
        KCM,
        if id == KEYBOARD {
            "FULL"
        } else {
            "SPECIAL_FUNCTION"
        },
    )?;
    let bytes = words(id, kind, keys)
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect::<Vec<u8>>();
    vm.void(
        &data.obj,
        "unmarshall",
        "([BII)V",
        &[o(&vm.byte_array(&bytes)?), n(0), n(bytes.len().try_into()?)],
    )?;
    data.seek(0)?;
    let creator = vm.static_field(KCM, "CREATOR", "Landroid/os/Parcelable$Creator;")?;
    let map = vm.object(
        &creator,
        "createFromParcel",
        "(Landroid/os/Parcel;)Ljava/lang/Object;",
        &[o(&data.obj)],
    )?;
    data.end()?;
    if id == KEYBOARD {
        for (key, mask, out) in [
            (LETTER_A, 0, b'a'),
            (LETTER_A, SHIFT, b'A'),
            (LETTER_A, CAPS, b'A'),
            (LETTER_A, SHIFT | CAPS, b'a'),
            (DIGIT_0 + 1, SHIFT, b'!'),
        ] {
            ensure!(
                vm.int(&map, "get", "(II)I", &[n(key), n(mask)])? == i32::from(out),
                "key map"
            );
        }
        ensure!(
            vm.int(&map, "getKeyboardType", "()I", &[])? == kind
                && vm.char(&map, "getNumber", "(I)C", &[n(DIGIT_0 + 1)])? == u16::from(b'1')
                && vm.char(&map, "getDisplayLabel", "(I)C", &[n(LETTER_A)])? == u16::from(b'A'),
            "virtual keyboard"
        );
    }
    Ok(map)
}

fn device(vm: &Vm, id: i32, keys: &Keys, width: i32, height: i32) -> Result<Obj> {
    let keyboard = id == KEYBOARD;
    let builder = vm.empty("android/view/InputDevice$Builder")?;
    let set = |method: &str, params: &str, args: &[Arg]| -> Result<()> {
        vm.object(
            &builder,
            method,
            &format!("({params})Landroid/view/InputDevice$Builder;"),
            args,
        )?;
        Ok(())
    };
    let source = vm.constant(
        INPUT,
        if keyboard {
            "SOURCE_KEYBOARD"
        } else {
            "SOURCE_TOUCHSCREEN"
        },
    )?;
    for (key, val) in [
        ("setId", id),
        ("setGeneration", 1),
        ("setAssociatedDisplayId", 0),
        ("setSources", source),
    ] {
        set(key, "I", &[n(val)])?
    }
    set(
        "setName",
        "Ljava/lang/String;",
        &[o(&vm.string(if keyboard {
            "Bndroid Keyboard"
        } else {
            "Bndroid Touch"
        })?)],
    )?;
    set(
        "setDescriptor",
        "Ljava/lang/String;",
        &[o(&vm.string(if keyboard {
            "bndroid:kbd"
        } else {
            "bndroid:touch"
        })?)],
    )?;
    set("setIsVirtualDevice", "Z", &[z(true)])?;
    set(
        "setKeyCharacterMap",
        "Landroid/view/KeyCharacterMap;",
        &[o(&characters(vm, id, keys)?)],
    )?;
    if keyboard {
        set(
            "setKeyboardType",
            "I",
            &[n(vm.constant(INPUT, "KEYBOARD_TYPE_ALPHABETIC")?)],
        )?;
        set(
            "setKeyboardLanguageTag",
            "Ljava/lang/String;",
            &[o(&vm.string("en-US")?)],
        )?;
        set(
            "setKeyboardLayoutType",
            "Ljava/lang/String;",
            &[o(&vm.string("qwerty")?)],
        )?;
    } else {
        for (axis, extent) in [(0, width), (1, height)] {
            set(
                "addMotionRange",
                "IIFFFFF",
                &[
                    n(axis),
                    n(source),
                    float(0.),
                    float((extent - 1) as f32),
                    float(0.),
                    float(0.),
                    float(0.),
                ],
            )?;
        }
    }
    let d = vm.object(&builder, "build", "()Landroid/view/InputDevice;", &[])?;
    ensure!(vm.int(&d, "getId", "()I", &[])? == id, "input identity");
    Ok(d)
}
pub fn write(target: &Wire, width: i32, height: i32) -> Result<()> {
    let keys = layout();
    for id in [KEYBOARD, 0] {
        target.item(&device(target.vm, id, &keys, width, height)?)?
    }
    target.count(keys.len())?;
    for code in keys.keys() {
        target.int(*code)?
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_is_sorted_and_touch_has_no_printable_keys() {
        let keys = layout();
        assert_eq!(keys.len(), 64);
        assert_eq!(keys[&8], (b'1', b'!'));
        assert_eq!(words(0, 4, &keys), [0, 1, 0, 0, 4, 0, 0, 0, 0, 0]);
        let data = words(-1, 4, &keys);
        assert_eq!(&data[7..11], &[4, 0, 0, 0]);
    }
}
