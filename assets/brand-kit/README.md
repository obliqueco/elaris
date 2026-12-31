# Digital brand kit

- logo/: SVG master, cropped SVG, black/white variants and transparent PNGs.
- web/: favicons, Apple touch icon, web-app icons, manifest and HTML metadata.
- native-app/: iOS asset catalog, Android adaptive/monochrome and legacy icons.
- social/: OG image (1200×630) and profile image (1024×1024), PNG and SVG.
- mockups/: cap and T-shirt digital presentation images.
- brand-guide/: palette, CSS variables and usage notes.

## Social sets

Each set pairs a 1024×1024 profile picture with a 1500×500 X banner. The banners use Instrument Sans.

| Elaris | Canary |
| --- | --- |
| Nebula · [avatar](social/elaris/nebula-avatar.png) · [banner](social/elaris/nebula-banner.png) | Flare · [avatar](social/canary/flare-avatar.png) · [banner](social/canary/flare-banner.png) |
| Azure · [avatar](social/elaris/azure-avatar.png) · [banner](social/elaris/azure-banner.png) | Honey · [avatar](social/canary/honey-avatar.png) · [banner](social/canary/honey-banner.png) |
| Eclipse · [avatar](social/elaris/eclipse-avatar.png) · [banner](social/elaris/eclipse-banner.png) | Graphite · [avatar](social/canary/graphite-avatar.png) · [banner](social/canary/graphite-banner.png) |
| Eclipse Gradient · [avatar](social/elaris/eclipse-gradient-avatar.png) · [banner](social/elaris/eclipse-gradient-banner.png) | Graphite Gradient · [avatar](social/canary/graphite-gradient-avatar.png) · [banner](social/canary/graphite-gradient-banner.png) |

## Elaris 0.5.0 release film

[Watch the 42-second film](social/elaris/elaris-0.5.0.mp4) · [English captions](social/elaris/elaris-0.5.0.vtt) · [Poster](social/elaris/elaris-0.5.0.jpg)

The film follows a tab search, a new Space, Shields and Reader View, then introduces the [experimental x64 Windows build](../../SETUP.md#windows-experimental). It uses the [White Orbit logo](logo/logo-white-orbit-2048.png). Pair the 1080p60 MP4 with the matching WebVTT file for captions.

The source recordings are [CC0](https://creativecommons.org/publicdomain/zero/1.0/). Music is [Static by HoliznaCC0](https://freemusicarchive.org/music/holiznacc0/lo-fi-and-chill/static-1/). Sound effects include recordings by [Kenney](https://opengameart.org/content/interface-sounds), [SoundBiterSFX](https://freesound.org/people/SoundBiterSFX/sounds/730938/), [Breviceps](https://freesound.org/people/Breviceps/sounds/447938/), [ManDaKi](https://freesound.org/people/ManDaKi/sounds/843786/) and [MegaPenguin13](https://freesound.org/people/MegaPenguin13/sounds/118206/).

## Desktop icons

Stable, beta and alpha builds use Eclipse. Canary and dev use Honey in light mode and Graphite in dark mode. The [Icon Composer documents](apple/Icon%20Exports/) supply the macOS appearance variants. The Linux and Windows window icons follow the desktop appearance where supported. Static launcher and executable icons use the light variant.

When changing the artwork, update the [Linux release](../../packaging/linux/icons/hicolor/) and [development](../../packaging/linux/icons-dev/hicolor/) sizes and scalable SVGs together with the [Windows ICO files](../../packaging/windows/). The browser also uses the 256 px Linux PNGs and [Graphite](apple/Icon%20Exports/Graphite.png) in About and onboarding.

## Website
Copy web/ contents into your site's /brand/ public directory, and social/ to /brand/social/. Adapt metadata.html to your framework. Replace example.com and description placeholders; adjust start_url if needed. A manifest alone does not create an installable PWA.

## Native apps
Import AppIcon.appiconset into Xcode Assets.xcassets; select it as the app icon. The default source is opaque and square. Merge Android res/ into your app resources and the icon attribute into your existing manifest, resolving naming conflicts. Adaptive artwork fits inside the 66dp safe circle. Native resources have not been compiled in Xcode/Android Studio: preview them on device before release.

## Source
The [white orbit logo](logo/logo-white-orbit.svg) has its own SVG master and transparent PNGs at 512, 1024 and 2048 pixels. Kit logo exports remain transparent even if you preview the SVG on white. Mockups are illustrative; no physical merchandise is included. This local edition has no payment or order processing.
