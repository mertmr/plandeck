# Credits

## Fonts

- **Inter** 4.1 (Regular, Medium, SemiBold, and Inter Display SemiBold), files `assets/fonts/Inter-*.ttf`
  and `assets/fonts/InterDisplay-SemiBold.ttf`. An open-source sans-serif font by Rasmus Andersson and
  contributors, licensed under the SIL Open Font License, Version 1.1 (`assets/fonts/OFL.txt`).
  Source: https://github.com/rsms/inter. The fonts are bundled unchanged and are the interface font.

## Files

- `assets/new-project.mpp`, the empty project that new `.mpp` files start from, is made from Project 2010
  sample files in the test data of [MPXJ](https://github.com/joniles/mpxj) (GNU LGPL 2.1).
- `src/mspdi_elements.txt`, the element names of Microsoft Project's XML schema that a test checks exports
  against, is taken from MPXJ's encoding of that schema.

## Libraries

- egui / eframe (MIT or Apache-2.0), chrono, serde, serde_json, cfb, rfd, image and others — see Cargo.toml.
