# Crowns as volumes of leaves: prior art and patents (#381, D-114)

The question (#381, the owner's walk in the village's wood, 2026-10-31): the probes' rays and the
far sun shadows meet each plant's crown as an opaque proxy, so the leaves under the canopy read 0.78
to 0.92 of a path tracer's light and the far shadows are solid blobs that pop as the cards take over
at 60 m. The proposal: for those rays only, each crown is a volume of leaves the light passes
through by its leaf area density, Beer-Lambert's transmittance T = exp(−G u s) (G about 0.5 for
leaves at random angles, u the leaf area per cubic metre, s the chord through the crown). The cards
stay for the picture and the near sun shadows.

Gathered 2026-12-10 by a research agent (web search and the papers' and patents' own pages where
they loaded). Not legal advice.

## Prior art

The model is forestry's and old in graphics:

- **Monsi and Saeki, 1953:** light through a plant canopy by Beer-Lambert's law, the leaf area
  index as the optical depth. The base of every canopy light model since.
- **Norman and Welles, 1983:** canopies as arrays of ellipsoidal sub-crowns, the direct beam and
  the sky's light attenuated through them, with multiple scattering
  (https://doi.org/10.2134/agronj1983.00021962007500030016x).
- **Reeves and Blau, 1985:** probabilistic shading and visibility of particle-system trees
  (SIGGRAPH 1985, https://history.siggraph.org/?p=107421).
- **Max, Mobley, Keating and Wu, 1997:** vegetation as a volume density of scattering surfaces for
  global illumination (https://www.osti.gov/biblio/649229).
- **Neyret, 1998:** ray-traced volumetric textures for forests and foliage (TVCG,
  https://evasion.inrialpes.fr/Publications/1998/Ney98).
- **Lokovic and Veach, 2000:** deep shadow maps, transmittance as a function of depth
  (https://graphics.stanford.edu/papers/deepshadows/).
- **Kim and Neumann, 2001:** opacity shadow maps for foliage, fur and hair.
- **Decaudin and Neyret, 2004:** real-time forests as volumetric textures
  (https://evasion.inrialpes.fr/Publications/2004/DN04).
- **Hegeman, Premože, Ashikhmin and Drettakis, 2006:** a tree's ambient occlusion from a
  statistical model of its leaves inside a sphere (https://hal.archives-ouvertes.fr/inria-00606775;
  the detail from a search snippet, the paper's PDF was not reachable).
- **Boulanger, Bouatouch and Pattanaik, 2008:** real-time indirect light of trees from a
  probabilistic leaf distribution (CGF 27(4)).
- **Gumbau et al., 2008:** foliage shadows from the leaf density along the light's direction.
- **Yuksel and Keyser, 2008:** deep opacity maps (https://cemyuksel.com/research/deepopacity/).
- **Bruneton and Neyret, 2012:** real-time forest lighting at all scales, the shadows between and
  inside trees included (CGF 31(2)).
- **Shipped:** Unreal Engine's two-sided mesh distance fields for foliage, "translucent" for its
  distance-field shadows and occlusion
  (https://dev.epicgames.com/documentation/en-us/unreal-engine/mesh-distance-fields-in-unreal-engine).
- **DDGI** (the probes Forge's follow): NVIDIA's GTC 2019 talk S9900, slide 13: "No patents on the
  algorithm".

## Patents met

| Patent | Holder | Status | What it claims | On the proposal |
|---|---|---|---|---|
| US 6,760,024 B1 and continuations (US 7,023,438, US 7,233,332) | Pixar | filed 2000-07-19; expired about 2020 by its term (the status page did not load) | deep shadow maps: per-pixel visibility functions of depth, compressed | the nearest in spirit (shadow rays through volumes), expired: prior art |
| US 7,589,723 B2 | Microsoft | filed 2005; listed "Expired - Fee Related" | translucent leaves from measured reflectance and transmittance maps | single leaves, not crowns; expired |
| US 11,004,254 and continuations US 11,847,733, US 12,333,642 | NVIDIA | live (2021 to 2025; priority date not read) | ray-traced shadows of alpha-tested geometry estimated by lookups in an alpha-only shadow map | no: no shadow map, no alpha test of leaves; stays clear while nothing estimates the cards' shadow hits through a shadow map |
| CN 114445532 A, CN 110838162 B, CN 112206528 B, CN 110288688 B, CN 112862968 B, CN 115294255 A, CN 116071479 A; CN 105913476 A | NetEase; Tencent | China only | vegetation rendering methods (titles and keywords only) | **not read: the gap** |

**What was searched:** Google Patents in G06T15 for crown, foliage, vegetation or canopy with
transmittance, opacity or attenuation and rays or shadows (the claims field: 198 results, about 47
read; vegetation terms in titles: 171, all read); then Google Patents and Espacenet refused every
request, so "leaf area density" and the searches by holder (NVIDIA, Microsoft, Sony, EA, Ubisoft,
Epic, Unity, IDV) ran on a general web search only, which found nothing relevant.

## Read

- No live patent found whose first claim reads on crowns as Beer-Lambert volumes for probe, bounce
  or sun rays; ellipsoidal crowns with this attenuation go back to 1983, volume-density vegetation
  for global illumination to 1997, statistical crown occlusion in real time to 2006–2012.
- **Before building:** re-run the holder and "leaf area density" searches on Google Patents, and
  read the claims of the Chinese vegetation patents above. Before a commercial release, a
  freedom-to-operate check by counsel, as for every patent note here.
- **If one turns up:** opacity or deep shadow maps (2000, 2001: prior art) for the far shadows.
