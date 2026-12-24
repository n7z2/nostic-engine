# Credits

Code from others that the engine is built with, beside Bevy and its own crates
(listed in `Cargo.toml`), where it does a part of the engine's work itself.

- **rerecast** (`nav::build`, the navigation mesh): a Rust port of Recast, by Jan
  Hohenheim and its contributors, <https://github.com/janhohenheim/rerecast>, under the
  MIT or Apache-2.0 licence (either, as its crate says). Recast itself, which it is
  ported from, is by Mikko Mononen and the recastnavigation contributors,
  <https://github.com/recastnavigation/recastnavigation>, under the zlib licence. The
  paths across the mesh (`nav::mesh`) are the engine's own, after Recast's Detour (its
  A* over polygons and its funnel).
