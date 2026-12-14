package org.bndroid.preview;

import android.graphics.*;

/** A live, session-only preview. Only the app icons and desktop materials change. */
final class HomeStyle {
    final Appearance appearance = new Appearance();
    private final PreviewLanguage language;
    private final Paint layer = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final ControlGlyphs symbols = new ControlGlyphs();
    private final int[] tones = {5,30,66,143,172,205,244,289,331};
    private final RectF box = new RectF();

    HomeStyle(PreviewLanguage language) { this.language=language; }
    String title() { return language.text("Customize","自定","カスタマイズ","사용자화"); }
    String name(int mode) {
        if (mode==Appearance.LIGHT) return language.text("Light","浅色","ライト","라이트");
        if (mode==Appearance.DARK) return language.text("Dark","深色","ダーク","다크");
        if (mode==Appearance.CLEAR) return language.text("Clear","透明","クリア","투명");
        return language.text("Tinted","着色","色合い","색조");
    }
    void begin(Canvas c,int x,int y,int radius) {
        if (appearance.style==Appearance.LIGHT) return;
        box.set(x-radius-3,y-radius-3,x+radius+3,y+radius+8);
        appearance.finish(layer);
        c.saveLayer(box,layer);
    }
    void end(Canvas c) {
        if (appearance.style!=Appearance.LIGHT) c.restore();
    }
    boolean tap(int x,int y) {
        if (x<28 || x>692) return false;
        if (y>=956 && y<1110) appearance.style=Math.min(3, (x-28)/166);
        else if (y>=1110 && y<1229) {
            appearance.style=Appearance.TINTED;
            appearance.hue=tones[Math.min(8,(x-28)*9/664)];
        } else if (y>=1242 && y<1368) appearance.large=!appearance.large;
        else if (y>=1368 && y<=1494) appearance.reduced=!appearance.reduced;
        else return false;
        appearance.save();
        return true;
    }
    private void label(Canvas c,String text,int x,int y,int size,int ink,boolean left) {
        layer.setColorFilter(null);
        layer.setColor(ink); layer.setStyle(Paint.Style.FILL);
        layer.setTypeface(Typeface.create(Typeface.DEFAULT,575,false));
        layer.setTextAlign(left?Paint.Align.LEFT:Paint.Align.CENTER);
        layer.setTextSize(size);
        float width=left?435:148;
        if (layer.measureText(text)>width) layer.setTextSize(Math.max(20,width*size/layer.measureText(text)));
        c.drawText(text,x,y-(layer.ascent()+layer.descent())*.5f,layer);
    }
    private void toggle(Canvas c,String title,int y,boolean on,int ink) {
        label(c,title,69,y,32,ink,true);
        layer.setColor(on?0xff30ce65:0xff8a90a0);
        c.drawRoundRect(528,y-33,650,y+33,33,33,layer);
        layer.setColor(Color.WHITE);
        c.drawCircle(on?616:562,y,28,layer);
    }
    void draw(Canvas c,boolean light) {
        layer.setColorFilter(null);
        layer.setStyle(Paint.Style.FILL);
        int ink=light?0xff10131e:Color.WHITE;
        label(c,title(),64,898,41,ink,true);
        layer.setColor(light?0x22050f24:0x2bffffff);
        c.drawCircle(612,898,44,layer);
        symbols.draw(c,ControlGlyphs.CHECK,612,898,43,ink);
        for (int i=0;i<4;i++) {
            int x=114+164*i;
            boolean selected=i==appearance.style;
            if (selected) {
                layer.setColor(light?0x220b4a9d:0x36ffffff);
                c.drawRoundRect(x-79,963,x+79,1102,49,49,layer);
            }
            int tone=i==0?Color.WHITE:i==1?0xff202339:i==2?0x7aa8ccff:
                    Color.HSVToColor(new float[]{appearance.hue,.72f,1f});
            layer.setColor(tone);
            c.drawCircle(x,1010,29,layer);
            if(selected) symbols.draw(c,ControlGlyphs.CHECK,x,1010,33,i==0?0xff194bb6:Color.WHITE);
            label(c,name(i),x,1068,27,ink,false);
        }
        for(int i=0;i<tones.length;i++){
            int x=72+72*i;
            int color=Color.HSVToColor(new float[]{tones[i],.63f,1f});
            if(appearance.style==Appearance.TINTED && tones[i]==appearance.hue) {
                layer.setColor(ink); c.drawCircle(x,1169,33,layer);
                layer.setColor(0xff25304a); c.drawCircle(x,1169,29,layer);
            }
            layer.setColor(color); c.drawCircle(x,1169,25,layer);
        }
        toggle(c,language.text("Large icons","大图标","大きいアイコン","큰 아이콘"),1304,appearance.large,ink);
        toggle(c,language.text("Reduce motion","减弱动态效果","視差効果を減らす","동작 줄이기"),
                1431,appearance.reduced,ink);
    }
}
