package org.bndroid.preview;

/** Compact per-boot preferences shared across both displays. Existing wall codes
 * are stable. The spare low-byte range 157..255 encodes the third wallpaper
 * without changing the 12-bit manager message or the dimming precision. */
final class ShellPreferences {
    static final int ALPINE = 0, COAST = 1, PRISM = 2;
    final int dim, language, wallpaper;
    final boolean light;
    private static final int LEVELS = 157, SPARE = 256 - LEVELS;

    ShellPreferences(int dim, int language, int wallpaper, boolean light) {
        if (dim < 0 || dim >= LEVELS || language < 0 || language > 3 || wallpaper < 0 || wallpaper > PRISM)
            throw new IllegalArgumentException("Invalid shell preference");
        this.dim = dim;
        this.language = language;
        this.wallpaper = wallpaper;
        this.light = light;
    }

    int pack() {
        int labels = language | (light ? 4 : 0);
        if (wallpaper != PRISM) return dim | (labels << 8) | (wallpaper << 11);
        int code = labels*LEVELS + dim;
        return ((code/SPARE) << 8) | (LEVELS + code%SPARE);
    }

    static ShellPreferences unpack(int value) {
        if (value < 0 || value >= 4096) return null;
        int dim = value & 255;
        if (dim < LEVELS)
            return new ShellPreferences(dim, (value >> 8)&3, value >> 11, (value&1024) != 0);
        int code = (value >> 8)*SPARE + dim-LEVELS;
        if (code >= 8*LEVELS) return null;
        return new ShellPreferences(code%LEVELS, (code/LEVELS)&3, PRISM, code >= 4*LEVELS);
    }
}
