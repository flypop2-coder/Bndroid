package org.bndroid.preview;

import android.graphics.*;

/** Foreground artwork for the built-in tools on a normalized 128px canvas. */
final class ToolArtwork {
    static final int STYLE = 3;
    private final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.DITHER_FLAG);
    private final RectF bounds = new RectF();
    private final Path path = new Path(), mask = new Path();
    private final ControlGlyphs symbols = new ControlGlyphs();
    private final int[] light = {0xff383841,0xff71ddff,0xff62f3c3,0xfffd8fd4};
    private final int[] dark = {0xff020205,0xff1840b4,0xff00756b,0xff632be2};

    private void fill(int color) {
        p.setStyle(Paint.Style.FILL);
        p.setColor(color);
        p.setShader(null);
    }
    private void stroke(int color,float width) {
        fill(color);
        p.setStyle(Paint.Style.STROKE);
        p.setStrokeWidth(width);
        p.setStrokeCap(Paint.Cap.ROUND);
        p.setStrokeJoin(Paint.Join.ROUND);
    }
    private void arrow(Canvas c,float x,float y) {
        path.reset();
        path.moveTo(x,y);
        path.lineTo(x+62,y);
        path.lineTo(x+45,y-17);
        c.drawPath(path,p);
        c.drawLine(x+62,y,x+45,y+17,p);
    }
    void draw(Canvas c,int id,float x,float y,float side) {
        c.save();
        c.translate(x-side/2,y-side/2);
        c.scale(side/128,side/128);
        bounds.set(0,0,128,128);
        Glass.shape(mask,bounds,33);
        fill(0x4a081322);
        c.save(); c.translate(0,5); c.drawPath(mask,p); c.restore();
        c.clipPath(mask);
        fill(Color.WHITE);
        p.setShader(new LinearGradient(32,0,89,127,light[id],dark[id],Shader.TileMode.CLAMP));
        c.drawPath(mask,p);
        switch(id) {
            case DeskTools.TIMER:
                stroke(0x44ff9e15,9);
                c.drawCircle(64,68,41,p);
                stroke(0xffffa221,9);
                c.drawArc(23,27,105,109,-90,278,false,p);
                stroke(0xffffffff,5);
                c.drawLine(64,68,80,48,p);
                fill(0xffffa727); c.drawCircle(64,68,7,p);
                stroke(0xffeeeeef,6);
                c.drawLine(56,13,72,13,p);
                c.drawLine(95,33,100,27,p);
                break;
            case DeskTools.WORLD:
                fill(0x3d1155b4);
                c.drawCircle(61,62,48,p);
                symbols.draw(c,ControlGlyphs.GLOBE,57,57,98,0xfff3fcff);
                fill(0x60102569); c.drawCircle(89,91,30,p);
                fill(Color.WHITE); c.drawCircle(89,88,30,p);
                stroke(0xff15223f,5);
                c.drawLine(89,88,89,69,p); c.drawLine(89,88,102,95,p);
                fill(0xffff7123); c.drawCircle(89,88,4,p);
                break;
            case DeskTools.UNITS:
                for(int pass=0;pass<2;pass++) {
                    stroke(0x30044550,12); arrow(c,30,46);
                    stroke(pass==0?Color.WHITE:0xffccffed,10); arrow(c,30,43);
                    c.rotate(180,64,64);
                }
                break;
            default:
                for(int i=0;i<3;i++) {
                    int cy=38+i*26;
                    fill(0x420f1444);
                    c.drawRoundRect(20,cy-4,108,cy+8,6,6,p);
                    fill(0x7bffffff);
                    c.drawRoundRect(20,cy-6,108,cy+4,6,6,p);
                    int cx=i==1?43:i==2?76:87;
                    fill(0x490f1444); c.drawCircle(cx,cy+2,13,p);
                    fill(Color.WHITE); c.drawCircle(cx,cy-1,12,p);
                }
        }
        fill(Color.WHITE);
        p.setShader(new LinearGradient(0,0,56,128,0x2affffff,0x00ffffff,Shader.TileMode.CLAMP));
        c.drawPath(mask,p);
        stroke(0x99ffffff,3);
        p.setShader(new LinearGradient(16,0,92,128,new int[]{0xccffffff,0x26ffffff,0x72ffffff},
                new float[]{0,.62f,1},Shader.TileMode.CLAMP));
        c.drawPath(mask,p);
        c.restore();
    }
}
