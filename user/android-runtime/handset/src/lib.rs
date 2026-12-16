//! Leaf JNI entry points for the launcher and hardware APKs. No JNI calls, object
//! ownership, pointers to Java storage, mutable globals or platform services.
//! Only primitive values cross this boundary. Java booleans use jboolean.
#![cfg_attr(all(target_os = "android", panic = "abort", not(test)), no_std)]
use bndr_handset::{
    clock::{self, Countdown},
    desktop, finder, gesture, hardware, motion, preferences, recents, shade, units, window,
};
use core::ffi::c_void;

#[cfg(all(target_os = "android", panic = "abort", not(test)))]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    // Compiled without libc or an unwinder. Do not return across a JNI
    // boundary on an invariant violation.
    // SAFETY: UDF is an intentional, non-returning trap with no memory access.
    unsafe { core::arch::asm!("udf #0", options(noreturn, nomem, nostack)) }
}

type Opaque = *mut c_void;
macro_rules! bridge {
    ($symbol:ident($($param:ident:$type:ty),*) -> $out:ty $block:block) => {
        // SAFETY: Name and primitive ABI correspond to the declarations in Handset.java.
        #[unsafe(no_mangle)]
        pub extern "system" fn $symbol(_:Opaque,_:Opaque,$($param:$type),*) -> $out $block
    };
}

bridge!(Java_org_bndroid_preview_Handset_overviewEdge(from:i32,dx:i32,up:i32)->u8{u8::from(recents::overview_edge(from,dx,up))});
bridge!(Java_org_bndroid_preview_Handset_deckAction(dx:i32,dy:i32,width:i32,time:i64,axis:i32)->i32{recents::deck_action(dx,dy,width,time,axis)});
bridge!(Java_org_bndroid_preview_Handset_deckOffset(d:f32)->f32{recents::deck_offset(d)});
bridge!(Java_org_bndroid_preview_Handset_card(complete:u8,protected:u8,drawn:u8,open:u8)->i32{
    recents::card(complete!=0,protected!=0,drawn!=0,open!=0)
});
bridge!(Java_org_bndroid_preview_Handset_spring(t:f32)->f32{motion::spring(t)});
bridge!(Java_org_bndroid_preview_Handset_ease(t:f32)->f32{motion::ease(t)});
bridge!(Java_org_bndroid_preview_Handset_pull(distance:i32,full:i32)->f32{motion::pull(distance,full)});
bridge!(Java_org_bndroid_preview_Handset_predecessor(left:i32)->i32{
    window::predecessor(left)
});
bridge!(Java_org_bndroid_preview_Handset_editorPan(caret:i32,bottom:i32,inset:i32)->i32{
    window::editor_pan(caret,bottom,inset)
});
bridge!(Java_org_bndroid_preview_Handset_opening(dock:u8,t:f32)->i64{
    window::opening(dock != 0,t)
});
bridge!(Java_org_bndroid_preview_Handset_placement(track:i32,start:i32,dx:i32,rise:i32,target:i32,t:f32)->i64{
    window::placement(track,start,dx,rise,target,t)
});
bridge!(Java_org_bndroid_preview_Handset_moved(x:i32,y:i32,ax:i32,ay:i32)->u8{u8::from(gesture::moved(x,y,ax,ay))});
bridge!(Java_org_bndroid_preview_Handset_held(start:i64,end:i64)->u8{u8::from(gesture::held(start,end))});
bridge!(Java_org_bndroid_preview_Handset_release(track:i32,x:i32,dx:i32,dy:i32,peer:u8,held:u8)->i32{
    gesture::release(track,x,dx,dy,peer!=0,held!=0)
});
bridge!(Java_org_bndroid_preview_Handset_pack(dim:i32,locale:i32,scene:i32,light:u8)->i32{
    preferences::pack(dim,locale,scene,light!=0).unwrap_or(-1)
});
bridge!(Java_org_bndroid_preview_Handset_decode(code:i32)->i32{preferences::decode(code).unwrap_or(-1)});
bridge!(Java_org_bndroid_preview_Handset_adjust(duration:i64,action:i32)->i64{clock::adjust(duration,action)});
bridge!(Java_org_bndroid_preview_Handset_phase(duration:i64,mark:i64,now:i64)->i32{
    Countdown::new(duration,mark).phase(now)
});
bridge!(Java_org_bndroid_preview_Handset_toggle(duration:i64,mark:i64,now:i64)->i64{
    Countdown::new(duration,mark).toggle(now)
});
bridge!(Java_org_bndroid_preview_Handset_remaining(duration:i64,mark:i64,now:i64)->i64{
    Countdown::new(duration,mark).remaining(now)
});
bridge!(Java_org_bndroid_preview_Handset_convert(pair:i32,reverse:u8,value:f64)->f64{
    units::convert(pair,reverse!=0,value).unwrap_or(f64::NAN)
});

bridge!(Java_org_bndroid_preview_Handset_guestPanel(x:i32)->i32{shade::guest_panel(x)});
bridge!(Java_org_bndroid_preview_Handset_guestReveal(down:i32,up:i32,height:i32)->f32{
    shade::guest_reveal(down,up,height)
});
bridge!(Java_org_bndroid_preview_Handset_panel(x:i32,y:i32,width:i32,edit:u8)->i32{
    shade::panel(x,y,width,edit!=0)
});
bridge!(Java_org_bndroid_preview_Handset_slide(dx:i32,up:i32,height:i32,tracking:u8)->f32{
    shade::slide(dx,up,height,tracking!=0)
});
bridge!(Java_org_bndroid_preview_Handset_closes(up:i32,millis:i64,cancelled:u8)->u8{
    u8::from(shade::closes(up,millis,cancelled!=0))
});
bridge!(Java_org_bndroid_preview_Handset_notice(dx:i32,dy:i32,width:i32,elapsed:i64,clear:u8,cancel:u8)->i32{
    shade::release(dx,dy,width,elapsed,clear!=0,cancel!=0)
});
bridge!(Java_org_bndroid_preview_Handset_order(scores:i64)->i64{finder::order(scores as u64) as i64});
bridge!(Java_org_bndroid_preview_Handset_findItem(sorted:i64,slot:i32,count:i32)->i32{
    finder::select(sorted as u64, slot, count)
});
bridge!(Java_org_bndroid_preview_Handset_findHit(x:i32,y:i32,keyboard:u8,typed:u8)->i32{
    finder::hit(x,y,keyboard!=0,typed!=0)
});
bridge!(Java_org_bndroid_preview_Handset_findPoint(index:i32,typed:u8)->i32{
    finder::center(index,typed!=0).map_or(-1,|(x,y)|x|(y<<16))
});

bridge!(Java_org_bndroid_preview_Handset_page(index:i32)->i32{desktop::page(index)});
bridge!(Java_org_bndroid_preview_Handset_start(position:i32,count:i32)->i32{desktop::start(position,count)});
bridge!(Java_org_bndroid_preview_Handset_destination(count:i32,position:i32,width:i32,step:i32,x:i32,y:i32)->i32{
    desktop::destination(count,position,width,step,x,y)
});
bridge!(Java_org_bndroid_preview_Handset_source(index:i32,from:i32,to:i32)->i32{desktop::source(index,from,to)});
bridge!(Java_org_bndroid_preview_Handset_edge(x:i32,width:i32,page:i32,last:i32)->i32{
    desktop::edge(x,width,page,last)
});
bridge!(Java_org_bndroid_preview_Handset_axis(dx:i32,dy:i32,corner:u8)->i32{desktop::axis(dx,dy,corner!=0)});
bridge!(Java_org_bndroid_preview_Handset_swipe(track:i32,dx:i32,dy:i32,width:i32,elapsed:i64,last:u8)->i32{
    desktop::release(track,dx,dy,width,elapsed,last!=0)
});
bridge!(Java_org_bndroid_preview_Handset_offset(delta:f32,width:f32,outer:u8)->f32{
    desktop::offset(delta,width,outer!=0)
});

bridge!(Java_org_bndroid_device_Hardware_stream(w:i32,h:i32,a:i32,b:i32,pixels:i32)->i64{hardware::stream_score(w,h,a,b,pixels)});
bridge!(Java_org_bndroid_device_Hardware_rotation(sensor:i32,display:i32,front:u8)->i32{hardware::rotation(sensor,display,front!=0)});
bridge!(Java_org_bndroid_device_Hardware_point(x:f32,y:f32,rotation:i32,front:u8,vertical:u8)->f32{let (u,v)=hardware::sensor_point(x,y,rotation,front!=0); if vertical!=0{v}else{u}});
bridge!(Java_org_bndroid_device_Hardware_meter(value:f32,axis:i32,cross:i32,w:i32,h:i32,half:i32)->i32{hardware::meter_center(value,axis,cross,w,h,half)});
bridge!(Java_org_bndroid_device_Hardware_inset(pixels:i32,ratio:f32)->i32{hardware::crop_inset(pixels,ratio)});
bridge!(Java_org_bndroid_device_Hardware_zoom(low:f32,high:f32,value:f32)->f32{hardware::zoom(low,high,value)});
bridge!(Java_org_bndroid_device_Hardware_fix(lat:f64,lon:f64,meters:f32,age:i64)->u8{u8::from(hardware::valid_fix(lat,lon,meters,age))});
bridge!(Java_org_bndroid_device_Hardware_audio(duration:i64,bytes:i64)->u8{u8::from(hardware::valid_audio(duration,bytes))});
bridge!(Java_org_bndroid_device_Hardware_limit()->i32{hardware::RECORD_LIMIT_MS});
bridge!(Java_org_bndroid_device_Hardware_duration(start:i64,now:i64,at:i64,total:i64)->i64{hardware::record_duration(start,now,at,total)});
bridge!(Java_org_bndroid_device_Hardware_bytes()->i64{hardware::RECORD_BYTES});
bridge!(Java_org_bndroid_device_Hardware_dial(length:i32,key:i32)->u8{u8::from(hardware::digit_allowed(length,key))});
bridge!(Java_org_bndroid_device_Hardware_ease(t:f32)->f32{motion::ease(t)});
