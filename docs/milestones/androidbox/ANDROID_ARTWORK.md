# Android phone artwork

[Home](APK_PREVIEW.md#phone-gestures) uses the existing alpine scene by
default. Select the second background on the Wallpaper page to see the
coast. Both images fill the guest screen. App names, shadows, icons, the
clock, status and home handle are drawn separately, so they keep updating
as you change languages, switch tasks or adjust brightness.

| Asset | Use |
| --- | --- |
| [Alpine](../../../user/app-manager/preview/assets/alpine.webp) | Default wallpaper |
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

The custom kernel gallery uses the pixels of QEMU's software display. The
wallpaper itself contains no controls. The new coast scene was generated
with the built-in `image_gen` tool, then encoded with FFmpeg for the guest.
The generation prompt was

> Use case: photorealistic-natural. Original full-bleed smartphone wallpaper, a tall vertical 9:20 canvas. Straight-down aerial fine art photograph of a quiet Pacific cove. The top 36% is a very clean deep sapphire ocean with gentle subtle ripples fading into turquoise and translucent sea glass. A single graceful diagonal arc of finely textured white surf curves through the middle of the picture from the lower left to the upper right, rolling onto a smooth apricot and rose sand beach. Long soft violet shadows of palm fronds enter only at the lower right edge of the sand, creating a calm dark lower quarter. Airy sunlit golden morning, luminous but natural colour, elegant simplicity, real foam, no clutter. Compose for a narrow vertical centre crop, with the strongest curve near the centre and quiet dark top region. Full bleed image only. No typography, logos, interface, phone, borders, people, boats or buildings.
