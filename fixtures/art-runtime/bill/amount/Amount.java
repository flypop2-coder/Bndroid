package org.bndroid.bill;

/** Fixed-point input, with independent limits for digits and participants. */
public final class Amount {
    private String input = "0";
    private int people = 2;

    public static Amount fromDraft(String value, int count) {
        if (value == null || !value.matches("(?:0|[1-9][0-9]{0,5})(?:\\.[0-9]{0,2})?")
                || count < 2 || count > 99)
            throw new IllegalArgumentException("Invalid bill draft");
        Amount result = new Amount();
        result.input = value;
        result.people = count;
        return result;
    }

    public void clear() {
        input = "0";
    }

    public void append(char key) {
        int point = input.indexOf('.');
        if (key == '.') {
            if (point == -1) input += key;
        } else if (key >= '0' && key <= '9') {
            if (point == -1 ? input.length() < 6 : input.length() - point < 3)
                input = input.equals("0") ? Character.toString(key) : input + key;
        }
    }

    public void erase() {
        input = input.length() > 1 ? input.substring(0, input.length() - 1) : "0";
    }

    public void change(int by) {
        people = Math.max(2, Math.min(99, people + by));
    }

    public int people() { return people; }
    public String input() { return input; }

    private int cents() {
        int point = input.indexOf('.');
        if (point < 0) return Integer.parseInt(input) * 100;
        int units = Integer.parseInt(input.substring(0, point));
        return units * 100 + Integer.parseInt((input.substring(point + 1) + "00").substring(0, 2));
    }

    private static String money(int value) {
        return "¥" + value / 100 + "." + (value % 100 < 10 ? "0" : "") + value % 100;
    }

    public String share() { return money(cents() / people); }
    public boolean even() { return cents() % people == 0; }

    public String breakdown() {
        int bill = cents();
        int extra = bill % people;
        if (bill == 0) return "输入账单金额后自动平分";
        if (extra == 0) return people + " 人平分，合计 " + money(bill);
        return extra + " 人付 " + money(bill / people + 1)
                + "，" + (people - extra) + " 人付 " + share();
    }
}
