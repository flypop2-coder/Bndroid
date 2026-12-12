import android.os.Parcel;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;

import java.lang.reflect.Method;
import java.util.Map;
import java.util.TreeMap;

/** Static devices on the session display. No hardware handles cross this boundary. */
final class InputStage {
    private static final int KEYBOARD = KeyCharacterMap.VIRTUAL_KEYBOARD;
    private final TreeMap<Integer, String> keys = new TreeMap<>();

    private InputStage() {
        for (int i = 0; i < 26; i++)
            add(KeyEvent.KEYCODE_A + i, (char)('a' + i), (char)('A' + i));
        for (int i = 0; i < 10; i++)
            add(KeyEvent.KEYCODE_0 + i, (char)('0' + i), ")!@#$%^&*(".charAt(i));
        add(KeyEvent.KEYCODE_GRAVE, 96, '~');
        add(KeyEvent.KEYCODE_MINUS, '-', '_');
        add(KeyEvent.KEYCODE_EQUALS, '=', '+');
        add(KeyEvent.KEYCODE_LEFT_BRACKET, '[', '{');
        add(KeyEvent.KEYCODE_RIGHT_BRACKET, ']', '}');
        add(KeyEvent.KEYCODE_BACKSLASH, '\\', '|');
        add(KeyEvent.KEYCODE_SEMICOLON, ';', ':');
        add(KeyEvent.KEYCODE_APOSTROPHE, '\'', '"');
        add(KeyEvent.KEYCODE_COMMA, ',', '<');
        add(KeyEvent.KEYCODE_PERIOD, '.', '>');
        add(KeyEvent.KEYCODE_SLASH, '/', '?');
        add(KeyEvent.KEYCODE_SPACE, ' ', ' ');
        add(KeyEvent.KEYCODE_ENTER, '\n', '\n');
        add(KeyEvent.KEYCODE_TAB, '\t', '\t');
        for (int code : new int[] {KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_DEL, KeyEvent.KEYCODE_FORWARD_DEL,
                KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_DPAD_UP,
                KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_MOVE_HOME, KeyEvent.KEYCODE_MOVE_END,
                KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT, KeyEvent.KEYCODE_CTRL_LEFT,
                KeyEvent.KEYCODE_CTRL_RIGHT, KeyEvent.KEYCODE_CAPS_LOCK}) {
            keys.put(code, "");
        }
    }

    private void add(int code, int base, char shifted) {
        keys.put(code, String.valueOf((char)base) + shifted);
    }

    private static void behavior(Parcel data, int meta, int character) {
        data.writeInt(1);
        data.writeInt(meta);
        data.writeInt(character);
        data.writeInt(KeyEvent.KEYCODE_UNKNOWN); // no fallback
        data.writeInt(KeyEvent.KEYCODE_UNKNOWN); // no replacement
    }

    private static void verify(KeyCharacterMap map) {
        int shift = KeyEvent.META_SHIFT_ON, caps = KeyEvent.META_CAPS_LOCK_ON;
        if (map.getKeyboardType() != KeyCharacterMap.FULL || map.get(KeyEvent.KEYCODE_A, 0) != 'a'
                || map.get(KeyEvent.KEYCODE_A, shift) != 'A' || map.get(KeyEvent.KEYCODE_A, caps) != 'A'
                || map.get(KeyEvent.KEYCODE_A, shift | caps) != 'a'
                || map.get(KeyEvent.KEYCODE_1, shift) != '!' || map.getNumber(KeyEvent.KEYCODE_1) != '1'
                || map.getDisplayLabel(KeyEvent.KEYCODE_A) != 'A')
            throw new IllegalStateException("Unexpected virtual key map");
    }

    private KeyCharacterMap characters(int id) {
        // Android 16 native KCM parcel. Build a session-local US keyboard,
        // with specific modifier combinations before the default behavior.
        Parcel data = Parcel.obtain();
        try {
            data.writeInt(id);
            data.writeInt(1);
            data.writeInt(0); // empty String8 filename
            data.writeInt(0); // aligned terminator
            data.writeInt(id == KEYBOARD ? KeyCharacterMap.FULL : KeyCharacterMap.SPECIAL_FUNCTION);
            data.writeInt(0); // no layout overlay
            data.writeInt(id == KEYBOARD ? keys.size() : 0);
            if (id == KEYBOARD) for (Map.Entry<Integer, String> entry : keys.entrySet()) {
                data.writeInt(entry.getKey());
                String pair = entry.getValue();
                char base = pair.isEmpty() ? 0 : pair.charAt(0);
                data.writeInt(Character.toUpperCase(base));
                data.writeInt(Character.isDigit(base) ? base : 0);
                if (!pair.isEmpty()) {
                    int shift = KeyEvent.META_SHIFT_ON, caps = KeyEvent.META_CAPS_LOCK_ON;
                    if (Character.isLetter(base)) {
                        behavior(data, shift | caps, base);
                        behavior(data, caps, pair.charAt(1));
                    }
                    if (pair.charAt(1) != base) behavior(data, shift, pair.charAt(1));
                    behavior(data, 0, base);
                }
                data.writeInt(0);
            }
            // The display broker translates scan codes before dispatch.
            data.writeInt(0);
            data.writeInt(0);
            data.writeInt(0);
            data.setDataPosition(0);
            KeyCharacterMap result = KeyCharacterMap.CREATOR.createFromParcel(data);
            if (data.dataAvail() != 0) throw new IllegalStateException("Unexpected key map layout");
            if (id == KEYBOARD) verify(result);
            return result;
        } finally {
            data.recycle();
        }
    }

    private InputDevice device(int id, int width, int height) throws Exception {
        Class<?> type = Class.forName("android.view.InputDevice$Builder");
        Object builder = type.getConstructor().newInstance();
        boolean keyboard = id == KEYBOARD;
        type.getMethod("setId", int.class).invoke(builder, id);
        type.getMethod("setGeneration", int.class).invoke(builder, 1);
        type.getMethod("setName", String.class).invoke(builder, keyboard ? "Bndroid Keyboard" : "Bndroid Touch");
        type.getMethod("setDescriptor", String.class).invoke(builder, keyboard ? "bndroid:kbd" : "bndroid:touch");
        type.getMethod("setIsVirtualDevice", boolean.class).invoke(builder, true);
        type.getMethod("setAssociatedDisplayId", int.class).invoke(builder, 0);
        type.getMethod("setSources", int.class).invoke(builder,
                keyboard ? InputDevice.SOURCE_KEYBOARD : InputDevice.SOURCE_TOUCHSCREEN);
        type.getMethod("setKeyCharacterMap", KeyCharacterMap.class).invoke(builder, characters(id));
        if (keyboard) {
            type.getMethod("setKeyboardType", int.class).invoke(builder, InputDevice.KEYBOARD_TYPE_ALPHABETIC);
            type.getMethod("setKeyboardLanguageTag", String.class).invoke(builder, "en-US");
            type.getMethod("setKeyboardLayoutType", String.class).invoke(builder, "qwerty");
        } else {
            Method range = type.getMethod("addMotionRange", int.class, int.class, float.class, float.class,
                    float.class, float.class, float.class);
            range.invoke(builder, MotionEvent.AXIS_X, InputDevice.SOURCE_TOUCHSCREEN, 0f, width - 1f, 0f, 0f, 0f);
            range.invoke(builder, MotionEvent.AXIS_Y, InputDevice.SOURCE_TOUCHSCREEN, 0f, height - 1f, 0f, 0f, 0f);
        }
        InputDevice device = (InputDevice)type.getMethod("build").invoke(builder);
        if (device.getId() != id) throw new IllegalStateException("Input identity");
        return device;
    }

    static void write(Parcel target, int width, int height) throws Exception {
        InputStage stage = new InputStage();
        PackageStage.writeItem(target, stage.device(KEYBOARD, width, height));
        PackageStage.writeItem(target, stage.device(0, width, height));
        target.writeInt(stage.keys.size());
        for (int code : stage.keys.keySet()) target.writeInt(code);
    }
}
