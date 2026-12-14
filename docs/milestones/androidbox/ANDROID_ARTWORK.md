# Android phone artwork

[AndroidBox Home](APK_PREVIEW.md#phone-gestures) and the [SDK desktop](ANDROID_SDK.md#desktop)
start with Prism. The mountains and coast remain available. The three
images fill the guest screen. App names, shadows, icons, the
clock, status and home handle are drawn separately, so they keep updating
as you change languages, switch tasks or adjust brightness.

The offline Rust desktop uses [a compact RGB copy](../../../crates/bndr-ui/assets/alpine/prism.rgb)
at 90 × 200. The renderer samples it bilinearly to stay within the 1 MiB
launcher image budget. Change the accent under Display to see the mountain
variant. The original full-size wallpaper remains in the Android apps.

| Asset | Use |
| --- | --- |
| [Prism](../../../user/app-manager/preview/assets/prism.webp) | Default Android desktop wallpaper |
| [Alpine](../../../user/app-manager/preview/assets/alpine.webp) | Mountain wallpaper |
| [Coast](../../../user/app-manager/preview/assets/coast.webp) | Second wallpaper, encoded as WebP |
| [Icon atlas](../../../user/app-manager/preview/assets/launcher_icons.png) | Dock tools and controls |
| [DeskIcons.java](../../../user/app-manager/preview/DeskIcons.java) | Live clock hands and date, language globe, lock and controls |
| [TaskHome.java](../../../user/app-manager/preview/TaskHome.java) | APK drawables and fallback artwork |

The [SDK desktop](../../../user/android-home/LaunchTarget.java) renders
Android launcher activities, including adaptive icon layers. The
[launcher drawings](../../../user/android-home/AppArtwork.java) include
a paper and pencil, a red book with a ribbon, a pocket calculator, stacked photos, a folder,
an address book and a camera. Each is rendered into the icon mask
without altering the original app. The local
[Notes](../../../fixtures/art-runtime/notes/res/drawable/notebook.xml),
[Counter](../../../fixtures/art-runtime/app/res/drawable/counter.xml),
[bill](../../../fixtures/art-runtime/bill/base/res/drawable/bill.xml),
[Postcards](../../../fixtures/art-runtime/expansion/res/drawable/album.xml),
[contact card](../../../fixtures/art-runtime/address/res/drawable/cards.xml)
and [message board](../../../fixtures/art-runtime/relay/res/drawable/message.xml)
APKs each have their own vector drawable. The system can also show these
icons in task cards. The [SDK gallery](ANDROID_SDK.md) uses unedited
Android display captures.

The appearance controls take inspiration from Apple's public
[Home Screen guide](https://support.apple.com/guide/iphone/iph385473442/27/ios/27)
and [Control Center guide](https://support.apple.com/guide/iphone/use-and-customize-control-center-iph59095ec58/27/ios/27).
Bndroid implements the visual effects with its own Canvas paths,
wallpaper sampling, icon treatments and animations. The two Android
launchers share [glass rendering](../../../user/app-manager/preview/Glass.java),
[control symbols](../../../user/app-manager/preview/ControlGlyphs.java)
and [widget faces](../../../user/app-manager/preview/WidgetFace.java).
No Apple graphics, typefaces or system binaries are required.

The custom kernel gallery uses the pixels of QEMU's software display. The
wallpaper itself contains no controls. The new coast scene was generated
with the built-in `image_gen` tool, then encoded with FFmpeg for the guest.
The generation prompt was

> Use case: photorealistic-natural. Original full-bleed smartphone wallpaper, a tall vertical 9:20 canvas. Straight-down aerial fine art photograph of a quiet Pacific cove. The top 36% is a very clean deep sapphire ocean with gentle subtle ripples fading into turquoise and translucent sea glass. A single graceful diagonal arc of finely textured white surf curves through the middle of the picture from the lower left to the upper right, rolling onto a smooth apricot and rose sand beach. Long soft violet shadows of palm fronds enter only at the lower right edge of the sand, creating a calm dark lower quarter. Airy sunlit golden morning, luminous but natural colour, elegant simplicity, real foam, no clutter. Compose for a narrow vertical centre crop, with the strongest curve near the centre and quiet dark top region. Full bleed image only. No typography, logos, interface, phone, borders, people, boats or buildings.

The Prism wallpaper was generated with the built-in `image_gen` tool and encoded as WebP using FFmpeg. The generation prompt was

> Use case: stylized-concept. An original flagship phone system wallpaper called Prism Tide. Portrait full bleed 9:20 vertical aspect. Abstract fine-art macro photograph of just two enormous overlapping polished translucent optical gel-glass surfaces in blue light, their soft inflated edges extend far past the edges of the screen. The top quarter is a rich, very smooth midnight cobalt to violet gradient, calm negative space, readable under white type. One very large, simple sweeping S-shaped curve of refracted deep ultramarine and luminous periwinkle enters halfway along the left edge and arcs towards the right 65% down. The edge is impeccably smooth and thick like the rim of a magnifying lens and casts a soft luminous shadow. A second large pillowy circular lens arcs up from the bottom right, with a bright turquoise pool of light and violet reflections, a very thin apricot-pink spectral highlight where the lenses meet. Deep blue at the foot. Quiet, bold sculptural forms. Silky, premium precise industrial design lighting. The effect of expensive real glass caustics, smooth subtle gradients with no banding, tactile rounded surfaces, simple composition. Design to allow a narrow centered vertical crop. Absolutely no text, letters, UI, device frames, logos, bubbles, small elements, stars, or borders.
