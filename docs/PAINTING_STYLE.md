# Painting style

Version 2.0, 2026-12-18. Replaces the greyscale house style of version 1, which was a wrong reading of the maintainer's references. Source: the maintainer's style guide (`PAINTING_STYLE.md`, Turkish, written with GPT, kept outside the repository). The short form is in the MCP server instructions.

## 1. Choosing a profile

1. The user's instructions for the job, the references they approved and the areas they protected come first.
2. Within a project, keep the last approved palette. Without another choice, **Style 3** is the default.
3. **Style 2** is the warm beige stone and dark wood look.
4. Greyscale only when the user chooses it or the project profile requires it. A plan drawn in black does not mean grey paint.
5. A new reference gets a new named, versioned profile; an approved profile is not edited.

## 2. Rules for every profile

- The drawing stays on top and untouched: lines, text, hatching, dimensions, levels and symbols stay visible. Nothing is added: no title, legend, numbers, logo, notes or scale bar. Analysis numbers appear in check images only.
- Columns, embedded columns and concrete walls are **48,48,48** with the hatch visible; never gold. They are the regions with state `ink` (task 4.12); not every ink region is a wall (planters, posts, figures).
- Exterior walls and parapets are **69,69,69**. Glazing niches, openings, tables and counters are not merged into the facade wall.
- Every stair (treads, landings, side strips) is one flat light grey **226,227,226**. No per-tread colours or checker; the stair well is not a tread.
- A door swing and threshold take the floor of the room the door opens into; tile direction, joints and wood grain continue across.
- Sanitary fixtures (WC pans, basins) are white, never dark grey, even when the segmenter makes them ink regions. Lift shafts and cars are dark grey or unpainted, never wood. Glazing may be light blue. Galleries and real slab openings stay white.
- Tables, counters, shelves, chairs and fixed furniture get their own material, not the floor's. A long thin shape is not a wall because of its shape alone; check for a table in front of a row of chairs.
- Do not hide misclassified areas by filling every gap with one colour. Keep deliberate white, protected, uncertain and missing areas apart.

## 3. Style 3 (light marble, oak, anthracite)

sRGB targets; a photo texture is not expected to hit them pixel by pixel.

| Surface | Texture | Target RGB | Size and use |
|---|---|---|---|
| Corridor, open office, hall, approved terrace | Marble005, low-contrast checker | 232,232,229 and 211,211,208 | 80 × 80 cm squares, neighbouring stone turned 90° |
| Closed room, meeting room | Marble019 | 222,222,219 | 60 × 60 cm, one tone |
| WC floor | Marble019 | 214,214,212 | 30 × 30 cm |
| Kitchen | Marble005 | 208,208,205 | 30 × 30 cm |
| Service, storage | Concrete034 | 176,177,176 or 182,183,182 | low contrast |
| Table | Wood068 | 150,133,108 | light oak, grain along the long side |
| Bar body, curved counter, slats | Wood095 | 186,166,134 | warm light oak |
| Bookcase, shelf, dark bench | Wood049 | 84,74,60 | dark wood |
| Stone counter top | Marble019 | 240,240,238 | fine-veined white |
| Chair, upholstery | flat or faint fabric | 52,56,64 | dark navy |
| Interior wall | flat anthracite | 52,54,54 | |
| Stair | flat | 226,227,226 | one tone for the whole stair |
| Lift car / shaft | flat dark grey | 96,99,101 | always dark grey (or left unpainted), never wood or floor (maintainer, 2026-12-21) |
| Glazing | translucent light blue | 200,216,226 | 85 % opacity |
| Sanitary fixture | flat white | 246,246,244 | |

Terrace example: hall and terrace share the checker, the bar counter is warm oak, round and rectangular tables light oak, chairs dark, tower ring walls facade grey. Do not carry these decisions to another building automatically.

## 4. Style 2 (warm stone, dark wood)

| Surface | Texture | Target RGB | Use |
|---|---|---|---|
| Open circulation | Marble014 | 212,204,190 | 60 × 60 cm light beige stone |
| Office, reading, meeting | WoodFloor047 or WoodFloor051 | 176,162,144 to 192,178,160 | light greige parquet, one direction per space |
| Table, shelf, counter | Wood049 | 80,70,62 | dark wood |
| Chair | Leather025 | 206,203,197 | light grey |
| Interior wall | flat | 26,24,23 | near black |
| WC | Marble021 | 206,201,191 | light stone, small tiles |
| Kitchen | Marble020 | 200,194,184 | warm grey stone |
| Plant room | Concrete034 | 176,177,176 | concrete |
| Stair | flat | 226,227,226 | |
| Lift | flat dark grey | 96,99,101 | always dark grey or unpainted |
| Glazing | translucent light blue | 196,214,224 | 85 % opacity |

Column and facade colours come from section 2.

## 4a. Profiles in the engine (task Q3)

Style 3 and Style 2 are built into PlanPaint as data (`planpaint styles`, MCP `list_styles`); `apply_style` / `planpaint style` paints a whole analysis in one write: rooms, stairs and walls by kind, every other region by the surface assigned to it. A texture surface uses the project material named like its asset in lower case (`marble019`, `wood068`), shown in the surface's target tone (mean moved to the target, grain and veining kept) and tile size; wood turns along each area's long side (the texture's grain must run along its width, as ambientCG woods do). A texture that is not defined is painted in the flat target colour and reported as missing. The Marble005 two-tone checker of section 3 is not generated yet: the hall floor is one tone.

## 5. Textures

- Sources: textures the user supplies or may use, CC0 or similarly licensed libraries such as [ambientCG](https://ambientcg.com/), original patterns. Record origin URL, asset, license, resolution and physical size (`define_material`).
- Use the Color/BaseColor/Albedo map, never normal, roughness or displacement maps. Start at 1K.
- **Keep the colour.** Match the target tone per surface while keeping local variation of grain and veining; never convert a texture to grey.
- Seamless tiling; no second joint over a texture that already has joints. A missing texture becomes the flat target colour, reported as missing; never a look-alike of another material.
- Placement is reproducible (page anchor, fixed seed).

## 6. Scale

`paper_mm = real_cm × 10 / scale_denominator`, `px = paper_mm × dpi / 25.4`. At 1:50 and 300 dpi an 80 cm tile is 189 px. Check `get_scale` before materials; no print output on an assumed 1:50.

## 7. Lines and exports

- PDF exports turn coloured CAD pens grey by default (`ink: "neutral"`, task 4.11); `ink: "original"` keeps them when their colours carry meaning. PNG/TIFF linework is always grey. Lines are never forced to black automatically.
- Shadows (soft, low opacity, limited to the floor mask) are not available yet.

## 8. Before delivery

- Profile, scale and texture list recorded; wood and stone sampled from the output are coloured.
- Door swings, thresholds, landings and stair sides checked; every table, chair, shelf, column, glazing and shaft looked at.
- Protected and deliberately white areas kept apart from missing paint.
- Lines on top, hatching visible, columns dark grey.
- Final PDF reopened: paper size, orientation, a known distance and texture direction checked.
- Assumptions and uncertain regions reported separately, never written on the sheet.

## What PlanPaint cannot do yet

- Shadows and ambient occlusion.
- Splitting a region that holds two surfaces (for example a parapet strip that widens into a roof area).
