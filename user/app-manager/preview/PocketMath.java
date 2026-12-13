package org.bndroid.preview;

import java.math.BigDecimal;
import java.math.MathContext;
import java.math.RoundingMode;

/** Immediate-operation decimal calculator. Keep the operand and last repeat separate. */
final class PocketMath {
    private static final MathContext PRECISION = new MathContext(12, RoundingMode.HALF_UP);
    private BigDecimal left, repeat;
    private String value = "0", op = "", last = "";
    private boolean replace, waiting, error;

    String display() { return value; }
    boolean failed() { return error; }
    String operation() { return waiting ? op : ""; }
    String expression() { return left == null ? "" : format(left) + "  " + op; }

    private void clear() {
        left = repeat = null;
        value = "0";
        op = last = "";
        error = replace = waiting = false;
    }

    private static String format(BigDecimal number) {
        number = number.round(PRECISION).stripTrailingZeros();
        if (number.scale() > 48 || number.scale() < -48) throw new ArithmeticException();
        String plain = number.toPlainString();
        return plain.length() <= 17 ? plain : number.toString();
    }

    private static BigDecimal apply(BigDecimal a, String operator, BigDecimal b) {
        switch (operator) {
            case "+": return a.add(b, PRECISION);
            case "−": return a.subtract(b, PRECISION);
            case "×": return a.multiply(b, PRECISION);
            case "÷": return a.divide(b, PRECISION);
            default: throw new IllegalArgumentException("Unexpected operator");
        }
    }

    // Linux evdev scan codes from the same virtio keyboard as the editor.
    static String key(int scan, boolean shift) {
        if (scan >= 2 && scan <= 11 && !shift) return String.valueOf((scan - 1) % 10);
        if (scan >= 71 && scan <= 83) return String.valueOf("789−456+1230.".charAt(scan - 71));
        if (scan == 6 && shift) return "%";
        if ((scan == 9 && shift) || scan == 55) return "×";
        if (scan == 12) return "−";
        if (scan == 13) return shift ? "+" : "=";
        if (scan == 14) return "⌫";
        if (scan == 28 || scan == 96) return "=";
        if (scan == 46 || scan == 111) return "AC";
        if (scan == 52) return ".";
        if (scan == 53 || scan == 98) return "÷";
        return null;
    }

    void press(String key) {
        if ("AC".equals(key)) { clear(); return; }
        boolean digit = key.length() == 1 && "0123456789.".contains(key);
        if (error) {
            if (!digit) return;
            clear();
        }
        if (digit) {
            if (replace) value = "0";
            replace = waiting = false;
            repeat = null;
            if (key.equals(".")) {
                if (!value.contains(".")) value += ".";
            } else if (value.equals("0") || value.equals("-0")) {
                value = value.substring(0, value.length() - 1) + key;
            } else if (value.replace(".", "").replace("-", "").length() < 12) {
                value += key;
            }
            return;
        }
        if ("⌫".equals(key)) {
            if (replace) return;
            value = value.substring(0, value.length() - 1);
            if (value.isEmpty() || value.equals("-")) value = "0";
            return;
        }
        try {
            BigDecimal current = new BigDecimal(value);
            if ("±".equals(key)) {
                if (waiting) value = "-0";
                else value = value.startsWith("-") ? value.substring(1) : "-" + value;
                waiting = false;
                replace = value.contains("E");
                repeat = null;
            } else if ("%".equals(key)) {
                BigDecimal fraction = current.movePointLeft(2);
                if ("+".equals(op) || "−".equals(op)) fraction = fraction.multiply(left);
                value = format(fraction);
                repeat = null;
                replace = true;
                waiting = false;
            } else if ("=".equals(key)) {
                if (left != null) {
                    repeat = current;
                    last = op;
                    value = format(apply(left, op, current));
                } else if (repeat != null) {
                    value = format(apply(current, last, repeat));
                }
                left = null;
                op = "";
                waiting = false;
                replace = true;
            } else {
                if (left != null && !waiting) current = apply(left, op, current);
                left = current;
                repeat = null;
                value = format(current);
                op = key;
                replace = waiting = true;
            }
        } catch (ArithmeticException invalid) {
            clear();
            error = true;
        }
    }
}
