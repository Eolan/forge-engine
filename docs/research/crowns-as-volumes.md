# Crowns as volumes of leaves: prior art and patents (#381, D-114)

The question (#381, the owner's walk in the village's wood, 2026-10-31): the probes' rays and the
far sun shadows meet each plant's crown as an opaque proxy, so the leaves under the canopy read 0.78
to 0.92 of a path tracer's light and the far shadows are solid blobs that pop as the cards take over
at 60 m. The proposal: for those rays only, each crown is a volume of leaves the light passes
through by its leaf area density, Beer-Lambert's transmittance T = exp(−G u s) (G about 0.5 for
leaves at random angles, u the leaf area per cubic metre, s the chord through the crown). The cards
stay for the picture and the near sun shadows.

**Since (2026-12-12):** the far shadows are built this way (D-114 step 1). The probes are not:
measured again without clouds, the leaves under the canopy are at 0.97 to 1.02 of the path's
light with the opaque proxies (the 0.78 to 0.92 above was read against a path too bright under clouds,
#422), and the volumes tried for the probes' rays are further from it (D-114, "Step 2 measured").

Gathered 2026-12-10 by a research agent (web search and the papers' and patents' own pages where
they loaded); the patents searched again on 2026-12-11. Not legal advice.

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

Searched on 2026-12-10, and again on 2026-12-11 for the gaps the first search left (the claims
read on Google Patents' own pages, the Chinese ones in machine translation). Statuses and expiries
are Google's estimates. Not legal advice.

| Patent | Holder | Where; status | What its first claim requires | On the proposal |
|---|---|---|---|---|
| **US 10,762,695 B1** | Electronic Arts | US; live, filed 2019-02-21, to about 2039-02 (fees paid 2024) | Shadows: from a visible point, several rays towards a light in directions within a range set by the light's size; for each, whether it meets another object; an occlusion value made by accumulating the lighting information of the transparent objects the rays cross; stored in a buffer applied to the image | **The one that bears on it.** A sun ray that multiplied each crown's transmittance, towards a point of the sun's disc, accumulates what transparent objects let through. The proposal is changed so that no ray does (below) |
| US 10,970,920 B2 (its continuation) | Electronic Arts | US; live, to about 2039-02 | The same with a second ray from the hit, reflected or refracted, and a factor from how far the two diverge | no: no second ray |
| US 12,333,642 B2; US 2025/0278887 A1 pending | NVIDIA | US only; granted 2025-06-17, priority 2019-07-25, to 2039-07-25 | A ray from a pixel towards the light, a distance value for the pixel, the pixel in shadow by the ray's hit, and a blur of the shadow that follows the distance value; claim 10 with translucent foliage in the scene, claim 17 with alpha-tested geometry. No shadow map in these claims | not the crown model: it bears on how a shadow denoiser sizes its blur, with leaf cards as much as with crowns. Forge's own path filters by variance (AMD's FidelityFX shadow denoiser, MIT, from a hit mask without distances); SIGMA, which takes hit distances, is NVIDIA's own SDK under its licence |
| US 11,004,254 B2, US 11,847,733 B2 | NVIDIA | US; live, to 2039 | Shadows of alpha-tested geometry estimated by lookups in an alpha-only shadow map | no: no shadow map |
| US 11,704,859 B2 (US 2022/0058854) | Sony Interactive Entertainment | US, JP, KR granted; EP, CN pending; priority 2020-08-20, to 2040-08 | A GPU whose hardware unit walks the acceleration structure at the shader's request and reports intersections, the shader testing whether the ray passed through a transparent part of an element | the hardware's and its API's way of testing any candidate (alpha-tested cards today as much as crowns): the GPU vendor's ground, nothing particular to crowns |
| US 6,760,024 B1 and continuations | Pixar | filed 2000; expired | deep shadow maps | prior art |
| US 7,589,723 B2 | Microsoft | expired | translucent leaves from measured maps | prior art |
| CN 114445532 B, CN 110838162 B, CN 112206528 B, CN 110288688 B, CN 112862968 B, CN 115294255 B, CN 116071479 A | NetEase | China only; granted 2023 to 2026 (the last pending) | ambient occlusion in vertex colours from a shrunk crown box; vertex offsets round a character; leaf normals from an ellipsoid round the plant; render priority from a file; normals from the terrain's; random placement; a noise map for culling and colour | no: none has rays or a transmittance |
| CN 105913476 B; CN 117132700 A | Tencent | China only; granted 2017; pending | far vegetation fused with a 2-D terrain view; plants placed inside a map's polygon | no |
| CN 121937605 A | Guangzhou Boguan | China only; pending, priority 2026-01-20 | models painted with a Gaussian brush into semantic Gaussian primitives under a tree of boxes | no: its tree is an index; rays and density only in dependent claims on Gaussians |

**What was searched, on a patent database:** "leaf area density" with rendering or a ray (all
forestry, remote sensing or agriculture); crown or canopy with ray tracing and transmittance,
Beer-Lambert or extinction; procedural primitives or bounding volumes with foliage and
transmittance or stochastic; foliage with acceleration structure; foliage with transmittance or
opacity and a ray; tree or foliage with sphere, ellipsoid or bounding volume and density or
probability; leaf or canopy density with a ray or a shadow; by holder Microsoft, Sony, Electronic
Arts, Tencent, Ubisoft, Epic, Unity and Interactive Data Visualization. **Not run there** (Google
Patents refused requests again; a general web search only, which found nothing): by holder
NVIDIA, NetEase, miHoYo, Huawei, Samsung, Imagination, AMD and Intel. Espacenet, Justia,
Patentscope and Lens served nothing. Seen and not read: Tencent's US 12,592,025 (lightmap baking,
by its snippet).

## Read

- **No patent found claims crowns as volumes of leaves** with a transmittance from the leaf area
  density, in a renderer: ellipsoidal crowns with this attenuation go back to 1983, volume-density
  vegetation for global illumination to 1997, statistical crown occlusion in real time to 2006–2012.
- **One live claim bears on how the proposal first traced the sun:** Electronic Arts' US 10,762,695,
  claim 1, on shadows from several rays over a light's size that accumulate what the transparent
  objects they cross let through. **The alternative, taken into D-114:** no ray accumulates
  anything through a crown. A ray that crosses one takes it as an opaque hit at random, with the
  chance 1 − T of its chord, or passes: the sun's rays as the probes' were already to do, and as an
  alpha-tested leaf card answers a ray today, hit or passed. The average over a pixel's frames is
  the same T. It also ends a ray at its first crown taken.
- **Found on the way, in what Forge already does** (for the owner; #436): the jelly's tinted shadow
  (#180) multiplies the sun's light by the jelly a ray to a point of the sun's disc crossed, which
  is nearer that claim's words than anything in D-114. Since 2026-12-12 that ray goes to the sun's
  centre, one direction (D-051's amendment): nothing is spread over the light's size.
- **Still to do before a commercial release:** the holder searches that did not run, and a
  freedom-to-operate check by counsel, as for every patent note here.
